use crate::{
    history::now_epoch_ms,
    json5::{self, Json5Value},
};
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

const MAX_STORE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_SNIPPET_BYTES: usize = 64 * 1024;
const MAX_CLIPBOARD_ITEM_BYTES: usize = 256 * 1024;

// ---------------------------------------------------------------------------
// Shell Profiles (P04) — distinct from named workspace layouts
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellProfile {
    pub id: String,
    pub name: String,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: BTreeMap<String, String>,
}

pub fn validate_profile_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Profile name cannot be empty".to_owned());
    }
    if trimmed.len() > 64 {
        return Err("Profile name exceeds 64 characters".to_owned());
    }
    if matches!(trimmed, "." | ".." | "default" | "__default__") {
        return Err(format!("'{trimmed}' is a reserved profile name"));
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || matches!(c, '/' | '\\'))
    {
        return Err("Profile name contains forbidden characters".to_owned());
    }
    Ok(trimmed.to_owned())
}

pub struct ProfileStore {
    path: PathBuf,
    profiles: Vec<ShellProfile>,
    last_error: Option<String>,
    corrupt_on_disk: bool,
}

impl ProfileStore {
    pub fn open(data_dir: &Path) -> Self {
        Self::open_file(data_dir.join("profiles.json"))
    }

    pub fn open_file(path: PathBuf) -> Self {
        match load_profiles(&path) {
            Ok(profiles) => Self {
                path,
                profiles,
                last_error: None,
                corrupt_on_disk: false,
            },
            Err(err) => Self {
                path,
                profiles: Vec::new(),
                last_error: Some(err),
                corrupt_on_disk: true,
            },
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn profiles(&self) -> &[ShellProfile] {
        &self.profiles
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn find_by_name(&self, name: &str) -> Option<&ShellProfile> {
        self.profiles
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    }

    pub fn add_or_update(&mut self, mut profile: ShellProfile) -> Result<ShellProfile, String> {
        if self.corrupt_on_disk {
            return Err(
                "profiles.json is unreadable on disk; repair or reset it before saving".to_owned(),
            );
        }
        profile.name = validate_profile_name(&profile.name)?;
        profile.program = profile.program.trim().to_owned();
        if profile.program.is_empty() {
            return Err("Profile program cannot be empty".to_owned());
        }
        if profile.program.chars().any(|c| c.is_control()) {
            return Err("Profile program contains control characters".to_owned());
        }
        if profile.id.trim().is_empty() {
            profile.id = format!("profile-{}", slug_id(&profile.name));
        }

        if let Some(existing) = self
            .profiles
            .iter()
            .find(|p| p.id != profile.id && p.name.eq_ignore_ascii_case(&profile.name))
        {
            return Err(format!("Duplicate profile name '{}'", existing.name));
        }

        if let Some(slot) = self.profiles.iter_mut().find(|p| p.id == profile.id) {
            *slot = profile.clone();
        } else {
            self.profiles.push(profile.clone());
        }
        self.persist()?;
        Ok(profile)
    }

    pub fn delete(&mut self, id: &str) -> Result<bool, String> {
        if self.corrupt_on_disk {
            return Err("profiles.json is unreadable on disk".to_owned());
        }
        let before = self.profiles.len();
        self.profiles.retain(|p| p.id != id);
        if self.profiles.len() == before {
            return Ok(false);
        }
        self.persist()?;
        Ok(true)
    }

    fn persist(&mut self) -> Result<(), String> {
        let json = serialize_profiles(&self.profiles);
        atomic_write_private(&self.path, json.as_bytes())?;
        self.last_error = None;
        self.corrupt_on_disk = false;
        Ok(())
    }
}

fn load_profiles(path: &Path) -> Result<Vec<ShellProfile>, String> {
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("read {}: {e}", path.display())),
    };
    if meta.len() > MAX_STORE_BYTES {
        return Err("profiles.json exceeds 2 MiB limit".to_owned());
    }
    let text = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    parse_profiles_json(&text)
}

pub fn parse_profiles_json(input: &str) -> Result<Vec<ShellProfile>, String> {
    let val = json5::parse(input)?;
    let arr = match &val {
        Json5Value::Array(a) => a,
        Json5Value::Object(map) => match map.get("profiles") {
            Some(Json5Value::Array(a)) => a,
            _ => return Err("profiles.json must be an array or { profiles: [...] }".to_owned()),
        },
        _ => return Err("profiles.json must be an array or object".to_owned()),
    };
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let obj = item
            .as_object()
            .ok_or_else(|| "profile entry must be an object".to_owned())?;
        let name = validate_profile_name(
            obj.get("name")
                .and_then(Json5Value::as_str)
                .ok_or_else(|| "profile missing 'name'".to_owned())?,
        )?;
        let id = obj
            .get("id")
            .and_then(Json5Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("profile-{}", slug_id(&name)));
        let program = obj
            .get("program")
            .or_else(|| obj.get("shell"))
            .and_then(Json5Value::as_str)
            .ok_or_else(|| format!("profile '{name}' missing 'program'"))?
            .trim()
            .to_owned();
        if program.is_empty() {
            return Err(format!("profile '{name}' has empty program"));
        }
        let mut args = Vec::new();
        if let Some(Json5Value::Array(raw_args)) = obj.get("args") {
            for a in raw_args {
                args.push(
                    a.as_str()
                        .ok_or_else(|| format!("profile '{name}' arg must be string"))?
                        .to_owned(),
                );
            }
        }
        let cwd = obj
            .get("cwd")
            .and_then(Json5Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from);
        let mut env = BTreeMap::new();
        if let Some(Json5Value::Object(raw_env)) = obj.get("env") {
            for (k, v) in raw_env {
                if let Some(vs) = v.as_str() {
                    env.insert(k.clone(), vs.to_owned());
                }
            }
        }
        out.push(ShellProfile {
            id,
            name,
            program,
            args,
            cwd,
            env,
        });
    }
    Ok(out)
}

fn serialize_profiles(profiles: &[ShellProfile]) -> String {
    let mut out = String::from("{\n  \"schemaVersion\": 1,\n  \"profiles\": [");
    for (i, p) in profiles.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("\n    {\n");
        out.push_str(&format!("      \"id\": {},\n", json5::escape_string(&p.id)));
        out.push_str(&format!(
            "      \"name\": {},\n",
            json5::escape_string(&p.name)
        ));
        out.push_str(&format!(
            "      \"program\": {},\n",
            json5::escape_string(&p.program)
        ));
        let args: Vec<String> = p.args.iter().map(|a| json5::escape_string(a)).collect();
        out.push_str(&format!("      \"args\": [{}],\n", args.join(", ")));
        match &p.cwd {
            Some(dir) => out.push_str(&format!(
                "      \"cwd\": {},\n",
                json5::escape_string(&dir.to_string_lossy())
            )),
            None => out.push_str("      \"cwd\": null,\n"),
        }
        let env_pairs: Vec<String> = p
            .env
            .iter()
            .map(|(k, v)| format!("{}: {}", json5::escape_string(k), json5::escape_string(v)))
            .collect();
        out.push_str(&format!("      \"env\": {{{}}}\n", env_pairs.join(", ")));
        out.push_str("    }");
    }
    if !profiles.is_empty() {
        out.push_str("\n  ");
    }
    out.push_str("]\n}\n");
    out
}

// ---------------------------------------------------------------------------
// Snippets Library (P09) — pure data, never executed on load
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snippet {
    pub id: String,
    pub name: String,
    pub content: String,
    pub description: Option<String>,
    pub tags: Vec<String>,
}

pub struct SnippetStore {
    path: PathBuf,
    snippets: Vec<Snippet>,
    last_error: Option<String>,
}

impl SnippetStore {
    pub fn open(data_dir: &Path) -> Self {
        Self::open_file(data_dir.join("snippets.json"))
    }

    pub fn open_file(path: PathBuf) -> Self {
        match load_snippets(&path) {
            Ok(snippets) => Self {
                path,
                snippets,
                last_error: None,
            },
            Err(err) => Self {
                path,
                snippets: Vec::new(),
                last_error: Some(err),
            },
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn snippets(&self) -> &[Snippet] {
        &self.snippets
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn find_by_name(&self, name: &str) -> Option<&Snippet> {
        self.snippets
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name))
    }

    pub fn add(
        &mut self,
        name: &str,
        content: &str,
        description: Option<String>,
        tags: Vec<String>,
    ) -> Result<Snippet, String> {
        let clean_name = validate_snippet_name(name)?;
        if content.is_empty() {
            return Err("Snippet content cannot be empty".to_owned());
        }
        if content.len() > MAX_SNIPPET_BYTES {
            return Err("Snippet exceeds 64 KiB size limit".to_owned());
        }
        if self
            .snippets
            .iter()
            .any(|s| s.name.eq_ignore_ascii_case(&clean_name))
        {
            return Err(format!("Snippet '{clean_name}' already exists"));
        }
        let snippet = Snippet {
            id: format!("snip-{}-{}", slug_id(&clean_name), now_epoch_ms()),
            name: clean_name,
            content: content.to_owned(),
            description: description.filter(|d| !d.trim().is_empty()),
            tags: tags
                .into_iter()
                .map(|t| t.trim().to_owned())
                .filter(|t| !t.is_empty())
                .collect(),
        };
        self.snippets.push(snippet.clone());
        self.persist()?;
        Ok(snippet)
    }

    pub fn delete(&mut self, id: &str) -> Result<bool, String> {
        let before = self.snippets.len();
        self.snippets.retain(|s| s.id != id);
        if self.snippets.len() == before {
            return Ok(false);
        }
        self.persist()?;
        Ok(true)
    }

    /// Validate and merge an external snippet JSON export without executing any content.
    pub fn import_json(&mut self, input: &str) -> Result<usize, String> {
        let parsed = parse_snippets_json(input)?;
        let mut added = 0usize;
        for snip in parsed {
            if !self
                .snippets
                .iter()
                .any(|s| s.name.eq_ignore_ascii_case(&snip.name))
            {
                self.snippets.push(snip);
                added += 1;
            }
        }
        if added > 0 {
            self.persist()?;
        }
        Ok(added)
    }

    fn persist(&mut self) -> Result<(), String> {
        let json = serialize_snippets(&self.snippets);
        atomic_write_private(&self.path, json.as_bytes())?;
        self.last_error = None;
        Ok(())
    }
}

fn validate_snippet_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Snippet name cannot be empty".to_owned());
    }
    if trimmed.len() > 64 {
        return Err("Snippet name exceeds 64 characters".to_owned());
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err("Snippet name contains control characters".to_owned());
    }
    Ok(trimmed.to_owned())
}

fn load_snippets(path: &Path) -> Result<Vec<Snippet>, String> {
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("read {}: {e}", path.display())),
    };
    if meta.len() > MAX_STORE_BYTES {
        return Err("snippets.json exceeds 2 MiB limit".to_owned());
    }
    let text = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    parse_snippets_json(&text)
}

pub fn parse_snippets_json(input: &str) -> Result<Vec<Snippet>, String> {
    let val = json5::parse(input)?;
    let arr = match &val {
        Json5Value::Array(a) => a,
        Json5Value::Object(map) => match map.get("snippets") {
            Some(Json5Value::Array(a)) => a,
            _ => return Err("snippets JSON must be an array or { snippets: [...] }".to_owned()),
        },
        _ => return Err("snippets JSON must be an array or object".to_owned()),
    };
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let obj = item
            .as_object()
            .ok_or_else(|| "snippet entry must be an object".to_owned())?;
        let name = validate_snippet_name(
            obj.get("name")
                .or_else(|| obj.get("title"))
                .and_then(Json5Value::as_str)
                .ok_or_else(|| "snippet missing 'name'".to_owned())?,
        )?;
        let content = obj
            .get("content")
            .or_else(|| obj.get("command"))
            .and_then(Json5Value::as_str)
            .ok_or_else(|| format!("snippet '{name}' missing 'content'"))?
            .to_owned();
        if content.is_empty() || content.len() > MAX_SNIPPET_BYTES {
            return Err(format!("snippet '{name}' has invalid content length"));
        }
        let id = obj
            .get("id")
            .and_then(Json5Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("snip-{}", slug_id(&name)));
        let description = obj
            .get("description")
            .and_then(Json5Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned);
        let mut tags = Vec::new();
        if let Some(Json5Value::Array(raw_tags)) = obj.get("tags") {
            for t in raw_tags {
                if let Some(ts) = t.as_str()
                    && !ts.trim().is_empty()
                {
                    tags.push(ts.trim().to_owned());
                }
            }
        }
        out.push(Snippet {
            id,
            name,
            content,
            description,
            tags,
        });
    }
    Ok(out)
}

fn serialize_snippets(snippets: &[Snippet]) -> String {
    let mut out = String::from("{\n  \"schemaVersion\": 1,\n  \"snippets\": [");
    for (i, s) in snippets.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("\n    {\n");
        out.push_str(&format!("      \"id\": {},\n", json5::escape_string(&s.id)));
        out.push_str(&format!(
            "      \"name\": {},\n",
            json5::escape_string(&s.name)
        ));
        out.push_str(&format!(
            "      \"content\": {},\n",
            json5::escape_string(&s.content)
        ));
        match &s.description {
            Some(d) => out.push_str(&format!(
                "      \"description\": {},\n",
                json5::escape_string(d)
            )),
            None => out.push_str("      \"description\": null,\n"),
        }
        let tags: Vec<String> = s.tags.iter().map(|t| json5::escape_string(t)).collect();
        out.push_str(&format!("      \"tags\": [{}]\n", tags.join(", ")));
        out.push_str("    }");
    }
    if !snippets.is_empty() {
        out.push_str("\n  ");
    }
    out.push_str("]\n}\n");
    out
}

// ---------------------------------------------------------------------------
// Clipboard History (P10) — never logs sensitive content
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardEntry {
    pub id: String,
    pub text: String,
    pub timestamp_ms: i64,
}

pub struct ClipboardStore {
    path: PathBuf,
    entries: Vec<ClipboardEntry>,
    max_items: usize,
    seq: u64,
    last_error: Option<String>,
}

impl ClipboardStore {
    pub fn open(data_dir: &Path, max_items: usize) -> Self {
        Self::open_file(data_dir.join("clipboard-history.json"), max_items)
    }

    pub fn open_file(path: PathBuf, max_items: usize) -> Self {
        let cap = max_items.clamp(1, 500);
        match load_clipboard(&path, cap) {
            Ok(entries) => Self {
                path,
                entries,
                max_items: cap,
                seq: 0,
                last_error: None,
            },
            Err(err) => Self {
                path,
                entries: Vec::new(),
                max_items: cap,
                seq: 0,
                last_error: Some(err),
            },
        }
    }

    pub fn entries(&self) -> &[ClipboardEntry] {
        &self.entries
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn set_max_items(&mut self, max_items: usize) {
        self.max_items = max_items.clamp(1, 500);
        if self.entries.len() > self.max_items {
            self.entries.truncate(self.max_items);
            let _ = self.persist();
        }
    }

    /// Capture a text entry, deduplicating identical text and enforcing retention bounds.
    pub fn capture(&mut self, text: &str) -> Result<bool, String> {
        if text.is_empty() || text.len() > MAX_CLIPBOARD_ITEM_BYTES {
            return Ok(false);
        }
        self.entries.retain(|e| e.text != text);
        self.seq = self.seq.saturating_add(1);
        let ts = now_epoch_ms();
        self.entries.insert(
            0,
            ClipboardEntry {
                id: format!("clip-{ts}-{}", self.seq),
                text: text.to_owned(),
                timestamp_ms: ts,
            },
        );
        if self.entries.len() > self.max_items {
            self.entries.truncate(self.max_items);
        }
        self.persist()?;
        Ok(true)
    }

    pub fn delete(&mut self, id: &str) -> Result<bool, String> {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        if self.entries.len() == before {
            return Ok(false);
        }
        self.persist()?;
        Ok(true)
    }

    pub fn clear(&mut self) -> Result<(), String> {
        self.entries.clear();
        self.persist()
    }

    fn persist(&mut self) -> Result<(), String> {
        let json = serialize_clipboard(&self.entries);
        match atomic_write_private(&self.path, json.as_bytes()) {
            Ok(()) => {
                self.last_error = None;
                Ok(())
            }
            Err(err) => {
                self.last_error = Some(err.clone());
                Err(err)
            }
        }
    }
}

fn load_clipboard(path: &Path, max_items: usize) -> Result<Vec<ClipboardEntry>, String> {
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("read {}: {e}", path.display())),
    };
    if meta.len() > MAX_STORE_BYTES {
        return Err("clipboard-history.json exceeds 2 MiB limit".to_owned());
    }
    let text = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    parse_clipboard_json(&text, max_items)
}

pub fn parse_clipboard_json(input: &str, max_items: usize) -> Result<Vec<ClipboardEntry>, String> {
    let val = json5::parse(input)?;
    let arr = match &val {
        Json5Value::Array(a) => a,
        Json5Value::Object(map) => match map.get("items") {
            Some(Json5Value::Array(a)) => a,
            _ => return Err("clipboard JSON must be an array or { items: [...] }".to_owned()),
        },
        _ => return Err("clipboard JSON must be an array or object".to_owned()),
    };
    let mut out = Vec::new();
    let mut seen_ids = std::collections::BTreeSet::new();
    for (idx, item) in arr.iter().enumerate() {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let Some(text) = obj
            .get("text")
            .or_else(|| obj.get("content"))
            .and_then(Json5Value::as_str)
        else {
            continue;
        };
        if text.is_empty() || text.len() > MAX_CLIPBOARD_ITEM_BYTES {
            continue;
        }
        let id = obj
            .get("id")
            .and_then(Json5Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("clip-import-{idx}"));
        if !seen_ids.insert(id.clone()) {
            continue;
        }
        let timestamp_ms = obj
            .get("timestamp")
            .or_else(|| obj.get("timestampMs"))
            .and_then(Json5Value::as_f64)
            .map(|n| n as i64)
            .unwrap_or(0);
        out.push(ClipboardEntry {
            id,
            text: text.to_owned(),
            timestamp_ms,
        });
        if out.len() >= max_items {
            break;
        }
    }
    Ok(out)
}

fn serialize_clipboard(entries: &[ClipboardEntry]) -> String {
    let mut out = String::from("{\n  \"schemaVersion\": 1,\n  \"items\": [");
    for (i, e) in entries.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("\n    {\n");
        out.push_str(&format!("      \"id\": {},\n", json5::escape_string(&e.id)));
        out.push_str(&format!(
            "      \"text\": {},\n",
            json5::escape_string(&e.text)
        ));
        out.push_str(&format!("      \"timestampMs\": {}\n", e.timestamp_ms));
        out.push_str("    }");
    }
    if !entries.is_empty() {
        out.push_str("\n  ");
    }
    out.push_str("]\n}\n");
    out
}

fn slug_id(name: &str) -> String {
    let slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "item".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn atomic_write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create dir: {e}"))?;
    }
    let tmp = path.with_extension("json.tmp");
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&tmp).map_err(|e| format!("open temp: {e}"))?;
    file.write_all(bytes)
        .and_then(|()| file.sync_data())
        .map_err(|e| format!("write temp: {e}"))?;
    drop(file);
    fs::rename(&tmp, path).map_err(|e| format!("rename: {e}"))
}

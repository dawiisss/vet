use std::{
    collections::BTreeSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

const MAX_MANIFEST_BYTES: usize = 512 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TaskSource {
    Npm,
    Cargo,
    Make,
    Python,
    DockerCompose,
    Deno,
    Taskfile,
}

impl TaskSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Npm => "npm",
            Self::Cargo => "Cargo",
            Self::Make => "Make",
            Self::Python => "Python",
            Self::DockerCompose => "Compose",
            Self::Deno => "Deno",
            Self::Taskfile => "Taskfile",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredTask {
    pub id: String,
    pub source: TaskSource,
    pub name: String,
    pub program: String,
    pub args: Vec<String>,
    pub display_command: String,
    pub cwd: PathBuf,
}

/// Discover runnable project tasks from manifests in `root` purely by static file parsing.
/// Never executes project code or spawns external tools.
pub fn discover_scripts(root: &Path) -> Vec<DiscoveredTask> {
    let mut tasks = Vec::new();
    let Ok(canon_root) = fs::canonicalize(root) else {
        return tasks;
    };

    discover_npm(&canon_root, &mut tasks);
    discover_cargo(&canon_root, &mut tasks);
    discover_make(&canon_root, &mut tasks);
    discover_python(&canon_root, &mut tasks);
    discover_compose(&canon_root, &mut tasks);
    discover_deno(&canon_root, &mut tasks);
    discover_taskfile(&canon_root, &mut tasks);
    tasks
}

fn read_bounded(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return None;
    }
    let mut f = fs::File::open(path).ok()?;
    let mut buf = Vec::with_capacity((meta.len() as usize).min(MAX_MANIFEST_BYTES));
    let mut limited = f.by_ref().take(MAX_MANIFEST_BYTES as u64);
    limited.read_to_end(&mut buf).ok()?;
    String::from_utf8(buf).ok()
}

fn discover_npm(root: &Path, out: &mut Vec<DiscoveredTask>) {
    let Some(text) = read_bounded(&root.join("package.json")) else {
        return;
    };
    for (name, cmd) in extract_json_string_map(&text, "scripts") {
        if !is_safe_task_name(&name) {
            continue;
        }
        out.push(DiscoveredTask {
            id: format!("npm:{name}"),
            source: TaskSource::Npm,
            display_command: if cmd.is_empty() {
                format!("npm run {name}")
            } else {
                cmd
            },
            program: if cfg!(windows) {
                "npm.cmd".to_owned()
            } else {
                "npm".to_owned()
            },
            args: vec!["run".to_owned(), "--".to_owned(), name.clone()],
            name,
            cwd: root.to_path_buf(),
        });
    }
}

fn discover_cargo(root: &Path, out: &mut Vec<DiscoveredTask>) {
    let Some(text) = read_bounded(&root.join("Cargo.toml")) else {
        return;
    };
    let is_workspace = text.contains("[workspace]");
    let defaults: &[(&str, &[&str])] = if is_workspace {
        &[
            ("check", &["check", "--workspace"]),
            ("test", &["test", "--workspace"]),
            ("build", &["build", "--workspace"]),
            ("clippy", &["clippy", "--workspace", "--all-targets"]),
        ]
    } else {
        &[
            ("check", &["check"]),
            ("test", &["test"]),
            ("build", &["build"]),
            ("run", &["run"]),
        ]
    };
    for (name, args) in defaults {
        let arg_vec: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
        out.push(DiscoveredTask {
            id: format!("cargo:{name}"),
            source: TaskSource::Cargo,
            name: (*name).to_owned(),
            program: "cargo".to_owned(),
            display_command: format!("cargo {}", arg_vec.join(" ")),
            args: arg_vec,
            cwd: root.to_path_buf(),
        });
    }
}

fn discover_make(root: &Path, out: &mut Vec<DiscoveredTask>) {
    let text =
        read_bounded(&root.join("Makefile")).or_else(|| read_bounded(&root.join("GNUmakefile")));
    let Some(text) = text else {
        return;
    };
    let mut seen = BTreeSet::new();
    for raw_line in text.lines() {
        if raw_line.starts_with('\t') || raw_line.starts_with(' ') || raw_line.starts_with('#') {
            continue;
        }
        let Some((lhs, rhs)) = raw_line.split_once(':') else {
            continue;
        };
        // Skip variable assignments (:=, ?=, +=) and double-colon pattern rules.
        if rhs.starts_with('=') || lhs.ends_with('?') || lhs.ends_with('+') {
            continue;
        }
        for target in lhs.split_whitespace() {
            if target.starts_with('.')
                || target.starts_with('-')
                || target.contains('%')
                || target.contains('$')
                || !is_safe_task_name(target)
            {
                continue;
            }
            if seen.insert(target.to_owned()) {
                out.push(DiscoveredTask {
                    id: format!("make:{target}"),
                    source: TaskSource::Make,
                    name: target.to_owned(),
                    program: "make".to_owned(),
                    args: vec!["--".to_owned(), target.to_owned()],
                    display_command: format!("make {target}"),
                    cwd: root.to_path_buf(),
                });
            }
        }
    }
}

fn discover_python(root: &Path, out: &mut Vec<DiscoveredTask>) {
    let pyproject = read_bounded(&root.join("pyproject.toml"));
    let has_pytest_ini = root.join("pytest.ini").is_file();
    if let Some(text) = &pyproject {
        let mut section = String::new();
        for raw_line in text.lines() {
            let line = raw_line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].trim().to_owned();
                continue;
            }
            if matches!(
                section.as_str(),
                "project.scripts" | "tool.poetry.scripts" | "tool.poe.tasks"
            ) && let Some((k, _)) = line.split_once('=')
            {
                let name = k.trim().trim_matches('"').trim_matches('\'').to_owned();
                if !is_safe_task_name(&name) || name.starts_with('-') {
                    continue;
                }
                let (program, args, display) = if section == "tool.poe.tasks" {
                    ("poe".to_owned(), vec![name.clone()], format!("poe {name}"))
                } else if section == "tool.poetry.scripts" {
                    (
                        "poetry".to_owned(),
                        vec!["run".to_owned(), name.clone()],
                        format!("poetry run {name}"),
                    )
                } else {
                    let py = if cfg!(windows) { "python" } else { "python3" };
                    (
                        py.to_owned(),
                        vec!["-m".to_owned(), name.clone()],
                        format!("{py} -m {name}"),
                    )
                };
                out.push(DiscoveredTask {
                    id: format!("python:{name}"),
                    source: TaskSource::Python,
                    name,
                    program,
                    args,
                    display_command: display,
                    cwd: root.to_path_buf(),
                });
            }
        }
    }
    if has_pytest_ini
        || pyproject
            .as_deref()
            .is_some_and(|t| t.contains("[tool.pytest"))
    {
        let py = if cfg!(windows) { "python" } else { "python3" };
        out.push(DiscoveredTask {
            id: "python:pytest".to_owned(),
            source: TaskSource::Python,
            name: "pytest".to_owned(),
            program: py.to_owned(),
            args: vec!["-m".to_owned(), "pytest".to_owned()],
            display_command: format!("{py} -m pytest"),
            cwd: root.to_path_buf(),
        });
    }
}

fn discover_compose(root: &Path, out: &mut Vec<DiscoveredTask>) {
    let text = [
        "compose.yml",
        "compose.yaml",
        "docker-compose.yml",
        "docker-compose.yaml",
    ]
    .iter()
    .find_map(|name| read_bounded(&root.join(name)));
    let Some(text) = text else {
        return;
    };
    for (name, args) in [
        ("up", vec!["compose", "up"]),
        ("down", vec!["compose", "down"]),
        ("ps", vec!["compose", "ps"]),
    ] {
        let arg_vec: Vec<String> = args.into_iter().map(str::to_owned).collect();
        out.push(DiscoveredTask {
            id: format!("compose:{name}"),
            source: TaskSource::DockerCompose,
            name: name.to_owned(),
            program: "docker".to_owned(),
            display_command: format!("docker {}", arg_vec.join(" ")),
            args: arg_vec,
            cwd: root.to_path_buf(),
        });
    }
    for svc in extract_yaml_section_keys(&text, "services") {
        if !is_safe_task_name(&svc) || svc.starts_with('-') {
            continue;
        }
        out.push(DiscoveredTask {
            id: format!("compose:logs:{svc}"),
            source: TaskSource::DockerCompose,
            name: format!("logs {svc}"),
            program: "docker".to_owned(),
            args: vec![
                "compose".to_owned(),
                "logs".to_owned(),
                "--tail".to_owned(),
                "100".to_owned(),
                "--".to_owned(),
                svc.clone(),
            ],
            display_command: format!("docker compose logs {svc}"),
            cwd: root.to_path_buf(),
        });
    }
}

fn discover_deno(root: &Path, out: &mut Vec<DiscoveredTask>) {
    let text =
        read_bounded(&root.join("deno.json")).or_else(|| read_bounded(&root.join("deno.jsonc")));
    let Some(text) = text else {
        return;
    };
    for (name, cmd) in extract_json_string_map(&text, "tasks") {
        if !is_safe_task_name(&name) || name.starts_with('-') {
            continue;
        }
        out.push(DiscoveredTask {
            id: format!("deno:{name}"),
            source: TaskSource::Deno,
            display_command: if cmd.is_empty() {
                format!("deno task {name}")
            } else {
                cmd
            },
            program: "deno".to_owned(),
            args: vec!["task".to_owned(), name.clone()],
            name,
            cwd: root.to_path_buf(),
        });
    }
}

fn discover_taskfile(root: &Path, out: &mut Vec<DiscoveredTask>) {
    let text = read_bounded(&root.join("Taskfile.yml"))
        .or_else(|| read_bounded(&root.join("Taskfile.yaml")));
    let Some(text) = text else {
        return;
    };
    for name in extract_yaml_section_keys(&text, "tasks") {
        if !is_safe_task_name(&name) || name.starts_with('-') {
            continue;
        }
        out.push(DiscoveredTask {
            id: format!("taskfile:{name}"),
            source: TaskSource::Taskfile,
            display_command: format!("task {name}"),
            program: "task".to_owned(),
            args: vec!["--".to_owned(), name.clone()],
            name,
            cwd: root.to_path_buf(),
        });
    }
}

fn is_safe_task_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 80 && !name.chars().any(|c| c.is_control() || c == '\0')
}

/// Extract top-level key names inside a YAML block (`services:` or `tasks:`).
fn extract_yaml_section_keys(text: &str, section: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let mut in_section = false;
    let mut child_indent: Option<usize> = None;

    for raw in text.lines() {
        let stripped = raw.split('#').next().unwrap_or("");
        if stripped.trim().is_empty() {
            continue;
        }
        let indent = stripped.len() - stripped.trim_start_matches(' ').len();
        let trimmed = stripped.trim();

        if indent == 0 {
            in_section = trimmed == format!("{section}:");
            child_indent = None;
            continue;
        }
        if !in_section {
            continue;
        }
        let target_indent = *child_indent.get_or_insert(indent);
        if indent == target_indent
            && let Some(key) = trimmed
                .strip_suffix(':')
                .or_else(|| trimmed.split_once(": ").map(|(k, _)| k))
        {
            let clean = key.trim().trim_matches('"').trim_matches('\'');
            if !clean.is_empty() {
                keys.push(clean.to_owned());
            }
        }
    }
    keys
}

/// Lightweight, panic-free extractor for a `"section": { "k": "v", ... }` map in JSON/JSONC.
fn extract_json_string_map(input: &str, section: &str) -> Vec<(String, String)> {
    let cleaned = strip_json_comments(input);
    let needle = format!("\"{section}\"");
    let Some(pos) = cleaned.find(&needle) else {
        return Vec::new();
    };
    let rest = &cleaned[pos + needle.len()..];
    let Some(colon) = rest.find(':') else {
        return Vec::new();
    };
    let after_colon = rest[colon + 1..].trim_start();
    if !after_colon.starts_with('{') {
        return Vec::new();
    }
    let bytes = after_colon.as_bytes();
    let mut i = 1usize;
    let mut out = Vec::new();

    while i < bytes.len() {
        skip_ws(bytes, &mut i);
        if i >= bytes.len() || bytes[i] == b'}' {
            break;
        }
        if bytes[i] == b',' {
            i += 1;
            continue;
        }
        let Some(key) = read_json_string(after_colon, &mut i) else {
            break;
        };
        skip_ws(bytes, &mut i);
        if i >= bytes.len() || bytes[i] != b':' {
            break;
        }
        i += 1;
        skip_ws(bytes, &mut i);
        if i < bytes.len() && bytes[i] == b'"' {
            if let Some(val) = read_json_string(after_colon, &mut i) {
                out.push((key, val));
            }
        } else {
            // Skip nested object/array value cleanly (e.g. Deno task object).
            skip_json_value(after_colon, &mut i);
            out.push((key, String::new()));
        }
    }
    out
}

fn strip_json_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0usize;
    let mut in_str = false;
    while i < chars.len() {
        let c = chars[i];
        if in_str {
            out.push(c);
            if c == '\\' && i + 1 < chars.len() {
                i += 1;
                out.push(chars[i]);
            } else if c == '"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if c == '"' {
            in_str = true;
            out.push(c);
            i += 1;
        } else if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            i += 2;
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i = (i + 2).min(chars.len());
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

fn skip_ws(bytes: &[u8], i: &mut usize) {
    while *i < bytes.len() && bytes[*i].is_ascii_whitespace() {
        *i += 1;
    }
}

fn read_json_string(src: &str, i: &mut usize) -> Option<String> {
    let bytes = src.as_bytes();
    if *i >= bytes.len() || bytes[*i] != b'"' {
        return None;
    }
    *i += 1;
    let mut out = String::new();
    while *i < bytes.len() {
        let ch = src[*i..].chars().next()?;
        *i += ch.len_utf8();
        match ch {
            '"' => return Some(out),
            '\\' => {
                let esc = src[*i..].chars().next()?;
                *i += esc.len_utf8();
                match esc {
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    other => out.push(other),
                }
            }
            other => out.push(other),
        }
    }
    None
}

fn skip_json_value(src: &str, i: &mut usize) {
    let bytes = src.as_bytes();
    let mut depth = 0usize;
    while *i < bytes.len() {
        match bytes[*i] {
            b'"' => {
                let _ = read_json_string(src, i);
            }
            b'{' | b'[' => {
                depth += 1;
                *i += 1;
            }
            b'}' | b']' => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
                *i += 1;
                if depth == 0 {
                    break;
                }
            }
            b',' if depth == 0 => break,
            _ => *i += 1,
        }
    }
}

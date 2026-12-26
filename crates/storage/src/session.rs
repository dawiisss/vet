use crate::json5::{self, Json5Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
};
use vet_core::{MIN_PANE_RATIO, SplitDirection};

pub const SESSION_SCHEMA_VERSION: u32 = 1;
const MAX_SNAPSHOT_BYTES: u64 = 1024 * 1024;
const MAX_TREE_DEPTH: usize = 16;
const MAX_TREE_NODES: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapshotPane {
    Terminal {
        cwd: Option<PathBuf>,
        program: Option<String>,
        args: Vec<String>,
    },
    Editor {
        path: PathBuf,
        line: Option<usize>,
        col: Option<usize>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum SnapshotNode {
    Leaf {
        id: String,
        pane: SnapshotPane,
    },
    Branch {
        direction: SplitDirection,
        children: Vec<SnapshotNode>,
        sizes: Vec<f32>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct SnapshotTab {
    pub id: String,
    pub label: Option<String>,
    pub root: SnapshotNode,
    pub focused_leaf: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceSnapshot {
    pub schema_version: u32,
    pub tabs: Vec<SnapshotTab>,
    pub active_tab_index: Option<usize>,
}

impl Default for WorkspaceSnapshot {
    fn default() -> Self {
        Self::empty()
    }
}

impl WorkspaceSnapshot {
    pub fn empty() -> Self {
        Self {
            schema_version: SESSION_SCHEMA_VERSION,
            tabs: Vec::new(),
            active_tab_index: None,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != SESSION_SCHEMA_VERSION {
            return Err(format!(
                "unsupported snapshot schemaVersion {} (expected {SESSION_SCHEMA_VERSION})",
                self.schema_version
            ));
        }
        if self.tabs.is_empty() {
            if self.active_tab_index.is_some() {
                return Err("empty snapshot cannot have active_tab_index".to_owned());
            }
            return Ok(());
        }
        if let Some(idx) = self.active_tab_index
            && idx >= self.tabs.len()
        {
            return Err(format!("active_tab_index {idx} out of bounds"));
        }
        let mut tab_ids = BTreeSet::new();
        let mut leaf_ids = BTreeSet::new();
        for tab in &self.tabs {
            if tab.id.is_empty() || !tab_ids.insert(tab.id.as_str()) {
                return Err(format!("invalid or duplicate tab id '{}'", tab.id));
            }
            let mut count = 0usize;
            let mut tab_leaves = BTreeSet::new();
            validate_node(&tab.root, 0, &mut count, &mut leaf_ids, &mut tab_leaves)?;
            if !tab_leaves.contains(tab.focused_leaf.as_str()) {
                return Err(format!(
                    "tab '{}' focused_leaf '{}' not found in tree",
                    tab.id, tab.focused_leaf
                ));
            }
        }
        Ok(())
    }

    pub fn from_json5_str(input: &str) -> Result<Self, String> {
        let val = json5::parse(input)?;
        Self::from_json5_value(&val)
    }

    pub(crate) fn from_json5_value(val: &Json5Value) -> Result<Self, String> {
        let obj = val
            .as_object()
            .ok_or_else(|| "snapshot root must be an object".to_owned())?;
        let schema_version =
            obj.get("schemaVersion")
                .and_then(Json5Value::as_f64)
                .ok_or_else(|| "missing numeric 'schemaVersion'".to_owned())? as u32;
        if schema_version != SESSION_SCHEMA_VERSION {
            return Err(format!(
                "unsupported snapshot schemaVersion {schema_version} (expected {SESSION_SCHEMA_VERSION})"
            ));
        }
        let tabs_val = match obj.get("tabs") {
            Some(Json5Value::Array(arr)) => arr,
            _ => return Err("snapshot missing 'tabs' array".to_owned()),
        };
        let mut tabs = Vec::with_capacity(tabs_val.len());
        for t in tabs_val {
            tabs.push(parse_snapshot_tab(t)?);
        }
        let active_tab_index = match obj.get("activeTabIndex") {
            None | Some(Json5Value::Null) => None,
            Some(Json5Value::Number(n)) if *n >= 0.0 => Some(*n as usize),
            _ => return Err("invalid 'activeTabIndex'".to_owned()),
        };
        let snap = Self {
            schema_version,
            tabs,
            active_tab_index,
        };
        snap.validate()?;
        Ok(snap)
    }

    pub fn to_json_string(&self) -> String {
        let mut out = String::new();
        out.push_str("{\n");
        out.push_str(&format!("  \"schemaVersion\": {},\n", self.schema_version));
        match self.active_tab_index {
            Some(i) => out.push_str(&format!("  \"activeTabIndex\": {i},\n")),
            None => out.push_str("  \"activeTabIndex\": null,\n"),
        }
        out.push_str("  \"tabs\": [");
        for (i, tab) in self.tabs.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push('\n');
            write_snapshot_tab(&mut out, tab, 4);
        }
        if !self.tabs.is_empty() {
            out.push_str("\n  ");
        }
        out.push_str("]\n}\n");
        out
    }
}

fn validate_node<'a>(
    node: &'a SnapshotNode,
    depth: usize,
    count: &mut usize,
    global_leaves: &mut BTreeSet<&'a str>,
    tab_leaves: &mut BTreeSet<&'a str>,
) -> Result<(), String> {
    if depth > MAX_TREE_DEPTH {
        return Err("snapshot split tree exceeds maximum depth".to_owned());
    }
    *count += 1;
    if *count > MAX_TREE_NODES {
        return Err("snapshot split tree exceeds maximum node count".to_owned());
    }
    match node {
        SnapshotNode::Leaf { id, pane } => {
            if id.is_empty() {
                return Err("empty leaf id".to_owned());
            }
            if !global_leaves.insert(id.as_str()) {
                return Err(format!("duplicate leaf id '{id}'"));
            }
            tab_leaves.insert(id.as_str());
            if let SnapshotPane::Editor { path, .. } = pane
                && path.as_os_str().is_empty()
            {
                return Err(format!("editor leaf '{id}' has empty path"));
            }
            Ok(())
        }
        SnapshotNode::Branch {
            children, sizes, ..
        } => {
            if children.len() < 2 {
                return Err("branch must have at least 2 children".to_owned());
            }
            if children.len() != sizes.len() {
                return Err("branch children/sizes length mismatch".to_owned());
            }
            let sum: f32 = sizes.iter().sum();
            if !sum.is_finite() || (sum - 1.0).abs() > 1e-2 {
                return Err(format!("branch sizes sum to {sum}, expected ~1.0"));
            }
            for &s in sizes {
                if !s.is_finite() || s <= 0.0 {
                    return Err(format!("invalid branch size {s}"));
                }
            }
            for child in children {
                validate_node(child, depth + 1, count, global_leaves, tab_leaves)?;
            }
            Ok(())
        }
    }
}

fn parse_snapshot_tab(val: &Json5Value) -> Result<SnapshotTab, String> {
    let obj = val
        .as_object()
        .ok_or_else(|| "tab entry must be an object".to_owned())?;
    let id = obj
        .get("id")
        .and_then(Json5Value::as_str)
        .ok_or_else(|| "tab missing 'id'".to_owned())?
        .to_owned();
    let label = match obj.get("label") {
        None | Some(Json5Value::Null) => None,
        Some(Json5Value::String(s)) if !s.is_empty() => Some(s.clone()),
        Some(Json5Value::String(_)) => None,
        _ => return Err(format!("tab '{id}' has invalid label")),
    };
    let focused_leaf = obj
        .get("focusedLeaf")
        .and_then(Json5Value::as_str)
        .ok_or_else(|| format!("tab '{id}' missing 'focusedLeaf'"))?
        .to_owned();
    let root_val = obj
        .get("root")
        .ok_or_else(|| format!("tab '{id}' missing 'root'"))?;
    let root = parse_snapshot_node(root_val, 0)?;
    Ok(SnapshotTab {
        id,
        label,
        root,
        focused_leaf,
    })
}

fn parse_snapshot_node(val: &Json5Value, depth: usize) -> Result<SnapshotNode, String> {
    if depth > MAX_TREE_DEPTH {
        return Err("snapshot tree depth exceeded".to_owned());
    }
    let obj = val
        .as_object()
        .ok_or_else(|| "split node must be an object".to_owned())?;
    let kind = obj
        .get("kind")
        .and_then(Json5Value::as_str)
        .ok_or_else(|| "split node missing 'kind'".to_owned())?;
    match kind {
        "terminal" => {
            let id = obj
                .get("id")
                .and_then(Json5Value::as_str)
                .ok_or_else(|| "terminal leaf missing 'id'".to_owned())?
                .to_owned();
            let cwd = obj
                .get("cwd")
                .and_then(Json5Value::as_str)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from);
            let program = obj
                .get("program")
                .and_then(Json5Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let mut args = Vec::new();
            if let Some(Json5Value::Array(arr)) = obj.get("args") {
                for a in arr {
                    args.push(
                        a.as_str()
                            .ok_or_else(|| "terminal arg must be string".to_owned())?
                            .to_owned(),
                    );
                }
            }
            Ok(SnapshotNode::Leaf {
                id,
                pane: SnapshotPane::Terminal { cwd, program, args },
            })
        }
        "editor" => {
            let id = obj
                .get("id")
                .and_then(Json5Value::as_str)
                .ok_or_else(|| "editor leaf missing 'id'".to_owned())?
                .to_owned();
            let path = PathBuf::from(
                obj.get("path")
                    .and_then(Json5Value::as_str)
                    .ok_or_else(|| "editor leaf missing 'path'".to_owned())?,
            );
            let line = obj
                .get("line")
                .and_then(Json5Value::as_f64)
                .filter(|n| *n >= 1.0)
                .map(|n| n as usize);
            let col = obj
                .get("col")
                .and_then(Json5Value::as_f64)
                .filter(|n| *n >= 1.0)
                .map(|n| n as usize);
            Ok(SnapshotNode::Leaf {
                id,
                pane: SnapshotPane::Editor { path, line, col },
            })
        }
        "branch" => {
            let dir_str = obj
                .get("direction")
                .and_then(Json5Value::as_str)
                .ok_or_else(|| "branch missing 'direction'".to_owned())?;
            let direction = match dir_str {
                "horizontal" => SplitDirection::Horizontal,
                "vertical" => SplitDirection::Vertical,
                other => return Err(format!("unknown branch direction '{other}'")),
            };
            let Json5Value::Array(children_raw) = obj
                .get("children")
                .ok_or_else(|| "branch missing 'children'".to_owned())?
            else {
                return Err("branch 'children' must be array".to_owned());
            };
            let mut children = Vec::with_capacity(children_raw.len());
            for c in children_raw {
                children.push(parse_snapshot_node(c, depth + 1)?);
            }
            let mut sizes = Vec::with_capacity(children.len());
            if let Some(Json5Value::Array(sizes_raw)) = obj.get("sizes") {
                for s in sizes_raw {
                    sizes.push(
                        s.as_f64()
                            .ok_or_else(|| "branch size must be number".to_owned())?
                            as f32,
                    );
                }
            } else {
                let eq = 1.0 / children.len().max(1) as f32;
                sizes.resize(children.len(), eq);
            }
            Ok(SnapshotNode::Branch {
                direction,
                children,
                sizes,
            })
        }
        other => Err(format!("unknown snapshot node kind '{other}'")),
    }
}

fn write_snapshot_tab(out: &mut String, tab: &SnapshotTab, indent: usize) {
    let pad = " ".repeat(indent);
    out.push_str(&format!("{pad}{{\n"));
    out.push_str(&format!(
        "{pad}  \"id\": {},\n",
        json5::escape_string(&tab.id)
    ));
    match &tab.label {
        Some(lbl) => out.push_str(&format!(
            "{pad}  \"label\": {},\n",
            json5::escape_string(lbl)
        )),
        None => out.push_str(&format!("{pad}  \"label\": null,\n")),
    }
    out.push_str(&format!(
        "{pad}  \"focusedLeaf\": {},\n",
        json5::escape_string(&tab.focused_leaf)
    ));
    out.push_str(&format!("{pad}  \"root\": "));
    write_snapshot_node(out, &tab.root, indent + 2);
    out.push('\n');
    out.push_str(&format!("{pad}}}"));
}

fn write_snapshot_node(out: &mut String, node: &SnapshotNode, indent: usize) {
    let pad = " ".repeat(indent);
    match node {
        SnapshotNode::Leaf { id, pane } => match pane {
            SnapshotPane::Terminal { cwd, program, args } => {
                out.push_str("{\n");
                out.push_str(&format!("{pad}  \"kind\": \"terminal\",\n"));
                out.push_str(&format!("{pad}  \"id\": {},\n", json5::escape_string(id)));
                match cwd {
                    Some(p) => out.push_str(&format!(
                        "{pad}  \"cwd\": {},\n",
                        json5::escape_string(&p.to_string_lossy())
                    )),
                    None => out.push_str(&format!("{pad}  \"cwd\": null,\n")),
                }
                match program {
                    Some(p) => out.push_str(&format!(
                        "{pad}  \"program\": {},\n",
                        json5::escape_string(p)
                    )),
                    None => out.push_str(&format!("{pad}  \"program\": null,\n")),
                }
                let args_str: Vec<String> = args.iter().map(|a| json5::escape_string(a)).collect();
                out.push_str(&format!("{pad}  \"args\": [{}]\n", args_str.join(", ")));
                out.push_str(&format!("{pad}}}"));
            }
            SnapshotPane::Editor { path, line, col } => {
                out.push_str("{\n");
                out.push_str(&format!("{pad}  \"kind\": \"editor\",\n"));
                out.push_str(&format!("{pad}  \"id\": {},\n", json5::escape_string(id)));
                out.push_str(&format!(
                    "{pad}  \"path\": {},\n",
                    json5::escape_string(&path.to_string_lossy())
                ));
                match line {
                    Some(n) => out.push_str(&format!("{pad}  \"line\": {n},\n")),
                    None => out.push_str(&format!("{pad}  \"line\": null,\n")),
                }
                match col {
                    Some(n) => out.push_str(&format!("{pad}  \"col\": {n}\n")),
                    None => out.push_str(&format!("{pad}  \"col\": null\n")),
                }
                out.push_str(&format!("{pad}}}"));
            }
        },
        SnapshotNode::Branch {
            direction,
            children,
            sizes,
        } => {
            let dir = match direction {
                SplitDirection::Horizontal => "horizontal",
                SplitDirection::Vertical => "vertical",
            };
            let sizes_str: Vec<String> = sizes.iter().map(|s| format!("{s:.4}")).collect();
            out.push_str("{\n");
            out.push_str(&format!("{pad}  \"kind\": \"branch\",\n"));
            out.push_str(&format!("{pad}  \"direction\": \"{dir}\",\n"));
            out.push_str(&format!("{pad}  \"sizes\": [{}],\n", sizes_str.join(", ")));
            out.push_str(&format!("{pad}  \"children\": ["));
            for (i, child) in children.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('\n');
                out.push_str(&" ".repeat(indent + 4));
                write_snapshot_node(out, child, indent + 4);
            }
            out.push_str(&format!("\n{pad}  ]\n{pad}}}"));
        }
    }
}

/// Validate a named workspace label (rejects reserved/empty/path-like names).
pub fn validate_workspace_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Workspace name cannot be empty".to_owned());
    }
    if trimmed.len() > 64 {
        return Err("Workspace name exceeds 64 characters".to_owned());
    }
    if matches!(trimmed, "." | ".." | "__default__" | "default") {
        return Err(format!("'{trimmed}' is a reserved workspace name"));
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || matches!(c, '/' | '\\' | '\0'))
    {
        return Err("Workspace name contains forbidden characters".to_owned());
    }
    Ok(trimmed.to_owned())
}

/// Report returned by converting an Electron Vet `session.json` layout to native format.
#[derive(Clone, Debug, PartialEq)]
pub struct ConvertedLayout {
    pub snapshot: WorkspaceSnapshot,
    pub browser_panes_removed: usize,
    pub tabs_removed: usize,
    pub converted_to_empty: bool,
    pub warnings: Vec<String>,
}

/// Convert a legacy Electron `session.json` layout into a `WorkspaceSnapshot`,
/// pruning browser leaves, collapsing degenerate splits, renormalizing surviving ratios,
/// and remapping focus cleanly.
pub fn convert_legacy_electron_session(input: &str) -> Result<ConvertedLayout, String> {
    let val = json5::parse(input)?;
    let obj = val
        .as_object()
        .ok_or_else(|| "legacy session root must be an object".to_owned())?;
    let Json5Value::Array(raw_tabs) = obj
        .get("tabs")
        .ok_or_else(|| "legacy session missing 'tabs' array".to_owned())?
    else {
        return Err("legacy session 'tabs' must be an array".to_owned());
    };
    let had_tabs = !raw_tabs.is_empty();
    let active_tab_id = obj.get("activeTabId").and_then(Json5Value::as_str);

    let mut seen_leaf_ids = BTreeSet::new();
    let mut browser_panes_removed = 0usize;
    let mut tabs_removed = 0usize;
    let mut warnings = Vec::new();
    let mut tabs = Vec::new();
    let mut active_tab_index = None;

    for (tab_idx, raw_tab) in raw_tabs.iter().enumerate() {
        let tobj = raw_tab
            .as_object()
            .ok_or_else(|| format!("legacy tab #{tab_idx} must be an object"))?;
        let tid = tobj
            .get("id")
            .and_then(Json5Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| format!("tab-{}", tab_idx + 1));
        let label = tobj
            .get("title")
            .or_else(|| tobj.get("label"))
            .and_then(Json5Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let root_val = tobj
            .get("splitTree")
            .or_else(|| tobj.get("root"))
            .ok_or_else(|| format!("legacy tab '{tid}' missing splitTree"))?;
        let desired_focus = tobj
            .get("activePaneId")
            .or_else(|| tobj.get("focusedTerminalId"))
            .and_then(Json5Value::as_str);

        let mut node_count = 0usize;
        let mut surviving_leaves = Vec::new();
        let converted = convert_legacy_node(
            root_val,
            0,
            &mut node_count,
            &mut seen_leaf_ids,
            &mut surviving_leaves,
            &mut browser_panes_removed,
            &mut warnings,
        )?;

        if let Some(root) = converted {
            let focused_leaf = desired_focus
                .filter(|id| surviving_leaves.iter().any(|s| s == id))
                .map(str::to_owned)
                .unwrap_or_else(|| surviving_leaves[0].clone());
            if active_tab_id == Some(tid.as_str()) {
                active_tab_index = Some(tabs.len());
            }
            tabs.push(SnapshotTab {
                id: tid,
                label,
                root,
                focused_leaf,
            });
        } else {
            tabs_removed += 1;
        }
    }

    if !tabs.is_empty() && active_tab_index.is_none() {
        active_tab_index = Some(0);
    }
    let converted_to_empty = had_tabs && tabs.is_empty();
    let snapshot = WorkspaceSnapshot {
        schema_version: SESSION_SCHEMA_VERSION,
        tabs,
        active_tab_index,
    };
    snapshot.validate()?;
    Ok(ConvertedLayout {
        snapshot,
        browser_panes_removed,
        tabs_removed,
        converted_to_empty,
        warnings,
    })
}

fn convert_legacy_node(
    val: &Json5Value,
    depth: usize,
    node_count: &mut usize,
    seen_ids: &mut BTreeSet<String>,
    surviving_leaves: &mut Vec<String>,
    browser_removed: &mut usize,
    warnings: &mut Vec<String>,
) -> Result<Option<SnapshotNode>, String> {
    if depth > MAX_TREE_DEPTH {
        return Err("legacy split tree exceeds maximum depth".to_owned());
    }
    *node_count += 1;
    if *node_count > MAX_TREE_NODES {
        return Err("legacy split tree exceeds maximum node count".to_owned());
    }
    let obj = val
        .as_object()
        .ok_or_else(|| "legacy split node must be an object".to_owned())?;

    if let Some(Json5Value::Array(children_raw)) = obj.get("children") {
        if children_raw.is_empty() {
            return Err("corrupt legacy branch with empty children".to_owned());
        }
        let dir = match obj.get("direction").and_then(Json5Value::as_str) {
            Some("vertical") => SplitDirection::Vertical,
            Some("horizontal") | None => SplitDirection::Horizontal,
            Some(other) => return Err(format!("corrupt legacy direction '{other}'")),
        };
        let raw_sizes: Vec<f32> = match obj.get("sizes") {
            Some(Json5Value::Array(arr)) if arr.len() == children_raw.len() => arr
                .iter()
                .map(|v| v.as_f64().unwrap_or(0.0).max(0.0) as f32)
                .collect(),
            _ => vec![1.0 / children_raw.len() as f32; children_raw.len()],
        };
        let mut kept_children = Vec::new();
        let mut kept_sizes = Vec::new();
        for (child_val, weight) in children_raw.iter().zip(raw_sizes) {
            if let Some(child_node) = convert_legacy_node(
                child_val,
                depth + 1,
                node_count,
                seen_ids,
                surviving_leaves,
                browser_removed,
                warnings,
            )? {
                kept_children.push(child_node);
                kept_sizes.push(weight);
            }
        }
        return match kept_children.len() {
            0 => Ok(None),
            1 => Ok(kept_children.pop()),
            n => {
                let sum: f32 = kept_sizes.iter().sum();
                if sum <= 1e-6 || !sum.is_finite() {
                    let eq = 1.0 / n as f32;
                    kept_sizes.fill(eq);
                } else {
                    for s in &mut kept_sizes {
                        *s /= sum;
                    }
                    // Guard against microscopic surviving slices.
                    let min_s = MIN_PANE_RATIO.min(1.0 / n as f32);
                    if kept_sizes.iter().any(|&s| s < min_s) {
                        for s in &mut kept_sizes {
                            if *s < min_s {
                                *s = min_s;
                            }
                        }
                        let new_sum: f32 = kept_sizes.iter().sum();
                        for s in &mut kept_sizes {
                            *s /= new_sum;
                        }
                    }
                }
                Ok(Some(SnapshotNode::Branch {
                    direction: dir,
                    children: kept_children,
                    sizes: kept_sizes,
                }))
            }
        };
    }

    // Browser leaf -> prune silently (never follow URLs).
    if obj.get("browserId").and_then(Json5Value::as_str).is_some() {
        *browser_removed += 1;
        return Ok(None);
    }

    // Editor leaf
    if let Some(eid) = obj.get("editorId").and_then(Json5Value::as_str) {
        if eid.is_empty() || !seen_ids.insert(eid.to_owned()) {
            return Err(format!("duplicate or empty legacy editorId '{eid}'"));
        }
        let Some(path_str) = obj.get("filePath").and_then(Json5Value::as_str) else {
            warnings.push(format!("Skipped editor leaf '{eid}' with missing filePath"));
            return Ok(None);
        };
        if path_str.is_empty() {
            warnings.push(format!("Skipped editor leaf '{eid}' with empty filePath"));
            return Ok(None);
        }
        surviving_leaves.push(eid.to_owned());
        return Ok(Some(SnapshotNode::Leaf {
            id: eid.to_owned(),
            pane: SnapshotPane::Editor {
                path: PathBuf::from(path_str),
                line: None,
                col: None,
            },
        }));
    }

    // Terminal leaf
    if let Some(tid) = obj.get("terminalId").and_then(Json5Value::as_str) {
        if tid.is_empty() || !seen_ids.insert(tid.to_owned()) {
            return Err(format!("duplicate or empty legacy terminalId '{tid}'"));
        }
        let cwd = obj
            .get("cwd")
            .and_then(Json5Value::as_str)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        surviving_leaves.push(tid.to_owned());
        return Ok(Some(SnapshotNode::Leaf {
            id: tid.to_owned(),
            pane: SnapshotPane::Terminal {
                cwd,
                program: None,
                args: Vec::new(),
            },
        }));
    }

    Err("corrupt legacy leaf node with neither terminalId, editorId, nor browserId".to_owned())
}

enum WriterJob {
    Write { path: PathBuf, contents: String },
    Flush(mpsc::Sender<()>),
}

/// Single-writer serialized snapshot & named-workspaces persistence store.
pub struct SessionStore {
    session_path: PathBuf,
    workspaces_path: PathBuf,
    writer_tx: mpsc::Sender<WriterJob>,
    pub autosave_paused: bool,
    named: BTreeMap<String, WorkspaceSnapshot>,
}

impl SessionStore {
    pub fn open(data_dir: &Path) -> Self {
        let session_path = data_dir.join("session.json");
        let workspaces_path = data_dir.join("workspaces.json");
        let named = load_named_workspaces(&workspaces_path).unwrap_or_default();

        let (tx, rx) = mpsc::channel::<WriterJob>();
        thread::spawn(move || {
            while let Ok(job) = rx.recv() {
                match job {
                    WriterJob::Write { path, contents } => {
                        let _ = atomic_write_private(&path, contents.as_bytes());
                    }
                    WriterJob::Flush(done) => {
                        let _ = done.send(());
                    }
                }
            }
        });

        Self {
            session_path,
            workspaces_path,
            writer_tx: tx,
            autosave_paused: false,
            named,
        }
    }

    pub fn session_path(&self) -> &Path {
        &self.session_path
    }

    pub fn has_saved_session(&self) -> bool {
        self.session_path.is_file()
    }

    pub fn load_session(&self) -> Result<Option<WorkspaceSnapshot>, String> {
        let meta = match fs::metadata(&self.session_path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("read {}: {e}", self.session_path.display())),
        };
        if meta.len() > MAX_SNAPSHOT_BYTES {
            return Err("session.json exceeds 1 MiB limit".to_owned());
        }
        let text = fs::read_to_string(&self.session_path)
            .map_err(|e| format!("read {}: {e}", self.session_path.display()))?;
        WorkspaceSnapshot::from_json5_str(&text).map(Some)
    }

    /// Queue an autosave snapshot on the single writer unless autosave is paused.
    pub fn autosave(&self, snapshot: &WorkspaceSnapshot) -> bool {
        if self.autosave_paused {
            return false;
        }
        let _ = self.writer_tx.send(WriterJob::Write {
            path: self.session_path.clone(),
            contents: snapshot.to_json_string(),
        });
        true
    }

    /// Explicitly save `session.json` immediately and resume autosave.
    pub fn save_now(&mut self, snapshot: &WorkspaceSnapshot) -> Result<(), String> {
        snapshot.validate()?;
        self.autosave_paused = false;
        let _ = self.writer_tx.send(WriterJob::Write {
            path: self.session_path.clone(),
            contents: snapshot.to_json_string(),
        });
        self.flush();
        Ok(())
    }

    /// Wait until all queued snapshot writes have reached disk.
    pub fn flush(&self) {
        let (done_tx, done_rx) = mpsc::channel();
        if self.writer_tx.send(WriterJob::Flush(done_tx)).is_ok() {
            let _ = done_rx.recv();
        }
    }

    pub fn named_workspaces(&self) -> &BTreeMap<String, WorkspaceSnapshot> {
        &self.named
    }

    pub fn save_named_workspace(
        &mut self,
        raw_name: &str,
        snapshot: WorkspaceSnapshot,
    ) -> Result<String, String> {
        let name = validate_workspace_name(raw_name)?;
        snapshot.validate()?;
        self.named.insert(name.clone(), snapshot);
        let contents = serialize_named_workspaces(&self.named);
        let _ = self.writer_tx.send(WriterJob::Write {
            path: self.workspaces_path.clone(),
            contents,
        });
        self.flush();
        Ok(name)
    }

    pub fn delete_named_workspace(&mut self, name: &str) -> bool {
        if self.named.remove(name).is_some() {
            let contents = serialize_named_workspaces(&self.named);
            let _ = self.writer_tx.send(WriterJob::Write {
                path: self.workspaces_path.clone(),
                contents,
            });
            self.flush();
            true
        } else {
            false
        }
    }
}

fn load_named_workspaces(path: &Path) -> Result<BTreeMap<String, WorkspaceSnapshot>, String> {
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(e) => return Err(e.to_string()),
    };
    if meta.len() > MAX_SNAPSHOT_BYTES {
        return Err("workspaces.json exceeds 1 MiB limit".to_owned());
    }
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let val = json5::parse(&text)?;
    let obj = val
        .as_object()
        .ok_or_else(|| "workspaces.json root must be an object".to_owned())?;
    let mut out = BTreeMap::new();
    for (name, snap_val) in obj {
        if validate_workspace_name(name).is_ok()
            && let Ok(snap) = WorkspaceSnapshot::from_json5_value(snap_val)
        {
            out.insert(name.clone(), snap);
        }
    }
    Ok(out)
}

fn serialize_named_workspaces(map: &BTreeMap<String, WorkspaceSnapshot>) -> String {
    let mut out = String::from("{\n");
    for (i, (name, snap)) in map.iter().enumerate() {
        if i > 0 {
            out.push_str(",\n");
        }
        out.push_str(&format!(
            "  {}: {}",
            json5::escape_string(name),
            snap.to_json_string().trim_end()
        ));
    }
    out.push_str("\n}\n");
    out
}

fn atomic_write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&tmp).map_err(|e| e.to_string())?;
    file.write_all(bytes)
        .and_then(|()| file.sync_data())
        .map_err(|e| e.to_string())?;
    drop(file);
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

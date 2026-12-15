//! "Add to Claude Code": registers `myaistats-mcp` as a user-scope MCP server in Claude Code's
//! `~/.claude.json` (`mcpServers.myaistats`), the same entry `claude mcp add --scope user` writes.
//!
//! `~/.claude.json` is large, rewritten by Claude Code all the time, and holds other servers'
//! settings (API keys in `env`) and project state. So, unlike the status-line installer:
//! - the file is edited in place: only the `myaistats` entry (or the `mcpServers` key holding
//!   it) is inserted or replaced; every other byte stays as it is;
//! - the preview shows only the changed lines, with string values of the context lines masked;
//! - the backup keeps the undo edit (the replaced `myaistats` text) and a hash of the file as
//!   written, never a copy of the file;
//! - uninstall restores the file byte for byte when it was not touched since, otherwise it
//!   removes our entry (or puts back the entry it replaced) with the same in-place edit.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use ts_rs::TS;

use crate::env::Env;
use crate::statusline::{line_diff, write_atomic, UninstallOutcome};

/// Name of the server entry.
pub const SERVER_NAME: &str = "myaistats";
/// File name of the server binary (without `.exe`).
pub const MCP_BIN: &str = "myaistats-mcp";

/// Claude Code's user config files: `~/.claude.json`, and `.claude.json` in each folder of
/// `CLAUDE_CONFIG_DIR` when it is set.
pub fn targets(env: &Env) -> Vec<PathBuf> {
    let mut v = vec![env.home.join(".claude.json")];
    if let Some(dirs) = env.var("CLAUDE_CONFIG_DIR") {
        let sep = if cfg!(windows) { ';' } else { ':' };
        for d in dirs
            .split([sep, ','])
            .map(str::trim)
            .filter(|d| !d.is_empty())
        {
            let p = crate::env::expand_tilde(env, d).join(".claude.json");
            if !v.contains(&p) {
                v.push(p);
            }
        }
    }
    v
}

/// The server entry, as `claude mcp add --scope user` writes it.
pub fn entry(exe: &Path, db: &Path) -> Value {
    json!({
        "type": "stdio",
        "command": exe.to_string_lossy(),
        "args": ["--db", db.to_string_lossy()],
        "env": {}
    })
}

/// The command to copy into a terminal instead of pressing Install.
pub fn add_command(exe: &Path, db: &Path, windows: bool) -> String {
    let q = |p: &Path| {
        let s = p.to_string_lossy();
        if windows {
            format!("\"{s}\"")
        } else {
            format!("'{}'", s.replace('\'', r"'\''"))
        }
    };
    format!(
        "claude mcp add --scope user {SERVER_NAME} -- {} --db {}",
        q(exe),
        q(db)
    )
}

fn is_ours(v: &Value) -> bool {
    v.get("command")
        .and_then(Value::as_str)
        .is_some_and(|c| c.contains(MCP_BIN))
}

// ------------------------------------------------------------------------- in-place JSON edit

/// One member of a JSON object: byte offsets into the text.
#[derive(Debug, Clone)]
struct Member {
    key: String,
    key_start: usize,
    value_start: usize,
    value_end: usize,
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | b'\r') {
        i += 1;
    }
    i
}

/// End (exclusive) of the string starting at `i` (a `"`).
fn string_end(b: &[u8], i: usize) -> Result<usize> {
    let mut j = i + 1;
    while j < b.len() {
        match b[j] {
            b'\\' => j += 2,
            b'"' => return Ok(j + 1),
            _ => j += 1,
        }
    }
    bail!("unterminated string")
}

/// End (exclusive) of the value starting at `i`.
fn value_end(b: &[u8], i: usize) -> Result<usize> {
    match b.get(i) {
        Some(b'"') => string_end(b, i),
        Some(b'{') | Some(b'[') => {
            let mut depth = 0usize;
            let mut j = i;
            while j < b.len() {
                match b[j] {
                    b'"' => {
                        j = string_end(b, j)?;
                        continue;
                    }
                    b'{' | b'[' => depth += 1,
                    b'}' | b']' => {
                        depth -= 1;
                        if depth == 0 {
                            return Ok(j + 1);
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            bail!("unterminated object")
        }
        Some(_) => {
            let mut j = i;
            while j < b.len() && !matches!(b[j], b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r')
            {
                j += 1;
            }
            Ok(j)
        }
        None => bail!("unexpected end of file"),
    }
}

/// Members of the object whose `{` is at `open`, and the offset of its `}`.
fn members(text: &str, open: usize) -> Result<(Vec<Member>, usize)> {
    let b = text.as_bytes();
    if b.get(open) != Some(&b'{') {
        bail!("not an object");
    }
    let mut out = Vec::new();
    let mut i = skip_ws(b, open + 1);
    if b.get(i) == Some(&b'}') {
        return Ok((out, i));
    }
    loop {
        if b.get(i) != Some(&b'"') {
            bail!("expected a key");
        }
        let kend = string_end(b, i)?;
        let key: String = serde_json::from_str(&text[i..kend])?;
        let colon = skip_ws(b, kend);
        if b.get(colon) != Some(&b':') {
            bail!("expected ':'");
        }
        let vs = skip_ws(b, colon + 1);
        let ve = value_end(b, vs)?;
        out.push(Member {
            key,
            key_start: i,
            value_start: vs,
            value_end: ve,
        });
        let j = skip_ws(b, ve);
        match b.get(j) {
            Some(b',') => i = skip_ws(b, j + 1),
            Some(b'}') => return Ok((out, j)),
            _ => bail!("expected ',' or '}}'"),
        }
    }
}

/// Text layout of the file, so inserted text looks like the rest.
struct Style {
    nl: &'static str,
    /// One indent step; `None` for single-line (minified) JSON.
    unit: Option<String>,
}

/// Whitespace from the start of the line to `at`, or `None` if other text precedes it.
fn line_indent(text: &str, at: usize) -> Option<String> {
    let start = text[..at].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let pre = &text[start..at];
    pre.chars()
        .all(|c| c == ' ' || c == '\t')
        .then(|| pre.to_string())
}

fn style(text: &str, root: &[Member]) -> Style {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let unit = match root.first() {
        Some(m) => line_indent(text, m.key_start).filter(|s| !s.is_empty()),
        None => Some("  ".into()),
    };
    Style { nl, unit }
}

/// `v` rendered to sit at indent `base`.
fn render(v: &Value, st: &Style, base: &str) -> String {
    match &st.unit {
        None => serde_json::to_string(v).unwrap_or_default(),
        Some(unit) => {
            let mut buf = Vec::new();
            let fmt = serde_json::ser::PrettyFormatter::with_indent(unit.as_bytes());
            let mut ser = serde_json::Serializer::with_formatter(&mut buf, fmt);
            v.serialize(&mut ser).ok();
            let s = String::from_utf8(buf).unwrap_or_default();
            s.replace('\n', &format!("{}{base}", st.nl))
        }
    }
}

fn key_json(k: &str) -> String {
    serde_json::to_string(k).unwrap_or_default()
}

/// Replace `start..end` with `text`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Edit {
    start: usize,
    end: usize,
    text: String,
}

impl Edit {
    fn apply(&self, s: &str) -> String {
        format!("{}{}{}", &s[..self.start], self.text, &s[self.end..])
    }
}

/// Insert `key: value` as the last member of the object at `open` (whose `}` is at `close`).
fn insert_member(
    text: &str,
    st: &Style,
    open: usize,
    close: usize,
    ms: &[Member],
    key: &str,
    value: &Value,
) -> Edit {
    match (ms.last(), &st.unit) {
        (Some(last), Some(_)) => {
            let ind = line_indent(text, last.key_start).unwrap_or_default();
            Edit {
                start: last.value_end,
                end: last.value_end,
                text: format!(
                    ",{}{ind}{}: {}",
                    st.nl,
                    key_json(key),
                    render(value, st, &ind)
                ),
            }
        }
        (Some(last), None) => Edit {
            start: last.value_end,
            end: last.value_end,
            text: format!(",{}:{}", key_json(key), render(value, st, "")),
        },
        (None, Some(unit)) => {
            // `{}` (or `{ }`): rewrite the empty object with one member.
            let outer = line_indent(text, open).unwrap_or_default();
            let inner = format!("{outer}{unit}");
            Edit {
                start: open,
                end: close + 1,
                text: format!(
                    "{{{nl}{inner}{}: {}{nl}{outer}}}",
                    key_json(key),
                    render(value, st, &inner),
                    nl = st.nl
                ),
            }
        }
        (None, None) => Edit {
            start: open,
            end: close + 1,
            text: format!("{{{}:{}}}", key_json(key), render(value, st, "")),
        },
    }
}

/// Remove member `idx` of an object.
fn remove_member(open: usize, close: usize, ms: &[Member], idx: usize) -> Edit {
    let empty = |start, end| Edit {
        start,
        end,
        text: "{}".into(),
    };
    if ms.len() == 1 {
        return empty(open, close + 1);
    }
    if idx > 0 {
        Edit {
            start: ms[idx - 1].value_end,
            end: ms[idx].value_end,
            text: String::new(),
        }
    } else {
        Edit {
            start: ms[0].key_start,
            end: ms[1].key_start,
            text: String::new(),
        }
    }
}

fn root_open(text: &str) -> Result<usize> {
    let i = skip_ws(text.as_bytes(), 0);
    match text.as_bytes().get(i) {
        Some(b'{') => Ok(i),
        _ => bail!("not a JSON object"),
    }
}

/// The edit that sets `mcpServers.myaistats` to `value` (`None` removes it). `None` when the
/// file needs no change.
fn set_entry(text: &str, value: Option<&Value>) -> Result<Option<Edit>> {
    if text.trim().is_empty() {
        let Some(v) = value else { return Ok(None) };
        let st = Style {
            nl: "\n",
            unit: Some("  ".into()),
        };
        let root = json!({ "mcpServers": { SERVER_NAME: v } });
        return Ok(Some(Edit {
            start: 0,
            end: text.len(),
            text: format!("{}\n", render(&root, &st, "")),
        }));
    }
    let open = root_open(text)?;
    let (root, close) = members(text, open)?;
    let st = style(text, &root);
    let Some(servers) = root.iter().find(|m| m.key == "mcpServers") else {
        let Some(v) = value else { return Ok(None) };
        let wrapped = json!({ SERVER_NAME: v });
        return Ok(Some(insert_member(
            text,
            &st,
            open,
            close,
            &root,
            "mcpServers",
            &wrapped,
        )));
    };
    if text.as_bytes()[servers.value_start] != b'{' {
        bail!("mcpServers is not an object");
    }
    let (ms, sclose) = members(text, servers.value_start)?;
    let found = ms.iter().position(|m| m.key == SERVER_NAME);
    Ok(match (found, value) {
        (Some(i), Some(v)) => {
            let m = &ms[i];
            let current: Value = serde_json::from_str(&text[m.value_start..m.value_end])?;
            if &current == v {
                None
            } else {
                let ind = line_indent(text, m.key_start).unwrap_or_default();
                Some(Edit {
                    start: m.value_start,
                    end: m.value_end,
                    text: render(v, &st, &ind),
                })
            }
        }
        (None, Some(v)) => Some(insert_member(
            text,
            &st,
            servers.value_start,
            sclose,
            &ms,
            SERVER_NAME,
            v,
        )),
        (Some(i), None) => Some(remove_member(servers.value_start, sclose, &ms, i)),
        (None, None) => None,
    })
}

/// The current `mcpServers.myaistats` value, if any.
fn current_entry(text: &str) -> Result<Option<Value>> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    let v: Value = serde_json::from_str(text)?;
    Ok(v.get("mcpServers")
        .and_then(|s| s.get(SERVER_NAME))
        .cloned())
}

// ------------------------------------------------------------------------------- preview

/// Masks string values (`"key": "value"` → `"key": "…"`) so the preview does not show other
/// servers' settings or keys.
fn mask_line(line: &str) -> String {
    let Some(colon) = line.find("\": \"") else {
        return line.to_string();
    };
    let tail = if line.trim_end().ends_with(',') {
        ","
    } else {
        ""
    };
    format!("{}\": \"…\"{tail}", &line[..colon])
}

/// Changed lines of `edit`, with up to two masked context lines around them.
fn preview(before: &str, edit: &Edit) -> Vec<String> {
    let after = edit.apply(before);
    let ls = before[..edit.start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let le_b = before[edit.end..]
        .find('\n')
        .map(|i| edit.end + i)
        .unwrap_or(before.len());
    let new_end = edit.start + edit.text.len();
    let le_a = after[new_end..]
        .find('\n')
        .map(|i| new_end + i)
        .unwrap_or(after.len());
    let mut out: Vec<String> = Vec::new();
    let pre: Vec<&str> = before[..ls].lines().collect();
    if pre.len() > 2 {
        out.push("  …".into());
    }
    for l in pre.iter().skip(pre.len().saturating_sub(2)) {
        out.push(format!("  {}", mask_line(l.trim_end_matches('\r'))));
    }
    let old = before[ls..le_b].replace('\r', "");
    let new = after[ls..le_a].replace('\r', "");
    for l in line_diff(&old, &new) {
        // Unchanged parts of the edited lines are context too.
        if let Some(rest) = l.strip_prefix("  ") {
            out.push(format!("  {}", mask_line(rest)));
        } else {
            out.push(l);
        }
    }
    let post: Vec<&str> = after[le_a..].lines().filter(|l| !l.is_empty()).collect();
    for l in post.iter().take(2) {
        out.push(format!("  {}", mask_line(l.trim_end_matches('\r'))));
    }
    if post.len() > 2 {
        out.push("  …".into());
    }
    out
}

// ------------------------------------------------------------------------------- install

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "McpInstallPlan")]
pub struct InstallPlan {
    pub path: String,
    pub exists: bool,
    /// Changed lines only, prefixed with `+ `, `- ` or `  `; other values are masked.
    pub diff: Vec<String>,
    /// Our entry is already there, exactly as it would be written.
    pub already_installed: bool,
    /// A different `myaistats` entry is there and will be replaced (and restored on uninstall).
    pub replaces_other: bool,
}

/// What installing would change. Nothing is written.
pub fn plan(path: &Path, exe: &Path, db: &Path) -> Result<InstallPlan> {
    let (exists, before) = read(path)?;
    let want = entry(exe, db);
    let edit = set_entry(&before, Some(&want))
        .with_context(|| format!("{} is not valid JSON; fix it first", path.display()))?;
    let current = current_entry(&before)?;
    Ok(InstallPlan {
        path: path.to_string_lossy().into(),
        exists,
        diff: edit
            .as_ref()
            .map(|e| preview(&before, e))
            .unwrap_or_default(),
        already_installed: edit.is_none(),
        replaces_other: current.as_ref().is_some_and(|c| c != &want && !is_ours(c)),
    })
}

fn read(path: &Path) -> Result<(bool, String)> {
    match fs::read(path) {
        Ok(bytes) => Ok((
            true,
            String::from_utf8(bytes).map_err(|_| anyhow!("{} is not UTF-8", path.display()))?,
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((false, String::new())),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

/// The undo record. It holds the replaced `myaistats` text, never the file.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Backup {
    path: String,
    existed: bool,
    /// SHA-256 of the file as written by [`install`].
    installed_sha256: String,
    /// Edit that turns the installed file back into the original.
    undo: Edit,
    /// The entry that was there before (restored by uninstall), if any.
    previous: Option<Value>,
}

fn sha(s: &str) -> String {
    Sha256::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn backup_path(data_dir: &Path, target: &Path) -> PathBuf {
    let tag: String = sha(&target.to_string_lossy()).chars().take(12).collect();
    data_dir
        .join("mcp")
        .join("backups")
        .join(format!("claude-{tag}.json"))
}

/// Apply a plan made by [`plan`]. The change is made again on the file as it is now (Claude
/// Code rewrites it often) and must be the one previewed.
pub fn install(data_dir: &Path, p: &InstallPlan, exe: &Path, db: &Path) -> Result<()> {
    let path = PathBuf::from(&p.path);
    let fresh = plan(&path, exe, db)?;
    if &fresh != p {
        bail!(
            "{} changed since the preview; review the change again",
            p.path
        );
    }
    let (exists, before) = read(&path)?;
    let want = entry(exe, db);
    let Some(edit) = set_entry(&before, Some(&want))? else {
        return Ok(());
    };
    let after = edit.apply(&before);
    // Sanity: the result parses and only our entry changed.
    let mut a: Value = serde_json::from_str(&after).context("the edited file does not parse")?;
    if !before.trim().is_empty() {
        let mut b: Value = serde_json::from_str(&before)?;
        for v in [&mut a, &mut b] {
            if let Some(s) = v.get_mut("mcpServers").and_then(Value::as_object_mut) {
                s.remove(SERVER_NAME);
                if s.is_empty() {
                    v.as_object_mut().unwrap().remove("mcpServers");
                }
            }
        }
        if a != b {
            bail!("refusing to write: the edit would change more than the {SERVER_NAME} entry");
        }
    }
    let bpath = backup_path(data_dir, &path);
    let previous_backup: Option<Backup> = fs::read_to_string(&bpath)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok());
    let undo = Edit {
        start: edit.start,
        end: edit.start + edit.text.len(),
        text: before[edit.start..edit.end].to_string(),
    };
    let b = Backup {
        path: p.path.clone(),
        // Reinstalling keeps what was there before MyAIStats.
        existed: previous_backup.as_ref().map_or(exists, |x| x.existed),
        installed_sha256: sha(&after),
        undo,
        previous: match previous_backup {
            Some(x) => x.previous,
            None => current_entry(&before)?,
        },
    };
    fs::create_dir_all(bpath.parent().unwrap())?;
    fs::write(&bpath, serde_json::to_string_pretty(&b)?)?;
    write_atomic(&path, after.as_bytes())
}

/// Undo [`install`].
pub fn uninstall(data_dir: &Path, path: &Path) -> Result<UninstallOutcome> {
    let bpath = backup_path(data_dir, path);
    let Ok(text) = fs::read_to_string(&bpath) else {
        return Ok(UninstallOutcome::NotInstalled);
    };
    let b: Backup = serde_json::from_str(&text)?;
    let (exists, current) = read(path)?;
    let outcome = if exists && sha(&current) == b.installed_sha256 {
        let original = b.undo.apply(&current);
        if !b.existed && original.trim().is_empty() {
            fs::remove_file(path)?;
        } else {
            write_atomic(path, original.as_bytes())?;
        }
        UninstallOutcome::Restored
    } else if !exists {
        UninstallOutcome::Restored
    } else {
        // The file changed since: keep every other change, only put our entry back.
        let still_ours = current_entry(&current)?.is_some_and(|v| is_ours(&v));
        if still_ours {
            if let Some(e) = set_entry(&current, b.previous.as_ref())? {
                write_atomic(path, e.apply(&current).as_bytes())?;
            }
        }
        UninstallOutcome::Merged
    };
    fs::remove_file(&bpath)?;
    Ok(outcome)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct McpStatus {
    pub path: String,
    pub exists: bool,
    /// A `myaistats` entry that runs `myaistats-mcp` is configured.
    pub installed: bool,
    /// Installed by the Install button (uninstall can undo it).
    pub has_backup: bool,
    /// Command of the configured `myaistats` entry, if any.
    pub command: Option<String>,
}

pub fn status(env: &Env, data_dir: &Path) -> Vec<McpStatus> {
    targets(env)
        .into_iter()
        .map(|path| {
            let text = fs::read_to_string(&path).ok();
            let cur = text
                .as_deref()
                .and_then(|t| current_entry(t).ok())
                .flatten();
            McpStatus {
                path: path.to_string_lossy().into(),
                exists: text.is_some(),
                installed: cur.as_ref().is_some_and(is_ours),
                has_backup: backup_path(data_dir, &path).exists(),
                command: cur
                    .as_ref()
                    .and_then(|v| v.get("command"))
                    .and_then(Value::as_str)
                    .map(str::to_string),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = "/opt/myaistats/myaistats-mcp";
    const DB: &str = "/home/demo/.local/share/app.myaistats.desktop/myaistats.db";

    /// Shaped like Claude Code's file: 2-space indent, other servers with keys, project state.
    const SAMPLE: &str = r#"{
  "numStartups": 12,
  "mcpServers": {
    "other": {
      "type": "stdio",
      "command": "other-server",
      "args": [],
      "env": {
        "OTHER_API_KEY": "placeholder-secret"
      }
    }
  },
  "projects": {
    "/home/demo/project-a": {
      "allowedTools": [],
      "lastCost": 1.5
    }
  },
  "unicode": "caf\u00e9 ü"
}
"#;

    fn exe() -> PathBuf {
        PathBuf::from(EXE)
    }
    fn db() -> PathBuf {
        PathBuf::from(DB)
    }

    fn setup(content: Option<&str>) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(".claude.json");
        if let Some(c) = content {
            fs::write(&file, c).unwrap();
        }
        let data = dir.path().join("data");
        (dir, file, data)
    }

    fn installed_entry(file: &Path) -> Option<Value> {
        current_entry(&fs::read_to_string(file).unwrap()).unwrap()
    }

    #[test]
    fn install_edits_only_our_entry_and_uninstall_restores_bytes() {
        let (_d, file, data) = setup(Some(SAMPLE));
        let p = plan(&file, &exe(), &db()).unwrap();
        assert!(!p.already_installed && !p.replaces_other);
        assert!(
            p.diff
                .iter()
                .any(|l| l.starts_with("+     \"myaistats\": {")),
            "{:#?}",
            p.diff
        );
        assert!(
            p.diff.iter().all(|l| !l.contains("placeholder-secret")),
            "{:#?}",
            p.diff
        );
        assert!(
            p.diff
                .iter()
                .all(|l| !l.starts_with("- ") || l == "-     }"),
            "{:#?}",
            p.diff
        );
        install(&data, &p, &exe(), &db()).unwrap();
        let after = fs::read_to_string(&file).unwrap();
        // Everything outside the inserted entry is byte-identical.
        assert!(after.starts_with(&SAMPLE[..SAMPLE.find("\n  },\n  \"projects\"").unwrap()]));
        assert!(after.contains("\"unicode\": \"caf\\u00e9 ü\""));
        assert_eq!(installed_entry(&file), Some(entry(&exe(), &db())));
        let v: Value = serde_json::from_str(&after).unwrap();
        assert_eq!(
            v["mcpServers"]["other"]["env"]["OTHER_API_KEY"],
            "placeholder-secret"
        );
        // The backup holds neither the file nor other servers' settings.
        let backup = fs::read_to_string(backup_path(&data, &file)).unwrap();
        assert!(!backup.contains("placeholder-secret") && !backup.contains("project-a"));
        assert!(status_of(&file, &data).installed);

        // Installing again changes nothing.
        let again = plan(&file, &exe(), &db()).unwrap();
        assert!(again.already_installed && again.diff.is_empty());

        assert_eq!(uninstall(&data, &file).unwrap(), UninstallOutcome::Restored);
        assert_eq!(fs::read_to_string(&file).unwrap(), SAMPLE);
        assert_eq!(
            uninstall(&data, &file).unwrap(),
            UninstallOutcome::NotInstalled
        );
    }

    fn status_of(file: &Path, data: &Path) -> McpStatus {
        let env = Env::with_home(file.parent().unwrap(), crate::env::Os::Linux);
        status(&env, data).into_iter().next().unwrap()
    }

    #[test]
    fn later_edits_are_kept_on_uninstall() {
        let (_d, file, data) = setup(Some(SAMPLE));
        let p = plan(&file, &exe(), &db()).unwrap();
        install(&data, &p, &exe(), &db()).unwrap();
        // Claude Code rewrites the file meanwhile.
        let edited = fs::read_to_string(&file)
            .unwrap()
            .replace("\"numStartups\": 12", "\"numStartups\": 13");
        fs::write(&file, &edited).unwrap();
        assert_eq!(uninstall(&data, &file).unwrap(), UninstallOutcome::Merged);
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            SAMPLE.replace("\"numStartups\": 12", "\"numStartups\": 13")
        );
    }

    #[test]
    fn a_users_own_entry_is_replaced_and_put_back() {
        let own = SAMPLE.replace(
            "\"mcpServers\": {\n",
            "\"mcpServers\": {\n    \"myaistats\": { \"command\": \"custom\" },\n",
        );
        let (_d, file, data) = setup(Some(&own));
        let p = plan(&file, &exe(), &db()).unwrap();
        assert!(p.replaces_other);
        install(&data, &p, &exe(), &db()).unwrap();
        assert_eq!(installed_entry(&file), Some(entry(&exe(), &db())));
        let touched = fs::read_to_string(&file).unwrap().replace("12", "14");
        fs::write(&file, &touched).unwrap();
        assert_eq!(uninstall(&data, &file).unwrap(), UninstallOutcome::Merged);
        assert_eq!(installed_entry(&file), Some(json!({ "command": "custom" })));
    }

    #[test]
    fn missing_empty_and_minified_files() {
        // Missing: created, then removed again.
        let (_d, file, data) = setup(None);
        let p = plan(&file, &exe(), &db()).unwrap();
        assert!(!p.exists);
        install(&data, &p, &exe(), &db()).unwrap();
        assert_eq!(installed_entry(&file), Some(entry(&exe(), &db())));
        assert_eq!(uninstall(&data, &file).unwrap(), UninstallOutcome::Restored);
        assert!(!file.exists());

        // No mcpServers key yet, CRLF line ends.
        let crlf = "{\r\n  \"numStartups\": 1\r\n}\r\n";
        let (_d, file, data) = setup(Some(crlf));
        let p = plan(&file, &exe(), &db()).unwrap();
        install(&data, &p, &exe(), &db()).unwrap();
        let t = fs::read_to_string(&file).unwrap();
        assert!(!t.replace("\r\n", "").contains('\n'), "{t:?}");
        assert_eq!(installed_entry(&file), Some(entry(&exe(), &db())));
        uninstall(&data, &file).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), crlf);

        // Empty mcpServers object.
        let empty = "{\n  \"mcpServers\": {},\n  \"x\": 1\n}\n";
        let (_d, file, data) = setup(Some(empty));
        let p = plan(&file, &exe(), &db()).unwrap();
        install(&data, &p, &exe(), &db()).unwrap();
        assert_eq!(installed_entry(&file), Some(entry(&exe(), &db())));
        let t = fs::read_to_string(&file)
            .unwrap()
            .replace("\"x\": 1", "\"x\": 2");
        fs::write(&file, t).unwrap();
        uninstall(&data, &file).unwrap();
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "{\n  \"mcpServers\": {},\n  \"x\": 2\n}\n"
        );

        // Minified.
        let min = r#"{"a":1,"mcpServers":{"o":{"command":"x"}}}"#;
        let (_d, file, data) = setup(Some(min));
        let p = plan(&file, &exe(), &db()).unwrap();
        install(&data, &p, &exe(), &db()).unwrap();
        let t = fs::read_to_string(&file).unwrap();
        assert!(!t.contains('\n'));
        assert_eq!(installed_entry(&file), Some(entry(&exe(), &db())));
        uninstall(&data, &file).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), min);
    }

    #[test]
    fn invalid_json_is_refused_and_a_changed_preview_is_rejected() {
        let (_d, file, _data) = setup(Some("{ \"a\": "));
        assert!(plan(&file, &exe(), &db()).is_err());
        let (_d, file, data) = setup(Some(SAMPLE));
        let p = plan(&file, &exe(), &db()).unwrap();
        // Unrelated changes elsewhere in the file still match the preview.
        let busy = SAMPLE.replace("\"lastCost\": 1.5", "\"lastCost\": 2.5");
        fs::write(&file, &busy).unwrap();
        assert_eq!(plan(&file, &exe(), &db()).unwrap(), p);
        // A change around the edit does not: the user has to look again.
        let changed = busy.replace("\"projects\"", "\"projectz\"");
        fs::write(&file, &changed).unwrap();
        assert!(install(&data, &p, &exe(), &db()).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), changed);
    }

    #[test]
    fn command_quotes_paths() {
        assert_eq!(
            add_command(
                Path::new("/opt/my apps/myaistats-mcp"),
                Path::new("/home/demo/it's.db"),
                false
            ),
            r"claude mcp add --scope user myaistats -- '/opt/my apps/myaistats-mcp' --db '/home/demo/it'\''s.db'"
        );
        assert_eq!(
            add_command(
                Path::new(r"C:\Apps\myaistats-mcp.exe"),
                Path::new(r"C:\Data\m.db"),
                true
            ),
            r#"claude mcp add --scope user myaistats -- "C:\Apps\myaistats-mcp.exe" --db "C:\Data\m.db""#
        );
    }
}

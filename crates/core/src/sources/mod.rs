//! Data sources: one module per tool. Every source only reads files.

use std::path::{Path, PathBuf};

use anyhow::Result;
use globset::{Glob, GlobSet, GlobSetBuilder};

use crate::env::Env;
use crate::model::{FileCursor, ParseOutput, SourceId};

pub mod antigravity;
pub mod claude_code;
pub mod codex;
pub mod copilot;
pub mod cursor;
pub mod extras;
pub mod gemini;
pub mod opencode;
pub mod vscode_tasks;

/// A tool whose local logs MyAIStats can read.
pub trait Source: Send + Sync {
    /// Stable id, e.g. `"claude_code"`.
    fn id(&self) -> SourceId;
    fn display_name(&self) -> &'static str;
    /// Candidate root folders (they may not exist), honouring env vars.
    fn discover(&self, env: &Env) -> Vec<PathBuf>;
    /// Globs, relative to each root, of the files this source parses (also used for watching).
    fn watch_globs(&self) -> Vec<String>;
    /// Parse a file, resuming from `prev` when the file is append-only and unchanged before it.
    fn parse_file(&self, path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput>;

    /// Bump to force a re-parse of every file of this source.
    fn parser_version(&self) -> u32 {
        1
    }
    /// Reverse-engineered formats are marked beta in the UI.
    fn is_beta(&self) -> bool {
        false
    }
    /// Extra per-file filter on top of the globs.
    fn accept_file(&self, _path: &Path) -> bool {
        true
    }
    /// Sources fed only by manual import (Cursor CSV, generic CSV/JSON).
    fn is_import_only(&self) -> bool {
        false
    }
    /// Maximum directory depth to walk below each root.
    fn max_depth(&self) -> usize {
        10
    }
    /// Whether tokens are billed by the tool's own subscription (show "API equivalent").
    fn subscription_billed(&self) -> bool {
        false
    }
}

/// Every built-in source, in display order.
pub fn all_sources() -> Vec<Box<dyn Source>> {
    use extras::{Amp, Droid, Goose, Grok, Kimi, Qwen, Zed};
    vec![
        Box::new(claude_code::ClaudeCode),
        Box::new(codex::Codex),
        Box::new(gemini::Gemini),
        Box::new(antigravity::Antigravity),
        Box::new(vscode_tasks::VsCodeTasks::cline()),
        Box::new(vscode_tasks::VsCodeTasks::roo()),
        Box::new(vscode_tasks::VsCodeTasks::kilo()),
        Box::new(vscode_tasks::ClineCli),
        Box::new(copilot::Copilot),
        Box::new(cursor::CursorCsv),
        Box::new(opencode::OpenCode::opencode()),
        Box::new(opencode::OpenCode::kilo_cli()),
        Box::new(Qwen),
        Box::new(Droid),
        Box::new(Goose),
        Box::new(Kimi),
        Box::new(Grok),
        Box::new(Zed),
        Box::new(Amp),
    ]
}

pub fn source_by_id(id: &str) -> Option<Box<dyn Source>> {
    all_sources().into_iter().find(|s| s.id() == id)
}

/// Compile a source's globs.
pub fn globset(source: &dyn Source) -> GlobSet {
    let mut b = GlobSetBuilder::new();
    for g in source.watch_globs() {
        if let Ok(glob) = Glob::new(&g) {
            b.add(glob);
        }
    }
    b.build().unwrap_or_else(|_| GlobSet::empty())
}

/// True when `path` (somewhere below `root`) is a file of this source.
pub fn matches(source: &dyn Source, set: &GlobSet, root: &Path, path: &Path) -> bool {
    let rel = match path.strip_prefix(root) {
        Ok(r) => r,
        Err(_) => return false,
    };
    let rel = rel.to_string_lossy().replace('\\', "/");
    set.is_match(&rel) && source.accept_file(path)
}

/// Walk a root and list the files of a source. Missing roots yield nothing.
pub fn list_files(source: &dyn Source, root: &Path) -> Vec<PathBuf> {
    if root.is_file() {
        return if source.accept_file(root) {
            vec![root.to_path_buf()]
        } else {
            Vec::new()
        };
    }
    if !root.is_dir() {
        return Vec::new();
    }
    let set = globset(source);
    walkdir::WalkDir::new(root)
        .follow_links(false)
        .max_depth(source.max_depth())
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .map(|e| e.into_path())
        .filter(|p| matches(source, &set, root, p))
        .collect()
}

/// Incrementally parse a JSON-lines file: resume after the last complete line when the
/// file only grew, carrying a parser state `S` in the cursor.
///
/// `on_line(state, line, out)` pushes events/limits into `out`. Events are deduplicated by key
/// (within this batch; the database merges across batches and files).
pub fn parse_jsonl<S>(
    path: &Path,
    prev: Option<&FileCursor>,
    mut on_line: impl FnMut(&mut S, &[u8], &mut ParseOutput),
) -> Result<ParseOutput>
where
    S: Default + serde::Serialize + serde::de::DeserializeOwned,
{
    let resume = crate::util::resume_offset(path, prev);
    let mut state: S = match (resume, prev) {
        (Some(_), Some(p)) => serde_json::from_value(p.state.clone()).unwrap_or_default(),
        _ => S::default(),
    };
    let mut out = ParseOutput {
        full_reparse: resume.is_none(),
        ..Default::default()
    };
    let consumed = crate::util::read_lines_from(path, resume.unwrap_or(0), |raw| {
        on_line(&mut state, raw, &mut out)
    })?;
    let (events, dups) = crate::merge::dedup_in_place(std::mem::take(&mut out.events));
    out.skipped.duplicate += dups;
    out.events = events;
    out.cursor = crate::util::text_cursor(path, consumed, serde_json::to_value(&state)?);
    Ok(out)
}

/// Parse a file that is always re-read whole (JSON documents, SQLite). Unchanged files yield
/// nothing; `parse` gets the whole file otherwise.
pub fn parse_whole(
    path: &Path,
    prev: Option<&FileCursor>,
    parse: impl FnOnce(&mut ParseOutput) -> Result<()>,
) -> Result<ParseOutput> {
    let mut out = ParseOutput {
        full_reparse: true,
        cursor: crate::util::whole_file_cursor(path),
        ..Default::default()
    };
    if crate::util::whole_file_unchanged(path, prev) {
        out.full_reparse = false;
        return Ok(out);
    }
    parse(&mut out)?;
    let (events, dups) = crate::merge::dedup_in_place(std::mem::take(&mut out.events));
    out.skipped.duplicate += dups;
    out.events = events;
    Ok(out)
}

/// Short stable hash for synthetic dedup keys.
pub fn short_hash(parts: &[&str]) -> String {
    crate::util::hash_hex(parts.join("\u{0}").as_bytes())
}

/// Normalise a project path: forward slashes, no trailing slash.
pub fn normalize_project(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    let mut s = t.replace('\\', "/");
    let unc = s.starts_with("//");
    while s.contains("//") {
        s = s.replace("//", "/");
    }
    if unc {
        s = format!("/{s}");
    }
    while s.len() > 1 && s.ends_with('/') && !(s.len() == 3 && s.as_bytes()[1] == b':') {
        s.pop();
    }
    Some(s)
}

/// `file:///home/demo/repo` → `/home/demo/repo` (percent-decoded; Windows drive letters kept).
pub fn file_uri_to_path(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    let decoded = percent_decode(rest);
    // file:///C:/x → /C:/x → C:/x
    let bytes = decoded.as_bytes();
    if bytes.len() >= 3 && bytes[0] == b'/' && bytes[2] == b':' {
        return Some(decoded[1..].to_string());
    }
    Some(decoded)
}

pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Guess the provider from a model id.
pub fn infer_provider(model: &str) -> Option<String> {
    let m = model.to_ascii_lowercase();
    if let Some((p, _)) = m.split_once('/') {
        return Some(p.to_string());
    }
    let p = if m.contains("claude")
        || m.contains("opus")
        || m.contains("sonnet")
        || m.contains("haiku")
    {
        "anthropic"
    } else if m.starts_with("gpt")
        || m.starts_with("o1")
        || m.starts_with("o3")
        || m.starts_with("o4")
        || m.contains("codex")
    {
        "openai"
    } else if m.contains("gemini") || m.contains("gemma") {
        "google"
    } else if m.contains("grok") {
        "xai"
    } else if m.contains("deepseek") {
        "deepseek"
    } else if m.contains("qwen") {
        "alibaba"
    } else if m.contains("kimi") {
        "moonshot"
    } else if m.contains("glm") {
        "zhipu"
    } else if m.contains("mistral") || m.contains("codestral") || m.contains("devstral") {
        "mistral"
    } else {
        return None;
    };
    Some(p.to_string())
}

#[cfg(test)]
pub(crate) mod test_util {
    use std::path::PathBuf;

    pub fn fixture(rel: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join(rel)
    }

    /// Copy a fixture file into a temp dir (so tests can append to it).
    pub fn temp_copy(rel: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let src = fixture(rel);
        let dst = dir.path().join(src.file_name().unwrap());
        std::fs::copy(&src, &dst).unwrap();
        (dir, dst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_normalisation() {
        assert_eq!(
            normalize_project("C:\\Users\\demo\\repo\\").as_deref(),
            Some("C:/Users/demo/repo")
        );
        assert_eq!(
            normalize_project("/home/demo//repo/").as_deref(),
            Some("/home/demo/repo")
        );
        assert_eq!(normalize_project("  ").as_deref(), None);
        assert_eq!(
            file_uri_to_path("file:///c%3A/Users/demo/My%20Repo").as_deref(),
            Some("c:/Users/demo/My Repo")
        );
    }

    #[test]
    fn source_ids_unique() {
        let mut ids: Vec<_> = all_sources().iter().map(|s| s.id()).collect();
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n);
    }
}

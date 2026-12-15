//! WebAssembly source plugins (F4).
//!
//! A plugin is a component implementing `myaistats:source@0.1.0`
//! (`crates/plugin-sdk/wit/source.wit`). It lives in `<app data>/plugins/<id>/` as
//! `plugin.wasm` plus `manifest.toml` (written when it is added).
//!
//! - The host does all file reading: read-only, only files matching the plugin's globs inside
//!   folders the user approved for that plugin, symlinks not followed.
//! - The plugin runs in [`host`]: no WASI, fuel and memory limits, a fresh instance per call.
//! - Every event is validated; a plugin that traps, loops, runs out of memory, reports an
//!   error or returns invalid data is disabled with the error shown on the Sources screen.
//!   Nothing it returned in that scan is stored, and the app keeps running.
//! - A plugin found on disk is disabled until the user enables it, and is disabled again
//!   whenever its `plugin.wasm` changes.
//!
//! Events are stored with the tool id `plugin:<id>`.

pub mod host;
#[cfg(test)]
pub(crate) mod tests;

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use anyhow::{anyhow, bail, Context, Result};
use base64::Engine as _;
use globset::{Glob, GlobSet, GlobSetBuilder};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ts_rs::TS;

use crate::db::{Db, Dirty, RowCtx};
use crate::model::{SkipStats, Tokens, UsageEvent};
use crate::scanner::{ScanCtx, SourceDiag};
use host::{CallError, Host, Loaded};

/// Database setting holding [`PluginState`] per plugin id.
pub const SETTINGS_KEY: &str = "plugins";
/// Tool id prefix of plugin events.
pub const SOURCE_PREFIX: &str = "plugin:";
/// Bytes handed to `parse` per call.
pub const CHUNK: usize = 8 << 20;
const MAX_STATE: usize = 1 << 20;
const MAX_EVENTS_PER_CALL: usize = 1_000_000;
const MAX_GLOBS: usize = 16;
const MAX_DEPTH: usize = 16;
const MAX_WASM: u64 = 64 << 20;

pub fn plugins_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("plugins")
}

pub fn source_id(plugin_id: &str) -> String {
    format!("{SOURCE_PREFIX}{plugin_id}")
}

/// Written next to `plugin.wasm` when a plugin is added.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub globs: Vec<String>,
    /// SHA-256 (hex) of `plugin.wasm`.
    pub sha256: String,
    /// UTC ms.
    pub added_at: i64,
}

/// What the user decided about one plugin (stored in the database).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginState {
    pub enabled: bool,
    /// The `plugin.wasm` the user enabled; a different file is disabled again.
    pub sha256: String,
    /// Approved folders.
    pub folders: Vec<String>,
    /// Why the plugin was disabled.
    pub error: Option<String>,
}

/// One plugin as the Sources screen shows it.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PluginView {
    pub id: String,
    /// Tool id of its events.
    pub source: String,
    pub name: String,
    pub version: String,
    pub globs: Vec<String>,
    pub folders: Vec<String>,
    pub enabled: bool,
    pub error: Option<String>,
    pub sha256: String,
    pub files: i64,
    pub events: i64,
    pub tokens: i64,
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn valid_id(id: &str) -> bool {
    let b = id.as_bytes();
    (2..=32).contains(&b.len())
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-' || *c == b'_')
}

/// Check what `describe` returned.
fn check_info(info: &host::PluginInfo) -> Result<()> {
    if !valid_id(&info.id) {
        bail!(
            "plugin id {:?} is not 2-32 characters of a-z, 0-9, - and _",
            host::clean_message(&info.id)
        );
    }
    if crate::sources::source_by_id(&info.id).is_some() {
        bail!("plugin id {:?} is the id of a built-in source", info.id);
    }
    let name_ok = |s: &str, max: usize| {
        !s.trim().is_empty() && s.chars().count() <= max && !s.chars().any(char::is_control)
    };
    if !name_ok(&info.name, 48) {
        bail!("plugin name must be 1-48 printable characters");
    }
    if !name_ok(&info.version, 32) {
        bail!("plugin version must be 1-32 printable characters");
    }
    if info.globs.is_empty() || info.globs.len() > MAX_GLOBS {
        bail!("a plugin needs 1-{MAX_GLOBS} file globs");
    }
    for g in &info.globs {
        if g.starts_with('/') || g.contains("..") || g.contains('\\') || g.len() > 200 {
            bail!(
                "glob {:?} must be relative to the approved folder",
                host::clean_message(g)
            );
        }
        Glob::new(g).map_err(|e| anyhow!("bad glob {g:?}: {e}"))?;
    }
    Ok(())
}

fn globset(globs: &[String]) -> GlobSet {
    let mut b = GlobSetBuilder::new();
    for g in globs {
        if let Ok(glob) = Glob::new(g) {
            b.add(glob);
        }
    }
    b.build().unwrap_or_else(|_| GlobSet::empty())
}

// ------------------------------------------------------------------------------- registry

/// The wasmtime host and compiled plugins (by SHA-256 of the wasm).
pub struct Registry {
    pub host: Host,
    compiled: HashMap<String, (Loaded, host::PluginInfo)>,
}

impl Registry {
    pub fn new() -> Result<Self> {
        Ok(Self {
            host: Host::new()?,
            compiled: HashMap::new(),
        })
    }

    /// Compile and describe a plugin (cached).
    fn load(&mut self, wasm: &[u8]) -> Result<(Loaded, host::PluginInfo)> {
        let sha = sha256_hex(wasm);
        if let Some(x) = self.compiled.get(&sha) {
            return Ok(x.clone());
        }
        let loaded = self.host.compile(wasm)?;
        let info = self
            .host
            .describe(&loaded)
            .map_err(|e| anyhow!("describe() {e}"))?;
        check_info(&info)?;
        self.compiled.insert(sha, (loaded.clone(), info.clone()));
        Ok((loaded, info))
    }
}

// ------------------------------------------------------------------------------- state

pub fn load_states(db: &Db) -> BTreeMap<String, PluginState> {
    db.get_setting(SETTINGS_KEY)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_states(db: &Db, states: &BTreeMap<String, PluginState>) -> Result<()> {
    db.set_setting(SETTINGS_KEY, &serde_json::to_string(states)?)
}

fn update_state(db: &Db, id: &str, f: impl FnOnce(&mut PluginState)) -> Result<()> {
    let mut all = load_states(db);
    f(all.entry(id.to_string()).or_default());
    save_states(db, &all)
}

/// Plugins on disk: (folder name, manifest or why it cannot be read). A missing plugins
/// folder means no plugins.
pub fn discover(data_dir: &Path) -> Vec<(String, Result<Manifest, String>)> {
    let Ok(rd) = fs::read_dir(plugins_dir(data_dir)) else {
        return Vec::new();
    };
    let mut out: Vec<(String, Result<Manifest, String>)> = rd
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| {
            let id = e.file_name().to_string_lossy().into_owned();
            let m = fs::read_to_string(e.path().join("manifest.toml"))
                .map_err(|_| "manifest.toml is missing".to_string())
                .and_then(|t| {
                    toml::from_str::<Manifest>(&t).map_err(|e| format!("manifest.toml: {e}"))
                });
            (id, m)
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn wasm_path(data_dir: &Path, id: &str) -> PathBuf {
    plugins_dir(data_dir).join(id).join("plugin.wasm")
}

/// Add (or replace) a plugin from a `.wasm` file. It is compiled and described in the
/// sandbox, copied to `plugins/<id>/` and left disabled.
pub fn add(
    reg: &mut Registry,
    db: &Db,
    data_dir: &Path,
    wasm: &[u8],
    now: i64,
) -> Result<Manifest> {
    if wasm.len() as u64 > MAX_WASM {
        bail!("the plugin is larger than 64 MiB");
    }
    let (_, info) = reg.load(wasm)?;
    let dir = plugins_dir(data_dir).join(&info.id);
    fs::create_dir_all(&dir)?;
    let m = Manifest {
        id: info.id.clone(),
        name: info.name.trim().to_string(),
        version: info.version.trim().to_string(),
        globs: info.globs.clone(),
        sha256: sha256_hex(wasm),
        added_at: now,
    };
    crate::statusline::write_atomic(&dir.join("plugin.wasm"), wasm)?;
    crate::statusline::write_atomic(&dir.join("manifest.toml"), toml::to_string(&m)?.as_bytes())?;
    // A new or replaced plugin starts disabled; approved folders are kept.
    update_state(db, &m.id, |s| {
        s.enabled = false;
        s.sha256.clear();
        s.error = None;
    })?;
    Ok(m)
}

/// Delete a plugin, its settings and its events.
pub fn remove(db: &mut Db, data_dir: &Path, id: &str) -> Result<()> {
    if !valid_id(id) {
        bail!("unknown plugin {id:?}");
    }
    let dir = plugins_dir(data_dir).join(id);
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    let mut all = load_states(db);
    all.remove(id);
    save_states(db, &all)?;
    db.delete_source(&source_id(id))
}

/// Enable (after the user saw the third-party warning) or disable a plugin.
pub fn set_enabled(db: &Db, data_dir: &Path, id: &str, enabled: bool) -> Result<()> {
    let m = discover(data_dir)
        .into_iter()
        .find(|(d, _)| d == id)
        .ok_or_else(|| anyhow!("unknown plugin {id:?}"))?
        .1
        .map_err(|e| anyhow!(e))?;
    let sha = if enabled {
        let bytes = fs::read(wasm_path(data_dir, id))?;
        let sha = sha256_hex(&bytes);
        if sha != m.sha256 {
            bail!("plugin.wasm does not match its manifest; add the plugin again");
        }
        sha
    } else {
        String::new()
    };
    update_state(db, id, |s| {
        s.enabled = enabled;
        s.sha256 = sha;
        s.error = None;
    })
}

/// Approve a folder for a plugin.
pub fn add_folder(db: &Db, id: &str, folder: &Path) -> Result<()> {
    if !folder.is_dir() {
        bail!("{} is not a folder", folder.display());
    }
    let f = folder.to_string_lossy().into_owned();
    update_state(db, id, |s| {
        if !s.folders.contains(&f) {
            s.folders.push(f);
        }
    })
}

pub fn remove_folder(db: &Db, id: &str, folder: &str) -> Result<()> {
    update_state(db, id, |s| s.folders.retain(|f| f != folder))
}

fn disable(db: &Db, id: &str, error: &str) -> Result<()> {
    tracing::warn!(plugin = id, "plugin disabled: {error}");
    update_state(db, id, |s| {
        s.enabled = false;
        s.sha256.clear();
        s.error = Some(error.to_string());
    })
}

pub fn list(db: &Db, data_dir: &Path) -> Result<Vec<PluginView>> {
    let states = load_states(db);
    let mut out = Vec::new();
    for (dir, m) in discover(data_dir) {
        let st = states.get(&dir).cloned().unwrap_or_default();
        let source = source_id(&dir);
        let (files, events, tokens): (i64, i64, i64) = db.conn.query_row(
            "SELECT (SELECT count(*) FROM source_file WHERE source = ?1),
                    (SELECT coalesce(sum(events), 0) FROM daily_rollup WHERE source = ?1),
                    (SELECT coalesce(sum(input + output + reasoning + cache_read + cache_write_5m + cache_write_1h), 0)
                       FROM daily_rollup WHERE source = ?1)",
            [&source],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let (name, version, globs, sha, error) = match m {
            Ok(m) => (m.name, m.version, m.globs, m.sha256, st.error.clone()),
            Err(e) => (
                dir.clone(),
                String::new(),
                Vec::new(),
                String::new(),
                Some(e),
            ),
        };
        out.push(PluginView {
            id: dir,
            source,
            name,
            version,
            globs,
            folders: st.folders,
            enabled: st.enabled && error.is_none(),
            error,
            sha256: sha,
            files,
            events,
            tokens,
        });
    }
    Ok(out)
}

/// Approved folders of enabled plugins (for the file watcher).
pub fn watch_folders(db: &Db) -> Vec<PathBuf> {
    load_states(db)
        .into_values()
        .filter(|s| s.enabled)
        .flat_map(|s| s.folders)
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .collect()
}

// ------------------------------------------------------------------------------- validation

/// Turn a plugin event into a stored event, or say why it is invalid. `Ok(None)`: an empty
/// event (no tokens, no cost), skipped.
pub fn validate(
    plugin: &str,
    e: &host::UsageEvent,
    now: i64,
) -> Result<Option<UsageEvent>, String> {
    const MAX_TOKENS: u64 = 10_000_000_000;
    let printable = |s: &str| !s.chars().any(char::is_control);
    if e.id.is_empty() || e.id.chars().count() > 128 || !printable(&e.id) {
        return Err("event id must be 1-128 printable characters".into());
    }
    // 2000-01-01 to two days from now.
    if e.timestamp_ms < 946_684_800_000 || e.timestamp_ms > now + 2 * 86_400_000 {
        return Err(format!("timestamp {} is out of range", e.timestamp_ms));
    }
    let model_ok = |c: char| c.is_ascii_alphanumeric() || ".-_:/@+".contains(c);
    if e.model.is_empty() || e.model.len() > 128 || !e.model.chars().all(model_ok) {
        return Err("model id must be 1-128 characters of letters, digits and .-_:/@+".into());
    }
    let session = match e.session_id.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(s) => {
            let ok = |c: char| c.is_ascii_alphanumeric() || ".-_:".contains(c);
            if s.len() > 128 || !s.chars().all(ok) {
                return Err(
                    "session id must be at most 128 characters of letters, digits and .-_:".into(),
                );
            }
            Some(s.to_string())
        }
    };
    let project = match e.project_path.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(p) => {
            let b = p.as_bytes();
            let absolute = p.starts_with('/')
                || p.starts_with("\\\\")
                || (b.len() >= 3
                    && b[0].is_ascii_alphabetic()
                    && b[1] == b':'
                    && (b[2] == b'/' || b[2] == b'\\'));
            if p.chars().count() > 1024 || !printable(p) || !absolute {
                return Err(
                    "project path must be an absolute path without control characters".into(),
                );
            }
            crate::sources::normalize_project(p)
        }
    };
    let buckets = [
        e.input,
        e.output,
        e.reasoning,
        e.cache_read,
        e.cache_write_5m,
        e.cache_write_1h,
    ];
    if buckets.iter().any(|&t| t > MAX_TOKENS) {
        return Err("a token count is larger than 10 billion".into());
    }
    let cost = match e.cost_usd {
        None => None,
        Some(c) if c.is_finite() && (0.0..=100_000.0).contains(&c) => Some(c),
        Some(_) => return Err("cost must be between 0 and 100000 USD".into()),
    };
    let tokens = Tokens {
        input: e.input as i64,
        output: e.output as i64,
        reasoning: e.reasoning as i64,
        cache_read: e.cache_read as i64,
        cache_write_5m: e.cache_write_5m as i64,
        cache_write_1h: e.cache_write_1h as i64,
    };
    if tokens.is_zero() && cost.unwrap_or(0.0) == 0.0 {
        return Ok(None);
    }
    let source = source_id(plugin);
    let mut ev = UsageEvent::new(
        &source,
        format!("{source}:{}", e.id),
        &e.model,
        e.timestamp_ms,
    );
    ev.tokens = tokens;
    ev.cost_reported = cost;
    ev.provider = crate::sources::infer_provider(&e.model);
    ev.session_id = session;
    ev.project_path = project;
    Ok(Some(ev))
}

// ------------------------------------------------------------------------------- scan

/// Files of one plugin: matching its globs inside its approved folders, no symlinks.
pub fn plugin_files(folders: &[String], globs: &[String]) -> Vec<PathBuf> {
    let set = globset(globs);
    let mut out = Vec::new();
    for f in folders {
        let root = Path::new(f);
        if !root.is_dir() {
            continue;
        }
        for e in walkdir::WalkDir::new(root)
            .follow_links(false)
            .max_depth(MAX_DEPTH)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            if !e.file_type().is_file() {
                continue;
            }
            let p = e.into_path();
            let Ok(rel) = p.strip_prefix(root) else {
                continue;
            };
            if set.is_match(rel.to_string_lossy().replace('\\', "/")) && !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

fn state_of(c: &crate::model::FileCursor) -> Vec<u8> {
    c.state
        .as_str()
        .and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok())
        .unwrap_or_default()
}

/// What parsing one file produced.
struct FileOut {
    path: PathBuf,
    events: Vec<UsageEvent>,
    cursor: crate::model::FileCursor,
    skipped: SkipStats,
    full: bool,
}

/// Feed the new bytes of one file to the plugin.
fn parse_file(
    reg: &Registry,
    loaded: &Loaded,
    id: &str,
    path: &Path,
    prev: Option<&crate::model::FileCursor>,
    now: i64,
) -> Result<FileOut, String> {
    let resume = crate::util::resume_offset(path, prev);
    let mut state = match (resume, prev) {
        (Some(_), Some(p)) => state_of(p),
        _ => Vec::new(),
    };
    let start = resume.unwrap_or(0);
    let mut f = fs::File::open(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let end = f.metadata().map(|m| m.len()).unwrap_or(0);
    f.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
    let mut pos = start;
    let mut events = Vec::new();
    let mut skipped = SkipStats::default();
    let mut buf = Vec::new();
    while pos < end {
        let n = ((end - pos) as usize).min(CHUNK);
        buf.resize(n, 0);
        f.read_exact(&mut buf).map_err(|e| e.to_string())?;
        pos += n as u64;
        let r = reg
            .host
            .parse(loaded, &buf, &state)
            .map_err(|e: CallError| e.to_string())?;
        if r.state.len() > MAX_STATE {
            return Err("returned a state larger than 1 MiB".into());
        }
        if r.events.len() > MAX_EVENTS_PER_CALL {
            return Err("returned more than a million events for one chunk".into());
        }
        for e in &r.events {
            match validate(id, e, now) {
                Ok(Some(ev)) => events.push(ev),
                Ok(None) => skipped.zero_tokens += 1,
                Err(why) => return Err(format!("returned an invalid event: {why}")),
            }
        }
        state = r.state;
    }
    let (events, dups) = crate::merge::dedup_in_place(events);
    skipped.duplicate += dups;
    let st = base64::engine::general_purpose::STANDARD.encode(&state);
    Ok(FileOut {
        path: path.to_path_buf(),
        events,
        cursor: crate::util::text_cursor(path, pos, serde_json::Value::String(st)),
        skipped,
        full: resume.is_none(),
    })
}

/// Parser version recorded for a plugin's files: changes with the plugin, so an updated
/// plugin re-reads its files from the start.
fn version_of(sha: &str) -> u32 {
    u32::from_str_radix(sha.get(..7).unwrap_or("0"), 16).unwrap_or(0) | 1
}

/// Run every enabled plugin over its approved folders. `only`: limit to these files (file
/// watcher). Plugin failures disable the plugin and land in the returned diagnostics; only
/// database errors fail the call.
pub fn scan(
    db: &mut Db,
    reg: &mut Registry,
    data_dir: &Path,
    ctx: &ScanCtx,
    only: Option<&[PathBuf]>,
    now: i64,
) -> Result<Vec<SourceDiag>> {
    let states = load_states(db);
    let mut diags = Vec::new();
    for (id, m) in discover(data_dir) {
        let Some(st) = states.get(&id).filter(|s| s.enabled) else {
            continue;
        };
        if ctx.cancel.load(Ordering::Relaxed) {
            break;
        }
        let mut diag = SourceDiag {
            source: source_id(&id),
            ..Default::default()
        };
        match scan_one(db, reg, data_dir, ctx, only, now, &id, m, st, &mut diag) {
            Ok(()) => {}
            Err(PluginFail::Plugin(msg)) => {
                disable(db, &id, &msg)?;
                diag.errors.push((id.clone(), msg));
            }
            Err(PluginFail::Db(e)) => return Err(e),
        }
        diags.push(diag);
    }
    Ok(diags)
}

enum PluginFail {
    Plugin(String),
    Db(anyhow::Error),
}

impl From<anyhow::Error> for PluginFail {
    fn from(e: anyhow::Error) -> Self {
        PluginFail::Db(e)
    }
}

#[allow(clippy::too_many_arguments)]
fn scan_one(
    db: &mut Db,
    reg: &mut Registry,
    data_dir: &Path,
    ctx: &ScanCtx,
    only: Option<&[PathBuf]>,
    now: i64,
    id: &str,
    manifest: Result<Manifest, String>,
    st: &PluginState,
    diag: &mut SourceDiag,
) -> Result<(), PluginFail> {
    let manifest = manifest.map_err(PluginFail::Plugin)?;
    let wasm = fs::read(wasm_path(data_dir, id))
        .map_err(|_| PluginFail::Plugin("plugin.wasm is missing".into()))?;
    let sha = sha256_hex(&wasm);
    if sha != st.sha256 || sha != manifest.sha256 {
        return Err(PluginFail::Plugin(
            "plugin.wasm changed since it was enabled; check it and enable it again".into(),
        ));
    }
    let (loaded, info) = reg
        .load(&wasm)
        .map_err(|e| PluginFail::Plugin(format!("{e:#}")))?;
    if info.id != id {
        return Err(PluginFail::Plugin(format!(
            "describe() says its id is {:?}, but it is installed as {id:?}",
            info.id
        )));
    }
    let source = source_id(id);
    let version = version_of(&sha);
    let mut files = plugin_files(&st.folders, &info.globs);
    if let Some(only) = only {
        files.retain(|f| only.iter().any(|o| o == f));
    }
    let stored: HashMap<String, (Option<crate::model::FileCursor>, i64)> = db
        .all_source_files()?
        .into_iter()
        .filter(|r| r.source == source)
        .map(|r| (r.path, (r.cursor, r.parser_version)))
        .collect();
    let mut outs = Vec::new();
    for path in files {
        diag.files_seen += 1;
        let key = path.to_string_lossy().to_string();
        let prev = match stored.get(&key) {
            Some((Some(c), v)) if *v == version as i64 => Some(c.clone()),
            _ => None,
        };
        if let Some(c) = &prev {
            let (size, mtime) = crate::util::file_meta(&path).unwrap_or((0, 0));
            if size == c.size && mtime == c.mtime_ms {
                continue;
            }
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let out = parse_file(reg, &loaded, id, &path, prev.as_ref(), now)
            .map_err(|m| PluginFail::Plugin(format!("{m} (file {name})")))?;
        outs.push(out);
    }
    // All files parsed without a failure: store them together.
    let mut dirty = Dirty::default();
    let tx = db.transaction()?;
    for o in outs {
        let key = o.path.to_string_lossy().to_string();
        if o.full {
            Db::reset_file_counters(&tx, &key)?;
        }
        let file_id = Db::upsert_source_file(
            &tx,
            &key,
            &source,
            "",
            &o.cursor,
            version,
            None,
            o.events.len() as u64,
            o.skipped.total(),
        )?;
        let row = RowCtx {
            bucketer: ctx.bucketer,
            prices: ctx.prices,
            machine: "",
            file_id: Some(file_id),
        };
        dirty.merge(Db::upsert_events(&tx, &o.events, &row)?);
        diag.files_parsed += 1;
        diag.events += o.events.len() as u64;
        diag.skipped.merge(&o.skipped);
    }
    if !dirty.is_empty() {
        Db::rebuild_sessions(&tx, &dirty.sessions)?;
        Db::rebuild_rollups(&tx, &dirty.days)?;
    }
    tx.commit().map_err(anyhow::Error::from)?;
    Ok(())
}

/// Read a `.wasm` file the user picked (size-checked).
pub fn read_wasm(path: &Path) -> Result<Vec<u8>> {
    let md = fs::metadata(path).with_context(|| format!("cannot read {}", path.display()))?;
    if md.len() > MAX_WASM {
        bail!("the plugin is larger than 64 MiB");
    }
    Ok(fs::read(path)?)
}

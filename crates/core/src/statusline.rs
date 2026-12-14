//! Status-line helper support: reading the snapshots `myaistats-statusline` writes, and the
//! installer that points Claude Code / Antigravity CLI at the helper.
//!
//! The installer is the only code in MyAIStats that writes into another tool's folder. It runs
//! only on an explicit user action, shows a diff first, backs the file up byte for byte and
//! restores it exactly on uninstall.

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use ts_rs::TS;

use crate::db::Db;
use crate::env::Env;
use crate::model::LimitSnapshot;

/// Marker that identifies our command inside a tool's settings.
pub const HELPER_NAME: &str = "myaistats-statusline";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum HelperTool {
    Claude,
    Antigravity,
}

impl HelperTool {
    pub const ALL: [HelperTool; 2] = [HelperTool::Claude, HelperTool::Antigravity];

    /// Value of the helper's `--tool` argument and of snapshot/config file names.
    pub fn arg(self) -> &'static str {
        match self {
            HelperTool::Claude => "claude",
            HelperTool::Antigravity => "antigravity",
        }
    }

    /// Source id used for limit snapshots.
    pub fn source(self) -> &'static str {
        match self {
            HelperTool::Claude => "claude_code",
            HelperTool::Antigravity => "antigravity",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "claude" | "claude_code" => Some(HelperTool::Claude),
            "antigravity" => Some(HelperTool::Antigravity),
            _ => None,
        }
    }
}

// ------------------------------------------------------------------------------- helper config

/// What the helper reads on every run (`<data>/statusline/<tool>.json`). Written by the app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct HelperConfig {
    /// The status-line command that was configured before ours; it is run with the same stdin
    /// and its output printed.
    pub previous: Option<String>,
    /// Show a warning prefix when the session cost passes this (USD); 0 disables.
    pub warn_cost_usd: f64,
    /// Show a warning prefix when the prompt fills this share of the context window (percent).
    pub context_warn_pct: f64,
    pub warnings: bool,
}

impl Default for HelperConfig {
    fn default() -> Self {
        Self {
            previous: None,
            warn_cost_usd: 5.0,
            context_warn_pct: 60.0,
            warnings: true,
        }
    }
}

pub fn statusline_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("statusline")
}

pub fn config_path(data_dir: &Path, tool: HelperTool) -> PathBuf {
    statusline_dir(data_dir).join(format!("{}.json", tool.arg()))
}

/// Sessions the context detector flagged (`{"<session id>": {"pct": 72, "advice": "/compact"}}`).
pub fn flags_path(data_dir: &Path) -> PathBuf {
    statusline_dir(data_dir).join("flags.json")
}

pub fn snapshots_path(data_dir: &Path, tool: HelperTool) -> PathBuf {
    data_dir
        .join("snapshots")
        .join(format!("{}.jsonl", tool.arg()))
}

pub fn load_config(data_dir: &Path, tool: HelperTool) -> HelperConfig {
    fs::read_to_string(config_path(data_dir, tool))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save_config(data_dir: &Path, tool: HelperTool, c: &HelperConfig) -> Result<()> {
    let p = config_path(data_dir, tool);
    fs::create_dir_all(p.parent().unwrap())?;
    write_atomic(&p, serde_json::to_string_pretty(c)?.as_bytes())
}

/// Update only the warning thresholds of existing helper configs (Settings changed).
pub fn update_thresholds(
    data_dir: &Path,
    warn_cost_usd: f64,
    context_warn_pct: f64,
    warnings: bool,
) {
    for tool in HelperTool::ALL {
        if !config_path(data_dir, tool).exists() {
            continue;
        }
        let mut c = load_config(data_dir, tool);
        c.warn_cost_usd = warn_cost_usd;
        c.context_warn_pct = context_warn_pct;
        c.warnings = warnings;
        let _ = save_config(data_dir, tool, &c);
    }
}

// ------------------------------------------------------------------------------- snapshot ingest

const OFFSET_KEY: &str = "statusline.offset.";

/// Read lines the helper appended since the last call and store their limit windows.
/// Returns the number of snapshots stored.
pub fn ingest(db: &mut Db, data_dir: &Path) -> Result<usize> {
    let mut stored = 0;
    for tool in HelperTool::ALL {
        let path = snapshots_path(data_dir, tool);
        let Ok(mut f) = fs::File::open(&path) else {
            continue;
        };
        let len = f.metadata()?.len();
        let key = format!("{OFFSET_KEY}{}", tool.arg());
        let mut offset: u64 = db
            .get_setting(&key)?
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        if offset > len {
            offset = 0; // rotated or truncated
        }
        if offset == len {
            continue;
        }
        f.seek(SeekFrom::Start(offset))?;
        let mut buf = Vec::new();
        f.take(len - offset).read_to_end(&mut buf)?;
        // Only complete lines; a partial last line is read next time.
        let complete = buf.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        let mut limits = Vec::new();
        for line in buf[..complete].split(|&b| b == b'\n') {
            let Ok(v) = serde_json::from_slice::<Value>(line) else {
                continue;
            };
            limits.extend(match tool {
                HelperTool::Claude => parse_claude_record(&v),
                HelperTool::Antigravity => parse_antigravity_record(&v),
            });
        }
        let tx = db.transaction()?;
        Db::insert_limits(&tx, &limits)?;
        tx.commit()?;
        stored += limits.len();
        db.set_setting(&key, &(offset + complete as u64).to_string())?;
    }
    Ok(stored)
}

fn num(v: Option<&Value>) -> Option<f64> {
    v.and_then(|x| {
        x.as_f64()
            .or_else(|| x.as_str().and_then(|s| s.trim().parse().ok()))
    })
    .filter(|x| x.is_finite())
}

/// Seconds or milliseconds since the epoch, or an RFC 3339 string → UTC ms.
fn time_ms(v: Option<&Value>) -> Option<i64> {
    let v = v?;
    if let Some(s) = v.as_str() {
        if let Some(t) = crate::util::parse_ts(s) {
            return Some(t);
        }
    }
    let n = num(Some(v))?;
    Some(if n > 1e12 {
        n as i64
    } else {
        (n * 1000.0) as i64
    })
}

/// One helper line for Claude Code: `rate_limits.five_hour` / `seven_day`
/// `{used_percentage, resets_at}` (documented status-line input).
pub fn parse_claude_record(v: &Value) -> Vec<LimitSnapshot> {
    let Some(ts) = num(v.get("ts")).map(|t| t as i64) else {
        return Vec::new();
    };
    let Some(rl) = v.get("rate_limits") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (key, window, minutes) in [("five_hour", "5h", 300), ("seven_day", "weekly", 10_080)] {
        let Some(w) = rl.get(key) else { continue };
        let used = num(w.get("used_percentage")).or_else(|| num(w.get("utilization")));
        if used.is_none() {
            continue;
        }
        out.push(LimitSnapshot {
            tool: "claude_code".into(),
            window: window.into(),
            used_percent: used.map(|u| u.clamp(0.0, 100.0)),
            window_minutes: Some(minutes),
            resets_at: time_ms(w.get("resets_at")),
            observed_at: ts,
            is_estimate: false,
            origin: "claude_statusline".into(),
            plan: None,
        });
    }
    out
}

/// One helper line for Antigravity CLI: `quota` = bucket id → `{remaining_fraction |
/// remaining_amount, reset_time, reset_in_seconds, disabled?}`.
pub fn parse_antigravity_record(v: &Value) -> Vec<LimitSnapshot> {
    let Some(ts) = num(v.get("ts")).map(|t| t as i64) else {
        return Vec::new();
    };
    let Some(quota) = v.get("quota").and_then(Value::as_object) else {
        return Vec::new();
    };
    let plan = v
        .get("plan_tier")
        .and_then(Value::as_str)
        .map(str::to_string);
    let mut out = Vec::new();
    for (bucket, q) in quota {
        if q.get("disabled").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let used = num(q.get("remaining_fraction")).map(|f| ((1.0 - f) * 100.0).clamp(0.0, 100.0));
        let resets_at = time_ms(q.get("reset_time"))
            .or_else(|| num(q.get("reset_in_seconds")).map(|s| ts + (s * 1000.0) as i64));
        if used.is_none() && resets_at.is_none() {
            continue;
        }
        let minutes = if bucket.contains("weekly") {
            Some(10_080)
        } else if bucket.contains("daily") {
            Some(1_440)
        } else {
            None
        };
        out.push(LimitSnapshot {
            tool: "antigravity".into(),
            window: bucket.clone(),
            used_percent: used,
            window_minutes: minutes,
            resets_at,
            observed_at: ts,
            is_estimate: false,
            origin: "antigravity_statusline".into(),
            plan: plan.clone(),
        });
    }
    out
}

// ------------------------------------------------------------------------------- installer

/// Settings files the helper can be installed into.
pub fn targets(env: &Env, tool: HelperTool) -> Vec<PathBuf> {
    match tool {
        HelperTool::Claude => {
            let mut v = vec![env.home.join(".claude").join("settings.json")];
            if let Some(dirs) = env.var("CLAUDE_CONFIG_DIR") {
                let sep = if cfg!(windows) { ';' } else { ':' };
                for d in dirs
                    .split([sep, ','])
                    .map(str::trim)
                    .filter(|d| !d.is_empty())
                {
                    let p = crate::env::expand_tilde(env, d).join("settings.json");
                    if !v.contains(&p) {
                        v.push(p);
                    }
                }
            }
            v
        }
        HelperTool::Antigravity => vec![env
            .home
            .join(".gemini")
            .join("antigravity-cli")
            .join("settings.json")],
    }
}

/// The command written into the tool's settings. Forward slashes work in both cmd and the bash
/// Claude Code uses on Windows.
pub fn helper_command(helper_exe: &Path, tool: HelperTool, data_dir: &Path) -> String {
    let q = |p: &Path| format!("\"{}\"", p.to_string_lossy().replace('\\', "/"));
    format!(
        "{} --tool {} --data {}",
        q(helper_exe),
        tool.arg(),
        q(data_dir)
    )
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct InstallPlan {
    pub tool: HelperTool,
    pub path: String,
    pub exists: bool,
    pub before: String,
    pub after: String,
    /// Line diff, each line prefixed with `+ `, `- ` or `  `.
    pub diff: Vec<String>,
    /// Status-line command that will be chained.
    pub previous_command: Option<String>,
    pub already_installed: bool,
}

fn command_of(root: &Value) -> Option<String> {
    root.get("statusLine")
        .and_then(|s| s.get("command"))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn is_ours(cmd: &str) -> bool {
    cmd.contains(HELPER_NAME)
}

fn render(v: &Value, crlf: bool, trailing_newline: bool) -> Result<String> {
    let mut s = serde_json::to_string_pretty(v)?;
    if trailing_newline {
        s.push('\n');
    }
    if crlf {
        s = s.replace('\n', "\r\n");
    }
    Ok(s)
}

/// What installing would change. Nothing is written.
pub fn plan(path: &Path, tool: HelperTool, command: &str) -> Result<InstallPlan> {
    let (exists, before) = match fs::read(path) {
        Ok(bytes) => (
            true,
            String::from_utf8(bytes).map_err(|_| anyhow!("{} is not UTF-8", path.display()))?,
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (false, String::new()),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    let mut root: Value = if before.trim().is_empty() {
        Value::Object(Map::new())
    } else {
        serde_json::from_str(&before)
            .with_context(|| format!("{} is not valid JSON; fix it first", path.display()))?
    };
    let obj = root
        .as_object_mut()
        .ok_or_else(|| anyhow!("{} is not a JSON object", path.display()))?;
    let previous = command_of(&Value::Object(obj.clone()));
    let already = previous.as_deref().is_some_and(is_ours);
    let mut line = Map::new();
    line.insert("type".into(), "command".into());
    line.insert("command".into(), command.into());
    if tool == HelperTool::Claude {
        // Keeps snapshots coming while a session is idle.
        line.insert("refreshInterval".into(), 60.into());
    }
    // Keep fields the user set on the status line (padding, …) that we do not manage.
    if let Some(Value::Object(old)) = obj.get("statusLine") {
        for (k, v) in old {
            if !line.contains_key(k) {
                line.insert(k.clone(), v.clone());
            }
        }
    }
    obj.insert("statusLine".into(), Value::Object(line));
    let crlf = before.contains("\r\n");
    let after = render(&root, crlf, before.is_empty() || before.ends_with('\n'))?;
    Ok(InstallPlan {
        tool,
        path: path.to_string_lossy().into(),
        exists,
        diff: line_diff(&before, &after),
        before,
        after,
        previous_command: if already { None } else { previous },
        already_installed: already,
    })
}

/// Backup record: the exact original bytes and what we wrote.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Backup {
    path: String,
    existed: bool,
    original: String,
    installed: String,
    previous_command: Option<String>,
}

fn backup_path(data_dir: &Path, tool: HelperTool, target: &Path) -> PathBuf {
    let h = Sha256::digest(target.to_string_lossy().as_bytes());
    let tag: String = h.iter().take(6).map(|b| format!("{b:02x}")).collect();
    statusline_dir(data_dir)
        .join("backups")
        .join(format!("{}-{tag}.json", tool.arg()))
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().ok_or_else(|| anyhow!("no parent folder"))?;
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(
        ".{}.myaistats-tmp",
        path.file_name().unwrap_or_default().to_string_lossy()
    ));
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Apply a plan made by [`plan`]. Fails if the file changed since the plan was made.
pub fn install(data_dir: &Path, p: &InstallPlan, cfg: &HelperConfig) -> Result<()> {
    let path = PathBuf::from(&p.path);
    let now = match fs::read(&path) {
        Ok(b) => String::from_utf8(b).unwrap_or_default(),
        Err(_) => String::new(),
    };
    if now != p.before || path.exists() != p.exists {
        bail!(
            "{} changed since the preview; review the diff again",
            p.path
        );
    }
    let bpath = backup_path(data_dir, p.tool, &path);
    // Reinstalling keeps the first backup (the file as it was before MyAIStats).
    let prev = if p.already_installed && bpath.exists() {
        let mut b: Backup = serde_json::from_str(&fs::read_to_string(&bpath)?)?;
        b.installed = p.after.clone();
        fs::write(&bpath, serde_json::to_string_pretty(&b)?)?;
        b.previous_command
    } else {
        let b = Backup {
            path: p.path.clone(),
            existed: p.exists,
            original: p.before.clone(),
            installed: p.after.clone(),
            previous_command: p.previous_command.clone(),
        };
        fs::create_dir_all(bpath.parent().unwrap())?;
        fs::write(&bpath, serde_json::to_string_pretty(&b)?)?;
        p.previous_command.clone()
    };
    save_config(
        data_dir,
        p.tool,
        &HelperConfig {
            previous: prev,
            ..cfg.clone()
        },
    )?;
    write_atomic(&path, p.after.as_bytes())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum UninstallOutcome {
    /// The file is byte for byte what it was before installing (or removed if it did not exist).
    Restored,
    /// The file was edited after installing; only the `statusLine` entry was put back.
    Merged,
    NotInstalled,
}

/// Undo [`install`] for one settings file.
pub fn uninstall(data_dir: &Path, tool: HelperTool, path: &Path) -> Result<UninstallOutcome> {
    let bpath = backup_path(data_dir, tool, path);
    let Ok(text) = fs::read_to_string(&bpath) else {
        return Ok(UninstallOutcome::NotInstalled);
    };
    let b: Backup = serde_json::from_str(&text)?;
    let current = fs::read(path)
        .ok()
        .map(|x| String::from_utf8_lossy(&x).into_owned());
    let outcome = if current.as_deref() == Some(b.installed.as_str()) || current.is_none() {
        if b.existed {
            write_atomic(path, b.original.as_bytes())?;
        } else if path.exists() {
            fs::remove_file(path)?;
        }
        UninstallOutcome::Restored
    } else {
        // Keep the user's later edits; swap only our status line back.
        let cur = current.unwrap_or_default();
        let mut root: Value =
            serde_json::from_str(&cur).context("settings file is not valid JSON")?;
        let orig: Value = if b.original.trim().is_empty() {
            Value::Object(Map::new())
        } else {
            serde_json::from_str(&b.original).unwrap_or(Value::Object(Map::new()))
        };
        if let Some(obj) = root.as_object_mut() {
            match orig.get("statusLine") {
                Some(old) => {
                    obj.insert("statusLine".into(), old.clone());
                }
                None => {
                    obj.remove("statusLine");
                }
            }
        }
        let crlf = cur.contains("\r\n");
        write_atomic(path, render(&root, crlf, cur.ends_with('\n'))?.as_bytes())?;
        UninstallOutcome::Merged
    };
    fs::remove_file(&bpath)?;
    // The helper config goes once no settings file uses the helper any more.
    if !fs::read_dir(bpath.parent().unwrap())
        .map(|d| {
            d.flatten()
                .any(|e| e.file_name().to_string_lossy().starts_with(tool.arg()))
        })
        .unwrap_or(false)
    {
        let _ = fs::remove_file(config_path(data_dir, tool));
    }
    Ok(outcome)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HelperStatus {
    pub tool: HelperTool,
    pub path: String,
    pub exists: bool,
    pub installed: bool,
    /// Command currently configured in the file.
    pub command: Option<String>,
    pub previous_command: Option<String>,
    /// UTC ms of the newest snapshot line, if any.
    pub last_snapshot: Option<i64>,
}

pub fn status(env: &Env, data_dir: &Path) -> Vec<HelperStatus> {
    let mut out = Vec::new();
    for tool in HelperTool::ALL {
        let last = fs::metadata(snapshots_path(data_dir, tool))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64);
        for path in targets(env, tool) {
            let text = fs::read_to_string(&path).ok();
            let cmd = text
                .as_deref()
                .and_then(|t| serde_json::from_str::<Value>(t).ok())
                .and_then(|v| command_of(&v));
            out.push(HelperStatus {
                tool,
                path: path.to_string_lossy().into(),
                exists: text.is_some(),
                installed: cmd.as_deref().is_some_and(is_ours),
                command: cmd,
                previous_command: load_config(data_dir, tool).previous,
                last_snapshot: last,
            });
        }
    }
    out
}

// ------------------------------------------------------------------------------- line diff

/// Minimal line diff (LCS); settings files are small.
pub fn line_diff(a: &str, b: &str) -> Vec<String> {
    let a: Vec<&str> = a.lines().collect();
    let b: Vec<&str> = b.lines().collect();
    let (n, m) = (a.len(), b.len());
    let mut lcs = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if a[i] == b[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] {
            out.push(format!("  {}", a[i]));
            i += 1;
            j += 1;
        } else if j < m && (i == n || lcs[i][j + 1] >= lcs[i + 1][j]) {
            out.push(format!("+ {}", b[j]));
            j += 1;
        } else {
            out.push(format!("- {}", a[i]));
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::Os;

    const ORIGINAL: &str = "{\r\n  \"model\": \"opus\",\r\n  \"statusLine\": {\r\n    \"type\": \"command\",\r\n    \"command\": \"~/bin/my-line.sh\",\r\n    \"padding\": 1\r\n  },\r\n  \"zeta\": [1, 2]\r\n}\r\n";

    #[test]
    fn install_then_uninstall_restores_bytes() {
        let d = tempfile::tempdir().unwrap();
        let data = d.path().join("data");
        let target = d.path().join("home/.claude/settings.json");
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, ORIGINAL).unwrap();
        let cmd = helper_command(
            Path::new("/opt/myaistats/myaistats-statusline"),
            HelperTool::Claude,
            &data,
        );
        let p = plan(&target, HelperTool::Claude, &cmd).unwrap();
        assert_eq!(p.previous_command.as_deref(), Some("~/bin/my-line.sh"));
        assert!(p
            .diff
            .iter()
            .any(|l| l.starts_with("+ ") && l.contains(HELPER_NAME)));
        assert!(p.after.contains("\r\n"), "line endings kept");
        // Key order kept: `model` stays first, `zeta` last.
        assert!(p.after.find("\"model\"").unwrap() < p.after.find("\"zeta\"").unwrap());
        install(&data, &p, &HelperConfig::default()).unwrap();
        let installed = fs::read_to_string(&target).unwrap();
        assert!(installed.contains(HELPER_NAME) && installed.contains("\"padding\": 1"));
        assert_eq!(
            load_config(&data, HelperTool::Claude).previous.as_deref(),
            Some("~/bin/my-line.sh")
        );
        // Reinstall keeps the original backup.
        let p2 = plan(&target, HelperTool::Claude, &cmd).unwrap();
        assert!(p2.already_installed);
        install(&data, &p2, &HelperConfig::default()).unwrap();
        assert_eq!(
            uninstall(&data, HelperTool::Claude, &target).unwrap(),
            UninstallOutcome::Restored
        );
        assert_eq!(fs::read(&target).unwrap(), ORIGINAL.as_bytes());
        assert!(!config_path(&data, HelperTool::Claude).exists());
        assert_eq!(
            uninstall(&data, HelperTool::Claude, &target).unwrap(),
            UninstallOutcome::NotInstalled
        );
    }

    #[test]
    fn missing_file_is_created_and_removed() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join(".gemini/antigravity-cli/settings.json");
        let p = plan(
            &target,
            HelperTool::Antigravity,
            "helper --tool antigravity",
        )
        .unwrap();
        assert!(!p.exists && p.previous_command.is_none());
        assert!(!p.after.contains("refreshInterval"));
        install(d.path(), &p, &HelperConfig::default()).unwrap();
        assert!(target.exists());
        assert_eq!(
            uninstall(d.path(), HelperTool::Antigravity, &target).unwrap(),
            UninstallOutcome::Restored
        );
        assert!(!target.exists());
    }

    #[test]
    fn later_edits_survive_uninstall() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("settings.json");
        fs::write(&target, "{\n  \"a\": 1\n}\n").unwrap();
        let p = plan(&target, HelperTool::Claude, "x myaistats-statusline").unwrap();
        install(d.path(), &p, &HelperConfig::default()).unwrap();
        let edited = fs::read_to_string(&target)
            .unwrap()
            .replace("\"a\": 1", "\"a\": 2");
        fs::write(&target, &edited).unwrap();
        assert_eq!(
            uninstall(d.path(), HelperTool::Claude, &target).unwrap(),
            UninstallOutcome::Merged
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), "{\n  \"a\": 2\n}\n");
    }

    #[test]
    fn stale_plan_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("settings.json");
        fs::write(&target, "{}\n").unwrap();
        let p = plan(&target, HelperTool::Claude, "myaistats-statusline").unwrap();
        fs::write(&target, "{\"b\": true}\n").unwrap();
        assert!(install(d.path(), &p, &HelperConfig::default()).is_err());
        assert!(plan(&d.path().join("bad.json"), HelperTool::Claude, "x").is_ok());
        fs::write(d.path().join("bad.json"), "{ nope").unwrap();
        assert!(plan(&d.path().join("bad.json"), HelperTool::Claude, "x").is_err());
    }

    #[test]
    fn claude_config_dirs_are_targets() {
        let mut env = Env::with_home("/home/demo", Os::Linux);
        env.vars
            .insert("CLAUDE_CONFIG_DIR".into(), "/home/demo/.claude-work".into());
        let t = targets(&env, HelperTool::Claude);
        assert_eq!(t.len(), 2);
        assert!(t[1].ends_with(".claude-work/settings.json"));
    }

    #[test]
    fn snapshot_lines_become_limits() {
        let c = serde_json::json!({"ts": 1_765_000_000_000i64, "session_id": "s1",
            "rate_limits": {"five_hour": {"used_percentage": 62.5, "resets_at": 1_765_010_000},
                            "seven_day": {"used_percentage": 21}}});
        let l = parse_claude_record(&c);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].window, "5h");
        assert_eq!(l[0].resets_at, Some(1_765_010_000_000));
        assert_eq!(l[1].used_percent, Some(21.0));
        let a = serde_json::json!({"ts": 1_000_000i64, "plan_tier": "pro", "quota": {
            "gemini-weekly": {"remaining_fraction": 0.25, "reset_in_seconds": 60},
            "other": {"disabled": true, "remaining_fraction": 0.5}}});
        let l = parse_antigravity_record(&a);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].used_percent, Some(75.0));
        assert_eq!(l[0].resets_at, Some(1_060_000));
        assert_eq!(l[0].window_minutes, Some(10_080));
    }

    #[test]
    fn ingest_reads_only_new_complete_lines() {
        let d = tempfile::tempdir().unwrap();
        let mut db = Db::open_in_memory().unwrap();
        let p = snapshots_path(d.path(), HelperTool::Claude);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        let line = |ts: i64, u: f64| {
            format!(
                "{{\"ts\":{ts},\"rate_limits\":{{\"five_hour\":{{\"used_percentage\":{u}}}}}}}\n"
            )
        };
        fs::write(&p, line(1000, 10.0) + "{\"ts\":2000,\"rate").unwrap();
        assert_eq!(ingest(&mut db, d.path()).unwrap(), 1);
        let mut f = fs::OpenOptions::new().append(true).open(&p).unwrap();
        use std::io::Write;
        write!(
            f,
            "_limits\":{{\"five_hour\":{{\"used_percentage\":20}}}}}}\n{}",
            line(3000, 30.0)
        )
        .unwrap();
        assert_eq!(ingest(&mut db, d.path()).unwrap(), 2);
        assert_eq!(ingest(&mut db, d.path()).unwrap(), 0);
        let n: i64 = db
            .conn
            .query_row("SELECT count(*) FROM limit_snapshot", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 3);
    }
}

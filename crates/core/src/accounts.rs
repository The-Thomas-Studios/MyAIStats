//! Accounts (16): which login each session ran under, so totals, filters and limits can be split
//! by account. See docs/accounts.md.
//!
//! The tools' logs do not name the account. What they do tell is the config folder a log lives
//! in, and each folder has a login file that names the signed-in account (Claude Code's
//! `.claude.json`, Codex's `auth.json`, Gemini CLI's `google_accounts.json`). Every scan reads
//! those files (read-only; only the account id, email, organisation and plan are kept, never a
//! token) and records when a folder's login changed. A local session belongs to the login its
//! folder had when the session started; sessions from before the first login seen count for
//! that first login. Limit observations get the account of the tool's main folder at the time.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::env::Env;
use crate::query::CostMode;

/// Tools whose login can be read.
pub const WITH_LOGIN: [&str; 3] = ["claude_code", "codex", "gemini"];

/// Who is signed in, as read from a login file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// Stable id: a hash of the account id or email (the raw id is not stored).
    pub key: String,
    pub email: Option<String>,
    pub org: Option<String>,
    pub plan: Option<String>,
}

/// A login found in one config folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Login {
    pub source: &'static str,
    /// The config folder; the tool's logs live below it.
    pub root: String,
    pub identity: Identity,
    /// When the login file last changed (ms).
    pub changed_at: i64,
    /// The folder whose login the tool's limits belong to.
    pub main: bool,
}

fn key_of(source: &str, id: &str) -> String {
    let h = crate::util::hash_hex(format!("{source}\0{}", id.to_lowercase()).as_bytes());
    h[..16].to_string()
}

fn text(v: &Value, ptr: &str) -> Option<String> {
    v.pointer(ptr)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Claude Code's `.claude.json`: `oauthAccount` (account uuid, email, organisation).
pub fn claude_identity(json: &str) -> Option<Identity> {
    let v: Value = serde_json::from_str(json).ok()?;
    let email = text(&v, "/oauthAccount/emailAddress");
    let id = text(&v, "/oauthAccount/accountUuid").or_else(|| email.clone())?;
    Some(Identity {
        key: key_of("claude_code", &id),
        email,
        org: text(&v, "/oauthAccount/organizationName"),
        plan: None,
    })
}

/// Codex's `auth.json`: the ChatGPT login (email and plan from the id token's claims, read
/// without the signature), or an API key (counted as one account, the key itself is ignored).
pub fn codex_identity(json: &str) -> Option<Identity> {
    let v: Value = serde_json::from_str(json).ok()?;
    if let Some(id_token) = text(&v, "/tokens/id_token") {
        let claims = crate::net::jwt_claims(&id_token).unwrap_or(Value::Null);
        let email = text(&claims, "/email");
        let auth = claims.get("https://api.openai.com/auth").cloned();
        let plan = auth.as_ref().and_then(|a| text(a, "/chatgpt_plan_type"));
        let id = email
            .clone()
            .or_else(|| text(&v, "/tokens/account_id"))
            .or_else(|| auth.as_ref().and_then(|a| text(a, "/chatgpt_account_id")))?;
        return Some(Identity {
            key: key_of("codex", &id),
            email,
            org: None,
            plan,
        });
    }
    if text(&v, "/OPENAI_API_KEY").is_some() {
        return Some(Identity {
            key: key_of("codex", "api-key"),
            email: None,
            org: None,
            plan: Some("api".into()),
        });
    }
    None
}

/// Gemini CLI's `google_accounts.json`: the active Google account.
pub fn gemini_identity(json: &str) -> Option<Identity> {
    let v: Value = serde_json::from_str(json).ok()?;
    let email = text(&v, "/active")?;
    Some(Identity {
        key: key_of("gemini", &email),
        email: Some(email),
        org: None,
        plan: None,
    })
}

/// Login files larger than this are not read (Claude Code's `.claude.json` grows with the
/// project list; a few MB is normal).
const MAX_LOGIN_FILE: u64 = 32 * 1024 * 1024;

fn read_login(path: &Path) -> Option<(String, i64)> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_LOGIN_FILE {
        return None;
    }
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    Some((std::fs::read_to_string(path).ok()?, mtime))
}

fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// The logins of this machine's tools, read-only.
pub fn detect(env: &Env) -> Vec<Login> {
    let mut out = Vec::new();
    // Claude Code: every config folder; the default folders share `~/.claude.json`.
    let defaults = [env.xdg_config().join("claude"), env.home.join(".claude")];
    let mut main_set = false;
    for root in crate::sources::claude_code::config_dirs(env) {
        if !root.is_dir() {
            continue;
        }
        // Both default folders share `~/.claude.json`: each gets its own timeline.
        let is_default = defaults.contains(&root);
        let mut files: Vec<PathBuf> = vec![root.join(".claude.json"), root.join(".config.json")];
        if is_default {
            files.insert(0, env.home.join(".claude.json"));
        }
        if let Some((id, at)) = files
            .iter()
            .filter_map(|f| read_login(f))
            .find_map(|(t, at)| claude_identity(&t).map(|i| (i, at)))
        {
            out.push(Login {
                source: "claude_code",
                root: path_str(&root),
                identity: id,
                changed_at: at,
                main: !main_set,
            });
            main_set = true;
        }
    }
    let codex = crate::sources::codex::codex_home(env);
    if let Some((t, at)) = read_login(&codex.join("auth.json")) {
        if let Some(id) = codex_identity(&t) {
            out.push(Login {
                source: "codex",
                root: path_str(&codex),
                identity: id,
                changed_at: at,
                main: true,
            });
        }
    }
    let gemini = crate::sources::gemini::gemini_home(env);
    if let Some((t, at)) = read_login(&gemini.join("google_accounts.json")) {
        if let Some(id) = gemini_identity(&t) {
            out.push(Login {
                source: "gemini",
                root: path_str(&gemini),
                identity: id,
                changed_at: at,
                main: true,
            });
        }
    }
    out
}

// --------------------------------------------------------------------------------- storing

/// Store the logins seen now: new accounts, and a new timeline entry for every folder whose
/// login changed. The first login of a folder covers everything before it (`since` 0). Then
/// assign sessions and limit observations. Returns whether a timeline changed.
pub fn sync(tx: &Transaction, logins: &[Login], now: i64) -> Result<bool> {
    let mut changed = false;
    for l in logins {
        let id = upsert(tx, l.source, &l.identity, now)?;
        let last: Option<i64> = tx
            .query_row(
                "SELECT account_id FROM account_login WHERE source = ?1 AND root = ?2
                 ORDER BY since DESC LIMIT 1",
                params![l.source, l.root],
                |r| r.get(0),
            )
            .optional()?;
        if last != Some(id) {
            let since = if last.is_none() {
                0
            } else {
                l.changed_at.min(now)
            };
            tx.execute(
                "INSERT OR REPLACE INTO account_login(source, root, since, account_id) VALUES(?1,?2,?3,?4)",
                params![l.source, l.root, since, id],
            )?;
            changed = true;
        }
        if l.main {
            tx.execute(
                "UPDATE account_login SET main = (root = ?2) WHERE source = ?1",
                params![l.source, l.root],
            )?;
        }
    }
    if changed {
        // A new entry can move later observations to another account.
        tx.execute("UPDATE limit_snapshot SET account_id = NULL", [])?;
    }
    assign_sessions(tx, changed)?;
    assign_limits(tx)?;
    Ok(changed)
}

fn upsert(tx: &Transaction, source: &str, i: &Identity, now: i64) -> Result<i64> {
    tx.execute(
        "INSERT INTO account(source, key, email, org, plan, first_seen, last_seen)
         VALUES(?1,?2,?3,?4,?5,?6,?6)
         ON CONFLICT(source, key) DO UPDATE SET
           email = COALESCE(excluded.email, email), org = COALESCE(excluded.org, org),
           plan = COALESCE(excluded.plan, plan), last_seen = excluded.last_seen",
        params![source, i.key, i.email, i.org, i.plan, now],
    )?;
    Ok(tx.query_row(
        "SELECT id FROM account WHERE source = ?1 AND key = ?2",
        params![source, i.key],
        |r| r.get(0),
    )?)
}

/// `path` is `root` or below it (either slash).
fn under(path: &str, root: &str) -> bool {
    let p = path.replace('\\', "/");
    let r = root.replace('\\', "/");
    let r = r.trim_end_matches('/');
    !r.is_empty() && p.starts_with(r) && (p.len() == r.len() || p.as_bytes()[r.len()] == b'/')
}

/// The account of a folder's timeline at `ts`: the last login seen at or before it, or the
/// first one for anything older.
fn at(timeline: &[(i64, i64)], ts: i64) -> Option<i64> {
    timeline
        .iter()
        .rev()
        .find(|(since, _)| *since <= ts)
        .or(timeline.first())
        .map(|(_, a)| *a)
}

/// Timelines per (source, root), oldest first.
/// The logins of one config folder: (since, account id), oldest first.
struct Timeline {
    source: String,
    root: String,
    main: bool,
    entries: Vec<(i64, i64)>,
}

fn timelines(conn: &Connection) -> Result<Vec<Timeline>> {
    let mut st = conn.prepare(
        "SELECT source, root, since, account_id, main FROM account_login ORDER BY source, root, since",
    )?;
    let mut out: Vec<Timeline> = Vec::new();
    let rows = st.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, bool>(4)?,
        ))
    })?;
    for r in rows {
        let (src, root, since, acc, main) = r?;
        match out.last_mut() {
            Some(t) if t.source == src && t.root == root => {
                t.main |= main;
                t.entries.push((since, acc));
            }
            _ => out.push(Timeline {
                source: src,
                root,
                main,
                entries: vec![(since, acc)],
            }),
        }
    }
    Ok(out)
}

/// Give local sessions the account of their folder at their start. Without `all`, only
/// sessions that have none yet.
pub fn assign_sessions(tx: &Transaction, all: bool) -> Result<usize> {
    let tl = timelines(tx)?;
    if tl.is_empty() {
        return Ok(0);
    }
    if all {
        tx.execute("DELETE FROM session_account", [])?;
    }
    let mut n = 0;
    let mut ins = tx.prepare_cached(
        "INSERT OR REPLACE INTO session_account(source, session_id, account_id) VALUES(?1,?2,?3)",
    )?;
    let sources: Vec<&str> = {
        let mut v: Vec<&str> = tl.iter().map(|t| t.source.as_str()).collect();
        v.dedup();
        v
    };
    for src in sources {
        let mut st = tx.prepare(
            "SELECT s.session_id, s.start_ts,
                    (SELECT f.path FROM usage_event e JOIN source_file f ON f.id = e.file_id
                     WHERE e.source = s.source AND e.session_id = s.session_id LIMIT 1)
             FROM session s
             WHERE s.source = ?1 AND s.machine = ''
               AND NOT EXISTS (SELECT 1 FROM session_account sa
                               WHERE sa.source = s.source AND sa.session_id = s.session_id)",
        )?;
        let rows: Vec<(String, i64, Option<String>)> = st
            .query_map([src], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (sid, start, path) in rows {
            let Some(path) = path else { continue };
            // The deepest folder that holds the file.
            let Some(t) = tl
                .iter()
                .filter(|t| t.source == src && under(&path, &t.root))
                .max_by_key(|t| t.root.len())
            else {
                continue;
            };
            if let Some(acc) = at(&t.entries, start) {
                ins.execute(params![src, sid, acc])?;
                n += 1;
            }
        }
    }
    Ok(n)
}

/// Give limit observations without an account the account of the tool's main folder at the
/// time they were made.
pub fn assign_limits(tx: &Transaction) -> Result<usize> {
    let mut n = 0;
    for Timeline {
        source: src,
        main,
        entries: timeline,
        ..
    } in timelines(tx)?
    {
        if !main {
            continue;
        }
        for (i, (since, acc)) in timeline.iter().enumerate() {
            let from = if i == 0 { i64::MIN } else { *since };
            let to = timeline.get(i + 1).map(|t| t.0).unwrap_or(i64::MAX);
            n += tx.execute(
                "UPDATE limit_snapshot SET account_id = ?1
                 WHERE tool = ?2 AND account_id IS NULL AND observed_at >= ?3 AND observed_at < ?4",
                params![acc, src, from, to],
            )?;
        }
    }
    Ok(n)
}

// --------------------------------------------------------------------------------- reading

/// One account, with what it was used for.
#[derive(Debug, Clone, Serialize, Deserialize, TS, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Account {
    pub id: i64,
    pub source: String,
    /// The name given by the user, else the email, else the organisation.
    pub label: Option<String>,
    pub name: Option<String>,
    pub email: Option<String>,
    pub org: Option<String>,
    pub plan: Option<String>,
    /// Signed in now in the tool's main folder.
    pub current: bool,
    pub sessions: i64,
    pub cost: f64,
    pub tokens: i64,
    pub first_ts: Option<i64>,
    pub last_ts: Option<i64>,
    /// Config folders this account was seen in.
    pub folders: Vec<String>,
}

/// Every account, by tool and first use.
pub fn list(conn: &Connection, mode: CostMode) -> Result<Vec<Account>> {
    let col = mode.col();
    let mut st = conn.prepare(&format!(
        "SELECT a.id, a.source, a.name, a.email, a.org, a.plan,
                count(s.session_id), COALESCE(sum(s.{col}), 0), COALESCE(sum(s.total_tokens), 0),
                min(s.start_ts), max(s.end_ts)
         FROM account a
         LEFT JOIN session_account sa ON sa.account_id = a.id
         LEFT JOIN session s ON s.source = sa.source AND s.session_id = sa.session_id
         GROUP BY a.id
         ORDER BY a.source, COALESCE(min(s.start_ts), a.first_seen), a.id"
    ))?;
    let mut out: Vec<Account> = st
        .query_map([], |r| {
            let name: Option<String> = r.get(2)?;
            let email: Option<String> = r.get(3)?;
            let org: Option<String> = r.get(4)?;
            Ok(Account {
                id: r.get(0)?,
                source: r.get(1)?,
                label: name.clone().or(email.clone()).or(org.clone()),
                name,
                email,
                org,
                plan: r.get(5)?,
                current: false,
                sessions: r.get(6)?,
                cost: r.get(7)?,
                tokens: r.get(8)?,
                first_ts: r.get(9)?,
                last_ts: r.get(10)?,
                folders: Vec::new(),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut current: HashMap<i64, bool> = HashMap::new();
    let mut folders: HashMap<i64, Vec<String>> = HashMap::new();
    for Timeline {
        root,
        main,
        entries: timeline,
        ..
    } in timelines(conn)?
    {
        if let Some((_, last)) = timeline.last() {
            if main {
                current.insert(*last, true);
            }
        }
        for (_, acc) in &timeline {
            let f = folders.entry(*acc).or_default();
            if !f.contains(&root) {
                f.push(root.clone());
            }
        }
    }
    for a in &mut out {
        a.current = current.contains_key(&a.id);
        a.folders = folders.remove(&a.id).unwrap_or_default();
    }
    Ok(out)
}

/// Name an account (an empty name goes back to the email).
pub fn rename(tx: &Transaction, id: i64, name: Option<&str>) -> Result<()> {
    let name = name.map(str::trim).filter(|n| !n.is_empty());
    if name.is_some_and(|n| n.chars().count() > 60) {
        bail!("the name is too long");
    }
    let n = tx.execute(
        "UPDATE account SET name = ?2 WHERE id = ?1",
        params![id, name],
    )?;
    if n == 0 {
        bail!("no such account");
    }
    Ok(())
}

/// The account of one session, if known.
pub fn of_session(conn: &Connection, source: &str, session_id: &str) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT account_id FROM session_account WHERE source = ?1 AND session_id = ?2",
            params![source, session_id],
            |r| r.get(0),
        )
        .optional()?)
}

#[cfg(test)]
mod tests;

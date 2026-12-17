//! The network requests that use another tool's login. Login tokens are read from the other
//! tool's files at request time, kept in memory for that request only, never refreshed, never
//! written and never logged.
//!
//! * "Sync Cursor usage": Cursor dashboard usage events (undocumented endpoint). Opt-in, off by
//!   default, behind a consent dialog.
//! * "Ask Anthropic for my Claude limits": Claude subscription windows, extra usage and saved
//!   resets (undocumented endpoint). On by default (the welcome dialog says so; Settings turns
//!   it off); without a Claude Code login nothing is sent. When it works it is the main source of
//!   Claude limits; the status-line helper is the fallback.
//! * "Count my Claude Code cloud sessions": the running totals of the sessions that run in
//!   Anthropic's cloud (the sessions API `claude --teleport` uses; undocumented). On by default,
//!   same login and host as the limits request; Settings turns it off.
//! * "Count my Codex cloud tasks": the task list of Codex cloud (chatgpt.com, undocumented) with
//!   the ChatGPT login Codex CLI keeps in `~/.codex/auth.json`. Opt-in, off by default, behind a
//!   consent dialog.
//!
// Request shapes ported from Tokscale crates/tokscale-cli/src/cursor.rs and
// crates/tokscale-cli/src/commands/usage/claude.rs (MIT).

use std::time::Duration;

use serde_json::Value;

use crate::env::{Env, Os};
use crate::model::LimitSnapshot;
#[cfg(feature = "cursor-sync")]
use crate::model::ParseOutput;
use crate::resets::{window_id, Banked, ExtraUsage, Grant};
use crate::sources::claude_code;
#[cfg(feature = "cursor-sync")]
use crate::sources::cursor;

/// Errors the UI turns into a sentence.
#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error("not signed in: {0}")]
    NotSignedIn(String),
    /// The stored login is past its expiry time: no request is made.
    #[error("login expired; sign in again (`claude /login` or `codex login`)")]
    Expired,
    #[error("the login token is encrypted by the OS; use CSV import instead")]
    TokenEncrypted,
    /// 401/403: the token expired. The app never refreshes it.
    #[error("login expired (HTTP {0}); open the tool once so it refreshes its login")]
    Unauthorized(u16),
    #[error("rate limited; retry after {0} s")]
    RateLimited(u64),
    #[error("HTTP {0}")]
    Http(u16),
    #[error("network error: {0}")]
    Network(String),
    #[error("unexpected response: {0}")]
    BadResponse(String),
}

fn client() -> Result<reqwest::blocking::Client, NetError> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| NetError::Network(e.to_string()))
}

fn check(resp: &reqwest::blocking::Response) -> Result<(), NetError> {
    let s = resp.status().as_u16();
    match s {
        200..=299 => Ok(()),
        401 | 403 => Err(NetError::Unauthorized(s)),
        429 => {
            let secs = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(60)
                .min(3600);
            Err(NetError::RateLimited(secs))
        }
        _ => Err(NetError::Http(s)),
    }
}

// ------------------------------------------------------------------------------------ Cursor

#[cfg(feature = "cursor-sync")]
mod cursor_sync_impl {
    use super::*;

    pub const CURSOR_USAGE_URL: &str = "https://cursor.com/api/dashboard/get-filtered-usage-events";
    const CURSOR_PAGE_SIZE: usize = 500;
    const CURSOR_MAX_PAGES: usize = 400;

    /// Fetch Cursor usage events between `start_ms` and `end_ms`. Events use the same dedup keys
    /// on every sync, so re-syncing an overlapping range is safe.
    pub fn cursor_sync(env: &Env, start_ms: i64, end_ms: i64) -> Result<ParseOutput, NetError> {
        let db = cursor::state_vscdb_candidates(env)
            .into_iter()
            .find(|p| p.exists())
            .ok_or_else(|| NetError::NotSignedIn("Cursor's state.vscdb was not found".into()))?;
        let token = cursor::read_access_token(&db).map_err(|e| {
            let msg = format!("{e:#}");
            if msg.contains("encrypted") {
                NetError::TokenEncrypted
            } else {
                NetError::NotSignedIn(msg)
            }
        })?;
        let cookie =
            cursor::session_cookie(&token).map_err(|e| NetError::NotSignedIn(format!("{e:#}")))?;
        drop(token);
        let http = client()?;
        let mut out = ParseOutput::default();
        for page in 1..=CURSOR_MAX_PAGES {
            let body = cursor::usage_events_request(page, CURSOR_PAGE_SIZE, start_ms, end_ms);
            let resp = http
                .post(CURSOR_USAGE_URL)
                .header("Accept", "*/*")
                .header("Content-Type", "application/json")
                .header("Origin", "https://cursor.com")
                .header("Referer", "https://cursor.com/dashboard")
                .header("Cookie", format!("WorkosCursorSessionToken={cookie}"))
                .header(
                    "User-Agent",
                    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36",
                )
                .json(&body)
                .send()
                .map_err(|e| NetError::Network(e.without_url().to_string()))?;
            check(&resp)?;
            let v: Value = resp
                .json()
                .map_err(|e| NetError::BadResponse(e.without_url().to_string()))?;
            let before = out.events.len();
            let total = cursor::parse_usage_events(&v, &mut out);
            let got = out.events.len() - before;
            let page_rows = v
                .get("usageEventsDisplay")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            let seen = (page * CURSOR_PAGE_SIZE) as u64;
            if page_rows == 0
                || total.is_some_and(|t| seen >= t)
                || (total.is_none() && got < CURSOR_PAGE_SIZE)
            {
                break;
            }
        }
        Ok(out)
    }
}
#[cfg(feature = "cursor-sync")]
pub use cursor_sync_impl::{cursor_sync, CURSOR_USAGE_URL};

// ------------------------------------------------------------------------------------ Claude

pub const ANTHROPIC_USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
/// `?cedar_ember=1` adds the saved-resets block to the same response.
const USAGE_QUERY: &str = "cedar_ember=1";
const ANTHROPIC_BETA: &str = "oauth-2025-04-20";
/// The saved-resets block is only sent to Claude Code's own client string.
const CLAUDE_CLI_VERSION: &str = "2.1.0";

pub fn claude_user_agent() -> String {
    format!("claude-cli/{CLAUDE_CLI_VERSION} (external, cli)")
}

/// Claude's OAuth access token: `CLAUDE_CODE_OAUTH_TOKEN`, else the freshest login among the
/// macOS Keychain, the Windows Credential Manager, `.credentials.json` in every Claude config dir
/// and, on Windows, the Claude desktop app's own token cache (Claude Code inside the app uses the
/// app's login and leaves the others to expire). Claude Code can move its login between these
/// stores and leave an old, expired copy behind, so every store is read and the login that
/// expires last wins. Returned to the caller only for the duration of one request. When every
/// login found is past its expiry, the result is "expired" without a request.
fn claude_access_token(env: &Env, now_ms: i64) -> Result<String, NetError> {
    if let Some(t) = env.var("CLAUDE_CODE_OAUTH_TOKEN") {
        return Ok(t.to_string());
    }
    let mut texts: Vec<String> = Vec::new();
    if env.os == Os::MacOs && !env.is_wsl {
        if let Ok(out) = std::process::Command::new("security")
            .args([
                "find-generic-password",
                "-s",
                "Claude Code-credentials",
                "-w",
            ])
            .output()
        {
            if out.status.success() {
                texts.push(String::from_utf8_lossy(&out.stdout).into_owned());
            }
        }
    }
    if env.os == Os::Windows {
        texts.extend(crate::wincred::claude_logins());
    }
    let mut dirs = claude_code::config_dirs(env);
    dirs.push(env.home.join(".claude"));
    for d in dirs {
        if let Ok(text) = std::fs::read_to_string(d.join(".credentials.json")) {
            texts.push(text);
        }
    }
    let mut logins: Vec<crate::claude_desktop::Login> =
        texts.iter().filter_map(|t| cli_login(t)).collect();
    logins.extend(crate::claude_desktop::logins(env));
    pick(logins, now_ms)
}

/// A Claude Code login text (`{"claudeAiOauth": {"accessToken", "expiresAt", "scopes"}}`).
fn cli_login(text: &str) -> Option<crate::claude_desktop::Login> {
    let v = serde_json::from_str::<Value>(text.trim()).ok()?;
    let token = v
        .pointer("/claudeAiOauth/accessToken")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())?;
    // Claude Code's own login always carries `user:profile`; a missing list is taken as such.
    let scopes = v.pointer("/claudeAiOauth/scopes").and_then(Value::as_array);
    let has = |s: &str| scopes.is_none_or(|l| l.iter().any(|x| x.as_str() == Some(s)));
    Some(crate::claude_desktop::Login {
        token: token.to_string(),
        expires_at: crate::util::json_ts(v.pointer("/claudeAiOauth/expiresAt")),
        profile: has("user:profile"),
        inference: has("user:inference"),
    })
}

#[cfg(test)]
fn pick_login(texts: &[String], now_ms: i64) -> Result<String, NetError> {
    pick(texts.iter().filter_map(|t| cli_login(t)).collect(), now_ms)
}

/// The usable login: one with `user:profile` (the usage and profile endpoints need it) before one
/// without, then the one that expires last (no expiry counts as not expiring).
fn pick(logins: Vec<crate::claude_desktop::Login>, now_ms: i64) -> Result<String, NetError> {
    let mut expired = false;
    let mut best: Option<((bool, i64), String)> = None;
    for l in logins {
        let exp = l.expires_at.unwrap_or(i64::MAX);
        if exp <= now_ms {
            expired = true;
            continue;
        }
        let rank = (l.profile, exp);
        if best.as_ref().is_none_or(|b| rank > b.0) {
            best = Some((rank, l.token));
        }
    }
    match best {
        Some((_, t)) => Ok(t),
        None if expired => Err(NetError::Expired),
        None => Err(NetError::NotSignedIn(
            "no Claude Code login found; run `claude` and log in".into(),
        )),
    }
}

fn iso_ms(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::String(s) => chrono::DateTime::parse_from_rfc3339(s)
            .ok()
            .map(|d| d.timestamp_millis()),
        Value::Number(n) => n.as_f64().and_then(crate::util::epoch_to_ms),
        _ => None,
    }
}

/// Parse the `/api/oauth/usage` response leniently into limit snapshots.
pub fn parse_claude_usage(v: &Value, observed_at: i64) -> Vec<LimitSnapshot> {
    let snap = |window: &str, minutes: Option<i64>, used: Option<f64>, resets: Option<i64>| {
        LimitSnapshot {
            tool: claude_code::ID.into(),
            window: window.into(),
            used_percent: used.filter(|u| u.is_finite()),
            window_minutes: minutes,
            resets_at: resets,
            observed_at,
            is_estimate: false,
            origin: "claude_oauth".into(),
            plan: None,
        }
    };
    let mut out = Vec::new();
    for (key, window, minutes) in [
        ("five_hour", "5h", Some(300)),
        ("seven_day", "weekly", Some(10080)),
        ("seven_day_opus", "model_weekly:opus", Some(10080)),
        ("seven_day_sonnet", "model_weekly:sonnet", Some(10080)),
    ] {
        if let Some(w) = v.get(key).filter(|w| w.is_object()) {
            let used = w.get("utilization").and_then(Value::as_f64);
            if used.is_some() {
                out.push(snap(window, minutes, used, iso_ms(w.get("resets_at"))));
            }
        }
    }
    for l in v
        .get("limits")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let kind = l.get("kind").and_then(Value::as_str).unwrap_or_default();
        let Some(pct) = l
            .get("percent")
            .or_else(|| l.get("utilization"))
            .and_then(Value::as_f64)
        else {
            continue;
        };
        let model = l
            .pointer("/scope/model/id")
            .or_else(|| l.pointer("/scope/model/display_name"))
            .and_then(Value::as_str)
            .map(|m| m.trim().to_ascii_lowercase());
        let window = match (kind, model) {
            ("weekly_scoped", Some(m)) => format!("model_weekly:{m}"),
            // Other kinds keep their name, so a new limit still shows up.
            (k, m) if !k.is_empty() => match m {
                Some(m) => format!("{k}:{m}"),
                None => k.to_string(),
            },
            _ => continue,
        };
        let minutes = if kind.starts_with("weekly") {
            Some(10080)
        } else {
            l.get("window_minutes").and_then(Value::as_i64)
        };
        if out.iter().any(|s: &LimitSnapshot| s.window == window) {
            continue;
        }
        out.push(snap(
            &window,
            minutes,
            Some(pct),
            iso_ms(l.get("resets_at")),
        ));
    }
    out
}

fn num(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
    .filter(|x: &f64| x.is_finite())
}

/// `extra_usage`: Anthropic reports the cap and the spend in cents.
pub fn parse_extra_usage(v: &Value) -> Option<ExtraUsage> {
    let e = v.get("extra_usage").filter(|e| e.is_object())?;
    let mut spend = Vec::new();
    if let Some(sp) = v.get("spend").and_then(Value::as_object) {
        for (k, x) in sp {
            match x {
                Value::Object(inner) => {
                    for (k2, y) in inner {
                        if let Some(n) = num(Some(y)) {
                            spend.push((format!("{k}.{k2}"), n));
                        }
                    }
                }
                other => {
                    if let Some(n) = num(Some(other)) {
                        spend.push((k.clone(), n));
                    }
                }
            }
        }
    }
    Some(ExtraUsage {
        is_enabled: e
            .get("is_enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        monthly_limit: num(e.get("monthly_limit")).map(|c| c / 100.0),
        used: num(e.get("used_credits")).map(|c| c / 100.0),
        utilization: num(e.get("utilization")),
        spend,
    })
}

/// `cedar_ember`: the account's saved resets.
pub fn parse_banked(v: &Value) -> Option<Banked> {
    let c = v.get("cedar_ember").filter(|c| c.is_object())?;
    let grants = c
        .get("grants")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|g| g.is_object())
        .map(|g| {
            let clears = match g.get("clears") {
                Some(Value::Array(a)) => {
                    a.iter().filter_map(Value::as_str).map(window_id).collect()
                }
                Some(Value::String(s)) => s.split(',').map(window_id).collect(),
                _ => Vec::new(),
            };
            Grant {
                label: g
                    .get("label")
                    .and_then(Value::as_str)
                    .unwrap_or("reset")
                    .to_string(),
                resets_total: num(g.get("resets_total")).unwrap_or(0.0) as i64,
                resets_left: num(g.get("resets_left")).unwrap_or(0.0) as i64,
                starts_at: iso_ms(g.get("starts_at")),
                ends_at: iso_ms(g.get("ends_at")),
                clears,
                paused: g.get("paused").and_then(Value::as_bool).unwrap_or(false),
                usable_now: g
                    .get("usable_now")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            }
        })
        .collect();
    Some(Banked {
        eligible: c.get("eligible").and_then(Value::as_bool).unwrap_or(false),
        ineligible_reason: c
            .get("ineligible_reason")
            .and_then(Value::as_str)
            .map(str::to_string),
        grants,
    })
}

/// Everything one request to the usage endpoint returns.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ClaudeUsage {
    pub windows: Vec<LimitSnapshot>,
    pub extra: Option<ExtraUsage>,
    pub banked: Option<Banked>,
}

pub fn parse_claude_response(v: &Value, observed_at: i64) -> ClaudeUsage {
    ClaudeUsage {
        windows: parse_claude_usage(v, observed_at),
        extra: parse_extra_usage(v),
        banked: parse_banked(v),
    }
}

/// One request to Anthropic's usage endpoint, with the headers Claude Code sends. The caller
/// polls at most once a minute and backs off after errors.
pub fn claude_usage(env: &Env, now_ms: i64) -> Result<ClaudeUsage, NetError> {
    let token = claude_access_token(env, now_ms)?;
    let resp = client()?
        .get(format!("{ANTHROPIC_USAGE_URL}?{USAGE_QUERY}"))
        .bearer_auth(&token)
        .header("anthropic-beta", ANTHROPIC_BETA)
        .header("User-Agent", claude_user_agent())
        .header("Accept", "application/json")
        .header("Content-Type", "application/json")
        .send()
        .map_err(|e| NetError::Network(e.without_url().to_string()))?;
    drop(token);
    check(&resp)?;
    let v: Value = resp
        .json()
        .map_err(|e| NetError::BadResponse(e.without_url().to_string()))?;
    let usage = parse_claude_response(&v, now_ms);
    if usage.windows.is_empty() {
        // The format changed: the status-line helper takes over.
        return Err(NetError::BadResponse(
            "no usage windows in the response".into(),
        ));
    }
    Ok(usage)
}

// ------------------------------------------------------------------------- Cloud sessions

pub const ANTHROPIC_PROFILE_URL: &str = "https://api.anthropic.com/api/oauth/profile";
pub const ANTHROPIC_SESSIONS_URL: &str = "https://api.anthropic.com/v1/sessions";
const SESSIONS_BETA: &str = "ccr-byoc-2025-07-29";
const SESSIONS_MAX_PAGES: usize = 20;

fn get_json(req: reqwest::blocking::RequestBuilder, token: &str) -> Result<Value, NetError> {
    let resp = req
        .bearer_auth(token)
        .header("User-Agent", claude_user_agent())
        .header("Accept", "application/json")
        .header("Content-Type", "application/json")
        .send()
        .map_err(|e| NetError::Network(e.without_url().to_string()))?;
    check(&resp)?;
    resp.json()
        .map_err(|e| NetError::BadResponse(e.without_url().to_string()))
}

/// The Claude Code cloud sessions of the signed-in account: the organisation id from the
/// profile, then the session list, page by page. Returns the raw session objects; the caller
/// keeps only numbers, model ids, repositories and timestamps (`cloud::parse_session`).
pub fn claude_cloud_sessions(env: &Env, now_ms: i64) -> Result<Vec<Value>, NetError> {
    let token = claude_access_token(env, now_ms)?;
    let http = client()?;
    let profile = get_json(
        http.get(ANTHROPIC_PROFILE_URL)
            .header("anthropic-beta", ANTHROPIC_BETA),
        &token,
    )?;
    let org = profile
        .pointer("/organization/uuid")
        .and_then(Value::as_str)
        .ok_or_else(|| NetError::BadResponse("no organization in the profile".into()))?
        .to_string();
    let mut out = Vec::new();
    let mut after: Option<String> = None;
    for _ in 0..SESSIONS_MAX_PAGES {
        let url = match &after {
            Some(a) => format!("{ANTHROPIC_SESSIONS_URL}?after_id={}", encode_query(a)),
            None => ANTHROPIC_SESSIONS_URL.to_string(),
        };
        let req = http
            .get(url)
            .header("x-organization-uuid", &org)
            .header("anthropic-beta", SESSIONS_BETA)
            .header("anthropic-version", "2023-06-01");
        let page = get_json(req, &token)?;
        let items = page
            .get("data")
            .or(page.get("sessions"))
            .and_then(Value::as_array)
            .or(page.as_array())
            .ok_or_else(|| NetError::BadResponse("no session list in the response".into()))?;
        out.extend(items.iter().cloned());
        let more = page
            .get("has_more")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let last = page
            .get("last_id")
            .and_then(Value::as_str)
            .map(str::to_string);
        match (more, last) {
            (true, Some(l)) if after.as_deref() != Some(l.as_str()) => after = Some(l),
            _ => break,
        }
    }
    drop(token);
    Ok(out)
}

// ------------------------------------------------------------------------ Codex cloud tasks

pub const CODEX_TASKS_URL: &str = "https://chatgpt.com/backend-api/wham/tasks/list";
const CODEX_TASKS_MAX_PAGES: usize = 10;

/// The payload of a JWT, without checking its signature (only `exp` and the account claim are
/// read, to skip a request that would fail).
pub(crate) fn jwt_claims(token: &str) -> Option<Value> {
    use base64::Engine;
    let payload = token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Codex CLI's ChatGPT login from `auth.json`: access token and account id.
fn codex_login(text: &str, now_ms: i64) -> Result<(String, String), NetError> {
    let v: Value = serde_json::from_str(text.trim())
        .map_err(|_| NetError::NotSignedIn("Codex's auth.json could not be read".into()))?;
    let token = v
        .pointer("/tokens/access_token")
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| {
            NetError::NotSignedIn("Codex is not signed in with ChatGPT; run `codex login`".into())
        })?
        .to_string();
    if let Some(exp) = jwt_claims(&token)
        .and_then(|c| c.get("exp").and_then(Value::as_f64))
        .and_then(crate::util::epoch_to_ms)
    {
        if exp <= now_ms {
            return Err(NetError::Expired);
        }
    }
    let account = v
        .pointer("/tokens/account_id")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            let id = v.pointer("/tokens/id_token").and_then(Value::as_str)?;
            jwt_claims(id)?
                .pointer("/https:~1~1api.openai.com~1auth/chatgpt_account_id")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .filter(|a| !a.is_empty())
        .ok_or_else(|| NetError::NotSignedIn("no ChatGPT account in Codex's login".into()))?;
    Ok((token, account))
}

/// The Codex cloud task list, page by page, as raw items. The caller keeps only ids, times and
/// status words (`cloud::parse_codex_tasks`).
pub fn codex_cloud_tasks(env: &Env, now_ms: i64) -> Result<Vec<crate::cloud::CloudTask>, NetError> {
    let path = crate::sources::codex::codex_home(env).join("auth.json");
    let text = std::fs::read_to_string(&path)
        .map_err(|_| NetError::NotSignedIn("no Codex login found; run `codex login`".into()))?;
    let (token, account) = codex_login(&text, now_ms)?;
    drop(text);
    let http = client()?;
    let mut out = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..CODEX_TASKS_MAX_PAGES {
        let mut url = format!("{CODEX_TASKS_URL}?limit=20&task_filter=current");
        if let Some(c) = &cursor {
            url.push_str("&cursor=");
            url.push_str(&encode_query(c));
        }
        let resp = http
            .get(url)
            .bearer_auth(&token)
            .header("ChatGPT-Account-Id", &account)
            .header("User-Agent", "codex_cli_rs")
            .header("Accept", "application/json")
            .send()
            .map_err(|e| NetError::Network(e.without_url().to_string()))?;
        check(&resp)?;
        let page: Value = resp
            .json()
            .map_err(|e| NetError::BadResponse(e.without_url().to_string()))?;
        let (tasks, next) = crate::cloud::parse_codex_tasks(&page);
        if tasks.is_empty() && cursor.is_none() && !page_has_list(&page) {
            return Err(NetError::BadResponse("no task list in the response".into()));
        }
        out.extend(tasks);
        match next {
            Some(n) if cursor.as_deref() != Some(n.as_str()) => cursor = Some(n),
            _ => break,
        }
    }
    drop(token);
    Ok(out)
}

fn page_has_list(v: &Value) -> bool {
    v.is_array()
        || ["items", "tasks", "data", "results"]
            .iter()
            .any(|k| v.get(*k).is_some_and(Value::is_array))
}

/// Percent-encode a query value.
fn encode_query(v: &str) -> String {
    v.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Minimum spacing between requests: once a minute, doubling after each error up to 30 min.
#[derive(Debug, Default, Clone)]
pub struct Throttle {
    next_allowed_ms: i64,
    failures: u32,
}

impl Throttle {
    pub fn ready(&self, now_ms: i64) -> bool {
        now_ms >= self.next_allowed_ms
    }
    pub fn success(&mut self, now_ms: i64) {
        self.success_in(now_ms, 60_000);
    }
    /// A success with a longer wait before the next request.
    pub fn success_in(&mut self, now_ms: i64, wait_ms: i64) {
        self.failures = 0;
        self.next_allowed_ms = now_ms + wait_ms;
    }
    pub fn failure(&mut self, now_ms: i64, retry_after_s: Option<u64>) {
        self.failures = self.failures.saturating_add(1);
        let backoff = 60_000i64 << self.failures.min(5);
        let backoff = backoff.min(30 * 60_000);
        let hinted = retry_after_s.map(|s| s as i64 * 1000).unwrap_or(0);
        self.next_allowed_ms = now_ms + backoff.max(hinted);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn claude_usage_lenient() {
        let v = serde_json::json!({
            "five_hour": {"utilization": 62.0, "resets_at": "2026-12-14T20:00:00Z"},
            "seven_day": {"utilization": 21.5, "resets_at": null},
            "seven_day_opus": null,
            "limits": [
                {"kind": "weekly_scoped", "percent": 40, "resets_at": "2026-12-20T00:00:00Z",
                 "scope": {"model": {"id": "Claude-Fable-5", "display_name": "Fable"}}, "is_active": false},
                {"kind": "something_new", "percent": 1},
                "garbage"
            ]
        });
        let s = parse_claude_usage(&v, 1);
        assert_eq!(s.len(), 4);
        // An unknown kind still shows up under its own name.
        assert_eq!(s[3].window, "something_new");
        assert_eq!(s[0].window, "5h");
        assert_eq!(s[0].used_percent, Some(62.0));
        assert_eq!(s[0].resets_at, Some(1_797_278_400_000));
        assert_eq!(s[1].resets_at, None);
        assert_eq!(s[2].window, "model_weekly:claude-fable-5");
        assert!(s
            .iter()
            .all(|x| !x.is_estimate && x.origin == "claude_oauth"));
        // A non-array `limits` does not break the windows.
        let v = serde_json::json!({"five_hour": {"utilization": 1.0}, "limits": {"x": 1}});
        assert_eq!(parse_claude_usage(&v, 1).len(), 1);
    }

    #[test]
    fn extra_usage_and_saved_resets() {
        let v = serde_json::json!({
            "five_hour": {"utilization": 10.0, "resets_at": "2026-12-14T20:00:00Z"},
            "extra_usage": {"is_enabled": true, "monthly_limit": 5000, "used_credits": 1234.0, "utilization": 24.68},
            "spend": {"total": 12.5, "by_model": {"opus": 10, "sonnet": "2.5"}, "note": "x"},
            "cedar_ember": {
                "eligible": true,
                "grants": [
                    {"label": "Holiday reset", "resets_total": 2, "resets_left": 1,
                     "starts_at": "2026-12-01T00:00:00Z", "ends_at": "2026-12-31T00:00:00Z",
                     "clears": ["five_hour", "seven_day"], "paused": false, "usable_now": true},
                    {"label": "Paused", "resets_total": 1, "resets_left": 1, "paused": true, "usable_now": true},
                    "garbage"
                ]
            }
        });
        let u = parse_claude_response(&v, 1);
        assert_eq!(u.windows.len(), 1);
        let e = u.extra.unwrap();
        assert!(e.is_enabled);
        assert_eq!(e.monthly_limit, Some(50.0));
        assert_eq!(e.used, Some(12.34));
        assert_eq!(e.spend.len(), 3);
        let b = u.banked.unwrap();
        assert!(b.eligible);
        assert_eq!(b.grants.len(), 2);
        assert_eq!(b.grants[0].clears, vec!["5h", "weekly"]);
        assert_eq!(b.grants[0].ends_at, Some(1_798_675_200_000));
        // Only the first grant can be spent now.
        assert_eq!(b.available(), 1);
        // Ineligible accounts and missing blocks.
        let v =
            serde_json::json!({"cedar_ember": {"eligible": false, "ineligible_reason": "surface"}});
        let b = parse_banked(&v).unwrap();
        assert_eq!(
            (b.eligible, b.ineligible_reason.as_deref()),
            (false, Some("surface"))
        );
        assert_eq!(b.available(), 0);
        assert!(parse_extra_usage(&serde_json::json!({})).is_none());
        assert!(
            claude_user_agent().starts_with("claude-cli/")
                && claude_user_agent().ends_with("(external, cli)")
        );
    }

    #[test]
    fn token_from_the_environment_and_expiry() {
        let d = tempfile::tempdir().unwrap();
        let mut env = Env::with_home(d.path(), Os::Linux);
        std::fs::create_dir_all(d.path().join(".claude")).unwrap();
        std::fs::write(
            d.path().join(".claude/.credentials.json"),
            r#"{"claudeAiOauth":{"accessToken":"placeholder-token","expiresAt":1797000000000}}"#,
        )
        .unwrap();
        assert!(matches!(
            claude_access_token(&env, 1_797_000_000_001),
            Err(NetError::Expired)
        ));
        assert_eq!(
            claude_access_token(&env, 1_796_999_999_999).unwrap(),
            "placeholder-token"
        );
        env.vars
            .insert("CLAUDE_CODE_OAUTH_TOKEN".into(), "env-placeholder".into());
        assert_eq!(
            claude_access_token(&env, 1_797_000_000_001).unwrap(),
            "env-placeholder"
        );
    }

    #[test]
    fn the_login_that_expires_last_wins_over_a_stale_copy() {
        let login = |t: &str, exp: i64| {
            format!(r#"{{"claudeAiOauth":{{"accessToken":"{t}","expiresAt":{exp}}}}}"#)
        };
        // A file left behind with an old token, and the fresh login Claude Code moved to
        // Credential Manager.
        let texts = vec![
            login("stale-placeholder", 1_700_000_000_000),
            "not json".to_string(),
            login("fresh-placeholder", 1_797_000_000_000),
            login("older-placeholder", 1_796_500_000_000),
        ];
        assert_eq!(
            pick_login(&texts, 1_796_000_000_000).unwrap(),
            "fresh-placeholder"
        );
        assert!(matches!(
            pick_login(&texts[..2], 1_796_000_000_000),
            Err(NetError::Expired)
        ));
        assert!(matches!(
            pick_login(&[], 1_796_000_000_000),
            Err(NetError::NotSignedIn(_))
        ));
    }

    #[test]
    fn codex_login_is_read_from_auth_json() {
        use base64::Engine;
        let b64 = |v: Value| {
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string().as_bytes())
        };
        let now = 1_767_268_800_000;
        let jwt = |claims: Value| format!("h.{}.s", b64(claims));
        let live = jwt(json!({ "exp": now / 1000 + 3600 }));
        let id =
            jwt(json!({ "https://api.openai.com/auth": { "chatgpt_account_id": "acct-demo" } }));
        let text = json!({ "tokens": { "access_token": live, "id_token": id } }).to_string();
        let (t, a) = codex_login(&text, now).unwrap();
        assert_eq!(t, live);
        assert_eq!(a, "acct-demo");
        let text =
            json!({ "tokens": { "access_token": "placeholder-token", "account_id": "acct-2" } })
                .to_string();
        assert_eq!(codex_login(&text, now).unwrap().1, "acct-2");
        let old = jwt(json!({ "exp": now / 1000 - 10 }));
        let text = json!({ "tokens": { "access_token": old, "account_id": "a" } }).to_string();
        assert!(matches!(codex_login(&text, now), Err(NetError::Expired)));
        let key_only = json!({ "OPENAI_API_KEY": "placeholder-key" }).to_string();
        assert!(matches!(
            codex_login(&key_only, now),
            Err(NetError::NotSignedIn(_))
        ));
    }

    #[test]
    fn throttle_backs_off() {
        let mut t = Throttle::default();
        assert!(t.ready(0));
        t.success(0);
        assert!(!t.ready(59_999));
        assert!(t.ready(60_000));
        t.failure(0, None);
        assert!(!t.ready(119_999));
        t.failure(0, Some(3600));
        assert!(!t.ready(3_599_999));
    }

    #[test]
    fn missing_logins_are_reported() {
        let d = tempfile::tempdir().unwrap();
        let env = Env::with_home(d.path(), Os::Linux);
        assert!(matches!(
            claude_usage(&env, 0),
            Err(NetError::NotSignedIn(_))
        ));
        #[cfg(feature = "cursor-sync")]
        assert!(matches!(
            cursor_sync(&env, 0, 1),
            Err(NetError::NotSignedIn(_))
        ));
    }
}

//! The two network opt-ins. Both are off by default and only run after the user accepted a
//! consent dialog (enforced by the app). Login tokens are read from the other tool's files at
//! request time, kept in memory for that request only, never refreshed, never written and never
//! logged.
//!
//! * "Sync Cursor usage": Cursor dashboard usage events (undocumented endpoint).
//! * "Ask Anthropic for my Claude limits": Claude subscription windows (undocumented endpoint).
//!
// Request shapes ported from Tokscale crates/tokscale-cli/src/cursor.rs and
// crates/tokscale-cli/src/commands/usage/claude.rs (MIT).

use std::time::Duration;

use serde_json::Value;

use crate::env::{Env, Os};
use crate::model::LimitSnapshot;
#[cfg(feature = "cursor-sync")]
use crate::model::ParseOutput;
use crate::sources::claude_code;
#[cfg(feature = "cursor-sync")]
use crate::sources::cursor;

/// Errors the UI turns into a sentence.
#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error("not signed in: {0}")]
    NotSignedIn(String),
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
const ANTHROPIC_BETA: &str = "oauth-2025-04-20";

/// Claude Code's OAuth access token: macOS Keychain first, then `.credentials.json` in every
/// Claude config dir. Returned to the caller only for the duration of one request.
fn claude_access_token(env: &Env) -> Result<String, NetError> {
    let from_json = |text: &str| -> Option<String> {
        let v: Value = serde_json::from_str(text).ok()?;
        let t = v.pointer("/claudeAiOauth/accessToken")?.as_str()?.trim();
        (!t.is_empty()).then(|| t.to_string())
    };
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
                if let Some(t) = from_json(&String::from_utf8_lossy(&out.stdout)) {
                    return Ok(t);
                }
            }
        }
    }
    let mut dirs = claude_code::config_dirs(env);
    dirs.push(env.home.join(".claude"));
    for d in dirs {
        let p = d.join(".credentials.json");
        if let Ok(text) = std::fs::read_to_string(&p) {
            if let Some(t) = from_json(&text) {
                return Ok(t);
            }
        }
    }
    Err(NetError::NotSignedIn(
        "no Claude Code login found; run `claude` and log in".into(),
    ))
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
        if l.get("kind").and_then(Value::as_str) != Some("weekly_scoped") {
            continue;
        }
        let model = l
            .pointer("/scope/model/id")
            .or_else(|| l.pointer("/scope/model/display_name"))
            .and_then(Value::as_str)
            .map(|m| m.trim().to_ascii_lowercase());
        let (Some(model), Some(pct)) = (model, l.get("percent").and_then(Value::as_f64)) else {
            continue;
        };
        let window = format!("model_weekly:{model}");
        if out.iter().any(|s: &LimitSnapshot| s.window == window) {
            continue;
        }
        out.push(snap(
            &window,
            Some(10080),
            Some(pct),
            iso_ms(l.get("resets_at")),
        ));
    }
    out
}

/// One request to Anthropic's usage endpoint. The caller polls at most once a minute and
/// backs off after errors.
pub fn claude_limits(env: &Env, now_ms: i64) -> Result<Vec<LimitSnapshot>, NetError> {
    let token = claude_access_token(env)?;
    let resp = client()?
        .get(ANTHROPIC_USAGE_URL)
        .bearer_auth(&token)
        .header("anthropic-beta", ANTHROPIC_BETA)
        .header("Accept", "application/json")
        .send()
        .map_err(|e| NetError::Network(e.without_url().to_string()))?;
    drop(token);
    check(&resp)?;
    let v: Value = resp
        .json()
        .map_err(|e| NetError::BadResponse(e.without_url().to_string()))?;
    let snaps = parse_claude_usage(&v, now_ms);
    if snaps.is_empty() {
        return Err(NetError::BadResponse(
            "no usage windows in the response".into(),
        ));
    }
    Ok(snaps)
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
        self.failures = 0;
        self.next_allowed_ms = now_ms + 60_000;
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
        assert_eq!(s.len(), 3);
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
            claude_limits(&env, 0),
            Err(NetError::NotSignedIn(_))
        ));
        #[cfg(feature = "cursor-sync")]
        assert!(matches!(
            cursor_sync(&env, 0, 1),
            Err(NetError::NotSignedIn(_))
        ));
    }
}

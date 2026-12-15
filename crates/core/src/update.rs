//! Opt-in check for new releases on GitHub. Off by default and only turned on after the user
//! accepted a consent dialog (enforced by the app). At most one request a day (every few hours
//! after an error) to the public GitHub releases API, without a token or any data about the
//! user. A newer version is offered as a link to its release page; nothing is downloaded or
//! installed by the app.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::net::NetError;

pub const RELEASES_API: &str =
    "https://api.github.com/repos/the-thomas-studios/myaistats/releases/latest";
pub const RELEASES_PAGE: &str = "https://github.com/the-thomas-studios/myaistats/releases/latest";

/// A successful check is repeated after a day…
pub const CHECK_EVERY_MS: i64 = 24 * 3_600_000;
/// …a failed one after three hours.
pub const RETRY_MS: i64 = 3 * 3_600_000;

pub(crate) const KEY_LATEST: &str = "update.latest";
pub(crate) const KEY_URL: &str = "update.url";
pub(crate) const KEY_CHECKED: &str = "update.checked_at";
pub(crate) const KEY_ERROR: &str = "update.error";

/// The newest published release.
#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: String,
}

/// What the Settings screen and the update banner show.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UpdateStatus {
    pub enabled: bool,
    pub current: String,
    pub latest: Option<String>,
    /// Release page of `latest`.
    pub url: Option<String>,
    /// `latest` is newer than `current`.
    pub newer: bool,
    pub checked_at: Option<i64>,
    /// The last check failed (network error, HTTP status).
    pub error: Option<String>,
}

/// `v1.2.3`, `1.2`, `1.2.3-beta.1` → (1, 2, 3). Pre-release and build suffixes are ignored.
pub fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let core = s.split(['-', '+']).next()?;
    let mut it = core.split('.');
    let major = it.next()?.parse().ok()?;
    let minor = it.next().map_or(Some(0), |x| x.parse().ok())?;
    let patch = it.next().map_or(Some(0), |x| x.parse().ok())?;
    Some((major, minor, patch))
}

/// `latest` is a higher version than `current` (unparseable versions never are).
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// The release in a `releases/latest` answer. Drafts and pre-releases are not offered.
pub fn parse_release(v: &Value) -> Option<Release> {
    if v["draft"].as_bool() == Some(true) || v["prerelease"].as_bool() == Some(true) {
        return None;
    }
    let tag = v["tag_name"].as_str()?;
    parse_version(tag)?;
    let url = v["html_url"]
        .as_str()
        .filter(|u| u.starts_with("https://github.com/"))
        .unwrap_or(RELEASES_PAGE);
    Some(Release {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        url: url.to_string(),
    })
}

/// One request to the GitHub releases API.
pub fn fetch_latest() -> Result<Release, NetError> {
    let resp = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| NetError::Network(e.to_string()))?
        .get(RELEASES_API)
        .header("User-Agent", "MyAIStats")
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|e| NetError::Network(e.without_url().to_string()))?;
    let s = resp.status().as_u16();
    if !(200..300).contains(&s) {
        return Err(NetError::Http(s));
    }
    let v: Value = resp
        .json()
        .map_err(|e| NetError::BadResponse(e.without_url().to_string()))?;
    parse_release(&v).ok_or_else(|| NetError::BadResponse("no published release".into()))
}

/// Open a release page of this project in the default browser (other URLs are refused).
pub fn open_release_page(url: &str) -> anyhow::Result<()> {
    let url = if url.starts_with("https://github.com/the-thomas-studios/myaistats/") {
        url
    } else {
        RELEASES_PAGE
    };
    #[cfg(target_os = "windows")]
    let mut cmd = std::process::Command::new("explorer");
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("open");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut cmd = std::process::Command::new("xdg-open");
    cmd.arg(url).spawn()?;
    Ok(())
}

/// Is a check due? `checked_at` is the last attempt, `failed` whether it failed.
pub fn due(now: i64, checked_at: Option<i64>, failed: bool) -> bool {
    match checked_at {
        None => true,
        Some(t) => now - t >= if failed { RETRY_MS } else { CHECK_EVERY_MS } || now < t,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert_eq!(parse_version("v0.3.0"), Some((0, 3, 0)));
        assert_eq!(parse_version("1.2"), Some((1, 2, 0)));
        assert_eq!(parse_version("2.0.1-beta.1"), Some((2, 0, 1)));
        assert_eq!(parse_version("nightly"), None);
        assert!(is_newer("v0.3.0", "0.2.0"));
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(!is_newer("0.2.0", "0.2.0"));
        assert!(!is_newer("v0.1.9", "0.2.0"));
        assert!(!is_newer("latest", "0.2.0"));
    }

    #[test]
    fn only_published_releases_are_offered() {
        let v = serde_json::json!({
            "tag_name": "v0.3.0", "draft": false, "prerelease": false,
            "html_url": "https://github.com/the-thomas-studios/myaistats/releases/tag/v0.3.0"
        });
        let r = parse_release(&v).unwrap();
        assert_eq!(r.version, "0.3.0");
        assert!(r.url.ends_with("/tag/v0.3.0"));
        let mut pre = v.clone();
        pre["prerelease"] = true.into();
        assert_eq!(parse_release(&pre), None);
        // A link outside GitHub is replaced by the releases page.
        let mut odd = v.clone();
        odd["html_url"] = "https://example.com/x".into();
        assert_eq!(parse_release(&odd).unwrap().url, RELEASES_PAGE);
        assert_eq!(parse_release(&serde_json::json!({})), None);
    }

    #[test]
    fn checks_once_a_day_and_retry_sooner_after_errors() {
        let h = 3_600_000;
        assert!(due(10 * h, None, false));
        assert!(!due(30 * h, Some(10 * h), false));
        assert!(due(34 * h, Some(10 * h), false));
        assert!(!due(12 * h, Some(10 * h), true));
        assert!(due(13 * h, Some(10 * h), true));
        // A clock that went back does not block checks forever.
        assert!(due(5 * h, Some(10 * h), false));
    }
}

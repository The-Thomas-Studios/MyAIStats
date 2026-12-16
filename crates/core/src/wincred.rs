//! Claude Code's login in the Windows Credential Manager.
//!
//! Newer Claude Code builds on Windows can keep the OAuth login in Credential Manager instead of
//! `.credentials.json` (feature flag `tengu_windows_credman`, forced by
//! `CLAUDE_CODE_FORCE_WINDOWS_CREDMAN`). The item is a generic credential named
//! `Claude Code-credentials/claude-code-user`; a long login is split into pieces `<name>#0`,
//! `<name>#1`, … with an index item `<name>#m`. After the move the file can be gone or left behind
//! with an old, expired token, so the caller compares every store and keeps the freshest login.
//!
//! Read only: items are read with `CredEnumerateW` and never written. Texts are returned to the
//! caller for one request and not kept.

/// Target names start with this (a suffix may follow for other config dirs).
pub const CLAUDE_TARGET_PREFIX: &str = "Claude Code-credentials";

/// Turn the raw items (target name, blob) into candidate login texts: whole items as they are,
/// split ones joined in piece order. Index items (`#m`) are skipped.
pub fn assemble(items: &[(String, Vec<u8>)]) -> Vec<String> {
    use std::collections::BTreeMap;
    let mut whole: Vec<String> = Vec::new();
    let mut split: BTreeMap<&str, Vec<(u32, &[u8])>> = BTreeMap::new();
    for (name, blob) in items {
        match name.rsplit_once('#') {
            Some((base, "m")) => {
                split.entry(base).or_default();
            }
            Some((base, n)) if n.chars().all(|c| c.is_ascii_digit()) && !n.is_empty() => {
                if let Ok(i) = n.parse::<u32>() {
                    split.entry(base).or_default().push((i, blob));
                }
            }
            _ => whole.extend(decode(blob)),
        }
    }
    for (_, mut pieces) in split {
        if pieces.is_empty() {
            continue;
        }
        pieces.sort_by_key(|p| p.0);
        // Only a run without gaps from #0: a missing piece means a broken login.
        if pieces.iter().enumerate().any(|(k, p)| p.0 as usize != k) {
            continue;
        }
        let joined: Vec<u8> = pieces.iter().flat_map(|p| p.1.iter().copied()).collect();
        whole.extend(decode(&joined));
    }
    whole
}

/// A blob as text: UTF-8, else UTF-16LE (how some tools write credentials), else base64 of
/// either. Only texts that look like JSON are kept.
fn decode(blob: &[u8]) -> Option<String> {
    let looks = |s: &str| s.trim_start().starts_with('{');
    let utf16 = |b: &[u8]| -> Option<String> {
        if b.len() & 1 == 1 {
            return None;
        }
        let units: Vec<u16> = b
            .chunks(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16(&units).ok()
    };
    let text = |b: &[u8]| -> Option<String> {
        // UTF-16LE text is also valid UTF-8 (a NUL after every ASCII character), so it is told
        // apart by its start: JSON opens with an ASCII `{`, i.e. `{` then NUL.
        let s = if b.len() >= 2 && b[1] == 0 {
            utf16(&b[..b.len() - b.len() % 2])?
        } else {
            std::str::from_utf8(b).ok()?.to_string()
        };
        let s = s.trim_end_matches('\0');
        looks(s).then(|| s.to_string())
    };
    if let Some(s) = text(blob) {
        return Some(s);
    }
    use base64::Engine as _;
    let raw = std::str::from_utf8(blob).ok()?.trim();
    let bytes = base64::engine::general_purpose::STANDARD.decode(raw).ok()?;
    text(&bytes)
}

/// Claude Code's login texts from Credential Manager (empty elsewhere or when there are none).
pub fn claude_logins() -> Vec<String> {
    assemble(&read_items(CLAUDE_TARGET_PREFIX))
}

#[cfg(windows)]
fn read_items(prefix: &str) -> Vec<(String, Vec<u8>)> {
    use windows_sys::Win32::Security::Credentials::{CredEnumerateW, CredFree, CREDENTIALW};
    let filter: Vec<u16> = format!("{prefix}*").encode_utf16().chain([0]).collect();
    let mut count: u32 = 0;
    let mut list: *mut *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: `filter` is NUL-terminated; on success `list` holds `count` valid pointers until
    // `CredFree`, and every blob pointer is valid for its stated size.
    unsafe {
        if CredEnumerateW(filter.as_ptr(), 0, &mut count, &mut list) == 0 || list.is_null() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for i in 0..count as usize {
            let c = &**list.add(i);
            if c.TargetName.is_null() {
                continue;
            }
            let mut len = 0;
            while *c.TargetName.add(len) != 0 {
                len += 1;
            }
            let name = String::from_utf16_lossy(std::slice::from_raw_parts(c.TargetName, len));
            let blob = if c.CredentialBlob.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec()
            };
            out.push((name, blob));
        }
        CredFree(list as *const _);
        out
    }
}

#[cfg(not(windows))]
fn read_items(_prefix: &str) -> Vec<(String, Vec<u8>)> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOGIN: &str =
        r#"{"claudeAiOauth":{"accessToken":"placeholder-token","expiresAt":1797000000000}}"#;

    #[test]
    fn a_whole_item_is_read_as_utf8_or_utf16() {
        let utf16: Vec<u8> = LOGIN.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        let items = vec![
            (
                "Claude Code-credentials/claude-code-user".to_string(),
                LOGIN.as_bytes().to_vec(),
            ),
            (
                "Claude Code-credentials-1a2b/claude-code-user".to_string(),
                utf16,
            ),
        ];
        assert_eq!(assemble(&items), vec![LOGIN.to_string(), LOGIN.to_string()]);
    }

    #[test]
    fn pieces_are_joined_in_order_and_a_gap_drops_the_login() {
        let (a, b) = LOGIN.split_at(30);
        let (b, c) = b.split_at(25);
        let name = "Claude Code-credentials/claude-code-user";
        let items = vec![
            (format!("{name}#2"), c.as_bytes().to_vec()),
            (format!("{name}#m"), b"3".to_vec()),
            (format!("{name}#0"), a.as_bytes().to_vec()),
            (format!("{name}#1"), b.as_bytes().to_vec()),
        ];
        assert_eq!(assemble(&items), vec![LOGIN.to_string()]);
        // The bug in Claude Code 2.1.302: the index names a piece that was never written.
        let broken: Vec<_> = items.into_iter().filter(|i| !i.0.ends_with("#1")).collect();
        assert!(assemble(&broken).is_empty());
    }

    #[test]
    fn base64_blobs_and_junk() {
        use base64::Engine as _;
        let b64 = base64::engine::general_purpose::STANDARD.encode(LOGIN);
        let items = vec![
            ("Claude Code-credentials/x".to_string(), b64.into_bytes()),
            (
                "Claude Code-credentials/y".to_string(),
                b"not a login".to_vec(),
            ),
        ];
        assert_eq!(assemble(&items), vec![LOGIN.to_string()]);
    }
}

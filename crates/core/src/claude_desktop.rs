//! The login of the Claude desktop app on Windows, for the Claude limits and cloud sessions
//! requests when Claude Code runs inside the app.
//!
//! Claude Code started from the desktop app gets its login from the app, not from
//! `.credentials.json` or Credential Manager, so those can hold an old, expired login (or none)
//! while the app works. The app keeps its own OAuth tokens in `config.json` under
//! `oauth:tokenCacheV2` (older builds: `oauth:tokenCache`), encrypted the way Chromium's OSCrypt
//! does on Windows: `v10` + 12-byte nonce + AES-256-GCM ciphertext + 16-byte tag, base64; the
//! AES key is `os_crypt.encrypted_key` in the sibling `Local State` file, `DPAPI` + a blob only
//! the signed-in Windows user can unwrap.
//!
//! Read only: nothing is written, the app's login is never refreshed (the app does that itself),
//! and the token goes back to the caller for one request and is not kept. Other keys in
//! `config.json` are not read. macOS and Linux are not supported (on macOS the key sits in the
//! app's own Keychain item, which would ask for the user's password).
// Ported from Claude-Code-Usage-Monitor src/poller/claude_desktop.rs (MIT): where the app keeps
// its token cache, the cache keys and the cache entry format.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::env::{Env, Os};

/// Cache keys in `config.json`, newest first.
pub const TOKEN_CACHE_KEYS: [&str; 2] = ["oauth:tokenCacheV2", "oauth:tokenCache"];
const OS_CRYPT_PREFIX: &[u8] = b"v10";
const DPAPI_PREFIX: &[u8] = b"DPAPI";
const NONCE_LEN: usize = 12;
const TAG_LEN: usize = 16;

/// One login from the app's token cache.
#[derive(Debug, Clone, PartialEq)]
pub struct Login {
    pub token: String,
    /// UTC milliseconds; `None` when the entry has no expiry.
    pub expires_at: Option<i64>,
    /// The entry carries `user:profile` (needed by the usage and profile endpoints).
    pub profile: bool,
    /// The entry carries `user:inference`.
    pub inference: bool,
    /// The entry carries `user:sessions:claude_code` (needed by the cloud sessions endpoint).
    pub sessions: bool,
}

/// The app's data folders, the migrated one first: `%LOCALAPPDATA%\Claude-Data\claude_<id>`,
/// then `%APPDATA%\Claude` and the Microsoft Store folder
/// `%LOCALAPPDATA%\Packages\Claude_<id>\LocalCache\Roaming\Claude`, which updates can leave
/// behind with an old cache.
pub fn data_dirs(env: &Env) -> Vec<PathBuf> {
    if env.os != Os::Windows {
        return Vec::new();
    }
    let local = env.app_local_data();
    let mut out = Vec::new();
    let mut migrated = subdirs(&local.join("Claude-Data"), |n| {
        let n = n.to_ascii_lowercase();
        n.starts_with("claude_") || n.starts_with("anthropicpbc.claude_")
    });
    migrated.sort();
    out.extend(migrated);
    out.push(env.app_config().join("Claude"));
    let mut store = subdirs(&local.join("Packages"), |n| {
        n.to_ascii_lowercase().starts_with("claude_")
    });
    store.sort();
    out.extend(
        store
            .into_iter()
            .map(|d| d.join("LocalCache").join("Roaming").join("Claude")),
    );
    out
}

fn subdirs(dir: &Path, keep: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    rd.flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter(|e| keep(&e.file_name().to_string_lossy()))
        .map(|e| e.path())
        .collect()
}

/// Every login in the app's token caches on this machine (empty off Windows, when the app is
/// not installed or signed out, or when a cache cannot be decrypted).
pub fn logins(env: &Env) -> Vec<Login> {
    let mut out = Vec::new();
    for dir in data_dirs(env) {
        let Ok(config) = std::fs::read_to_string(dir.join("config.json")) else {
            continue;
        };
        let Ok(state) = std::fs::read_to_string(dir.join("Local State")) else {
            continue;
        };
        out.extend(read_cache(&config, &state, dpapi_unprotect));
    }
    out
}

/// The logins in one `config.json`, with the key from its `Local State`; `unwrap` removes the
/// DPAPI protection from the key (a parameter so tests can use a plain key).
pub fn read_cache(
    config: &str,
    local_state: &str,
    unwrap: impl Fn(&[u8]) -> Option<Vec<u8>>,
) -> Vec<Login> {
    let Ok(cfg) = serde_json::from_str::<Value>(config) else {
        return Vec::new();
    };
    let values: Vec<&str> = TOKEN_CACHE_KEYS
        .iter()
        .filter_map(|k| cfg.get(*k).and_then(Value::as_str))
        .filter(|v| !v.trim().is_empty())
        .collect();
    if values.is_empty() {
        return Vec::new();
    }
    let Some(key) = aes_key(local_state, unwrap) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for v in values {
        let Some(plain) = decrypt(&key, v) else {
            continue;
        };
        if let Ok(cache) = serde_json::from_slice::<Value>(&plain) {
            out.extend(entries(&cache));
        }
    }
    out
}

/// The AES key from `Local State`: base64 `os_crypt.encrypted_key`, `DPAPI` prefix removed,
/// then unwrapped.
fn aes_key(local_state: &str, unwrap: impl Fn(&[u8]) -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    use base64::Engine as _;
    let v: Value = serde_json::from_str(local_state).ok()?;
    let b64 = v.pointer("/os_crypt/encrypted_key")?.as_str()?;
    let raw = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .ok()?;
    let wrapped = raw.strip_prefix(DPAPI_PREFIX)?;
    let key = unwrap(wrapped)?;
    (key.len() == 32).then_some(key)
}

/// One cache value: base64 of `v10` + nonce + ciphertext + tag, AES-256-GCM without extra data.
pub fn decrypt(key: &[u8], value: &str) -> Option<Vec<u8>> {
    use aws_lc_rs::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
    use base64::Engine as _;
    let raw = base64::engine::general_purpose::STANDARD
        .decode(value.trim())
        .ok()?;
    let body = raw.strip_prefix(OS_CRYPT_PREFIX)?;
    if body.len() < NONCE_LEN + TAG_LEN {
        return None;
    }
    let (nonce, sealed) = body.split_at(NONCE_LEN);
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).ok()?);
    let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
    let mut buf = sealed.to_vec();
    let plain = key.open_in_place(nonce, Aad::empty(), &mut buf).ok()?;
    Some(plain.to_vec())
}

/// The entries of a decrypted cache: keys `<install>:<user>:<base url>:<scopes>`, values
/// `{ "token", "expiresAt" }`. Entries for another API host are skipped.
pub fn entries(cache: &Value) -> Vec<Login> {
    let Some(map) = cache.as_object() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (k, v) in map {
        if k.contains("://") && !k.contains("://api.anthropic.com") {
            continue;
        }
        let Some(token) = v
            .get("token")
            .or(v.get("accessToken"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
        else {
            continue;
        };
        let expires_at = crate::util::json_ts(v.get("expiresAt"));
        out.push(Login {
            token: token.to_string(),
            expires_at,
            profile: k.contains("user:profile"),
            inference: k.contains("user:inference"),
            sessions: k.contains("user:sessions"),
        });
    }
    out
}

#[cfg(windows)]
fn dpapi_unprotect(blob: &[u8]) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptUnprotectData, CRYPT_INTEGER_BLOB};
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(blob.len()).ok()?,
        pbData: blob.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    // SAFETY: `input` points at `blob` for its length and is only read; on success `output`
    // holds a buffer allocated by the system that is copied and then freed with `LocalFree`.
    unsafe {
        if CryptUnprotectData(
            &input,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            &mut output,
        ) == 0
            || output.pbData.is_null()
        {
            return None;
        }
        let key = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData as _);
        Some(key)
    }
}

#[cfg(not(windows))]
fn dpapi_unprotect(_blob: &[u8]) -> Option<Vec<u8>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;
    use serde_json::json;

    const KEY: [u8; 32] = [7; 32];

    fn seal(key: &[u8], plain: &[u8], nonce: [u8; 12]) -> String {
        use aws_lc_rs::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
        let k = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).unwrap());
        let mut buf = plain.to_vec();
        k.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut buf)
            .unwrap();
        let mut raw = b"v10".to_vec();
        raw.extend(nonce);
        raw.extend(buf);
        base64::engine::general_purpose::STANDARD.encode(raw)
    }

    /// A `Local State` whose "DPAPI" blob is the key itself, with an unwrap that returns it.
    fn local_state() -> String {
        let mut wrapped = b"DPAPI".to_vec();
        wrapped.extend(KEY);
        json!({ "os_crypt": { "encrypted_key":
            base64::engine::general_purpose::STANDARD.encode(wrapped) } })
        .to_string()
    }

    fn plain_unwrap(b: &[u8]) -> Option<Vec<u8>> {
        Some(b.to_vec())
    }

    #[test]
    fn the_cache_is_decrypted_and_entries_are_read() {
        let cache = json!({
            "inst:user:https://api.anthropic.com:user:profile user:inference":
                { "token": "placeholder-a", "expiresAt": 1_797_000_000_000_i64 },
            "inst:user:https://api.anthropic.com:user:inference user:sessions:claude_code":
                { "token": "placeholder-b", "expiresAt": 1_797_000_100_000_i64 },
            "inst:user:https://api-staging.example.com:user:profile":
                { "token": "placeholder-c", "expiresAt": 1_797_000_000_000_i64 },
            "inst:user:https://api.anthropic.com:user:profile": { "token": "" }
        });
        let config = json!({
            "oauth:tokenCacheV2": seal(&KEY, cache.to_string().as_bytes(), [1; 12]),
            "oauth:tokenCache": "",
            "other": "ignored"
        })
        .to_string();
        let mut got = read_cache(&config, &local_state(), plain_unwrap);
        got.sort_by(|a, b| a.token.cmp(&b.token));
        assert_eq!(
            got,
            vec![
                Login {
                    token: "placeholder-a".into(),
                    expires_at: Some(1_797_000_000_000),
                    profile: true,
                    inference: true,
                    sessions: false,
                },
                Login {
                    token: "placeholder-b".into(),
                    expires_at: Some(1_797_000_100_000),
                    profile: false,
                    inference: true,
                    sessions: true,
                },
            ]
        );
    }

    #[test]
    fn both_cache_keys_are_read() {
        let one = |t: &str| {
            json!({ "i:u:https://api.anthropic.com:user:profile":
                { "token": t, "expiresAt": 1 } })
            .to_string()
        };
        let config = json!({
            "oauth:tokenCacheV2": seal(&KEY, one("placeholder-new").as_bytes(), [2; 12]),
            "oauth:tokenCache": seal(&KEY, one("placeholder-old").as_bytes(), [3; 12]),
        })
        .to_string();
        let got: Vec<String> = read_cache(&config, &local_state(), plain_unwrap)
            .into_iter()
            .map(|l| l.token)
            .collect();
        assert_eq!(got, vec!["placeholder-new", "placeholder-old"]);
    }

    #[test]
    fn a_wrong_key_tampering_or_junk_give_nothing() {
        let cache = json!({ "i:u:user:profile": { "token": "placeholder" } }).to_string();
        let sealed = seal(&KEY, cache.as_bytes(), [4; 12]);
        assert!(decrypt(&KEY, &sealed).is_some());
        assert!(decrypt(&[8; 32], &sealed).is_none());
        let mut raw = base64::engine::general_purpose::STANDARD
            .decode(&sealed)
            .unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 1;
        let tampered = base64::engine::general_purpose::STANDARD.encode(raw);
        assert!(decrypt(&KEY, &tampered).is_none());
        assert!(decrypt(&KEY, "not base64 at all!").is_none());
        assert!(decrypt(&KEY, "djEwAAAA").is_none());
        // No DPAPI prefix, a short key, or an unwrap that fails: no logins.
        let config = json!({ "oauth:tokenCacheV2": sealed }).to_string();
        let bad_state = json!({ "os_crypt": { "encrypted_key": "AAAA" } }).to_string();
        assert!(read_cache(&config, &bad_state, plain_unwrap).is_empty());
        assert!(read_cache(&config, &local_state(), |_| None).is_empty());
        assert!(read_cache(&config, &local_state(), |_| Some(vec![1; 16])).is_empty());
        assert!(read_cache("{}", &local_state(), plain_unwrap).is_empty());
        assert!(read_cache("junk", &local_state(), plain_unwrap).is_empty());
    }

    /// The real DPAPI round trip: a key protected for this Windows user is unwrapped.
    #[cfg(windows)]
    #[test]
    fn dpapi_unwraps_a_key_protected_for_this_user() {
        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CRYPT_INTEGER_BLOB};
        let input = CRYPT_INTEGER_BLOB {
            cbData: KEY.len() as u32,
            pbData: KEY.as_ptr() as *mut u8,
        };
        let mut out = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };
        // SAFETY: `input` is read only; `out` is copied and freed with `LocalFree`.
        let wrapped = unsafe {
            assert_ne!(
                CryptProtectData(
                    &input,
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    0,
                    &mut out,
                ),
                0
            );
            let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            LocalFree(out.pbData as _);
            v
        };
        assert_ne!(wrapped, KEY.to_vec());
        assert_eq!(dpapi_unprotect(&wrapped), Some(KEY.to_vec()));
        // The whole path with the real unwrap.
        let mut state_blob = b"DPAPI".to_vec();
        state_blob.extend(&wrapped);
        let state = json!({ "os_crypt": { "encrypted_key":
            base64::engine::general_purpose::STANDARD.encode(state_blob) } })
        .to_string();
        let cache = json!({ "i:u:https://api.anthropic.com:user:profile":
            { "token": "placeholder", "expiresAt": 1 } })
        .to_string();
        let config =
            json!({ "oauth:tokenCacheV2": seal(&KEY, cache.as_bytes(), [5; 12]) }).to_string();
        let got = read_cache(&config, &state, dpapi_unprotect);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].token, "placeholder");
    }

    #[test]
    fn data_folders_on_windows_only() {
        let d = tempfile::tempdir().unwrap();
        let env = Env::with_home(d.path(), Os::Windows);
        let local = env.app_local_data();
        std::fs::create_dir_all(local.join("Claude-Data/claude_pzs8sxrjxfjjc")).unwrap();
        std::fs::create_dir_all(local.join("Claude-Data/unrelated")).unwrap();
        std::fs::create_dir_all(local.join("Packages/Claude_pzs8sxrjxfjjc")).unwrap();
        let dirs = data_dirs(&env);
        assert_eq!(
            dirs,
            vec![
                local.join("Claude-Data/claude_pzs8sxrjxfjjc"),
                env.app_config().join("Claude"),
                local.join("Packages/Claude_pzs8sxrjxfjjc/LocalCache/Roaming/Claude"),
            ]
        );
        assert!(data_dirs(&Env::with_home(d.path(), Os::MacOs)).is_empty());
        assert!(data_dirs(&Env::with_home(d.path(), Os::Linux)).is_empty());
    }
}

//! Write [MyAIStats](https://github.com/The-Thomas-Studios/MyAIStats) source plugins in Rust.
//!
//! A plugin is a WebAssembly component implementing the `myaistats:source@0.1.0` world
//! (`wit/source.wit`). It gets the bytes the host read from log files and returns usage events:
//! numbers, a model id, a session id, a project path and a timestamp. It has no filesystem,
//! network, clock or environment access.
//!
//! ```ignore
//! use myaistats_plugin_sdk::{export_plugin, lines, Plugin, PluginInfo, ParseResult, UsageEvent};
//!
//! struct MyTool;
//!
//! impl Plugin for MyTool {
//!     fn describe() -> PluginInfo {
//!         PluginInfo::new("my-tool", "My Tool", "0.1.0", &["**/*.log"])
//!     }
//!     fn parse(bytes: Vec<u8>, state: Vec<u8>) -> Result<ParseResult, String> {
//!         Ok(lines(&bytes, state, |line| {
//!             // Turn one line into an event, or None to skip it.
//!             let _ = line;
//!             None
//!         }))
//!     }
//! }
//!
//! export_plugin!(MyTool);
//! ```
//!
//! Build with `cargo build --release --target wasm32-wasip2`; the `.wasm` file in
//! `target/wasm32-wasip2/release/` is the plugin.

/// Generated bindings of `wit/source.wit`.
#[doc(hidden)]
pub mod bindings {
    wit_bindgen::generate!({
        world: "source",
        path: "wit",
        pub_export_macro: true,
        export_macro_name: "export_plugin",
        default_bindings_module: "myaistats_plugin_sdk::bindings",
    });
}

/// `export_plugin!(MyType)` exports `MyType` (which implements [`Plugin`]) as the component.
pub use bindings::export_plugin;
pub use bindings::myaistats::source::types::{ParseResult, PluginInfo, UsageEvent};
/// The trait a plugin implements: `describe` and `parse`.
pub use bindings::Guest as Plugin;

impl PluginInfo {
    pub fn new(id: &str, name: &str, version: &str, globs: &[&str]) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            version: version.into(),
            globs: globs.iter().map(|g| g.to_string()).collect(),
        }
    }
}

impl UsageEvent {
    /// An event with no tokens yet; set the buckets you know.
    pub fn new(id: impl Into<String>, timestamp_ms: i64, model: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            timestamp_ms,
            model: model.into(),
            session_id: None,
            project_path: None,
            input: 0,
            output: 0,
            reasoning: 0,
            cache_read: 0,
            cache_write_5m: 0,
            cache_write_1h: 0,
            cost_usd: None,
        }
    }
}

/// Split appended bytes into complete lines. `state` is what the previous call returned (the
/// unfinished last line); `on_line` gets each complete, non-empty line without its line end.
/// The unfinished tail goes back to the host as the new state.
pub fn lines(
    bytes: &[u8],
    state: Vec<u8>,
    mut on_line: impl FnMut(&[u8]) -> Option<UsageEvent>,
) -> ParseResult {
    let mut events = Vec::new();
    let mut carry = state;
    let mut rest = bytes;
    while let Some(nl) = rest.iter().position(|&b| b == b'\n') {
        let (line, tail) = rest.split_at(nl);
        rest = &tail[1..];
        let full: &[u8] = if carry.is_empty() {
            line
        } else {
            carry.extend_from_slice(line);
            &carry
        };
        let trimmed = trim(full);
        if !trimmed.is_empty() {
            if let Some(e) = on_line(trimmed) {
                events.push(e);
            }
        }
        carry.clear();
    }
    carry.extend_from_slice(rest);
    ParseResult {
        events,
        state: carry,
    }
}

fn trim(mut b: &[u8]) -> &[u8] {
    while let [first, tail @ ..] = b {
        if first.is_ascii_whitespace() {
            b = tail;
        } else {
            break;
        }
    }
    while let [head @ .., last] = b {
        if last.is_ascii_whitespace() {
            b = head;
        } else {
            break;
        }
    }
    b
}

/// Short stable hash (FNV-1a, 64-bit, hex) for event ids derived from content.
pub fn hash_id(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// Parse an RFC 3339 / ISO 8601 UTC timestamp (`2026-03-18T09:30:00Z`, with optional
/// fraction and `+hh:mm` offset) or epoch seconds / milliseconds into UTC milliseconds.
pub fn parse_timestamp(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Ok(n) = s.parse::<f64>() {
        if !n.is_finite() || n <= 0.0 {
            return None;
        }
        return Some(if n > 1e11 {
            n as i64
        } else {
            (n * 1000.0) as i64
        });
    }
    let b = s.as_bytes();
    let num = |r: core::ops::Range<usize>| -> Option<i64> {
        let t = s.get(r)?;
        t.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| t.parse().ok())?
    };
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (mut h, mut mi, mut sec, mut ms) = (0, 0, 0, 0);
    let mut i = 10;
    if b.len() > 10 {
        if !matches!(b[10], b'T' | b't' | b' ') || b.len() < 19 {
            return None;
        }
        h = num(11..13)?;
        mi = num(14..16)?;
        sec = num(17..19)?;
        i = 19;
        if b.get(i) == Some(&b'.') {
            let start = i + 1;
            let mut j = start;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            let frac = &s[start..j.min(start + 3)];
            ms = format!("{frac:0<3}").parse().ok()?;
            i = j;
        }
    }
    let offset_min = match b.get(i) {
        None | Some(b'Z') | Some(b'z') => 0,
        Some(sign @ (b'+' | b'-')) => {
            let oh = num(i + 1..i + 3)?;
            let om = num(i + 4..i + 6).or_else(|| num(i + 3..i + 5))?;
            let m = oh * 60 + om;
            if *sign == b'+' {
                m
            } else {
                -m
            }
        }
        _ => return None,
    };
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let days = days_from_civil(y, mo, d);
    Some((((days * 24 + h) * 60 + mi - offset_min) * 60 + sec) * 1000 + ms)
}

/// Days since 1970-01-01 (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_carry_the_unfinished_tail() {
        let mut seen = Vec::new();
        let r = lines(b"one\ntw", Vec::new(), |l| {
            seen.push(l.to_vec());
            None
        });
        assert_eq!(r.state, b"tw");
        let r = lines(b"o\r\n\nthree\n", r.state, |l| {
            seen.push(l.to_vec());
            None
        });
        assert!(r.state.is_empty());
        assert_eq!(seen, [b"one".to_vec(), b"two".to_vec(), b"three".to_vec()]);
    }

    #[test]
    fn timestamps() {
        assert_eq!(
            parse_timestamp("2026-03-18T09:30:00Z"),
            Some(1_773_826_200_000)
        );
        assert_eq!(
            parse_timestamp("2026-03-18T10:30:00.250+01:00"),
            Some(1_773_826_200_250)
        );
        assert_eq!(
            parse_timestamp("2026-03-18 09:30:00"),
            Some(1_773_826_200_000)
        );
        assert_eq!(parse_timestamp("1773826200"), Some(1_773_826_200_000));
        assert_eq!(parse_timestamp("1773826200250"), Some(1_773_826_200_250));
        assert_eq!(parse_timestamp("2026-03-18"), Some(1_773_792_000_000));
        assert_eq!(parse_timestamp("yesterday"), None);
        assert_eq!(parse_timestamp("2026-13-01T00:00:00Z"), None);
    }

    #[test]
    fn hash_is_stable() {
        assert_eq!(hash_id(b"a"), "af63dc4c8601ec8c");
    }
}

//! Small helpers: file fingerprints, incremental line reading, timestamps, lenient JSON access.

use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use crate::model::FileCursor;

const HEAD_BYTES: usize = 4096;

/// (size, mtime in UTC ms) of a file.
pub fn file_meta(path: &Path) -> std::io::Result<(u64, i64)> {
    let md = std::fs::metadata(path)?;
    let mtime = md
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    Ok((md.len(), mtime))
}

/// Hex SHA-256 prefix of the first 4 KiB of a file; detects rewrites and rotation.
pub fn head_hash(path: &Path) -> String {
    let mut buf = vec![0u8; HEAD_BYTES];
    let n = File::open(path)
        .and_then(|mut f| {
            let mut total = 0;
            loop {
                let r = f.read(&mut buf[total..])?;
                if r == 0 {
                    break;
                }
                total += r;
                if total == buf.len() {
                    break;
                }
            }
            Ok(total)
        })
        .unwrap_or(0);
    hash_hex(&buf[..n])
}

pub fn hash_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// Decide where to resume an append-only text file.
///
/// Returns `Some(offset)` to continue from a previous cursor, or `None` when the file must be
/// re-read from the start (first scan, shrunk, or its first bytes changed).
pub fn resume_offset(path: &Path, prev: Option<&FileCursor>) -> Option<u64> {
    let prev = prev?;
    let (size, _) = file_meta(path).ok()?;
    if size < prev.offset || prev.offset == 0 {
        return None;
    }
    // The head hash covers the first 4 KiB; while the file is smaller than that, appended
    // bytes change it, so compare only the prefix that existed before.
    let current = if prev.size < HEAD_BYTES as u64 {
        partial_head_hash(path, prev.size as usize)
    } else {
        head_hash(path)
    };
    if current != prev.head_hash {
        return None;
    }
    Some(prev.offset)
}

fn partial_head_hash(path: &Path, len: usize) -> String {
    let mut buf = vec![0u8; len.min(HEAD_BYTES)];
    let n = File::open(path)
        .and_then(|mut f| f.read(&mut buf))
        .unwrap_or(0);
    // Read may return short; loop for completeness.
    let mut total = n;
    if total < buf.len() {
        if let Ok(mut f) = File::open(path) {
            total = 0;
            while total < buf.len() {
                match f.read(&mut buf[total..]) {
                    Ok(0) | Err(_) => break,
                    Ok(r) => total += r,
                }
            }
        }
    }
    hash_hex(&buf[..total])
}

/// Build a cursor for a text file after `consumed` bytes were processed.
pub fn text_cursor(path: &Path, consumed: u64, state: serde_json::Value) -> FileCursor {
    let (size, mtime_ms) = file_meta(path).unwrap_or((0, 0));
    let head_hash = if size < HEAD_BYTES as u64 {
        partial_head_hash(path, size as usize)
    } else {
        head_hash(path)
    };
    FileCursor {
        offset: consumed,
        size,
        mtime_ms,
        head_hash,
        state,
    }
}

/// Cursor for files that are always re-read whole (JSON documents, SQLite databases).
pub fn whole_file_cursor(path: &Path) -> FileCursor {
    let (size, mtime_ms) = file_meta(path).unwrap_or((0, 0));
    // Include the WAL so SQLite changes are noticed.
    let wal = wal_path(path);
    let (wal_size, wal_mtime) = file_meta(&wal).unwrap_or((0, 0));
    FileCursor {
        offset: 0,
        size: size + wal_size,
        mtime_ms: mtime_ms.max(wal_mtime),
        head_hash: String::new(),
        state: serde_json::Value::Null,
    }
}

/// True when a whole-file source has not changed since `prev`.
pub fn whole_file_unchanged(path: &Path, prev: Option<&FileCursor>) -> bool {
    match prev {
        Some(p) => {
            let now = whole_file_cursor(path);
            now.size == p.size && now.mtime_ms == p.mtime_ms
        }
        None => false,
    }
}

pub fn wal_path(path: &Path) -> std::path::PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push("-wal");
    std::path::PathBuf::from(s)
}

/// Read complete lines of a text file starting at `offset`.
///
/// Calls `f(line_bytes)` for each complete (newline-terminated) line and returns the offset
/// just after the last complete line. A trailing partial line (still being written) is left
/// for the next run. Lines are never held all at once: memory use is one line.
pub fn read_lines_from(path: &Path, offset: u64, mut f: impl FnMut(&[u8])) -> std::io::Result<u64> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut reader = BufReader::with_capacity(256 * 1024, file);
    let mut consumed = offset;
    let mut line = Vec::with_capacity(8 * 1024);
    loop {
        line.clear();
        let n = reader.read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        if line.last() != Some(&b'\n') {
            // Incomplete last line: do not consume it.
            break;
        }
        consumed += n as u64;
        let trimmed = trim_ascii(&line);
        if !trimmed.is_empty() {
            f(trimmed);
        }
    }
    Ok(consumed)
}

/// Read every line of a zstd-compressed file (archives are immutable; no resume).
pub fn read_zst_lines(path: &Path, mut f: impl FnMut(&[u8])) -> std::io::Result<()> {
    let file = File::open(path)?;
    let decoder = zstd::stream::read::Decoder::new(file)?;
    let mut reader = BufReader::with_capacity(256 * 1024, decoder);
    let mut line = Vec::with_capacity(8 * 1024);
    loop {
        line.clear();
        let n = reader.read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        let trimmed = trim_ascii(&line);
        if !trimmed.is_empty() {
            f(trimmed);
        }
    }
    Ok(())
}

pub fn trim_ascii(b: &[u8]) -> &[u8] {
    let start = b
        .iter()
        .position(|c| !c.is_ascii_whitespace())
        .unwrap_or(b.len());
    let end = b
        .iter()
        .rposition(|c| !c.is_ascii_whitespace())
        .map(|i| i + 1)
        .unwrap_or(start);
    &b[start..end.max(start)]
}

/// Parse an RFC 3339 / ISO-8601 timestamp to UTC milliseconds.
pub fn parse_ts(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(s) {
        return Some(dt.timestamp_millis());
    }
    for fmt in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S",
    ] {
        if let Ok(ndt) = chrono::NaiveDateTime::parse_from_str(s, fmt) {
            return Some(ndt.and_utc().timestamp_millis());
        }
    }
    if let Ok(d) = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return d
            .and_hms_opt(0, 0, 0)
            .map(|n| n.and_utc().timestamp_millis());
    }
    None
}

/// Interpret a numeric epoch that may be seconds, milliseconds, microseconds or nanoseconds.
pub fn epoch_to_ms(v: f64) -> Option<i64> {
    if !v.is_finite() || v <= 0.0 {
        return None;
    }
    let ms = if v < 1e11 {
        v * 1000.0
    } else if v < 1e14 {
        v
    } else if v < 1e17 {
        v / 1000.0
    } else {
        v / 1_000_000.0
    };
    Some(ms as i64)
}

/// Timestamp from a JSON value that is either an RFC 3339 string or a numeric epoch.
pub fn json_ts(v: Option<&serde_json::Value>) -> Option<i64> {
    match v? {
        serde_json::Value::String(s) => {
            parse_ts(s).or_else(|| s.parse::<f64>().ok().and_then(epoch_to_ms))
        }
        serde_json::Value::Number(n) => n.as_f64().and_then(epoch_to_ms),
        _ => None,
    }
}

/// Lenient integer read: accepts numbers, numeric strings and floats; clamps at zero.
pub fn json_i64(v: Option<&serde_json::Value>) -> Option<i64> {
    match v? {
        serde_json::Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        serde_json::Value::String(s) => s.trim().parse::<f64>().ok().map(|f| f as i64),
        _ => None,
    }
}

pub fn json_u(v: Option<&serde_json::Value>) -> i64 {
    json_i64(v).unwrap_or(0).max(0)
}

pub fn json_f64(v: Option<&serde_json::Value>) -> Option<f64> {
    match v? {
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::String(s) => s
            .trim()
            .trim_start_matches('$')
            .replace(',', "")
            .parse()
            .ok(),
        _ => None,
    }
    .filter(|f: &f64| f.is_finite())
}

pub fn json_str(v: Option<&serde_json::Value>) -> Option<&str> {
    v?.as_str().map(str::trim).filter(|s| !s.is_empty())
}

/// First value among several keys.
pub fn first<'a>(v: &'a serde_json::Value, keys: &[&str]) -> Option<&'a serde_json::Value> {
    keys.iter().find_map(|k| v.get(*k).filter(|x| !x.is_null()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn reads_only_complete_lines() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.jsonl");
        std::fs::write(&p, b"{\"a\":1}\n{\"b\":2}\n{\"c\"").unwrap();
        let mut lines = Vec::new();
        let off = read_lines_from(&p, 0, |l| {
            lines.push(String::from_utf8_lossy(l).to_string())
        })
        .unwrap();
        assert_eq!(lines, vec!["{\"a\":1}", "{\"b\":2}"]);
        assert_eq!(off, 16);
        let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        f.write_all(b":3}\n").unwrap();
        let mut more = Vec::new();
        let off2 = read_lines_from(&p, off, |l| {
            more.push(String::from_utf8_lossy(l).to_string())
        })
        .unwrap();
        assert_eq!(more, vec!["{\"c\":3}"]);
        assert_eq!(off2, 24);
    }

    #[test]
    fn resume_detects_rewrite() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.jsonl");
        std::fs::write(&p, b"line1\n").unwrap();
        let c = text_cursor(&p, 6, serde_json::Value::Null);
        std::fs::write(&p, b"line1\nline2\n").unwrap();
        assert_eq!(resume_offset(&p, Some(&c)), Some(6));
        std::fs::write(&p, b"other\nline2\n").unwrap();
        assert_eq!(resume_offset(&p, Some(&c)), None);
    }

    #[test]
    fn timestamps() {
        assert_eq!(
            parse_ts("2025-01-10T10:00:00.000Z"),
            Some(1_736_503_200_000)
        );
        assert_eq!(epoch_to_ms(1_736_503_200.0), Some(1_736_503_200_000));
        assert_eq!(epoch_to_ms(1_736_503_200_000.0), Some(1_736_503_200_000));
    }
}

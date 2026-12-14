//! Antigravity (beta): per-conversation SQLite databases written by the Antigravity CLI
//! (`~/.gemini/antigravity-cli/conversations/<uuid>.db`) and the IDE
//! (`~/.gemini/antigravity/conversations/<uuid>.db`).
//!
// Ported from Tokscale crates/tokscale-core/src/sessions/antigravity_cli.rs and
// crates/tokscale-core/src/pricing/aliases.rs (MIT).
//
// Each `gen_metadata` row is one generation, a protobuf `GeneratorMetadata` blob. Only a few
// fields are read with a tiny wire-format reader:
//   #1 chatModel
//     #19 responseModel (string), #21 display label (string)
//     #9  generation info; #9.#4 = {seconds, nanos} timestamp (agy <= 1.1.17)
//     #4  ModelUsageStats: #1 model enum, #2 input, #3 output total, #4 cache write,
//         #5 cache read, #9 thinking, #10 response output, #11 response id
// `trajectory_metadata_blob`: #1.#1 workspace URI, #2 created-at timestamp.
// `steps` (step_type 15): #1 timestamp, #9.#11 response id, #20.#3 generation index.
//
// Simplification versus Tokscale: the inferred agy 1.1.18 `#9.#10` timestamp is not decoded;
// those rows are dated from the `steps` table, else the session created-at, else file mtime.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;

use super::{file_uri_to_path, infer_provider, normalize_project, parse_whole, short_hash, Source};
use crate::env::Env;
use crate::model::{FileCursor, ParseOutput, SourceId, Tokens, UsageEvent};
use crate::sqlite_ro;

const PARSER_VERSION: u32 = 1;

pub struct Antigravity;

impl Source for Antigravity {
    fn id(&self) -> SourceId {
        "antigravity"
    }
    fn display_name(&self) -> &'static str {
        "Antigravity"
    }
    fn discover(&self, env: &Env) -> Vec<PathBuf> {
        let g = super::gemini::gemini_home(env);
        // `antigravity-backup/` is deliberately not read.
        vec![
            g.join("antigravity-cli"),
            g.join("antigravity"),
            g.join("antigravity-ide"),
            env.app_config().join("orca").join("agy-sessions"),
        ]
    }
    fn watch_globs(&self) -> Vec<String> {
        vec![
            "conversations/*.db".into(),
            "conversations/implicit/*.db".into(),
            // Orca agent homes: agy-sessions/<agent>/conversations/*.db
            "*/conversations/*.db".into(),
        ]
    }
    fn max_depth(&self) -> usize {
        3
    }
    fn is_beta(&self) -> bool {
        true
    }
    fn subscription_billed(&self) -> bool {
        true
    }
    fn parser_version(&self) -> u32 {
        PARSER_VERSION
    }
    fn parse_file(&self, path: &Path, prev: Option<&FileCursor>) -> Result<ParseOutput> {
        parse_whole(path, prev, |out| parse_db(path, out))
    }
}

/// Antigravity's internal model ids → public model ids (from Tokscale's alias table).
const ALIASES: &[(&str, &str)] = &[
    ("model_placeholder_m26", "claude-opus-4-6"),
    ("model_placeholder_m35", "claude-sonnet-4-6"),
    ("model_placeholder_m36", "gemini-3.1-pro"),
    ("model_placeholder_m37", "gemini-3.1-pro"),
    ("model_placeholder_m16", "gemini-3.1-pro"),
    ("model_placeholder_m18", "gemini-3-flash-preview"),
    ("model_placeholder_m84", "gemini-3-flash-preview"),
    ("model_placeholder_m132", "gemini-3.5-flash-high"),
    ("model_placeholder_m133", "gemini-3.5-flash-high"),
    ("model_placeholder_m187", "gemini-3.5-flash-extra-low"),
    ("model_placeholder_m20", "gemini-3.5-flash-medium"),
    ("model_placeholder_m47", "gemini-3-flash-preview"),
    ("gemini-pro-default", "gemini-3.1-pro"),
    ("gemini-pro-agent", "gemini-3.1-pro"),
    ("gemini-3-flash-agent", "gemini-3.5-flash-high"),
    ("gemini-3-flash-b", "gemini-3.5-flash-high"),
    ("gemini-3.5-flash-low", "gemini-3.5-flash-medium"),
    ("gemini-flash-worker-agy", "gemini-4-hydrogen"),
    ("gemini-pro-orchestrator-neon", "gemini-4-neon"),
    ("gemini-pro-orchestrator-g1-pro", "gemini-4-argon"),
    ("gemini-pro-orchestrator-argon", "gemini-4-argon"),
    ("gemini-pro-orchestrator", "gemini-4-carbon"),
    ("model_placeholder_m669", "gemini-4-hydrogen"),
    ("model_placeholder_m537", "gemini-4-neon"),
    ("model_placeholder_m668", "gemini-4-argon"),
    ("model_placeholder_m681", "gemini-4-argon"),
    ("model_placeholder_m667", "gemini-4-carbon"),
    ("model_placeholder_m532", "gemini-4-neon"),
    ("model_placeholder_m533", "gemini-4-neon"),
    ("model_placeholder_m534", "gemini-4-neon"),
    ("model_placeholder_m535", "gemini-4-neon"),
    ("model_placeholder_m525", "gemini-4-hydrogen"),
    ("model_placeholder_m526", "gemini-4-hydrogen"),
    ("model_placeholder_m527", "gemini-4-hydrogen"),
    ("model_placeholder_m528", "gemini-4-hydrogen"),
    ("model_placeholder_m427", "gemini-4-carbon"),
    ("model_placeholder_m437", "gemini-4-carbon"),
    ("model_placeholder_m438", "gemini-4-carbon"),
    ("model_placeholder_m417", "gemini-4-argon"),
    ("model_placeholder_m418", "gemini-4-argon"),
    ("model_placeholder_m419", "gemini-4-argon"),
    ("model_openai_gpt_oss_120b_medium", "gpt-oss-120b-medium"),
];

pub fn resolve_alias(model: &str) -> Option<&'static str> {
    let l = model.trim().to_ascii_lowercase();
    ALIASES.iter().find(|(k, _)| *k == l).map(|(_, v)| *v)
}

fn canonical(model: &str) -> String {
    resolve_alias(model)
        .map(str::to_string)
        .unwrap_or_else(|| model.to_string())
}

/// The generic router label names no model.
fn is_routing_label(model: &str) -> bool {
    model.trim().eq_ignore_ascii_case("gemini-default")
}

fn display_label_to_model(label: &str) -> Option<&'static str> {
    match label.trim() {
        "Gemini 3.5 Flash (Low)" => Some("gemini-3.5-flash-extra-low"),
        "Gemini 3.5 Flash (Medium)" => Some("gemini-3.5-flash-medium"),
        "Gemini 3.5 Flash (High)" => Some("gemini-3.5-flash-high"),
        _ => None,
    }
}

/// Model ids recovered from the rest of a conversation for rows missing `#19`.
#[derive(Default)]
struct SessionModels {
    by_label: HashMap<String, String>,
    sole: Option<String>,
}

impl SessionModels {
    fn from_blobs<'a>(blobs: impl Iterator<Item = &'a [u8]>) -> Self {
        let mut by_label: HashMap<&str, Option<&str>> = HashMap::new();
        let mut distinct: HashSet<&str> = HashSet::new();
        let mut unresolved: Vec<&str> = Vec::new();
        for blob in blobs {
            let Some(cm) = pb::message(blob, 1) else {
                continue;
            };
            let label = pb::non_empty_str(cm, 21);
            let Some(model) = pb::non_empty_str(cm, 19).filter(|m| !is_routing_label(m)) else {
                unresolved.extend(label);
                continue;
            };
            distinct.insert(model);
            if let Some(label) = label {
                by_label
                    .entry(label)
                    .and_modify(|r| {
                        if let Some(existing) = *r {
                            if canonical(existing) != canonical(model) {
                                *r = None;
                            }
                        }
                    })
                    .or_insert(Some(model));
            }
        }
        let by_label: HashMap<String, String> = by_label
            .into_iter()
            .filter_map(|(l, m)| Some((l.to_string(), m?.to_string())))
            .collect();
        let all_identified = unresolved.iter().all(|l| by_label.contains_key(*l));
        let sole = (distinct.len() == 1 && all_identified)
            .then(|| distinct.iter().next().map(|m| m.to_string()))
            .flatten();
        Self { by_label, sole }
    }

    fn recover(&self, cm: &[u8]) -> Option<&str> {
        match pb::non_empty_str(cm, 21) {
            Some(label) => self.by_label.get(label).map(String::as_str),
            None => self.sole.as_deref(),
        }
    }
}

fn proto_ts_ms(ts: &[u8]) -> Option<i64> {
    let secs = i64::try_from(pb::varint(ts, 1)?).ok()?;
    let nanos = i64::try_from(pb::varint(ts, 2).unwrap_or(0)).ok()?;
    if !(0..=999_999_999).contains(&nanos) {
        return None;
    }
    secs.checked_mul(1000)?
        .checked_add(nanos / 1_000_000)
        .filter(|&ms| ms > 0)
}

fn parse_db(path: &Path, out: &mut ParseOutput) -> Result<()> {
    let db = sqlite_ro::open(path)?;
    if !sqlite_ro::has_table(&db, "gen_metadata") {
        out.warnings.push("no gen_metadata table".into());
        return Ok(());
    }
    let session = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("unknown")
        .to_string();
    let mtime = crate::util::file_meta(path).map(|m| m.1).unwrap_or(0);

    // Session created-at and workspace.
    let meta: Option<Vec<u8>> = if sqlite_ro::has_table(&db, "trajectory_metadata_blob") {
        db.query_row(
            "SELECT data FROM trajectory_metadata_blob LIMIT 1",
            [],
            |r| r.get(0),
        )
        .ok()
    } else {
        None
    };
    let created = meta
        .as_deref()
        .and_then(|b| pb::message(b, 2))
        .and_then(proto_ts_ms);
    let project = meta
        .as_deref()
        .and_then(|b| pb::message(b, 1))
        .and_then(|f| pb::str_field(f, 1))
        .and_then(file_uri_to_path)
        .and_then(|p| normalize_project(&p));
    let fallback_ts = created.unwrap_or(mtime);

    // Per-turn timestamps from the steps table.
    let mut by_resp: HashMap<String, i64> = HashMap::new();
    let mut by_idx: HashMap<i64, i64> = HashMap::new();
    if sqlite_ro::has_table(&db, "steps") {
        let mut st =
            db.prepare("SELECT metadata FROM steps WHERE step_type = 15 AND metadata IS NOT NULL")?;
        let rows = st.query_map([], |r| r.get::<_, Vec<u8>>(0))?;
        for blob in rows.flatten() {
            let Some(ts) = pb::message(&blob, 1).and_then(proto_ts_ms) else {
                continue;
            };
            if let Some(id) = pb::message(&blob, 9).and_then(|m| pb::non_empty_str(m, 11)) {
                by_resp.insert(id.trim().to_string(), ts);
            }
            if let Some(i) = pb::message(&blob, 20).and_then(|m| pb::varint(m, 3)) {
                if let Ok(i) = i64::try_from(i) {
                    by_idx.insert(i, ts);
                }
            }
        }
    }

    let mut st = db.prepare("SELECT idx, data FROM gen_metadata ORDER BY idx")?;
    let rows: Vec<(Option<i64>, Vec<u8>)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .flatten()
        .collect();
    let models = SessionModels::from_blobs(rows.iter().map(|(_, b)| b.as_slice()));
    let mut seen = HashSet::new();

    for (n, (idx, blob)) in rows.iter().enumerate() {
        let Some(cm) = pb::message(blob, 1) else {
            out.skipped.malformed += 1;
            continue;
        };
        let Some(usage) = pb::message(cm, 4) else {
            out.skipped.no_usage += 1;
            continue;
        };
        let v = |f| i64::try_from(pb::varint(usage, f).unwrap_or(0)).unwrap_or(i64::MAX);
        let (input, total_out, cw, cr, thinking, resp_out) = (v(2), v(3), v(4), v(5), v(9), v(10));
        let output = if resp_out > 0 {
            resp_out
        } else {
            total_out.saturating_sub(thinking).max(0)
        };
        let tokens = Tokens {
            input,
            output,
            reasoning: thinking,
            cache_read: cr,
            cache_write_5m: cw,
            cache_write_1h: 0,
        };
        if tokens.is_zero() {
            out.skipped.zero_tokens += 1;
            continue;
        }
        let resp_id = pb::non_empty_str(usage, 11).map(|s| s.trim().to_string());
        if let Some(id) = &resp_id {
            if !seen.insert(id.clone()) {
                out.skipped.duplicate += 1;
                continue;
            }
        }
        let ts = pb::message(cm, 9)
            .and_then(|g| pb::message(g, 4))
            .and_then(proto_ts_ms)
            .or_else(|| resp_id.as_ref().and_then(|id| by_resp.get(id).copied()))
            .or_else(|| idx.and_then(|i| by_idx.get(&i).copied()))
            .unwrap_or(fallback_ts);

        let response_model = pb::non_empty_str(cm, 19);
        let enum_model = pb::varint(usage, 1)
            .filter(|&e| e > 1000)
            .map(|e| format!("model_placeholder_m{}", e - 1000))
            .filter(|m| resolve_alias(m).is_some());
        let raw = response_model
            .filter(|m| !is_routing_label(m))
            .or_else(|| models.recover(cm))
            .or_else(|| pb::non_empty_str(cm, 21).and_then(display_label_to_model))
            .map(str::to_string)
            .or(enum_model)
            .or_else(|| response_model.map(str::to_string))
            .unwrap_or_else(|| "unknown".into());
        let model = canonical(&raw);

        let key = match (&resp_id, idx) {
            (Some(id), _) => format!("antigravity:{session}:{id}"),
            (None, Some(i)) => format!("antigravity:{session}:idx:{i}"),
            (None, None) => format!(
                "antigravity:{session}:n:{n}:{}",
                short_hash(&[&format!("{blob:?}")])
            ),
        };
        let mut e = UsageEvent::new("antigravity", key, &model, ts);
        e.session_id = Some(session.clone());
        e.project_path = project.clone();
        e.tokens = tokens;
        e.provider = infer_provider(&model).or_else(|| Some("google".into()));
        out.events.push(e);
    }
    Ok(())
}

/// Minimal protobuf wire-format reader (no schema).
pub(crate) mod pb {
    enum Wire<'a> {
        Varint(u64),
        Len(&'a [u8]),
        Other,
    }

    struct Reader<'a> {
        buf: &'a [u8],
        pos: usize,
    }

    impl<'a> Reader<'a> {
        fn varint(&mut self) -> Option<u64> {
            let mut r = 0u64;
            let mut shift = 0;
            loop {
                let b = *self.buf.get(self.pos)?;
                self.pos += 1;
                r |= u64::from(b & 0x7f) << shift;
                if b & 0x80 == 0 {
                    return Some(r);
                }
                shift += 7;
                if shift >= 64 {
                    return None;
                }
            }
        }
        fn skip(&mut self, n: usize) -> Option<&'a [u8]> {
            let end = self.pos.checked_add(n).filter(|&e| e <= self.buf.len())?;
            let s = &self.buf[self.pos..end];
            self.pos = end;
            Some(s)
        }
        fn next(&mut self) -> Option<(u64, Wire<'a>)> {
            if self.pos >= self.buf.len() {
                return None;
            }
            let tag = self.varint()?;
            let w = match tag & 7 {
                0 => Wire::Varint(self.varint()?),
                1 => {
                    self.skip(8)?;
                    Wire::Other
                }
                2 => {
                    let n = usize::try_from(self.varint()?).ok()?;
                    Wire::Len(self.skip(n)?)
                }
                5 => {
                    self.skip(4)?;
                    Wire::Other
                }
                _ => return None,
            };
            Some((tag >> 3, w))
        }
    }

    pub fn message(buf: &[u8], field: u64) -> Option<&[u8]> {
        let mut r = Reader { buf, pos: 0 };
        while let Some((f, w)) = r.next() {
            if let (true, Wire::Len(b)) = (f == field, w) {
                return Some(b);
            }
        }
        None
    }

    pub fn varint(buf: &[u8], field: u64) -> Option<u64> {
        let mut r = Reader { buf, pos: 0 };
        while let Some((f, w)) = r.next() {
            if let (true, Wire::Varint(v)) = (f == field, w) {
                return Some(v);
            }
        }
        None
    }

    pub fn str_field(buf: &[u8], field: u64) -> Option<&str> {
        message(buf, field).and_then(|b| std::str::from_utf8(b).ok())
    }

    pub fn non_empty_str(buf: &[u8], field: u64) -> Option<&str> {
        str_field(buf, field).filter(|s| !s.trim().is_empty())
    }

    /// Test helpers: build protobuf bytes.
    #[cfg(test)]
    pub mod enc {
        pub fn varint(mut v: u64, out: &mut Vec<u8>) {
            loop {
                let b = (v & 0x7f) as u8;
                v >>= 7;
                if v == 0 {
                    out.push(b);
                    return;
                }
                out.push(b | 0x80);
            }
        }
        pub fn vfield(field: u64, v: u64, out: &mut Vec<u8>) {
            varint(field << 3, out);
            varint(v, out);
        }
        pub fn lfield(field: u64, bytes: &[u8], out: &mut Vec<u8>) {
            varint((field << 3) | 2, out);
            varint(bytes.len() as u64, out);
            out.extend_from_slice(bytes);
        }
        pub fn ts(secs: u64) -> Vec<u8> {
            let mut t = Vec::new();
            vfield(1, secs, &mut t);
            t
        }
    }
}

#[cfg(test)]
mod tests {
    use super::pb::enc::*;
    use super::*;

    fn gen(
        model: Option<&str>,
        label: Option<&str>,
        usage: &[(u64, u64)],
        resp: Option<&str>,
        secs: Option<u64>,
    ) -> Vec<u8> {
        let mut u = Vec::new();
        for &(f, v) in usage {
            vfield(f, v, &mut u);
        }
        if let Some(r) = resp {
            lfield(11, r.as_bytes(), &mut u);
        }
        let mut cm = Vec::new();
        lfield(4, &u, &mut cm);
        if let Some(s) = secs {
            let mut g = Vec::new();
            lfield(4, &ts(s), &mut g);
            lfield(9, &g, &mut cm);
        }
        if let Some(m) = model {
            lfield(19, m.as_bytes(), &mut cm);
        }
        if let Some(l) = label {
            lfield(21, l.as_bytes(), &mut cm);
        }
        let mut b = Vec::new();
        lfield(1, &cm, &mut b);
        b
    }

    fn make_db(path: &Path) {
        let c = rusqlite::Connection::open(path).unwrap();
        c.execute_batch(
            "CREATE TABLE gen_metadata(idx INTEGER, data BLOB);
             CREATE TABLE trajectory_metadata_blob(data BLOB);
             CREATE TABLE steps(step_type INTEGER, metadata BLOB);",
        )
        .unwrap();
        let mut meta = Vec::new();
        let mut folder = Vec::new();
        lfield(1, b"file:///home/demo/agy%20app", &mut folder);
        lfield(1, &folder, &mut meta);
        lfield(2, &ts(1_736_400_000), &mut meta);
        c.execute("INSERT INTO trajectory_metadata_blob VALUES(?1)", [&meta])
            .unwrap();
        let rows = [
            // Old layout: explicit timestamp, thinking + response output.
            gen(
                Some("gemini-pro-agent"),
                Some("Gemini 3.1 Pro (High)"),
                &[(2, 1000), (3, 300), (5, 50), (9, 100), (10, 200)],
                Some("r1"),
                Some(1_736_500_000),
            ),
            // Missing #19: recovered from the label; dated from steps by response id.
            gen(
                None,
                Some("Gemini 3.1 Pro (High)"),
                &[(2, 10), (3, 5), (5, 4000)],
                Some("r2"),
                None,
            ),
            // Duplicate response id.
            gen(
                Some("gemini-pro-agent"),
                None,
                &[(2, 1000), (3, 300)],
                Some("r1"),
                None,
            ),
            // Routing label + Flash display label.
            gen(
                Some("gemini-default"),
                Some("Gemini 3.5 Flash (High)"),
                &[(2, 7), (3, 3)],
                None,
                None,
            ),
            // Zero usage.
            gen(Some("gemini-pro-agent"), None, &[], Some("r4"), None),
        ];
        for (i, r) in rows.iter().enumerate() {
            c.execute(
                "INSERT INTO gen_metadata VALUES(?1, ?2)",
                rusqlite::params![i as i64, r],
            )
            .unwrap();
        }
        let mut step = Vec::new();
        lfield(1, &ts(1_736_600_000), &mut step);
        let mut nine = Vec::new();
        lfield(11, b"r2", &mut nine);
        lfield(9, &nine, &mut step);
        c.execute("INSERT INTO steps VALUES(15, ?1)", [&step])
            .unwrap();
    }

    #[test]
    fn conversation_db() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("0b5c-conv.db");
        make_db(&p);
        let out = Antigravity.parse_file(&p, None).unwrap();
        assert_eq!(out.events.len(), 3);
        assert_eq!(out.skipped.duplicate, 1);
        assert_eq!(out.skipped.zero_tokens, 1);

        let e = &out.events[0];
        assert_eq!(e.model_raw, "gemini-3.1-pro");
        assert_eq!(e.ts, 1_736_500_000_000);
        assert_eq!(
            (
                e.tokens.input,
                e.tokens.output,
                e.tokens.reasoning,
                e.tokens.cache_read
            ),
            (1000, 200, 100, 50)
        );
        assert_eq!(e.project_path.as_deref(), Some("/home/demo/agy app"));
        assert_eq!(e.session_id.as_deref(), Some("0b5c-conv"));

        let e = &out.events[1];
        assert_eq!(e.model_raw, "gemini-3.1-pro");
        assert_eq!(e.ts, 1_736_600_000_000);

        let e = &out.events[2];
        assert_eq!(e.model_raw, "gemini-3.5-flash-high");
        assert_eq!(e.ts, 1_736_400_000_000, "falls back to session created-at");

        // Unchanged file → nothing new.
        let again = Antigravity.parse_file(&p, Some(&out.cursor)).unwrap();
        assert!(again.events.is_empty());
    }
}

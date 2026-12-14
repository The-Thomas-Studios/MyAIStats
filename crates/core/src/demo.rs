//! Synthetic usage data: the 1M-event query benchmark and the UI demo / screenshot mode.
//! Deterministic for a given seed. Contains no real data.

use anyhow::Result;

use crate::db::{Db, RowCtx};
use crate::model::{Tokens, UsageEvent};
use crate::pricing::PriceBook;
use crate::tz::Bucketer;

/// xorshift64*: tiny deterministic PRNG.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn f(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, a: i64, b: i64) -> i64 {
        a + (self.f() * (b - a + 1) as f64) as i64
    }
    fn pick<'a, T>(&mut self, items: &'a [(T, f64)]) -> &'a T {
        let tot: f64 = items.iter().map(|x| x.1).sum();
        let mut r = self.f() * tot;
        for (it, w) in items {
            if r < *w {
                return it;
            }
            r -= w;
        }
        &items[items.len() - 1].0
    }
}

struct ToolProfile {
    source: &'static str,
    models: &'static [(&'static str, f64)],
    /// Typical prompt size and cache behaviour.
    cache_heavy: bool,
    reports_cost: bool,
}

const TOOLS: &[(ToolProfile, f64)] = &[
    (
        ToolProfile {
            source: "claude_code",
            models: &[
                ("claude-sonnet-4-5-20250929", 5.0),
                ("claude-opus-4-6", 3.0),
                ("claude-haiku-4-5-20251001", 1.0),
            ],
            cache_heavy: true,
            reports_cost: false,
        },
        44.0,
    ),
    (
        ToolProfile {
            source: "codex",
            models: &[("gpt-5-codex", 4.0), ("gpt-5", 2.0)],
            cache_heavy: true,
            reports_cost: false,
        },
        20.0,
    ),
    (
        ToolProfile {
            source: "cursor",
            models: &[
                ("composer-1", 2.0),
                ("claude-sonnet-4-5", 2.0),
                ("gpt-5", 1.0),
            ],
            cache_heavy: true,
            reports_cost: true,
        },
        11.0,
    ),
    (
        ToolProfile {
            source: "gemini",
            models: &[("gemini-2.5-pro", 3.0), ("gemini-2.5-flash", 2.0)],
            cache_heavy: false,
            reports_cost: false,
        },
        8.0,
    ),
    (
        ToolProfile {
            source: "antigravity",
            models: &[("gemini-3-pro-preview", 2.0), ("claude-sonnet-4-5", 1.0)],
            cache_heavy: true,
            reports_cost: false,
        },
        6.0,
    ),
    (
        ToolProfile {
            source: "opencode",
            models: &[("claude-sonnet-4-5", 2.0), ("gpt-5-mini", 1.0)],
            cache_heavy: true,
            reports_cost: true,
        },
        5.0,
    ),
    (
        ToolProfile {
            source: "cline",
            models: &[("claude-sonnet-4-5", 1.0), ("deepseek-chat", 1.0)],
            cache_heavy: false,
            reports_cost: true,
        },
        3.0,
    ),
    (
        ToolProfile {
            source: "copilot",
            models: &[("gpt-4.1", 2.0), ("claude-sonnet-4", 1.0)],
            cache_heavy: false,
            reports_cost: false,
        },
        3.0,
    ),
];

const PROJECTS: &[(&str, f64)] = &[
    ("/home/demo/work/atlas-api", 9.0),
    ("/home/demo/work/atlas-web", 7.0),
    ("/home/demo/oss/tinyparse", 4.0),
    ("/home/demo/work/billing-service", 4.0),
    ("/home/demo/side/myaistats", 3.0),
    ("/home/demo/side/raytracer", 2.0),
    ("/home/demo/work/infra", 2.0),
    ("/home/demo/notes", 1.0),
    ("/home/demo/oss/lsp-kit", 1.5),
    ("/home/demo/side/game-jam", 1.0),
    ("/home/demo/work/atlas-api/.claude/worktrees/feature-x", 1.5),
];

/// Hour-of-day weights: office hours with a late-evening tail.
const HOURS: [f64; 24] = [
    0.6, 0.4, 0.2, 0.1, 0.05, 0.05, 0.1, 0.3, 0.8, 1.6, 2.4, 2.6, 1.4, 1.8, 2.5, 2.7, 2.4, 1.9,
    1.2, 1.0, 1.3, 1.5, 1.2, 0.9,
];

/// Generate about `events` usage events over the `days` days ending today.
pub fn generate(
    db: &mut Db,
    events: u64,
    days: i64,
    now_ms: i64,
    seed: u64,
    bucketer: &Bucketer,
    prices: &PriceBook,
) -> Result<u64> {
    let mut rng = Rng(seed.max(1));
    let today = bucketer.today(now_ms);
    let first = today - days + 1;
    let hours: Vec<(i64, f64)> = HOURS
        .iter()
        .enumerate()
        .map(|(h, w)| (h as i64, *w))
        .collect();
    let mut made = 0u64;
    let mut session_no = 0u64;
    let mut batch: Vec<UsageEvent> = Vec::with_capacity(20_000);
    let flush = |db: &mut Db, batch: &mut Vec<UsageEvent>| -> Result<()> {
        let tx = db.transaction()?;
        let ctx = RowCtx {
            bucketer,
            prices,
            machine: "",
            file_id: None,
        };
        Db::upsert_events(&tx, batch, &ctx)?;
        tx.commit()?;
        batch.clear();
        Ok(())
    };
    // Usage grows over time; weekends are quieter; a few days off.
    let day_weights: Vec<(i64, f64)> = (first..=today)
        .map(|d| {
            let age = (d - first) as f64 / days.max(1) as f64;
            let dow = (d + 3).rem_euclid(7);
            let weekend = if dow >= 5 { 0.35 } else { 1.0 };
            let off = if (d * 7919).rem_euclid(23) == 0 {
                0.0
            } else {
                1.0
            };
            (d, (0.25 + age * 1.5) * weekend * off)
        })
        .collect();
    while made < events {
        session_no += 1;
        let tool = rng.pick(TOOLS);
        let day = *rng.pick(&day_weights);
        let hour = *rng.pick(&hours);
        let start = bucketer.day_start_ms(day) + hour * 3_600_000 + rng.range(0, 3_599_999);
        let project = *rng.pick(PROJECTS);
        let main_model = *rng.pick(tool.models);
        let n = rng.range(3, 90).min((events - made) as i64);
        let session = format!("demo-{session_no:08x}");
        let mut ts = start;
        let mut context = rng.range(8_000, 30_000);
        for i in 0..n {
            ts += rng.range(8_000, 240_000);
            if ts > now_ms {
                break;
            }
            let model = if rng.f() < 0.12 {
                *rng.pick(tool.models)
            } else {
                main_model
            };
            context += rng.range(500, 6_000);
            if context > 160_000 {
                // Compaction.
                context = rng.range(20_000, 40_000);
            }
            let output = rng.range(80, 3_500);
            let reasoning = if model.starts_with("gpt-5") || model.contains("gemini") {
                rng.range(0, 2_000)
            } else {
                0
            };
            let tokens = if tool.cache_heavy {
                let write = if i == 0 || rng.f() < 0.15 {
                    rng.range(1_000, 12_000)
                } else {
                    rng.range(0, 1_500)
                };
                Tokens {
                    input: rng.range(3, 2_500),
                    output,
                    reasoning,
                    cache_read: context,
                    cache_write_5m: write,
                    cache_write_1h: 0,
                }
            } else {
                Tokens {
                    input: context / 3,
                    output,
                    reasoning,
                    cache_read: context / 6,
                    cache_write_5m: 0,
                    cache_write_1h: 0,
                }
            };
            let mut e = UsageEvent::new(tool.source, format!("demo:{session}:{i}"), model, ts);
            e.session_id = Some(session.clone());
            e.project_path = Some(project.to_string());
            e.provider = crate::sources::infer_provider(model);
            e.is_subagent = tool.source == "claude_code" && rng.f() < 0.08;
            if tool.reports_cost {
                e.cost_reported = prices
                    .cost_for(tool.source, model, &tokens, false)
                    .0
                    .map(|c| c * 0.9);
            }
            e.tokens = tokens;
            batch.push(e);
            made += 1;
        }
        if batch.len() >= 20_000 {
            flush(db, &mut batch)?;
        }
    }
    // Today: one long session whose context keeps growing without /compact, so the demo shows
    // an unusual day (F23) and a bloated-context flag (F10).
    let spike_start = (now_ms - 3 * 3_600_000).max(bucketer.day_start_ms(today) + 60_000);
    let steps = ((now_ms - spike_start) / 90_000).clamp(10, 110);
    for i in 0..steps {
        let ts = spike_start + i * 90_000;
        let mut e = UsageEvent::new(
            "claude_code",
            format!("demo:spike:{i}"),
            "claude-opus-4-1-20250805",
            ts,
        );
        e.session_id = Some("demo-spike-session".into());
        e.project_path = Some(PROJECTS[0].0.to_string());
        e.provider = crate::sources::infer_provider("claude-opus-4-1");
        e.tokens = Tokens {
            input: 18_000 + i * 170_000 / steps,
            output: rng.range(200, 900),
            ..Default::default()
        };
        batch.push(e);
    }
    if !batch.is_empty() {
        flush(db, &mut batch)?;
    }
    let tx = db.transaction()?;
    Db::rebuild_all_sessions(&tx)?;
    Db::rebuild_all_rollups(&tx)?;
    tx.commit()?;
    // A few limit snapshots so the Limits screen has something to show.
    let tx = db.transaction()?;
    let mut snaps = Vec::new();
    for k in 0..48 {
        let at = now_ms - (47 - k) * 3_600_000;
        snaps.push(crate::model::LimitSnapshot {
            tool: "codex".into(),
            window: "5h".into(),
            used_percent: Some(((k % 5) as f64 * 19.0 + 7.0).min(100.0)),
            window_minutes: Some(300),
            resets_at: Some(at + (5 - k % 5) * 3_600_000),
            observed_at: at,
            is_estimate: false,
            origin: "codex_log".into(),
            plan: Some("plus".into()),
        });
        snaps.push(crate::model::LimitSnapshot {
            tool: "codex".into(),
            window: "weekly".into(),
            used_percent: Some(20.0 + k as f64 * 0.6),
            window_minutes: Some(10080),
            resets_at: Some(now_ms + 3 * 86_400_000),
            observed_at: at,
            is_estimate: false,
            origin: "codex_log".into(),
            plan: Some("plus".into()),
        });
    }
    Db::insert_limits(&tx, &snaps)?;
    tx.commit()?;
    Ok(made)
}

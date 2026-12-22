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
    // Claude Code sessions that ran in the cloud, and Codex cloud tasks.
    let tx = db.transaction()?;
    demo_cloud(&tx, &mut rng, now_ms, bucketer, prices)?;
    demo_local(&tx, &mut Rng(seed ^ 0x10ca1), now_ms, bucketer, prices)?;
    tx.commit()?;
    let tx = db.transaction()?;
    Db::rebuild_all_sessions(&tx)?;
    Db::rebuild_all_rollups(&tx)?;
    demo_code_and_tags(&tx, &mut rng, now_ms)?;
    tx.commit()?;
    // 30 days of hourly limit snapshots: scheduled resets, a few early ones, saved resets and
    // extra usage, so every part of the Limits screen has something to show.
    let tx = db.transaction()?;
    demo_limits(&tx, &mut rng, now_ms)?;
    demo_accounts(&tx, &mut rng, now_ms)?;
    tx.commit()?;
    // Tool calls, result sizes, API errors and response times for Claude Code and Codex.
    let tx = db.transaction()?;
    demo_activity(&tx, &mut rng)?;
    tx.commit()?;
    db.set_setting(crate::api::CLOUD_OK_AT, &(now_ms - 4 * 60_000).to_string())?;
    // The update check (opt-in) last found this very version.
    db.set_setting(crate::update::KEY_LATEST, env!("CARGO_PKG_VERSION"))?;
    db.set_setting(crate::update::KEY_URL, crate::update::RELEASES_PAGE)?;
    db.set_setting(
        crate::update::KEY_CHECKED,
        &(now_ms - 2 * 3_600_000).to_string(),
    )?;
    Ok(made)
}

fn demo_cloud(
    tx: &rusqlite::Transaction,
    rng: &mut Rng,
    now_ms: i64,
    bucketer: &Bucketer,
    prices: &PriceBook,
) -> Result<()> {
    const DAY: i64 = 86_400_000;
    let sessions: Vec<crate::cloud::CloudSession> = (0..14)
        .map(|i| {
            let created = now_ms - rng.range(1, 30) * DAY - rng.range(0, DAY);
            let updated = (created + rng.range(20 * 60_000, 2 * DAY)).min(now_ms);
            let output = rng.range(20_000, 400_000);
            let tokens = Tokens {
                input: rng.range(2_000, 40_000),
                output,
                cache_read: output * rng.range(15, 60),
                cache_write_5m: output * rng.range(1, 4),
                ..Default::default()
            };
            let model = if i % 4 == 0 {
                "claude-sonnet-4-5"
            } else {
                "claude-opus-4-6"
            };
            let cost = prices
                .cost_for("claude_code", model, &tokens, false)
                .0
                .unwrap_or(0.0);
            crate::cloud::CloudSession {
                id: format!("session_demo{i:02}"),
                created_ms: created,
                updated_ms: updated,
                model: model.into(),
                repo: Some(format!(
                    "github.com/demo/{}",
                    PROJECTS[i % 3].0.rsplit('/').next().unwrap_or("app")
                )),
                tokens,
                cost,
            }
        })
        .collect();
    let events = crate::cloud::plan(&sessions, &Default::default(), bucketer);
    let ctx = RowCtx {
        bucketer,
        prices,
        machine: crate::cloud::MACHINE,
        file_id: None,
    };
    Db::upsert_events(tx, &events, &ctx)?;
    let statuses = ["completed", "completed", "completed", "failed", "completed"];
    let tasks: Vec<crate::cloud::CloudTask> = (0..38)
        .map(|i| {
            let created = now_ms - rng.range(0, 40 * DAY);
            crate::cloud::CloudTask {
                id: format!("task_e_demo{i:03}"),
                created_ms: created,
                updated_ms: Some(created + rng.range(60_000, 3_600_000)),
                status: Some(statuses[i % statuses.len()].into()),
            }
        })
        .collect();
    crate::cloud::store_tasks(tx, crate::cloud::CODEX_TASKS, &tasks)?;
    Ok(())
}

/// Requests to Ollama and LM Studio as the local proxy would have recorded them: bursts of work
/// over the last 45 days, a few streamed answers without token counts.
fn demo_local(
    tx: &rusqlite::Transaction,
    rng: &mut Rng,
    now_ms: i64,
    bucketer: &Bucketer,
    prices: &PriceBook,
) -> Result<()> {
    use crate::local::{LMSTUDIO, OLLAMA};
    const DAY: i64 = 86_400_000;
    // (tool, model, output tokens per second, ms to the first token), weight
    type LocalModel = (&'static str, &'static str, f64, i64);
    let models: &[(LocalModel, f64)] = &[
        ((OLLAMA, "qwen2.5-coder:7b", 55.0, 350), 5.0),
        ((OLLAMA, "llama3.1:8b", 48.0, 420), 2.0),
        ((OLLAMA, "gpt-oss:20b", 28.0, 900), 2.5),
        ((LMSTUDIO, "qwen/qwen3-coder-30b", 34.0, 700), 3.0),
        ((LMSTUDIO, "google/gemma-3-12b", 38.0, 500), 1.0),
    ];
    let mut records = Vec::new();
    for _ in 0..26 {
        let start = now_ms - rng.range(0, 45 * DAY);
        let (source, model, tps, first) = *rng.pick(models);
        let mut ts = start;
        for i in 0..rng.range(4, 30) {
            let output = rng.range(40, 1_400);
            let first_ms = first + rng.range(0, first);
            let gen_ms = (output as f64 * 1000.0 / (tps * (0.8 + rng.f() * 0.4))) as i64;
            let estimated = source == LMSTUDIO && i % 9 == 4;
            let tokens = if estimated {
                Tokens {
                    output: output / 3,
                    ..Default::default()
                }
            } else {
                Tokens {
                    input: rng.range(800, 24_000),
                    output,
                    ..Default::default()
                }
            };
            records.push(crate::local::Record {
                source,
                model: model.into(),
                ts,
                tokens,
                estimated,
                first_ms,
                last_ms: first_ms + gen_ms,
            });
            ts += first_ms + gen_ms + rng.range(20_000, 6 * 60_000);
        }
    }
    records.retain(|r| r.ts <= now_ms);
    let sink = crate::local::Sink::default();
    let (events, timings) = crate::local::events(tx, &mut records, &sink)?;
    let ctx = RowCtx {
        bucketer,
        prices,
        machine: "",
        file_id: None,
    };
    Db::upsert_events(tx, &events, &ctx)?;
    crate::local::store_timings(tx, &timings)?;
    Ok(())
}

/// Files the demo agents read and edit, relative to the project.
const FILES: &[(&str, f64)] = &[
    ("src/main.rs", 5.0),
    ("src/lib.rs", 4.0),
    ("src/api/routes.ts", 3.0),
    ("src/db/schema.sql", 2.5),
    ("README.md", 2.0),
    ("package.json", 2.0),
    ("src/components/App.tsx", 2.0),
    ("tests/integration.rs", 1.5),
    ("Cargo.toml", 1.5),
    ("docs/architecture.md", 1.0),
    ("src/util/format.ts", 1.0),
    ("src/config.yaml", 0.8),
];

/// Skills listed in every demo Claude Code session; most are never used.
const DEMO_SKILLS: &[&str] = &[
    "pdf",
    "docx",
    "xlsx",
    "pptx",
    "frontend-design",
    "webapp-testing",
    "brand-guidelines",
    "canvas-design",
];

fn demo_activity(tx: &rusqlite::Transaction, rng: &mut Rng) -> Result<()> {
    use crate::model::{Activity, ApiError, Mark, Timing, ToolCall, ToolResult};
    let claude: &[(&str, f64)] = &[
        ("Read", 9.0),
        ("Edit", 5.0),
        ("Bash", 6.0),
        ("Grep", 3.0),
        ("Glob", 1.5),
        ("Write", 1.0),
        ("WebFetch", 0.6),
        ("Task", 0.5),
        ("mcp__github__get_issue", 0.4),
        ("TodoWrite", 1.0),
    ];
    let codex: &[(&str, f64)] = &[
        ("shell", 10.0),
        ("apply_patch", 5.0),
        ("update_plan", 1.0),
        ("web_search", 0.5),
    ];
    /// key, source, session, ts, model, output tokens, project path, subagent
    type Row = (
        String,
        String,
        String,
        i64,
        String,
        i64,
        Option<String>,
        bool,
    );
    let rows: Vec<Row> = {
        let mut st = tx.prepare(
            "SELECT dedup_key, source, session_id, ts, model, output, project_path, is_subagent FROM usage_event
             WHERE source IN ('claude_code', 'codex') AND session_id IS NOT NULL
             ORDER BY source, session_id, ts",
        )?;
        let v = st
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        v
    };
    let mut a = Activity::default();
    let mut n = 0u64;
    let mut looping: Option<(String, String, i64)> = None; // file, hash, calls left
    let mut prev_session = String::new();
    let mut prev_ts = 0i64;
    let mut since_compact = 0i64;
    let mut agent: Option<String> = None;
    for (key, source, session, ts, model, output, project, sub) in rows {
        let project = project.unwrap_or_default();
        let mark =
            |kind: &str, name: &str, detail: Option<String>, ts: i64, value: i64, value2: i64| {
                Mark {
                    source: source.clone(),
                    session_id: session.clone(),
                    ts,
                    kind: kind.into(),
                    name: name.into(),
                    detail,
                    value,
                    value2,
                    agent: None,
                }
            };
        // What the user typed: the first request of a session and about one in four after
        // that answers a prompt written a few seconds before it.
        if !sub && (session != prev_session || rng.f() < 0.25) {
            let at = ts - rng.range(3_000, 20_000);
            if session != prev_session || at > prev_ts {
                a.marks.push(mark("prompt", "", None, at, 0, 0));
            }
        }
        if !sub {
            prev_ts = ts;
        }
        if session != prev_session {
            prev_session = session.clone();
            since_compact = 0;
            agent = None;
            // The fixed context loaded at the start of the session.
            if source == "codex" {
                a.marks.push(mark(
                    "ctx",
                    "instructions",
                    Some("AGENTS.md".into()),
                    ts,
                    rng.range(600, 2_400),
                    0,
                ));
            } else {
                a.marks.push(mark(
                    "ctx",
                    "instructions",
                    Some(format!("{project}/CLAUDE.md")),
                    ts,
                    rng.range(900, 5_200),
                    0,
                ));
                a.marks.push(mark(
                    "ctx",
                    "instructions",
                    Some("~/.claude/CLAUDE.md".into()),
                    ts,
                    rng.range(250, 900),
                    0,
                ));
                for (server, tokens) in [("github", 1_400), ("Figma", 4_100), ("linear", 900)] {
                    a.marks
                        .push(mark("ctx", "mcp", Some(server.into()), ts, tokens, 0));
                }
                a.marks.push(mark(
                    "ctx",
                    "skills",
                    None,
                    ts,
                    1_900,
                    DEMO_SKILLS.len() as i64,
                ));
                a.marks.push(mark(
                    "skills_listed",
                    "",
                    Some(DEMO_SKILLS.join("\n")),
                    ts,
                    0,
                    0,
                ));
                a.marks.push(mark("ctx", "agents", None, ts, 700, 4));
                if rng.f() < 0.3 {
                    let cmd = *rng.pick(&[("review", 3.0), ("init", 0.5), ("release-notes", 1.0)]);
                    a.marks.push(mark("command", cmd, None, ts - 1_000, 0, 0));
                }
            }
        }
        // Long sessions compact now and then.
        since_compact += 1;
        if since_compact > rng.range(30, 80) {
            since_compact = 0;
            let manual = source == "claude_code" && rng.f() < 0.2;
            let name = if source == "codex" {
                "unknown"
            } else if manual {
                "manual"
            } else {
                "auto"
            };
            a.marks.push(mark(
                "compact",
                name,
                None,
                ts - 500,
                rng.range(120_000, 180_000),
                rng.range(12_000, 30_000),
            ));
        }
        if source == "claude_code" && rng.f() < 0.004 {
            let skill = *rng.pick(&[
                ("pdf", 2.0),
                ("frontend-design", 3.0),
                ("webapp-testing", 1.0),
            ]);
            a.marks.push(mark(
                "skill",
                skill,
                Some(format!("demo-skill-{ts}")),
                ts,
                0,
                0,
            ));
        }
        if source == "claude_code" && rng.f() < 0.003 {
            a.marks.push(mark("interrupt", "", None, ts + 2_000, 0, 0));
        }
        // Subagent requests belong to the latest subagent of the session.
        if sub {
            if agent.is_none() {
                n += 1;
                let id = format!("demo-agent-{n}");
                let call = format!("demo-task-{n}");
                let kind = *rng.pick(&[
                    ("Explore", 4.0),
                    ("general-purpose", 2.0),
                    ("code-reviewer", 1.0),
                ]);
                a.marks
                    .push(mark("task", kind, Some(call.clone()), ts - 2_000, 0, 0));
                a.marks
                    .push(mark("spawn", &id, Some(call), ts - 1_000, 0, 0));
                agent = Some(id);
            }
            if let Some(id) = &agent {
                a.agents.push((key.clone(), id.clone()));
            }
        } else if rng.f() < 0.3 {
            agent = None;
        }
        // Response time: a second or two to the first token, then the model's pace.
        let tps = if model.contains("opus") {
            45.0
        } else if model.contains("haiku") || model.contains("mini") {
            150.0
        } else if model.contains("gpt") {
            70.0
        } else {
            85.0
        };
        // Every ninth day the service is slow: later first tokens and a slower pace.
        let slow_day = (ts / 86_400_000) % 9 == 4;
        let (first, tps) = if slow_day {
            (rng.range(3_000, 9_000), tps / 1.8)
        } else {
            (rng.range(600, 4_500), tps)
        };
        let last = first + ((output as f64 / tps) * 1000.0 * (0.7 + rng.f() * 0.6)) as i64;
        a.timings.push(Timing {
            event_key: key.clone(),
            first_ms: first,
            last_ms: last,
        });
        if rng.f() < 0.018 {
            let kind = *rng.pick(&[
                ("overloaded", 4.0),
                ("rate_limit", 2.0),
                ("api_error", 1.5),
                ("limit", 0.6),
            ]);
            a.errors.push(ApiError {
                source: source.clone(),
                session_id: Some(session.clone()),
                ts: ts - rng.range(2_000, 30_000),
                kind: kind.into(),
            });
        }
        // Now and then an agent rereads the same file over and over.
        if looping.is_none() && source == "claude_code" && rng.f() < 0.004 {
            let file = format!("{project}/{}", rng.pick(FILES));
            looping = Some((
                file.clone(),
                crate::agents::input_hash("Read", file.as_bytes()),
                rng.range(3, 9),
            ));
        }
        let calls = if let Some((file, hash, left)) = looping.as_mut() {
            n += 1;
            a.calls.push(ToolCall {
                source: source.clone(),
                call_id: format!("demo-call-{n}"),
                session_id: Some(session.clone()),
                event_key: Some(key.clone()),
                ts,
                name: "Read".into(),
                kind: "read".into(),
                file_path: Some(file.clone()),
                input_hash: Some(hash.clone()),
            });
            a.results.push(ToolResult {
                source: source.clone(),
                call_id: format!("demo-call-{n}"),
                tokens: rng.range(1_500, 6_000),
                is_error: false,
            });
            *left -= 1;
            if *left <= 0 {
                looping = None;
            }
            0
        } else if rng.f() < 0.25 {
            0
        } else {
            rng.range(1, 3)
        };
        for _ in 0..calls {
            let name = *rng.pick(if source == "codex" { codex } else { claude });
            let kind = crate::agents::action_kind(name);
            let file = match (kind, name) {
                ("read" | "edit", "apply_patch") => Some(rng.pick(FILES).to_string()),
                ("read" | "edit", _) => Some(format!("{project}/{}", rng.pick(FILES))),
                _ => None,
            };
            let tokens = match kind {
                "read" => rng.range(300, 7_000),
                "command" => rng.range(40, 2_500),
                "search" => rng.range(80, 1_800),
                "edit" => rng.range(30, 400),
                "web" => rng.range(800, 5_000),
                "agent" => rng.range(500, 3_000),
                _ => rng.range(20, 600),
            };
            n += 1;
            let id = format!("demo-call-{n}");
            a.calls.push(ToolCall {
                source: source.clone(),
                call_id: id.clone(),
                session_id: Some(session.clone()),
                event_key: Some(key.clone()),
                ts,
                name: name.into(),
                kind: kind.into(),
                input_hash: Some(crate::agents::input_hash(name, id.as_bytes())),
                file_path: file,
            });
            // Calls that need an answer: commands, web, writes and MCP tools.
            let asks = source == "claude_code"
                && matches!(kind, "command" | "web" | "mcp")
                && rng.f() < 0.14;
            if asks {
                let deny = rng.f() < if name == "WebFetch" { 0.02 } else { 0.12 };
                a.marks.push(Mark {
                    source: source.clone(),
                    session_id: session.clone(),
                    ts: ts + rng.range(2_000, 45_000),
                    kind: "permission".into(),
                    name: if deny { "deny" } else { "allow" }.into(),
                    detail: Some(id.clone()),
                    value: 0,
                    value2: 1,
                    agent: None,
                });
            }
            a.results.push(ToolResult {
                source: source.clone(),
                call_id: id,
                tokens,
                is_error: rng.f() < 0.03,
            });
        }
    }
    crate::agents::store(tx, &a)
}

fn demo_limits(tx: &rusqlite::Transaction, rng: &mut Rng, now_ms: i64) -> Result<()> {
    use crate::model::LimitSnapshot;
    use crate::resets::{Banked, ExtraUsage, Grant};
    const HOUR: i64 = 3_600_000;
    const DAY: i64 = 86_400_000;
    let now = now_ms - now_ms % HOUR;
    let start = now - 30 * DAY;
    // Early resets: (tool, window, hour). The Claude 5-hour one spends a saved reset.
    let day_at = |d: i64, h: i64| now - d * DAY - (now % DAY) + h * HOUR;
    let banked_at = day_at(3, 15);
    let early = [
        ("claude_code", "weekly", day_at(9, 14)),
        ("claude_code", "5h", banked_at),
        ("codex", "weekly", day_at(6, 11)),
    ];
    let specs: [(&str, &str, i64, f64, Option<&str>); 4] = [
        ("claude_code", "5h", 300, 15.0, None),
        ("claude_code", "weekly", 10080, 0.55, None),
        ("codex", "5h", 300, 12.0, Some("plus")),
        ("codex", "weekly", 10080, 0.5, Some("plus")),
    ];
    let mut snaps = Vec::new();
    for (tool, window, minutes, rate, plan) in specs {
        let len = minutes * 60_000;
        let mut cycle = start - start.rem_euclid(len);
        let mut used: f64 = 0.0;
        let mut at = start;
        while at <= now {
            if at >= cycle + len {
                cycle += len * ((at - cycle) / len);
                used = 0.0;
            }
            if early
                .iter()
                .any(|(t, w, e)| *t == tool && *w == window && *e == at)
            {
                cycle = at;
                used = 0.0;
            }
            let h = at.rem_euclid(DAY) / HOUR;
            if (7..23).contains(&h) {
                used = (used + rate * rng.range(30, 170) as f64 / 100.0).min(100.0);
            }
            // A busy window just before each early reset.
            if early
                .iter()
                .any(|(t, w, e)| *t == tool && *w == window && *e == at + HOUR)
            {
                used = used.max(rng.range(68, 88) as f64);
            }
            // The last hours of Claude come from Anthropic's usage endpoint.
            let origin = match tool {
                "codex" => "codex_log",
                _ if at > now - 6 * HOUR => "claude_oauth",
                _ => "claude_statusline",
            };
            snaps.push(LimitSnapshot {
                tool: tool.into(),
                window: window.into(),
                used_percent: Some((used * 10.0).round() / 10.0),
                window_minutes: Some(minutes),
                resets_at: Some(cycle + len),
                observed_at: at,
                is_estimate: false,
                origin: origin.into(),
                plan: plan.map(str::to_string),
            });
            at += HOUR;
        }
    }
    Db::insert_limits(tx, &snaps)?;
    let grants = |left: i64| Banked {
        eligible: true,
        ineligible_reason: None,
        grants: vec![
            Grant {
                label: "Holiday reset".into(),
                resets_total: 2,
                resets_left: left,
                starts_at: Some(now - 20 * DAY),
                // Runs out tomorrow: the "use it or lose it" reminder shows.
                ends_at: Some(now + 20 * HOUR),
                clears: vec!["5h".into(), "weekly".into()],
                paused: false,
                usable_now: true,
                unavailable_reason: None,
            },
            Grant {
                label: "Launch week".into(),
                resets_total: 1,
                resets_left: 1,
                starts_at: Some(now - 2 * DAY),
                ends_at: Some(now + 12 * DAY),
                clears: vec!["5h".into()],
                paused: false,
                usable_now: true,
                unavailable_reason: None,
            },
        ],
    };
    crate::resets::store_banked(tx, "claude_code", banked_at - 2 * HOUR, &grants(2))?;
    crate::resets::store_banked(tx, "claude_code", banked_at + 5 * 60_000, &grants(1))?;
    crate::resets::store_banked(tx, "claude_code", now, &grants(1))?;
    // Extra usage this month, growing.
    for (k, used) in [(9, 6.2), (5, 11.8), (2, 15.1), (0, 18.4)] {
        let e = ExtraUsage {
            is_enabled: true,
            monthly_limit: Some(50.0),
            used: Some(used),
            utilization: Some(used / 50.0 * 100.0),
            spend: Vec::new(),
        };
        crate::resets::store_extra(tx, "claude_code", now - k * DAY, &e)?;
    }
    crate::resets::detect(tx)?;
    Ok(())
}

const DEMO_REPOS: [&str; 4] = [
    "/home/demo/work/atlas-api",
    "/home/demo/work/atlas-web",
    "/home/demo/oss/tinyparse",
    "/home/demo/work/billing-service",
];

const DEMO_FEATURES: [(&str, &str); 16] = [
    ("feature/rate-limits", "Add rate limiting to the public API"),
    ("fix/pagination", "Fix pagination off-by-one"),
    ("refactor/auth", "Refactor auth middleware"),
    ("feature/csv-export", "Add CSV export"),
    ("perf/search-index", "Speed up the search index"),
    ("fix/flaky-retry", "Fix flaky retry test"),
    ("feature/dark-mode", "Add dark mode toggle"),
    ("chore/settings-v2", "Migrate settings to the v2 schema"),
    ("fix/error-messages", "Improve error messages"),
    ("feature/webhook-signing", "Add webhook signatures"),
    ("perf/price-cache", "Cache price lookups"),
    ("refactor/billing-worker", "Split the billing worker"),
    ("docs/openapi", "Add OpenAPI docs"),
    ("fix/timezones", "Fix time-zone bucketing"),
    ("chore/flags", "Remove dead feature flags"),
    ("perf/tokenizer-bench", "Add tokenizer benchmarks"),
];

/// Synthetic commits for a few demo projects, tags on most sessions, one auto-tag rule and a
/// note, so the Code tab, the tag filter and Work types have something to show.
/// Two Claude Code accounts (personal in `~/.claude`, work in `~/.claude-work` for the work
/// projects), one Codex and one Gemini account; the work account's limits as last seen two
/// hours ago.
fn demo_accounts(tx: &rusqlite::Transaction, rng: &mut Rng, now_ms: i64) -> Result<()> {
    const HOUR: i64 = 3_600_000;
    const DAY: i64 = 24 * HOUR;
    // id, tool, email, organisation, plan, config folder, main folder
    type Row<'a> = (
        i64,
        &'a str,
        &'a str,
        Option<&'a str>,
        Option<&'a str>,
        &'a str,
        bool,
    );
    let accounts: [Row; 4] = [
        (
            1,
            "claude_code",
            "me@example.com",
            None,
            Some("max"),
            "/home/demo/.claude",
            true,
        ),
        (
            2,
            "claude_code",
            "dev@example.org",
            Some("Example Corp"),
            Some("team"),
            "/home/demo/.claude-work",
            false,
        ),
        (
            3,
            "codex",
            "me@example.com",
            None,
            Some("plus"),
            "/home/demo/.codex",
            true,
        ),
        (
            4,
            "gemini",
            "me@example.com",
            None,
            None,
            "/home/demo/.gemini",
            true,
        ),
    ];
    for (id, source, email, org, plan, root, main) in accounts {
        tx.execute(
            "INSERT INTO account(id, source, key, email, org, plan, first_seen, last_seen)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            rusqlite::params![
                id,
                source,
                format!("demo{id}"),
                email,
                org,
                plan,
                now_ms - 400 * DAY,
                now_ms
            ],
        )?;
        tx.execute(
            "INSERT INTO account_login(source, root, since, account_id, main) VALUES(?1, ?2, 0, ?3, ?4)",
            rusqlite::params![source, root, id, main],
        )?;
    }
    tx.execute("UPDATE account SET name = 'Work' WHERE id = 2", [])?;
    tx.execute_batch(
        "INSERT INTO session_account(source, session_id, account_id)
           SELECT source, session_id,
                  CASE source WHEN 'codex' THEN 3 WHEN 'gemini' THEN 4
                       ELSE (CASE WHEN COALESCE(project_path, '') LIKE '/home/demo/work/%' THEN 2 ELSE 1 END) END
           FROM session WHERE machine = '' AND source IN ('claude_code', 'codex', 'gemini');
         UPDATE limit_snapshot SET account_id = 1 WHERE tool = 'claude_code';
         UPDATE limit_snapshot SET account_id = 3 WHERE tool = 'codex';",
    )?;
    // The work account: the same windows at a different level, last seen two hours ago.
    let scale = rng.range(45, 65) as f64 / 100.0;
    tx.execute(
        "INSERT INTO limit_snapshot(tool, window, used_percent, window_minutes, resets_at, observed_at,
             is_estimate, origin, plan, account_id)
         SELECT tool, window, round(used_percent * ?3 * 10) / 10.0, window_minutes, resets_at,
                observed_at + 1, 0, origin, plan, 2
         FROM limit_snapshot
         WHERE tool = 'claude_code' AND observed_at >= ?1 AND observed_at <= ?2
           AND origin = 'claude_statusline'",
        rusqlite::params![now_ms - 10 * DAY, now_ms - 2 * HOUR, scale],
    )?;
    Ok(())
}

fn demo_code_and_tags(tx: &rusqlite::Transaction, rng: &mut Rng, now_ms: i64) -> Result<()> {
    let mut feature = 0usize;
    let mut pr = 101i64;
    let mut left = 0i64;
    for root in DEMO_REPOS {
        tx.execute(
            "INSERT INTO git_repo(root, user_email, scanned_at, head) VALUES(?1, 'demo@example.com', 0, 'demo')",
            [root],
        )?;
        let repo = tx.last_insert_rowid();
        let sessions: Vec<(i64, i64)> = {
            let mut st = tx.prepare(
                "SELECT start_ts, end_ts FROM session WHERE project_path = ?1 ORDER BY start_ts",
            )?;
            let rows = st
                .query_map([root], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            rows
        };
        let mut ins = tx.prepare(
            "INSERT OR IGNORE INTO git_commit(repo_id, hash, ts, subject, added, deleted, pr, branch, ai_trailer)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )?;
        for (start, end) in sessions {
            if rng.f() < 0.35 {
                continue;
            }
            let n = rng.range(1, 3);
            for k in 0..n {
                if left <= 0 {
                    feature = (feature + 1 + rng.range(0, 3) as usize) % DEMO_FEATURES.len();
                    pr += 1;
                    left = rng.range(2, 9);
                }
                left -= 1;
                let (branch, title) = DEMO_FEATURES[feature];
                let direct = rng.f() < 0.15;
                let ts = start + (end - start) * (k + 1) / (n + 1) + rng.range(0, 15) * 60_000;
                let hash = format!(
                    "{:016x}{:016x}{:08x}",
                    rng.next(),
                    rng.next(),
                    rng.next() as u32
                );
                let added = rng.range(4, 420);
                let deleted = rng.range(0, added / 2);
                let subject = if direct {
                    "Update changelog".to_string()
                } else if k == n - 1 && left == 0 {
                    format!("{title} (#{pr})")
                } else {
                    title.to_string()
                };
                ins.execute(rusqlite::params![
                    repo,
                    hash,
                    ts,
                    subject,
                    added,
                    deleted,
                    (!direct).then_some(pr),
                    if direct { "main" } else { branch },
                    rng.f() < 0.6
                ])?;
            }
        }
    }
    crate::git::attribute(tx)?;

    let ids: Vec<(String, i64)> = {
        let mut st = tx.prepare("SELECT name, id FROM tag WHERE builtin = 1")?;
        let rows = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        rows
    };
    let id = |name: &str| ids.iter().find(|(n, _)| n == name).map(|(_, i)| *i);
    tx.execute(
        "INSERT INTO tag(name, color, builtin) VALUES('perf', '#22c55e', 0)",
        [],
    )?;
    let perf = tx.last_insert_rowid();
    let weights: [(Option<i64>, f64); 8] = [
        (id("bug"), 24.0),
        (id("feature"), 30.0),
        (id("refactor"), 12.0),
        (id("experiment"), 7.0),
        (id("learning"), 5.0),
        (id("docs"), 4.0),
        (Some(perf), 4.0),
        (None, 14.0),
    ];
    let keys: Vec<(String, String)> = {
        let mut st = tx.prepare("SELECT source, session_id FROM session ORDER BY start_ts")?;
        let rows = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        rows
    };
    {
        let mut ins = tx.prepare(
            "INSERT OR IGNORE INTO session_tag(source, session_id, tag_id) VALUES(?1, ?2, ?3)",
        )?;
        for (src, sid) in &keys {
            if let Some(t) = rng.pick(&weights) {
                ins.execute(rusqlite::params![src, sid, t])?;
            }
            // A few sessions carry two tags.
            if rng.f() < 0.06 {
                if let Some(t) = id("refactor") {
                    ins.execute(rusqlite::params![src, sid, t])?;
                }
            }
        }
    }
    if let Some(docs) = id("docs") {
        tx.execute(
            "INSERT INTO tag_rule(tag_id, kind, pattern) VALUES(?1, 'project', 'notes')",
            [docs],
        )?;
    }
    tx.execute(
        "INSERT INTO session_note(source, session_id, note, updated_at)
         VALUES('claude_code', 'demo-spike-session', 'Big refactor of the request router; context kept growing.', 0)",
        [],
    )?;
    // A few more notes for search.
    const NOTES: &[&str] = &[
        "Flaky login test: retried three times, finally pinned the clock.",
        "Migrated the billing webhooks to the new queue.",
        "Spike: compare parser speed with and without SIMD.",
        "Docs pass on the public API; screenshots still to redo.",
        "Paired on the cache invalidation bug, fixed for real this time.",
        "Release prep: changelog, version bump, smoke test.",
    ];
    let mut note = tx.prepare(
        "INSERT OR IGNORE INTO session_note(source, session_id, note, updated_at) VALUES(?1, ?2, ?3, ?4)",
    )?;
    for (i, text) in NOTES.iter().enumerate() {
        if let Some((src, sid)) = keys.get(keys.len() * (i + 1) / (NOTES.len() + 2)) {
            note.execute(rusqlite::params![src, sid, text, i as i64 + 1])?;
        }
    }
    drop(note);
    demo_survival(tx, rng, now_ms)?;
    // A few work types corrected by hand.
    {
        let mut ins = tx.prepare(
            "INSERT OR IGNORE INTO session_work(source, session_id, kind) VALUES(?1, ?2, ?3)",
        )?;
        for (i, (src, sid)) in keys.iter().enumerate() {
            if i % 97 == 11 {
                let kind = ["refactor", "tests", "bug", "docs"][(i / 97) % 4];
                ins.execute(rusqlite::params![src, sid, kind])?;
            }
        }
    }
    crate::tags::apply_rules(tx)?;
    Db::refresh_all_search(tx)?;
    Ok(())
}

/// Survival of the demo commits linked to sessions: most lines stay, older ones less so; a few
/// commits never reached the main line.
fn demo_survival(tx: &rusqlite::Transaction, rng: &mut Rng, now_ms: i64) -> Result<()> {
    let commits: Vec<(i64, String, i64, i64, Option<String>)> = {
        let mut st = tx.prepare(
            "SELECT DISTINCT c.repo_id, c.hash, c.ts, c.added, c.branch FROM git_commit c
             JOIN session_commit sc ON sc.repo_id = c.repo_id AND sc.hash = c.hash",
        )?;
        let rows = st
            .query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        rows
    };
    let mut ins = tx.prepare(
        "INSERT OR REPLACE INTO code_survival(repo_id, hash, horizon, added, alive)
         VALUES(?1, ?2, ?3, ?4, ?5)",
    )?;
    for (repo, hash, ts, added, branch) in commits {
        // Experiments and refactors churn more than fixes.
        let churn = match branch.as_deref().and_then(crate::code::kind_from_branch) {
            Some("refactor") => 1.4,
            Some("bug") => 0.7,
            _ => 1.0,
        };
        let unmerged = rng.f() < 0.04;
        let mut alive = added as f64;
        for (h, loss) in [(7i64, 0.12), (30, 0.14), (90, 0.12)] {
            if ts + h * 86_400_000 > now_ms {
                break;
            }
            alive *= 1.0 - (loss * churn * (0.4 + rng.f() * 1.2)).min(0.9);
            let value = (!unmerged).then_some(alive.round() as i64);
            ins.execute(rusqlite::params![repo, hash, h, added, value])?;
        }
    }
    Ok(())
}

/// Stacks of the demo projects, whose folders do not exist.
pub fn demo_stack(path: &std::path::Path) -> Vec<String> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let s: &[&str] = match name.as_str() {
        "atlas-api" => &["Axum", "Tokio", "Rust", "Docker"],
        "atlas-web" => &["Next.js", "React", "TypeScript", "Node.js", "Tailwind CSS"],
        "tinyparse" => &["Rust"],
        "billing-service" => &["FastAPI", "Python", "Docker"],
        "myaistats" => &["Tauri", "React", "Rust", "TypeScript", "Node.js", "Vite"],
        "raytracer" => &["C/C++ (CMake)"],
        "infra" => &["Docker"],
        "lsp-kit" => &["TypeScript", "Node.js"],
        "game-jam" => &["Godot"],
        _ => &[],
    };
    s.iter().map(|x| x.to_string()).collect()
}

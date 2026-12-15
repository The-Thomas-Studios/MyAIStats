//! Development bridge: serves `Core::call` over HTTP on 127.0.0.1 so the UI can run in a plain
//! browser (`pnpm --dir ui dev` proxies `/api` here). Never used by the packaged app.
//!
//! `cargo run -p myaistats-core --example serve -- [--demo] [--db <path>] [--port 1421] [--scan]`
//!
//! `--demo` fills a temporary database with synthetic data (no real logs are read).

use std::sync::Arc;

use myaistats_core::api::Core;
use myaistats_core::env::Env;
use serde_json::{json, Value};

fn main() -> anyhow::Result<()> {
    let mut demo = false;
    let mut scan = false;
    let mut port = 1421u16;
    let mut db_path = None;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--demo" => demo = true,
            "--scan" => scan = true,
            "--port" => port = it.next().and_then(|p| p.parse().ok()).unwrap_or(port),
            "--db" => db_path = it.next().map(std::path::PathBuf::from),
            _ => anyhow::bail!("unknown argument {a}"),
        }
    }
    let tmp = tempfile::tempdir()?;
    let path = db_path.unwrap_or_else(|| {
        if demo {
            tmp.path().join("demo.db")
        } else {
            dirs::data_local_dir()
                .unwrap_or_else(|| ".".into())
                .join("MyAIStats")
                .join("dev-bridge.db")
        }
    });
    let env = if demo {
        Env::with_home(tmp.path(), myaistats_core::env::Os::current())
    } else {
        Env::from_system()
    };
    let mut core = Core::open(&path, env)?;
    if demo {
        let now = chrono::Utc::now().timestamp_millis();
        core.now_override = Some(now);
        let mut db = myaistats_core::db::Db::open(&path)?;
        let n = myaistats_core::demo::generate(
            &mut db,
            250_000,
            400,
            now,
            42,
            &core.bucketer(),
            &core.prices(),
        )?;
        eprintln!("demo: {n} synthetic events");
    }
    let core = Arc::new(core);
    if demo {
        // Claude ceilings so the estimated Claude windows show up too (the synthetic spend is
        // far above any real plan, so the demo uses its own numbers).
        let mut s = core.settings();
        s.claude_plan = "custom".into();
        s.claude_ceiling_5h = Some(400.0);
        s.claude_ceiling_weekly = Some(4000.0);
        core.call("settings_set", json!({ "settings": s }))?;
        // Plans so "what you paid" comparisons have something to show: a running monthly plan,
        // a yearly one, an expired monthly plan followed by a free one.
        let today = chrono::Utc::now().date_naive();
        let ago = |m: u32| {
            today
                .checked_sub_months(chrono::Months::new(m))
                .unwrap_or(today)
                .format("%Y-%m-%d")
                .to_string()
        };
        for (tool, plan, price, months, start, end) in [
            ("claude_code", "Max 5x", 100.0, 1, Some(ago(11)), None),
            ("cursor", "Pro", 192.0, 12, Some(ago(8)), None),
            ("codex", "Plus", 20.0, 1, Some(ago(6)), Some(ago(2))),
            ("codex", "Free", 0.0, 1, Some(ago(2)), None),
        ] {
            core.call(
                "subscription_save",
                json!({ "subscription": { "tool": tool, "plan": plan, "price": price, "periodMonths": months,
                    "currency": "USD", "startDate": start, "endDate": end } }),
            )?;
        }
        // The status-line helper from the same build, so its install flow can be tried against
        // the demo's temporary home folder.
        let helper = std::env::current_exe()?
            .parent()
            .and_then(|d| d.parent())
            .map(|d| {
                d.join(format!(
                    "myaistats-statusline{}",
                    std::env::consts::EXE_SUFFIX
                ))
            });
        if let Some(h) = helper.filter(|h| h.exists()) {
            core.set_helper_exe(h);
        }
    }
    // Background tick like the app's (status-line snapshots, estimates, alerts), once a minute.
    {
        let core = core.clone();
        std::thread::spawn(move || loop {
            if let Err(e) = core.tick() {
                eprintln!("tick: {e:#}");
            }
            std::thread::sleep(std::time::Duration::from_secs(60));
        });
    }
    if scan && !demo {
        let r = core.scan(&|_| {})?;
        eprintln!("scan: {} events inserted", r.events_inserted);
    }
    let server =
        tiny_http::Server::http(("127.0.0.1", port)).map_err(|e| anyhow::anyhow!("{e}"))?;
    eprintln!(
        "bridge on http://127.0.0.1:{port}/api/<command>  db={}",
        path.display()
    );
    for mut req in server.incoming_requests() {
        let url = req.url().to_string();
        let Some(cmd) = url
            .strip_prefix("/api/")
            .map(|c| c.split('?').next().unwrap_or("").to_string())
        else {
            let _ =
                req.respond(tiny_http::Response::from_string("not found").with_status_code(404));
            continue;
        };
        let mut body = String::new();
        let _ = req.as_reader().read_to_string(&mut body);
        let args: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
        let core = core.clone();
        std::thread::spawn(move || {
            let out = match core.call(&cmd, args) {
                Ok(v) => json!({ "ok": true, "data": v }),
                Err(e) => json!({ "ok": false, "error": format!("{e:#}") }),
            };
            let header = tiny_http::Header::from_bytes("Content-Type", "application/json").unwrap();
            let _ =
                req.respond(tiny_http::Response::from_string(out.to_string()).with_header(header));
        });
    }
    Ok(())
}

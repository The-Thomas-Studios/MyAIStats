use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;

use super::*;
use crate::api::Core;
use crate::env::Env;

fn measure(ct: &str, body: &str) -> Option<Measured> {
    let mut m = Meter::new(ct);
    m.feed(body.as_bytes());
    m.finish()
}

fn tokens(input: i64, output: i64, reasoning: i64, cache_read: i64) -> Tokens {
    Tokens {
        input,
        output,
        reasoning,
        cache_read,
        ..Default::default()
    }
}

const OLLAMA_STREAM: &str = r#"{"model":"qwen2.5-coder:7b","created_at":"2026-01-01T00:00:00Z","message":{"role":"assistant","content":"Hel"},"done":false}
{"model":"qwen2.5-coder:7b","created_at":"2026-01-01T00:00:00Z","message":{"role":"assistant","content":"lo"},"done":false}
{"model":"qwen2.5-coder:7b","created_at":"2026-01-01T00:00:01Z","message":{"role":"assistant","content":""},"done":true,"done_reason":"stop","total_duration":900000000,"prompt_eval_count":26,"prompt_eval_duration":100000000,"eval_count":298,"eval_duration":700000000}
"#;

#[test]
fn ollama_native_stream_counts_come_from_the_final_object() {
    let m = measure("application/x-ndjson", OLLAMA_STREAM).unwrap();
    assert_eq!(m.model.as_deref(), Some("qwen2.5-coder:7b"));
    assert_eq!(m.tokens, tokens(26, 298, 0, 0));
    assert!(!m.estimated);
}

#[test]
fn byte_by_byte_feeding_gives_the_same_numbers() {
    for body in [OLLAMA_STREAM, OPENAI_SSE] {
        let mut m = Meter::new("text/event-stream");
        for b in body.as_bytes() {
            m.feed(std::slice::from_ref(b));
        }
        assert_eq!(m.finish(), measure("text/event-stream", body));
    }
}

const OPENAI_SSE: &str = "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"model\":\"qwen/qwen3-coder-30b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"Hi\"}}]}\n\n\
data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"model\":\"qwen/qwen3-coder-30b\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"model\":\"qwen/qwen3-coder-30b\",\"choices\":[],\"usage\":{\"prompt_tokens\":1200,\"completion_tokens\":340,\"total_tokens\":1540,\"prompt_tokens_details\":{\"cached_tokens\":200},\"completion_tokens_details\":{\"reasoning_tokens\":40}}}\n\n\
data: [DONE]\n\n";

#[test]
fn openai_stream_usage_splits_cached_and_reasoning_tokens() {
    let m = measure("text/event-stream", OPENAI_SSE).unwrap();
    assert_eq!(m.model.as_deref(), Some("qwen/qwen3-coder-30b"));
    // Cached ⊂ prompt and reasoning ⊂ completion are split into disjoint buckets.
    assert_eq!(m.tokens, tokens(1000, 300, 40, 200));
    assert_eq!(m.tokens.total(), 1540);
}

#[test]
fn a_stream_without_usage_is_estimated_from_its_parts() {
    let body =
        "data: {\"model\":\"llama3.1:8b\",\"choices\":[{\"delta\":{\"content\":\"a\"}}]}\n\n\
data: {\"model\":\"llama3.1:8b\",\"choices\":[{\"delta\":{\"content\":\"b\"}}]}\n\n\
data: {\"model\":\"llama3.1:8b\",\"choices\":[{\"delta\":{\"content\":\"c\"}}]}\n\n\
data: [DONE]\n\n";
    let m = measure("text/event-stream", body).unwrap();
    assert!(m.estimated);
    assert_eq!(m.tokens, tokens(0, 3, 0, 0));
}

#[test]
fn a_pretty_printed_json_answer_is_read_whole() {
    let body = serde_json::to_string_pretty(&json!({
        "id": "chatcmpl-1",
        "object": "chat.completion",
        "model": "google/gemma-3-12b",
        "choices": [{"index": 0, "message": {"role": "assistant", "content": "x"}}],
        "usage": {"prompt_tokens": 50, "completion_tokens": 7, "total_tokens": 57},
        "stats": {"tokens_per_second": 42.0, "time_to_first_token": 0.1}
    }))
    .unwrap();
    let m = measure("application/json; charset=utf-8", &body).unwrap();
    assert_eq!(m.model.as_deref(), Some("google/gemma-3-12b"));
    assert_eq!(m.tokens, tokens(50, 7, 0, 0));
}

#[test]
fn anthropic_and_responses_style_streams() {
    let anthropic = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"model\":\"qwen3:8b\",\"usage\":{\"input_tokens\":90,\"output_tokens\":1}}}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"x\"}}\n\n\
event: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":55}}\n\n";
    let m = measure("text/event-stream", anthropic).unwrap();
    assert_eq!(m.model.as_deref(), Some("qwen3:8b"));
    assert_eq!(m.tokens, tokens(90, 55, 0, 0));

    let responses = "data: {\"type\":\"response.output_text.delta\",\"delta\":\"x\"}\n\n\
data: {\"type\":\"response.completed\",\"response\":{\"model\":\"gpt-oss:20b\",\"usage\":{\"input_tokens\":300,\"output_tokens\":120,\"output_tokens_details\":{\"reasoning_tokens\":100}}}}\n\n";
    let m = measure("text/event-stream", responses).unwrap();
    assert_eq!(m.model.as_deref(), Some("gpt-oss:20b"));
    assert_eq!(m.tokens, tokens(300, 20, 100, 0));
}

#[test]
fn lm_studio_native_stats_and_embeddings() {
    let v1 = json!({"model_instance_id": "x", "output": [], "stats": {"input_tokens": 12, "total_output_tokens": 30, "reasoning_output_tokens": 10}});
    let m = measure("application/json", &v1.to_string()).unwrap();
    assert_eq!(m.tokens, tokens(12, 20, 10, 0));
    assert_eq!(m.model, None);

    let embed =
        json!({"model": "nomic-embed-text", "embeddings": [[0.1, 0.2]], "prompt_eval_count": 8});
    let m = measure("application/json", &embed.to_string()).unwrap();
    assert_eq!(m.tokens, tokens(8, 0, 0, 0));
}

#[test]
fn answers_without_numbers_are_not_recorded() {
    let tags = json!({"models": [{"name": "llama3.1:8b", "size": 4_900_000_000_i64}]});
    assert_eq!(measure("application/json", &tags.to_string()), None);
    let pull = "{\"status\":\"pulling manifest\"}\n{\"status\":\"downloading\",\"total\":100,\"completed\":50}\n";
    assert_eq!(measure("application/x-ndjson", pull), None);
    assert_eq!(measure("text/plain", "Ollama is running"), None);
}

#[test]
fn only_the_model_field_is_read_from_a_request() {
    let body = br#"{"model":"llama3.1:8b","messages":[{"role":"user","content":"secret"}]}"#;
    assert_eq!(request_model(body).as_deref(), Some("llama3.1:8b"));
    assert_eq!(request_model(b"not json"), None);
}

#[test]
fn model_names_split_into_family_and_size() {
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    assert_eq!(
        name_parts("qwen2.5-coder:7b-instruct-q4_K_M"),
        (s(&["qwen", "2.5", "coder", "7b"]), Some(7.0))
    );
    assert_eq!(
        name_parts("lmstudio-community/Meta-Llama-3.1-8B-Instruct-GGUF"),
        (s(&["llama", "3.1", "8b"]), Some(8.0))
    );
    assert_eq!(
        name_parts("qwen/qwen3-coder-30b-a3b-instruct-mlx"),
        (s(&["qwen", "3", "coder", "30b"]), Some(30.0))
    );
    assert_eq!(
        name_parts("gpt-oss:20b"),
        (s(&["gpt", "oss", "20b"]), Some(20.0))
    );
    assert_eq!(name_parts("mistral:latest"), (s(&["mistral"]), None));
    assert_eq!(
        name_parts("deepseek-r1:1.5b"),
        (s(&["deepseek", "r", "1", "1.5b"]), Some(1.5))
    );
}

fn price(input: f64, output: f64) -> Price {
    Price {
        input,
        output,
        ..Default::default()
    }
}

#[test]
fn the_same_model_on_a_cloud_host_is_preferred_at_the_median_price() {
    let book: Vec<(String, Price)> = vec![
        ("groq/llama-3.1-8b-instant".into(), price(0.05e-6, 0.08e-6)),
        (
            "together_ai/meta-llama/meta-llama-3.1-8b-instruct-turbo".into(),
            price(0.18e-6, 0.18e-6),
        ),
        (
            "deepinfra/meta-llama/meta-llama-3.1-8b-instruct".into(),
            price(0.03e-6, 0.05e-6),
        ),
        ("ollama/llama3.1".into(), price(0.0, 0.0)),
        (
            "groq/llama-3.1-70b-versatile".into(),
            price(0.59e-6, 0.79e-6),
        ),
        ("gpt-4.1-nano".into(), price(0.1e-6, 0.4e-6)),
        (
            "openrouter/openai/gpt-oss-20b".into(),
            price(0.05e-6, 0.2e-6),
        ),
    ];
    let eq = |m: &str| equivalent(m, book.iter().map(|(k, p)| (k, p)));
    // Three hosts sell Llama 3.1 8B: the middle price wins; free local listings are ignored.
    assert_eq!(eq("llama3.1:8b"), "groq/llama-3.1-8b-instant");
    assert_eq!(eq("llama3.1:70b"), "groq/llama-3.1-70b-versatile");
    assert_eq!(eq("gpt-oss:20b"), "openrouter/openai/gpt-oss-20b");
    // Nobody sells it: a model of similar size.
    assert_eq!(eq("my-finetune:3b"), "gpt-4.1-nano");
    assert_eq!(eq("codestral:22b"), "gpt-4.1-mini");
    assert_eq!(eq("command-r-plus:104b"), "gpt-4.1");
    assert_eq!(eq("unknownmodel"), "gpt-4.1-mini");
    assert_eq!(eq("nomic-embed-text:latest"), "text-embedding-3-small");
}

#[test]
fn local_events_are_priced_as_their_cloud_equivalent() {
    let book = PriceBook::load_default();
    let t = tokens(1_000_000, 1_000_000, 0, 0);
    // A local id is never priced as a free local listing.
    let (cost, _) = book.cost_for(OLLAMA, "llama3.1:8b", &t, false);
    assert!(cost.unwrap() > 0.0);
    let key = book.local_equivalent("llama3.1:8b");
    assert!(key.contains("llama") && key.contains("8b"), "{key}");
    // Unknown to every host: priced by size.
    assert_eq!(book.local_equivalent("zzmodel:3b"), "gpt-4.1-nano");
    let (small, _) = book.cost_for(LMSTUDIO, "zzmodel:3b", &t, false);
    let (nano, _) = book.cost_for("codex", "gpt-4.1-nano", &t, false);
    assert_eq!(small, nano);
}

fn record(source: &'static str, model: &str, ts: i64, out: i64) -> Record {
    Record {
        source,
        model: model.into(),
        ts,
        tokens: tokens(100, out, 0, 0),
        estimated: false,
        first_ms: 200,
        last_ms: 1200,
    }
}

const T0: i64 = 1_767_268_800_000; // 2026-01-01 12:00 UTC
const MIN: i64 = 60_000;

fn core() -> (tempfile::TempDir, Core) {
    let dir = tempfile::tempdir().unwrap();
    let env = Env::with_home(dir.path(), crate::env::Os::Linux);
    let core = Core::open(&dir.path().join("t.db"), env).unwrap();
    (dir, core)
}

#[test]
fn requests_form_sessions_split_at_thirty_minute_gaps() {
    let (_d, core) = core();
    core.store_local(vec![
        record(OLLAMA, "llama3.1:8b", T0, 50),
        record(OLLAMA, "llama3.1:8b", T0 + 10 * MIN, 50),
        record(LMSTUDIO, "google/gemma-3-12b", T0 + 11 * MIN, 50),
        record(OLLAMA, "llama3.1:8b", T0 + 45 * MIN, 50),
    ])
    .unwrap();
    // A later batch continues the last stored session.
    core.store_local(vec![record(OLLAMA, "qwen2.5-coder:7b", T0 + 50 * MIN, 50)])
        .unwrap();
    let sessions = core
        .with_read(|db| {
            let mut st = db.conn.prepare(
                "SELECT session_id, count(*) FROM usage_event GROUP BY session_id ORDER BY 1",
            )?;
            let rows = st
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
        .unwrap();
    assert_eq!(
        sessions,
        vec![
            (format!("lmstudio-{}", T0 + 11 * MIN), 1),
            (format!("ollama-{T0}"), 2),
            (format!("ollama-{}", T0 + 45 * MIN), 2),
        ]
    );
}

#[test]
fn local_models_sum_tokens_time_speed_and_cloud_cost() {
    let (_d, core) = core();
    let mut est = record(OLLAMA, "llama3.1:8b", T0 + MIN, 9);
    est.estimated = true;
    est.tokens = tokens(0, 9, 0, 0);
    core.store_local(vec![
        record(OLLAMA, "llama3.1:8b", T0, 1001),
        est,
        record(LMSTUDIO, "zzmodel:3b", T0 + 2 * MIN, 41),
    ])
    .unwrap();
    let v = core.call("local_models", json!({ "filters": {} })).unwrap();
    let m: LocalModels = serde_json::from_value(v.clone()).unwrap_or_else(|_| panic!("{v}"));
    assert_eq!(m.requests, 3);
    assert!(m.ever);
    let llama = m.models.iter().find(|x| x.model == "llama3.1:8b").unwrap();
    assert_eq!((llama.requests, llama.estimated), (2, 1));
    assert_eq!((llama.input, llama.output, llama.tokens), (100, 1010, 1110));
    assert_eq!(llama.busy_ms, 2400);
    assert_eq!(llama.first_ms, Some(200));
    // 1010 output tokens over 2 × 1000 ms of generation.
    assert!((llama.tokens_per_sec.unwrap() - 505.0).abs() < 1e-9);
    let z = m.models.iter().find(|x| x.model == "zzmodel:3b").unwrap();
    assert_eq!(z.equivalent, "gpt-4.1-nano");
    let book = PriceBook::load_default();
    let want = book
        .cost_for("codex", "gpt-4.1-nano", &tokens(100, 41, 0, 0), false)
        .0
        .unwrap();
    assert!((z.cloud_cost - want).abs() < 1e-12);
    assert!((m.cloud_cost - m.models.iter().map(|x| x.cloud_cost).sum::<f64>()).abs() < 1e-12);
    // Reported cost is zero: a local request is free.
    let o = core
        .call("overview", json!({ "filters": {}, "mode": "reported" }))
        .unwrap();
    assert_eq!(o["allTime"]["cost"].as_f64(), Some(0.0), "{o}");
    // Filters apply.
    let v = core
        .call(
            "local_models",
            json!({ "filters": { "sources": ["lmstudio"] } }),
        )
        .unwrap();
    assert_eq!(v["requests"], 1);
}

/// A model server that sends an answer in two parts, `gap` apart.
fn fake_upstream(gap: Duration) -> (u16, std::thread::JoinHandle<Vec<u8>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let h = std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut r = BufReader::new(s.try_clone().unwrap());
        let mut len = 0;
        let mut head = Vec::new();
        loop {
            let mut line = String::new();
            r.read_line(&mut line).unwrap();
            if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                len = v.trim().parse().unwrap();
            }
            head.extend_from_slice(line.as_bytes());
            if line == "\r\n" {
                break;
            }
        }
        let mut body = vec![0; len];
        r.read_exact(&mut body).unwrap();
        head.extend_from_slice(&body);
        let lines: Vec<&str> = OLLAMA_STREAM.split_inclusive('\n').collect();
        let (a, b) = (lines[..2].concat(), lines[2..].concat());
        write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap();
        write!(s, "{:x}\r\n{a}\r\n", a.len()).unwrap();
        s.flush().unwrap();
        std::thread::sleep(gap);
        write!(s, "{:x}\r\n{b}\r\n0\r\n\r\n", b.len()).unwrap();
        s.flush().unwrap();
        head
    });
    (port, h)
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Start a proxy on a free port. Another test can take the port between picking it and
/// listening on it, so a taken port means another try.
fn start_proxy(source: &'static str, upstream: &str, sink: &Arc<Sink>) -> (Proxy, u16) {
    let mut last = None;
    for _ in 0..20 {
        let port = free_port();
        let ep = Endpoint {
            source,
            port,
            upstream: upstream.into(),
        };
        match Proxy::start(ep, sink.clone()) {
            Ok(p) => return (p, port),
            Err(e) => last = Some(e),
        }
    }
    panic!("no free port: {last:?}");
}

#[test]
fn the_proxy_forwards_unchanged_streams_early_and_records_numbers_only() {
    let (up, server) = fake_upstream(Duration::from_millis(400));
    let sink = Arc::new(Sink::default());
    let (_p, port) = start_proxy(OLLAMA, &format!("http://127.0.0.1:{up}"), &sink);
    let req = r#"{"model":"qwen2.5-coder:7b","messages":[{"role":"user","content":"hi"}]}"#;
    let t = Instant::now();
    let resp = reqwest::blocking::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .post(format!("http://127.0.0.1:{port}/api/chat?x=1"))
        .header("Content-Type", "application/json")
        .header("Authorization", "Bearer local")
        .body(req)
        .send()
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(
        resp.headers()["content-type"].to_str().unwrap(),
        "application/x-ndjson"
    );
    let mut r = BufReader::new(resp);
    let mut first = String::new();
    r.read_line(&mut first).unwrap();
    // The first part arrives before the model server sends the rest.
    assert!(
        t.elapsed() < Duration::from_millis(350),
        "{:?}",
        t.elapsed()
    );
    let mut rest = String::new();
    r.read_to_string(&mut rest).unwrap();
    assert_eq!(first + &rest, OLLAMA_STREAM);
    // The request reached the model server as sent.
    let got = String::from_utf8(server.join().unwrap()).unwrap();
    assert!(got.starts_with("POST /api/chat?x=1 HTTP/1.1\r\n"), "{got}");
    assert!(got.contains("authorization: Bearer local\r\n"), "{got}");
    assert!(got.ends_with(req));
    // Wait for the request thread to finish recording.
    let deadline = Instant::now() + Duration::from_secs(5);
    let recs = loop {
        let r = sink.take();
        if !r.is_empty() || Instant::now() > deadline {
            break r;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(recs.len(), 1);
    let r = &recs[0];
    assert_eq!((r.source, r.model.as_str()), (OLLAMA, "qwen2.5-coder:7b"));
    assert_eq!(r.tokens, tokens(26, 298, 0, 0));
    assert!(r.first_ms < 300 && r.last_ms >= 400, "{r:?}");
}

#[test]
fn an_unreachable_model_server_answers_502_and_is_counted() {
    let sink = Arc::new(Sink::default());
    // Nothing listens on port 1; a freed port could be taken by another test.
    let (_p, port) = start_proxy(LMSTUDIO, "http://127.0.0.1:1", &sink);
    let resp = reqwest::blocking::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .get(format!("http://127.0.0.1:{port}/v1/models"))
        .send()
        .unwrap();
    assert_eq!(resp.status(), 502);
    assert!(sink.take().is_empty());
    assert_eq!(sink.counts(LMSTUDIO).2, 1);
    // A taken port is reported, not fatal.
    assert!(Proxy::start(
        Endpoint {
            source: OLLAMA,
            port,
            upstream: "http://127.0.0.1:11434".into(),
        },
        sink,
    )
    .is_err());
}

#[test]
fn proxies_follow_the_settings_and_never_run_in_the_demo() {
    let mut s = AppSettings::default();
    assert!(endpoints(&s).is_empty());
    s.local_lmstudio = true;
    s.local_lmstudio_upstream = " http://127.0.0.1:1234/ ".into();
    assert_eq!(
        endpoints(&s),
        vec![Endpoint {
            source: LMSTUDIO,
            port: 1235,
            upstream: "http://127.0.0.1:1234".into()
        }]
    );
    let mut r = Runner::default();
    // Another test can take the port first: try a few.
    for _ in 0..20 {
        s.local_lmstudio_port = free_port();
        r.sync(&endpoints(&s));
        if r.status(&s)[1].running {
            break;
        }
    }
    let st = r.status(&s);
    assert!(st[1].running && st[1].enabled && !st[0].running, "{st:?}");
    r.sync(&[]);
    assert!(!r.status(&s)[1].running);
}

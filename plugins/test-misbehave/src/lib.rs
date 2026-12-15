//! Test plugin for the host's sandbox. What it does depends on the first line of the file:
//! `loop` spins forever, `trap` panics, `oom` allocates without end, `bad-model`,
//! `bad-time`, `bad-tokens`, `bad-path` and `bad-cost` return one invalid event, `env` and
//! `clock` call into WASI (linked as traps), anything else returns one valid event.

use myaistats_plugin_sdk::*;

struct Misbehave;

impl Plugin for Misbehave {
    fn describe() -> PluginInfo {
        PluginInfo::new("misbehave", "Misbehave", "0.0.1", &["**/*.txt"])
    }

    fn parse(bytes: Vec<u8>, _state: Vec<u8>) -> Result<ParseResult, String> {
        let cmd = std::str::from_utf8(&bytes)
            .unwrap_or("")
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_string();
        let mut e = UsageEvent::new("e1", 1_773_826_200_000, "test-model");
        e.input = 10;
        match cmd.as_str() {
            "loop" => {
                let mut x: u64 = 1;
                loop {
                    x = std::hint::black_box(x.wrapping_mul(3).wrapping_add(1));
                }
            }
            "trap" => panic!("boom"),
            "oom" => {
                // Reserve without touching, so it hits the memory cap, not the fuel limit.
                loop {
                    let v: Vec<u8> = Vec::with_capacity(64 << 20);
                    std::mem::forget(std::hint::black_box(v));
                }
            }
            "error" => return Err("cannot read this file".into()),
            "env" => e.model = std::env::var("HOME").unwrap_or_default(),
            "clock" => {
                e.timestamp_ms = std::time::SystemTime::now()
                    .elapsed()
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0)
            }
            "bad-model" => e.model = "model\nwith a line break".into(),
            "bad-time" => e.timestamp_ms = -5,
            "bad-tokens" => e.input = u64::MAX,
            "bad-path" => e.project_path = Some("relative/\u{7}path".into()),
            "bad-cost" => e.cost_usd = Some(f64::NAN),
            _ => {}
        }
        Ok(ParseResult {
            events: vec![e],
            state: Vec::new(),
        })
    }
}

export_plugin!(Misbehave);

//! Template for a MyAIStats source plugin. Copy this folder, rename the package, then fill in
//! `describe` and `parse`. Build with `cargo build --release --target wasm32-wasip2` and add
//! `target/wasm32-wasip2/release/my_plugin.wasm` in MyAIStats → Sources → Add plugin….

use myaistats_plugin_sdk::*;

struct MyPlugin;

impl Plugin for MyPlugin {
    fn describe() -> PluginInfo {
        // id: a-z, 0-9, `-`, `_`; it becomes the tool id of the events.
        PluginInfo::new("my-tool", "My Tool", "0.1.0", &["**/*.log"])
    }

    fn parse(bytes: Vec<u8>, state: Vec<u8>) -> Result<ParseResult, String> {
        // `lines` splits the appended bytes into complete lines and keeps the unfinished
        // last line in the state for the next call.
        Ok(lines(&bytes, state, |line| {
            // Example line: `<epoch seconds> <model> <input tokens> <output tokens>`.
            let mut f = std::str::from_utf8(line).ok()?.split_whitespace();
            let ts = parse_timestamp(f.next()?)?;
            let model = f.next()?;
            let mut e = UsageEvent::new(hash_id(line), ts, model);
            e.input = f.next()?.parse().ok()?;
            e.output = f.next()?.parse().ok()?;
            Some(e)
        }))
    }
}

export_plugin!(MyPlugin);

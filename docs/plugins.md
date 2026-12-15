# Source plugins (WebAssembly)

MyAIStats reads the logs of many AI coding tools itself (see [data-sources.md](data-sources.md)).
For a tool it does not support yet you can add a **source plugin**: a WebAssembly component
that turns the tool's log bytes into usage events.

- Plugins are installed from a file (Sources → Plugins → **Add plugin…**). There is no plugin
  store and MyAIStats never downloads plugins.
- A plugin found on disk is **off** until you turn it on; turning it on shows a warning that it
  is third-party code. Changing its `plugin.wasm` turns it off again.
- It reads only files that match its globs inside folders **you approve** for it.

## Sandbox

The host (MyAIStats) does all file reading, read-only, without following symlinks. The plugin
runs in [wasmtime](https://wasmtime.dev) and gets:

| | |
|---|---|
| Filesystem, network, clock, environment, randomness | none: no WASI is linked, every import the component declares traps when called |
| CPU | a fuel budget per call: 200 million instructions plus 500 per input byte |
| Memory | 256 MiB of linear memory |
| State | a fresh instance per call; only the state the plugin returns is kept (at most 1 MiB per file) |

A plugin that traps (panics, calls an import), runs out of fuel (loops), hits the memory limit,
returns an error, or returns an invalid event is **turned off** with the reason shown on the
Sources screen. Nothing it returned in that scan is stored, and the rest of the app keeps
working.

## Files

```text
<app data>/plugins/<id>/plugin.wasm
<app data>/plugins/<id>/manifest.toml
```

`manifest.toml` is written by MyAIStats when the plugin is added, from what `describe()` returns:

```toml
id = "jsonl-usage"
name = "JSONL usage"
version = "0.1.0"
globs = ["**/*.jsonl"]
sha256 = "<hex SHA-256 of plugin.wasm>"
added_at = 1773964800000
```

Which plugins are on, their approved folders and the last error are stored in MyAIStats'
database, not in the plugin folder. Events are stored with the tool id `plugin:<id>`. Removing
a plugin deletes its folder and its events; the tool's own log files are never touched.

## The interface: `myaistats:source@0.1.0`

The full WIT file is [`crates/plugin-sdk/wit/source.wit`](../crates/plugin-sdk/wit/source.wit).
In short:

```wit
package myaistats:source@0.1.0;

interface types {
    record plugin-info {
        id: string,            // 2-32 of a-z 0-9 - _, starts with a letter; not a built-in id
        name: string,          // 1-48 characters
        version: string,       // 1-32 characters
        globs: list<string>,   // 1-16 globs relative to an approved folder, e.g. "**/*.jsonl"
    }
    record usage-event {
        id: string,                  // unique key, 1-128 characters; same key = same event
        timestamp-ms: s64,           // UTC ms, 2000-01-01 .. now + 2 days
        model: string,               // 1-128 of letters, digits and .-_:/@+
        session-id: option<string>,  // up to 128 of letters, digits and .-_:
        project-path: option<string>,// absolute path, up to 1024 characters
        input: u64, output: u64, reasoning: u64,
        cache-read: u64, cache-write-5m: u64, cache-write-1h: u64,   // each at most 1e10
        cost-usd: option<f64>,       // 0 .. 100000; empty = price by model
    }
    record parse-result { events: list<usage-event>, state: list<u8> }
}

world source {
    use types.{plugin-info, parse-result};
    export describe: func() -> plugin-info;
    export parse: func(bytes: list<u8>, state: list<u8>) -> result<parse-result, string>;
}
```

There is no free-text field: an event carries numbers, a model id, a session id, a project path
and a timestamp, the same as the built-in sources. Never put prompt or response text anywhere.

**Token buckets are disjoint**: `input` excludes cache reads and writes, `output` excludes
reasoning. If the tool reports `input` including cached tokens, subtract them.

**How `parse` is called.** For each matching file the host remembers how far it has read.
`parse` receives the bytes appended since then (in chunks of at most 8 MiB) plus the state the
previous call returned for that file. The state starts empty, and is empty again when the file
was rewritten or shrank (the host then re-reads it from the start). A record can be split
across calls: keep the unfinished tail in the state. Events with an `id` already stored are
merged, so re-reading a file never double-counts. Events with no tokens and no cost are
skipped.

## Writing a plugin in Rust

`crates/plugin-sdk` wraps the bindings and adds helpers (`lines` for line-based logs,
`parse_timestamp`, `hash_id`). A whole plugin:

```rust
use myaistats_plugin_sdk::*;
use serde_json::Value;

struct Jsonl;

impl Plugin for Jsonl {
    fn describe() -> PluginInfo {
        PluginInfo::new("jsonl-usage", "JSONL usage", "0.1.0", &["**/*.jsonl"])
    }

    fn parse(bytes: Vec<u8>, state: Vec<u8>) -> Result<ParseResult, String> {
        Ok(lines(&bytes, state, |line| {
            let v: Value = serde_json::from_slice(line).ok()?;
            let ts = parse_timestamp(v.get("timestamp")?.as_str()?)?;
            let model = v.get("model")?.as_str()?;
            let mut e = UsageEvent::new(hash_id(line), ts, model);
            e.input = v.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
            e.output = v.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
            Some(e)
        }))
    }
}

export_plugin!(Jsonl);
```

1. Copy [`plugins/template`](../plugins/template) and rename the package.
2. `rustup target add wasm32-wasip2`
3. `cargo build --release --target wasm32-wasip2`
4. Add `target/wasm32-wasip2/release/<name>.wasm` in Sources → Plugins.

[`plugins/example-jsonl`](../plugins/example-jsonl) is a complete example: it reads JSON lines
with the column names the built-in generic import understands, and gives the same totals.
CI builds it on every push (artifact `example-plugin`).

Use `panic = "abort"` and `opt-level = "s"` in the release profile (see `plugins/Cargo.toml`);
the example is about 100 KB.

## Other languages

Any toolchain that produces a WebAssembly **component** exporting `myaistats:source/…@0.1.0`
works, with one condition: the plugin must not call WASI while running, because every import
traps. Languages whose runtime calls WASI at start-up or for every allocation will not work
as they are.

- **C / C++**: generate bindings with `wit-bindgen c`, build with wasi-sdk as a reactor
  (no `main`), then `wasm-tools component new`.
- **Others** (JavaScript, Python, Go): their component toolchains embed a runtime that reads
  the clock, randomness or environment at start-up, which traps here. They may work once those
  runtimes can be built without WASI.

You can check a component's imports with `wasm-tools component wit plugin.wasm`; ideally it has
none.

## Tests

`crates/core/src/plugins/tests.rs` builds the plugins in `plugins/` and checks that:

- the example plugin gives the same events, tokens, cost, sessions and daily rollups as the
  built-in generic import on `crates/core/tests/fixtures/plugins/usage.jsonl`, and appended
  bytes (cut mid-line) are parsed incrementally with the plugin's state;
- a looping plugin is stopped by the fuel limit and turned off; traps, the memory limit,
  calls to WASI (environment, clock) and plugin errors turn it off too;
- malformed events (bad model id, timestamp, token count, path, cost) are rejected;
- a new plugin is off until enabled; a changed `plugin.wasm` turns it off;
- only matching files in approved folders are read, symlinks are not followed;
- the app works with the plugins folder missing.

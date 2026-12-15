# Plugins

Source plugins for MyAIStats, built as WebAssembly components (`wasm32-wasip2`). See
[docs/plugins.md](../docs/plugins.md) for the interface, the sandbox and how to install one.

| Folder | What |
|---|---|
| `example-jsonl` | Complete example: JSON lines with the generic import's column names |
| `template` | Starting point for a new plugin |
| `test-misbehave` | Used by the host's tests: loops, traps, allocates and returns bad data on request |

```bash
rustup target add wasm32-wasip2
```

```bash
cargo build --release --target wasm32-wasip2
```

The `.wasm` files land in `target/wasm32-wasip2/release/`.

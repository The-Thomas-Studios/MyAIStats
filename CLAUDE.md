# MyAIStats — project conventions

Local desktop dashboard for AI coding tool usage. Tauri 2 + Rust backend, React 18 + TypeScript UI.

## Layout

- `crates/core` — pure Rust, no Tauri deps: sources (parsers), data model, SQLite storage,
  pricing, aggregation, limits, achievements, status-line installer logic. Fully unit-tested.
- `crates/core/tests/fixtures/<source>/` — tiny anonymised sample logs. Never commit real user data.
- `crates/statusline` — the `myaistats-statusline` sidecar (Tauri `externalBin`). Must stay tiny
  and fast (< 50 ms), must never fail loudly.
- `crates/mcp` — the `myaistats-mcp` sidecar: stdio MCP server (rmcp) over the database opened
  read-only. Tools and answers live in `core::mcp`; see `docs/mcp.md`.
- `crates/plugin-sdk` — guest SDK for WebAssembly source plugins; the WIT interface is
  `crates/plugin-sdk/wit/source.wit`. The host (wasmtime sandbox) is `core::plugins`.
- `plugins/` — separate workspace built for `wasm32-wasip2`: example plugin, template, and the
  misbehaving plugin used by the host tests. Needs `rustup target add wasm32-wasip2`.
- `src-tauri` — Tauri shell: commands, tray, notifications, file watcher wiring.
- `ui` — React app (Vite, Tailwind v4, shadcn-style components, ECharts, TanStack Query, Zustand,
  react-i18next).
- `docs/` — `data-sources.md`, `pricing.md`, `limits-and-alerts.md`, `code-and-savings.md`,
  `agents-and-models.md`, `efficiency.md`, `time-and-pace.md`, `code-and-projects.md`,
  `accounts.md`, `local-models.md`, `phone.md`, `wrapped-and-data.md`, `reports-and-sharing.md`, `mcp.md`, `plugins.md`, `portable.md`,
  screenshots (demo mode only: `node scripts/screenshots.mjs`).

## Hard rules

- Fully local. Three network requests are on by default, and each can be turned off in Settings:
  the LiteLLM price list download, and two requests to api.anthropic.com with the login of
  Claude Code or the Claude app that send nothing when there is none: the Claude limits request
  and the cloud sessions request (token and cost totals of Claude Code sessions that run in
  Anthropic's cloud). The welcome
  dialog names all three. Every other network feature is opt-in, off by default and behind a
  consent dialog. So are the local servers: the Ollama / LM Studio recording proxy
  (`core::local`, 127.0.0.1 only, numbers only) and the phone view (`core::phone`, LAN peers
  only, read-only, one-time pairing links, device keys in memory only).
- Read-only towards other tools' data. Open foreign SQLite with `mode=ro` (copy-to-temp fallback,
  see `core::sqlite_ro`). Never write into `~/.claude`, `~/.codex`, `~/.gemini`, VS Code storage etc.
  The status-line installer is the only exception (explicit user action, backup + exact restore).
- Never store or log prompt/response text. Parsers extract numbers, model ids, timestamps,
  session ids and project paths only; for agent activity also tool names, action kinds, input
  hashes and the file paths of reads and edits (never tool inputs or results); for session marks
  also the names of skills, MCP servers, slash commands and subagent types, the paths of loaded
  instruction files and the sizes of context parts (never their content).
- Never persist login tokens. The network features that use a login (Claude limits, cloud
  sessions, Codex cloud tasks, Cursor sync) read it at request time, keep it in memory, never
  refresh it. Accounts (`core::accounts`) keep only the email, organisation and plan from login
  files, and a hash of the account id.

## Conventions

- Rust: `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings` must pass.
- UI: `pnpm lint`, `pnpm typecheck`, `pnpm test` must pass. All UI strings live in
  `ui/src/locales/{en,ru}.json`; no hard-coded strings in components.
- Timestamps are stored as UTC milliseconds; bucket by user timezone at query time.
- Token buckets are disjoint: total = input + output + reasoning + cache_read + cache_write_5m +
  cache_write_1h. Parsers must split subsets (e.g. Codex cached ⊂ input) before emitting events.
- Ported code carries a `// Ported from <project> <path> (MIT)` comment and is listed in
  `THIRD_PARTY_NOTICES.md`.
- When a parser's output changes, bump that source's `PARSER_VERSION` so files are re-parsed.
- Commit messages: plain, descriptive, imperative mood; no attribution trailers.
- Release notes (the list of changes) are written directly in the GitHub release, not in files in
  the repo. `release.yml` only builds and attaches the files; it never changes a release's text.

## Adding a data source

1. Create `crates/core/src/sources/<name>.rs` implementing `Source`.
2. Register it in `sources::all_sources()`.
3. Add fixtures under `crates/core/tests/fixtures/<name>/` and tests for exact buckets, dedup and
   incremental parsing.
4. Document paths and format in `docs/data-sources.md` and the README table.
5. Add the tool's colour and display name to `ui/src/lib/tools.ts`.

## Useful commands

- `pnpm install` then `pnpm tauri dev`
- `cargo test --workspace` (the plugin tests build `plugins/` for `wasm32-wasip2`)
- `node scripts/build-sidecar.mjs --debug` (needed once before `cargo build` of the app)
- `cargo run -p myaistats-core --example scan` — scan this machine and print totals
- `cargo run -p myaistats-core --example serve -- --demo` — dev bridge on 127.0.0.1:1421 with
  synthetic data; `pnpm --dir ui dev` proxies `/api` to it so the UI runs in a plain browser
- `node scripts/package.mjs <windows|linux|macos>` — after `pnpm tauri build`: release names in
  `dist/`, Windows portable ZIP
- `cargo run --release -p myaistats-core --example bench` — 1M synthetic events, every query < 200 ms
- TypeScript types in `ui/src/bindings` are generated by `cargo test` (ts-rs); commit them

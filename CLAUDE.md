# MyAIStats — project conventions

Local desktop dashboard for AI coding tool usage. Tauri 2 + Rust backend, React 18 + TypeScript UI.

## Layout

- `crates/core` — pure Rust, no Tauri deps: sources (parsers), data model, SQLite storage,
  pricing, aggregation, limits, achievements, status-line installer logic. Fully unit-tested.
- `crates/core/tests/fixtures/<source>/` — tiny anonymised sample logs. Never commit real user data.
- `crates/statusline` — the `myaistats-statusline` sidecar (Tauri `externalBin`). Must stay tiny
  and fast (< 50 ms), must never fail loudly.
- `src-tauri` — Tauri shell: commands, tray, notifications, file watcher wiring.
- `ui` — React app (Vite, Tailwind v4, shadcn-style components, ECharts, TanStack Query, Zustand,
  react-i18next).
- `docs/` — `data-sources.md`, `pricing.md`, screenshots.

## Hard rules

- Fully local. The only default network request is the LiteLLM price list download. Every other
  network feature is opt-in, off by default and behind a consent dialog.
- Read-only towards other tools' data. Open foreign SQLite with `mode=ro` (copy-to-temp fallback,
  see `core::sqlite_ro`). Never write into `~/.claude`, `~/.codex`, `~/.gemini`, VS Code storage etc.
  The status-line installer is the only exception (explicit user action, backup + exact restore).
- Never store or log prompt/response text. Parsers extract numbers, model ids, timestamps,
  session ids and project paths only.
- Never persist login tokens. The two network opt-ins read them at request time, keep them in
  memory, never refresh them.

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

## Adding a data source

1. Create `crates/core/src/sources/<name>.rs` implementing `Source`.
2. Register it in `sources::all_sources()`.
3. Add fixtures under `crates/core/tests/fixtures/<name>/` and tests for exact buckets, dedup and
   incremental parsing.
4. Document paths and format in `docs/data-sources.md` and the README table.
5. Add the tool's colour and display name to `ui/src/lib/tools.ts`.

## Useful commands

- `pnpm install` then `pnpm tauri dev`
- `cargo test --workspace`
- `node scripts/build-sidecar.mjs --debug` (needed once before `cargo build` of the app)
- `cargo run -p myaistats-core --example scan` — scan this machine and print totals

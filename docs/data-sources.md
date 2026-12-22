# Data sources

MyAIStats only **reads** files that AI coding tools already write. It never writes, locks or
migrates anything inside another tool's folders. Foreign SQLite databases are opened with
`mode=ro` (with a copy-to-temp fallback when the file is locked or its WAL cannot be read).
No prompt or response text is ever stored: parsers keep only token counts, model ids,
timestamps, session ids and project paths.

Formats below were checked against the upstream source of
[Tokscale](https://github.com/junhoyeo/tokscale) and
[ccusage](https://github.com/ryoppippi/ccusage) (both MIT) in December 2026. Where upstream
and the original product brief disagreed, upstream won; those spots are marked **Δ**.

All token buckets are stored **disjoint**:
`total = input + output + reasoning + cache_read + cache_write_5m + cache_write_1h`.

| Source | Status | Default location(s) | Env overrides |
|---|---|---|---|
| Claude Code | stable | `~/.claude/projects/**/*.jsonl`, `~/.config/claude/projects/**/*.jsonl` | `CLAUDE_CONFIG_DIR` (comma list), `XDG_CONFIG_HOME` |
| Codex CLI | stable | `~/.codex/sessions/**/rollout-*.jsonl[.zst]`, `~/.codex/archived_sessions/` | `CODEX_HOME` |
| Gemini CLI | stable | `~/.gemini/tmp/*/chats/*.json`, `~/.gemini/tmp/**/session-*.json[l]` | `GEMINI_CLI_HOME` |
| Google Antigravity | **beta** | `~/.gemini/antigravity-cli/conversations/**/*.db`, `~/.gemini/antigravity/conversations/*.db`, `~/.gemini/antigravity-ide/conversations/**/*.db`, Orca agent homes | `GEMINI_CLI_HOME` |
| Cursor | stable (CSV import only) | CSV export from cursor.com → Settings → Usage | — |
| GitHub Copilot | stable | `~/.copilot/session-store.db`, `~/.copilot/otel/*.jsonl` | `COPILOT_OTEL_FILE_EXPORTER_PATH` |
| Cline / Roo Code / Kilo Code | stable | VS Code-family `globalStorage/<ext-id>/tasks/*/ui_messages.json` | — |
| Kilo CLI | stable | `~/.local/share/kilo/kilo.db` | `XDG_DATA_HOME` |
| Cline CLI | stable | `~/.cline/data/sessions/` | `CLINE_SESSION_DATA_DIR`, `CLINE_DATA_DIR`, `CLINE_DIR` |
| OpenCode | stable | `~/.local/share/opencode/opencode*.db`, `~/.local/share/opencode/storage/message/**/*.json` | `XDG_DATA_HOME` |
| Zed Agent | stable | `~/.local/share/zed/threads/threads.db` (macOS `~/Library/Application Support/Zed/...`, Windows `%LOCALAPPDATA%\Zed\...`) | `XDG_DATA_HOME` |
| Qwen CLI | stable | `~/.qwen/projects/*/chats/*.jsonl` | — |
| Droid (Factory) | stable | `~/.factory/sessions/**/*.settings.json` | — |
| Goose | stable | `~/.local/share/goose/sessions/sessions.db` (+ macOS / Windows / legacy Block paths) | `GOOSE_PATH_ROOT` |
| Kimi CLI / Kimi Code | stable | `~/.kimi/sessions/*/*/wire.jsonl`, `~/.kimi-code/sessions/**/wire.jsonl` | `KIMI_CODE_HOME` |
| Grok Build | beta | `~/.grok/logs/unified.jsonl` | `GROK_HOME` |
| Amp | beta | `~/.local/share/amp/threads/*.json` (legacy local threads only) | — |
| Ollama, LM Studio | opt-in | no logs: counted by a recording proxy on 127.0.0.1 (see [local-models.md](local-models.md)) | — |
| Kiro | planned | — | — |
| Generic CSV / JSON | stable | user import with a column-mapping dialog | — |

Every source reports diagnostics (files found, files parsed, events, skipped rows with reasons,
last error) on the **Sources** screen. Users can add extra folders per source (for example logs
copied from another machine) and give them a machine label.

On Windows MyAIStats also looks inside WSL: it lists distros with `wsl.exe -l -q` and scans the
same Linux paths under `\\wsl.localhost\<distro>\home\<user>\`. A stopped distro is skipped; a
distro is never started just to be scanned.

---

## 1. Claude Code

* **Roots.** `$CLAUDE_CONFIG_DIR` (comma-separated; an entry that ends in `projects` means its
  parent) else both `$XDG_CONFIG_HOME/claude` (default `~/.config/claude`) and `~/.claude`.
  Files: `<root>/projects/**/*.jsonl`, including `subagents/**/agent-*.jsonl`.
  `subagents/**/journal.jsonl` (workflow journals) is skipped.
* **Usage lines.** `type: "assistant"` with `message.model`, `message.id`,
  `message.usage { input_tokens, output_tokens, cache_creation_input_tokens,
  cache_read_input_tokens, cache_creation { ephemeral_5m_input_tokens,
  ephemeral_1h_input_tokens }, speed? }` and top-level `requestId`, `sessionId`, `timestamp`,
  `cwd`, `isSidechain`, `agentId`.
* **Mapping.** `input_tokens → input`, `output_tokens → output`,
  `cache_read_input_tokens → cache_read`, `ephemeral_1h → cache_write_1h`,
  `cache_creation_input_tokens − ephemeral_1h → cache_write_5m`. `speed: "fast"` sets `is_fast`.
  `<synthetic>` placeholder models (local API-error notices) are skipped.
* **Dedup.** Key = `message.id + requestId` (`message:<id>` when there is no request id), shared
  across files because a response is copied into resumed and forked transcripts.
  **Δ** Tokscale merges duplicate copies with a per-field maximum (streaming copies grow);
  ccusage prefers the copy with `speed: fast`, then the one with `cache_creation`. MyAIStats does
  both: a copy with a higher *quality rank* (fast > standard > unspecified, then split cache
  present) replaces the stored buckets; equal rank merges by per-field maximum. As in Tokscale,
  `input_tokens` from a copy that reports the cache split wins outright over a copy that does
  not (the latter may count the whole prompt), and `cache_write_1h` is clamped to the total
  cache write.
* **Advisor calls (Δ, not in the brief).** `usage.iterations[]` entries with
  `type: "advisor_message"` are separate model calls billed on their own model. They become
  their own events with key `<parent-key>:advisor:<index>`.
* **Project.** The `cwd` field (more reliable than the slugged folder name); the slug is only a
  fallback.
* **Subagents.** Events in `isSidechain` files count toward the parent session (the `sessionId`
  in the file is the parent's) and are flagged `is_subagent`.
* **Real limit resets.** An `isApiErrorMessage` line containing
  `Claude AI usage limit reached|<unix_seconds>` gives the true reset time of the current
  5-hour window; it is stored as a `limit_snapshot`.
* **Timestamp.** The assistant line's own `timestamp` (as ccusage). **Δ** Tokscale dates a
  response at the preceding user message; daily totals may differ around midnight.
* **Agent activity (parser version 4).** `tool_use` blocks in assistant lines give a tool call:
  its `id`, tool `name`, an action kind (see agents-and-models.md), a SHA-256 hash of its input
  (to spot identical calls) and, for reads and edits only, the file path from
  `input.file_path | notebook_path | path`. `tool_result` blocks in user lines give the size of
  the result (as ≈ 4 bytes per token) and `is_error`. The input and the result text themselves
  are never stored. `type: "system", subtype: "api_error"` lines and `isApiErrorMessage` lines
  are API errors, classified as `limit`, `rate_limit` (429), `overloaded` (529) or `api_error`.
  Response time: from the last user line before a response to the first and the last copy of
  that response.
* **Session marks (parser version 5).** Sizes and names only, never text; see efficiency.md.
  * A `type: "user"` line you typed (not a tool result, `isMeta`, `isCompactSummary`, a
    subagent line or local command output; interrupts excluded) → a `prompt` mark: its time
    only, for [waiting time](time-and-pace.md).
  * `type: "system", subtype: "compact_boundary"`: `compactMetadata { trigger, preTokens,
    postTokens }` → a compaction (auto or manual, tokens before and after).
  * `attachment` lines: `instructions.files[] { path, content }` → the path and size of each
    CLAUDE.md the tool loaded; `skill_listing { content, names }` → the size of the skill list
    and the skill names; `mcp_instructions_delta { addedNames, addedBlocks }` → MCP server names
    and the size of their instructions; `agent_listing_delta { addedLines }` → the size of the
    subagent list. The content is measured (≈ 4 bytes per token) and dropped.
  * User lines: `permissionDecision { decision, source }` → a permission asked of the user
    (allowed or denied); the older refusal text "The user doesn't want to proceed with this tool
    use" counts as denied. `toolUseResult.interrupted` and the "[Request interrupted by user"
    marker → an interrupted turn. `toolUseResult.agentId` → the subagent a `Task` call started.
    `<command-name>/name</command-name>` → the name of a slash command.
  * Assistant `tool_use` blocks of `Skill` / `SlashCommand` (the skill name) and `Task` / `Agent`
    (`subagent_type`) → which skills and subagent types were used.
  * Requests in `subagents/agent-<id>.jsonl` (or with `agentId`) are linked to their subagent.

## 2. Codex CLI

* **Roots.** `$CODEX_HOME` (default `~/.codex`) `/sessions/**/rollout-*.jsonl` and
  `/archived_sessions/**`, plus zstd-compressed `*.jsonl.zst` copies.
* **Lines.** `session_meta` (session id, `cwd`, `originator`, `forked_from_id`, `source`),
  `turn_context` (model), `event_msg` with `payload.type == "token_count"` carrying
  `payload.info.total_token_usage` (cumulative) and `payload.info.last_token_usage` (per
  response) with `input_tokens, cached_input_tokens, output_tokens, reasoning_output_tokens,
  total_tokens`.
* **Subsets.** `cached_input_tokens ⊂ input_tokens` and `reasoning_output_tokens ⊂
  output_tokens`. MyAIStats emits `input − cached`, `cached → cache_read`,
  `output − reasoning`, `reasoning`.
* **Increment source.** `last_token_usage` is the per-response increment; the cumulative total is
  only used for monotonicity and dedup (ported from Tokscale `codex.rs`). A snapshot whose total
  equals the previous one emits nothing. A total that *regresses* by about one recent increment
  (≥ 98 % of the previous total, or within 2× the last increment) is a stale, out-of-order
  snapshot and is skipped instead of being treated as a reset.
* **Dedup (Δ).** The brief suggested dedup by `session_meta` content. Upstream (Tokscale) keys
  each response by `session id + model + cumulative totals`, which is stable across the
  `sessions/` and `archived_sessions/` copies *and* across forked child rollouts that replay
  their parent's history. MyAIStats uses that key.
* **Forked rollouts (Δ).** A `session_meta` with `forked_from_id` (or
  `source.subagent.thread_spawn.parent_thread_id`) starts by replaying the parent's history.
  Those replayed `token_count` rows are skipped (they only set the inherited baseline) until the
  child's own first `turn_context`.
* **`token_usage_record` (Δ, not in the brief).** Newer Codex writes one record per response
  right before its `token_count`. Normally the `token_count` reports the same response, so the
  record adds nothing. After a context compaction (`compacted` item) the following
  `token_count` does not advance, and the record is the only trace of the compaction request;
  MyAIStats then counts the record.
* **Limits.** The same `token_count` payload carries `payload.rate_limits { primary
  {used_percent, window_minutes, resets_at}, secondary {...}, plan_type, limit_id, credits }`
  (`resets_at` in Unix seconds). The latest one is stored as a real `limit_snapshot` (5-hour
  primary window, weekly secondary window), "as of" the event time.
* **Agent activity (parser version 4).** `response_item` payloads `function_call`,
  `custom_tool_call`, `local_shell_call` and `web_search_call` are tool calls (name, action kind,
  input hash; for `apply_patch` the first `*** Update/Add/Delete File:` path). They are linked
  to the next counted response. `function_call_output` / `custom_tool_call_output` give result
  sizes. `event_msg` `error` and `stream_error` are API errors. Response time: from the last
  user message or tool output to the first output item and to the `token_count`.
* **Session marks (parser version 5).** The top-level `compacted` line → a compaction (Codex
  does not say whether it was automatic); `event_msg` `turn_aborted` → an interrupted turn;
  `session_meta.payload.instructions` → the size of the instructions (AGENTS.md) the session
  started with (measured and dropped); `event_msg` `user_message` → a `prompt` mark (its time
  only; not in subagent sessions). Codex logs no permission decisions, skills or subagents.
* **Resets.** Codex writes no saved resets and no reset events: its logs have no counterpart of
  Anthropic's `cedar_ember`. Its resets (scheduled and early) are found the same way as for every
  tool, from the history of its `limit_snapshot` rows (see limits-and-alerts.md); a Codex reset is
  never `banked`.

## 3. Gemini CLI

* **Roots.** `$GEMINI_CLI_HOME` or `~/.gemini` `/tmp/*/chats/*.json` (chat recordings),
  `/tmp/**/session-*.jsonl` (current recordings and headless stream-json) and legacy
  `session-*.json`.
* **Messages.** `type: "gemini"` with `model`, `id`, `timestamp` and
  `tokens { input, output, cached, thoughts, tool, total }`.
* **Mapping.** `thoughts` is a separate bucket → `reasoning` (not inside output). `tool`
  tokens are added to input. **Δ** `input` may already include `cached`: when
  `total == input + output + thoughts + tool` (cache-inclusive) the cached part is subtracted
  from input (Tokscale rule).
* **Dedup.** A message id seen again in the same file replaces the earlier copy (recordings are
  rewritten as messages stream).

## 4. Google Antigravity (beta)

Google does not document a usage log for the CLI or the IDE. The local conversation databases
still hold usage, and two independent trackers (Tokscale, CodeBurn) decode them the same way.
Every field number below is reverse-engineered and can change in any Antigravity update.
MyAIStats fails soft and shows parse-error counts.

* **Roots.** Under `~/.gemini/` (`%USERPROFILE%\.gemini\` on Windows):
  `antigravity-cli/conversations/` (+ `implicit/`), `antigravity/conversations/` (app and IDE
  extension; the standalone app 2.19+ writes `.db` here), `antigravity-ide/conversations/`
  (+ `implicit/`). `antigravity-backup/` is skipped. Orca agent homes:
  `~/.config/orca/agy-sessions/*/conversations/*.db`,
  `~/Library/Application Support/orca/agy-sessions/...`, `%APPDATA%\orca\agy-sessions\...`.
* **`gen_metadata.data` protobuf** (one row per generation):
  * `#1` chat model message; `#1.#19` internal model id (may be missing on continuation
    turns: recovered from other rows of the same file via the `#21` display label, which is only
    a join key, never a pricing key); `#1.#9.#4` = `{#1 seconds, #2 nanos}` on older builds.
  * `#1.#4` `ModelUsageStats`: `#1` model enum (`MODEL_PLACEHOLDER_Mnnn`, stored as
    `1000 + nnn`), `#2` input (non-cached), `#3` total output, `#4` cache write, `#5` cache
    read, `#9` thinking output, `#10` response output, `#11` response id (dedup key).
  * `output = #10` when present, else `#3 − #9` (`#3` is the total of thinking and response).
    A repeated response id inside one file is counted once.
* **Timestamp.** `#1.#9.#4`; else (**Δ**, agy 1.1.18+ drops it) the `steps` table
  (`step_type = 15`, `metadata.#1` timestamp, joined by `metadata.#9.#11` response id or
  `metadata.#20.#3` generation index); else the conversation created-at; else file mtime.
* **`trajectory_metadata_blob`.** `#2` = created-at `{seconds, nanos}`, `#1.#1` = workspace
  URI (project).
* **Δ vs Tokscale.** Tokscale also tries to decode an inferred agy 1.1.18 timestamp at
  `#1.#9.#10` (8 opaque bytes, pinned to the session lifetime). MyAIStats does not; those rows are
  dated from `steps`, else the created-at, which can move a turn to the session start day.
* **Models.** Placeholder ids and internal ids (`gemini-pro-default`, `gemini-3-flash-agent`,
  …) are mapped to real models with Tokscale's alias table; unresolved ids are kept and show as
  "unpriced".
* **Old `.pb` conversations (planned).** They cannot be decoded offline. Not in v1: a future
  opt-in, off by default, would read them while Antigravity runs, MyAIStats finds the language-server
  process, reads `--https_server_port` / `--csrf_token` (Windows: also
  `--extension_server_port` / `--extension_server_csrf_token`) from its command line and calls
  `GetAllCascadeTrajectories` and `GetCascadeTrajectoryGeneratorMetadata` on
  `https://127.0.0.1:<port>` (Connect protocol), local-only traffic.
* **Cost.** Paid by a Google AI subscription: only "API equivalent" is shown.

## 5. Cursor

Cursor keeps no usage ledger on disk (`state.vscdb` only holds the login token).

* **Default: CSV import.** Drag the CSV exported from cursor.com → Settings → Usage onto the
  Sources screen, or enable "watch my Downloads folder for Cursor usage CSVs". Columns are
  matched by header name. Known layouts:
  * `Date,Model,Input (w/ Cache Write),Input (w/o Cache Write),Cache Read,Output Tokens,Total Tokens,Cost,Cost to you`
  * `Date,Kind,Model,Max Mode,Input (w/ Cache Write),…,Cost`
  * `Date,Cloud Agent ID,Automation ID,Kind,Model,Max Mode,Input (w/ Cache Write),…,Cost`
* **Mapping.** `Input (w/o Cache Write) → input`, `Input (w/ Cache Write) → cache_write_5m`,
  `Cache Read → cache_read`, `Output Tokens → output`, `Cost → cost_reported` (a `$` prefix is
  stripped; text such as `Included` stores null). `Total Tokens` is a checksum
  (`= w/ + w/o + Cache Read + Output`); a mismatch is logged, the row is kept. Re-imports are
  deduplicated by row hash.
* **No project, session or tool-call data** in the export. Cursor is shown as "no project data".
* **Pricing.** Cursor-only model names (`auto`, Composer, …) use a bundled Cursor price table;
  a numeric `cost_reported` is preferred for Cursor.
* **No Cursor plan quota.** MyAIStats does not read, fetch or show Cursor plan limits.
* **Network sync is not shipped in v1.** The code below exists but is compiled only with the
  `cursor-sync` Cargo feature of `myaistats-core`, which is off by default and has no UI. It is
  kept for a later decision; release builds never contain it.
* **Disabled "Sync Cursor usage" (`--features cursor-sync`).** Reads `cursorAuth/accessToken`
  from `ItemTable` in Cursor's `state.vscdb` (read-only), account id = JWT `sub`, and calls
  `POST https://cursor.com/api/dashboard/get-filtered-usage-events` with cookie
  `WorkosCursorSessionToken=<accountId>%3A%3A<jwt>`. Undocumented endpoint (request shape
  from Tokscale). The token is never refreshed or stored. 401/403 → "open Cursor and sign in
  again".
* **macOS limitation.** Newer Cursor builds on macOS store the token encrypted with Electron Safe
  Storage (value prefixed `cursor-safe-storage:`). MyAIStats does not touch the Keychain; sync
  reports "token is encrypted, use CSV import".

## 6. GitHub Copilot

* **Copilot CLI.** `~/.copilot/session-store.db`, table `assistant_usage_events` (`model,
  copilot_usage_model, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens,
  reasoning_tokens, created_at, session_id`) joined to `sessions` for `cwd`.
* **VS Code Copilot Chat.** Only when OpenTelemetry file export is enabled:
  `~/.copilot/otel/*.jsonl` or `$COPILOT_OTEL_FILE_EXPORTER_PATH`. GenAI spans carry
  `gen_ai.usage.input_tokens`, `gen_ai.usage.output_tokens`,
  `gen_ai.usage.cache_read.input_tokens`, `gen_ai.response.model`. The Sources screen shows how
  to enable it when nothing is found.
* **Δ, beta.** OTEL handling is simplified versus Tokscale: chat spans and inference log records
  are deduplicated by `gen_ai.response.id`; agent-turn / `invoke_agent` records are skipped so a
  turn is not counted twice. Input is cache-inclusive and split before storing. Copilot CLI cost
  comes from `nano_aiu / 1e11` when present.
* Copilot bills premium requests, not tokens: costs are labelled "API equivalent".

## 7. Cline / Roo Code / Kilo Code

* **Roots.** VS Code-family `globalStorage` (`Code`, `Code - Insiders`, `VSCodium`, `Cursor`,
  `Windsurf`, and `~/.vscode-server/data/User/globalStorage`) `/<extension-id>/tasks/<taskId>/
  ui_messages.json`. Ids: `saoudrizwan.claude-dev` (Cline), `rooveterinaryinc.roo-cline`
  (Roo), `kilocode.kilo-code` (Kilo).
* **Rows.** `say: "api_req_started"` with a JSON string in `text`: `tokensIn, tokensOut,
  cacheReads, cacheWrites, cost, apiProtocol`. Model from `modelInfo` or the sibling
  `api_conversation_history.json` / `task_metadata.json`.
* **Cache semantics (Δ, precise rule from Tokscale `roocode.rs`).** Cline keeps `tokensIn`
  disjoint from the cache buckets. Roo and Kilo store `tokensIn` gross of cache from
  2025-11-02 (Roo v3.29.5) on; before that only `apiProtocol: openai` rows were gross. Gross
  rows store `input = tokensIn − cacheReads − cacheWrites`.
* `cost` → `cost_reported`.
* **Cline CLI.** First existing of `$CLINE_SESSION_DATA_DIR`, `$CLINE_DATA_DIR/sessions`,
  `$CLINE_DIR/data/sessions`, `~/.cline/data/sessions/`. Its SDK usage events are gross of
  cache (subtracted).

## 8. OpenCode

* `~/.local/share/opencode/opencode.db` (1.2+, also `opencode-stable.db` and other channel
  databases): table `message` (`id, session_id, data` JSON) joined to `session.directory`.
  Legacy JSON under `~/.local/share/opencode/storage/message/**/*.json`.
* Assistant messages: `tokens { input, output, reasoning, cache { read, write } }`,
  `modelID`, `providerID`, `time { created, completed }`, `cost` → `cost_reported`.
* Dedup by message id (the same message may exist in the DB and in legacy JSON).
* **Kilo CLI** uses the same schema in `~/.local/share/kilo/kilo.db` (separate tool id
  `kilo_cli`).

## 9. Extra sources

* **Zed Agent.** `threads.db`, table `threads` with zstd-compressed JSON `data`; per-request
  `request_token_usage` map plus `model`. Only threads served by Zed's own provider (`zed.dev`)
  or a subscription-linked OpenAI provider are counted (other providers are the user's own API
  keys and already show in that provider's bill). One replaceable event per thread.
* **Qwen CLI.** `~/.qwen/projects/*/chats/*.jsonl`, assistant lines with Gemini-style
  `usageMetadata { promptTokenCount, candidatesTokenCount, cachedContentTokenCount,
  thoughtsTokenCount }` (prompt is cache-inclusive).
* **Droid.** `~/.factory/sessions/**/*.settings.json` with cumulative `tokenUsage {inputTokens,
  outputTokens, cacheCreationTokens, cacheReadTokens, thinkingTokens}` and `model`.
  **Δ** Tokscale apportions the total across the transcript; MyAIStats stores one replaceable
  event per session dated at its last write, so a multi-day session lands on its last day.
* **Goose.** `sessions.db`, table `sessions` (`accumulated_input_tokens`,
  `accumulated_output_tokens`, `model_config_json`, `working_dir`). Dated rows of
  `usage_ledger` are used when the table exists; the remainder of the session total is one
  replaceable residual event.
* **Kimi.** `wire.jsonl` `StatusUpdate` (`token_usage { input_other, output, input_cache_read,
  input_cache_creation }`) and Kimi Code `usage.record` lines.
* **Grok Build (beta).** `$GROK_HOME` or `~/.grok/logs/unified.jsonl`,
  `shell.turn.inference_done` records with per-inference token breakdowns; the model comes from
  the preceding "model changed" record. Projects come from the URL-encoded workspace folder
  names in `sessions/<workspace>/<session id>/`. The legacy `updates.jsonl` only has cumulative
  totals without an input/output split and is not used for tokens.
* **Amp (beta).** Only legacy local thread files (`~/.local/share/amp/threads/*.json`,
  per-message usage with a ledger fallback; credits → `cost_reported`). Current Amp keeps usage on its servers (Tokscale syncs
  it with an account token), which is outside MyAIStats' local-only rules.
* **Kiro (planned).** Kiro mostly writes context percentages, not token counts; Tokscale
  reconstructs estimates from four different stores in ~6,600 lines. Not ported in v1.

## 10. Generic CSV / JSON import

A mapping dialog lets the user pick columns (CSV) or keys (JSON array of objects) for date,
model, input, output, cache read, cache write, cost and tool name. Imported rows are
deduplicated by row hash and tagged with the chosen tool name (`custom:<slug>`). Dates accept
ISO 8601, epoch seconds/milliseconds, `YYYY-MM-DD` (stored at 12:00 UTC) and a few common
local formats. "Input includes cache" subtracts cache read and write from input. Every import
is recorded in `import_log`.

## 11. ccusage and Tokscale files (F25)

Sources → "ccusage and Tokscale" reads the JSON reports people already have and writes the
current selection back in the same shapes. Code: `crates/core/src/interop/`.

**Formats read.** Fields are matched by name; anything unknown is ignored.

| Tool | Command | Stored as |
|---|---|---|
| ccusage | `daily --json` (also `--breakdown`, `--instances`, `--by-agent`, combined `ccusage daily`) | one row per day, tool and model |
| ccusage | `monthly --json` | one row per month, tool and model |
| ccusage | `session --json` | one row per session and model |
| Tokscale | `graph --output data.json` | one row per day, client and model |
| Tokscale | `monthly --json` | one row per month (no tool: shown as "other") |
| Tokscale | `sessions --json` | one row per session (titles are never read) |
| Tokscale | `--json`, `models --json` with any `--group-by` | undated totals |
| Tokscale | custom pricing file (`schemas/custom-pricing.schema.json`) | price overrides |

ccusage weekly reports are refused (a week cannot be placed on days). Token buckets are made
disjoint as everywhere else: ccusage's Codex output includes reasoning, so it is split out;
`cacheCreation1hTokens` is split out of `cacheCreationTokens`; a total above the listed buckets
(Goose) counts as reasoning. Codex reports give cost per day only, so it is spread over the
day's models by tokens (the day's total is exact). Tools are named by ccusage's `agent` fields
and `[agent] model` labels, or by Tokscale's `client`; a single-tool ccusage report does not
say which tool it is about, so the preview asks (Claude Code by default).

**Never on top of raw data.** The files are aggregates, so they are kept in
`imported_aggregate` (with the file in `import_batch`) and placed into the rollups under the
machine `@import` only where MyAIStats has nothing:

- a day counts only for a (tool, day) without raw events; when two files cover it, the one
  imported first wins;
- a session is listed only when no raw session has its id; its tokens count on its last day
  if that day is free;
- a month counts only when that tool has no raw data and no imported days in it (Tokscale's
  tool-less months: no data of any tool);
- undated rows (Tokscale models) are kept as file totals and never placed in time.

This is recomputed after every scan, so raw data that arrives later takes the day over.
Imported rows have no hour (`hour = -1`); hour-of-day charts skip them. The preview shows what
will be added, what is skipped because MyAIStats or another file already covers it, what was
imported before and what has no date. Importing the same file twice changes nothing. Deleting
a file from the list removes its rows and re-places the others. Sessions and batches are marked
"imported from ccusage/Tokscale".

**Export.** ccusage daily, monthly and session, and Tokscale models (`client,model`), monthly
and graph, for the current filters or all data, in the chosen cost mode, with project names
masked when "Hide project names" is on. ccusage has no reasoning field, so reasoning is added
to output; tools other than Claude Code are written as `[tool] model`, the label ccusage uses
in combined reports, so a re-import puts them back under their tool. Re-importing an export
into an empty database gives the same token and cost totals (tested for every format).

---

## 12. Source plugins (F4)

Tools without a built-in parser can be added as WebAssembly plugins: a sandboxed component gets
the bytes of matching files in folders the user approves and returns usage events (tool id
`plugin:<id>`). Off until enabled, read-only, no system access. See [plugins.md](plugins.md).

## 13. Cloud sessions and tasks

Work that runs on a provider's servers leaves no logs on this computer.

**Claude Code cloud sessions** (claude.ai/code, sessions started from GitHub or the Claude app).
On by default; Settings → Network turns it off. Every 10 minutes, with the Claude Code or Claude app login (see
[limits-and-alerts.md](limits-and-alerts.md) for where the login is read from):

1. `GET https://api.anthropic.com/v1/code/sessions?limit=200` with
   `anthropic-beta: ccr-byoc-2025-07-29` and `anthropic-version: 2023-06-01`, following
   `next_cursor` → `cursor` (at most 20 pages). This is the unofficial API Claude Code itself uses;
   it needs a login with the `user:sessions:claude_code` scope, so such a login is tried first.
2. Only where that answers 404 or 410, the list Claude Code used before:
   `GET /api/oauth/profile` → `organization.uuid`, then `GET /v1/sessions` with
   `x-organization-uuid`, following `has_more` / `last_id` → `after_id`.
3. Only when no session in the list has a total: `GET /v1/code/sessions/<id>` for the newest 20.

Each session object carries a running total in `external_metadata.usage` (`input_tokens`,
`output_tokens`, `cache_read_tokens`, `cache_write_tokens` and sometimes `cost_usd`), the model in
`config.model` (older list: `session_context.model`), the repository in
`session_context.sources[].git_repository.url` or `external_metadata.current_branches` and
`created_at` / `updated_at`. Ids are stored as `session_…` whichever list they came from
(`cse_…` in the current one). Sessions with `environment_kind: "bridge"` are Remote Control
sessions: they run on a person's own computer and are counted from its logs, so they are left out,
and rows earlier versions stored for them are removed. Titles, prompts and events are never read. Because the API gives one
total per session, not per request, `core::cloud` stores it as rows per local day under source
`claude_code`, machine `cloud`, dedup key `cloud:<session>:<day>`:

- a session seen for the first time has its total spread evenly over the days from `created_at`
  to `updated_at` (at most 60);
- later, whatever the total grew by is added to the day of `updated_at`.

The rows count in every total and show up in the machine filter as "Cloud". Cache writes are
counted as 5-minute writes; a reported `cost_usd` is kept as the tool's own cost, and without one
the tokens are priced like any other usage.

**Codex cloud tasks** (chatgpt.com/codex). Opt-in behind a consent dialog. Every 30 minutes, with
the ChatGPT login Codex CLI keeps in `$CODEX_HOME/auth.json` (`tokens.access_token`, and
`tokens.account_id` or the `chatgpt_account_id` claim of `tokens.id_token`):
`GET https://chatgpt.com/backend-api/wham/tasks/list?limit=20&task_filter=current` with
`ChatGPT-Account-Id`, following `cursor` (at most 10 pages). The format is undocumented and read
leniently (`items` / `tasks` / `data`; `id`; `created_at` as epoch seconds or RFC 3339; a status
word). Only task ids, times and status are stored, in `cloud_task`. The service reports no
tokens, so the Tools page shows a count (7 days, 30 days, all) rather than usage.

## 14. Ollama and LM Studio

Neither writes token logs. An opt-in proxy on `127.0.0.1` (Settings → Network) forwards a
tool's requests to the model server unchanged and keeps the model id, token counts and answer
times of each answer (source `ollama` / `lmstudio`). Formats, setup and the cloud equivalent used
for the API cost are in [local-models.md](local-models.md).

## Pricing notes

See [`pricing.md`](pricing.md) for the price list, model matching, tiers and fast mode.

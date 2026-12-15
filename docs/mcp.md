# MCP server (`myaistats-mcp`)

MyAIStats ships a small [Model Context Protocol](https://modelcontextprotocol.io) server so
Claude Code (or any MCP client) can ask about your AI coding spend while you work: "what has
this session cost so far?", "how close am I to the 5-hour limit?", "what did I spend this
week by model?".

- **Transport:** stdio. The client starts the binary; there is no port and no daemon.
- **Read-only:** it opens MyAIStats' own SQLite database with `mode=ro` and
  `PRAGMA query_only=ON`. It never runs migrations, never writes settings, never scans logs.
  If the database is from another MyAIStats version it refuses to start and asks you to open
  the app once.
- **No network:** it does not download prices or call any API. It uses the price list the app
  stored last.
- **Built with** the official Rust SDK, [`rmcp`](https://crates.io/crates/rmcp).

The binary is bundled with the app as a Tauri sidecar, next to the app executable
(`myaistats-mcp`, `myaistats-mcp.exe` on Windows).

## Adding it to Claude Code

Settings → **Add to Claude Code (MCP)** shows the exact command for your machine, for example:

```bash
claude mcp add --scope user myaistats -- '/opt/MyAIStats/myaistats-mcp' --db '/home/demo/.local/share/app.myaistats.desktop/myaistats.db'
```

Run it in a terminal, then restart Claude Code (or run `/mcp`).

The optional **Install** button writes the same entry for you. It works like the status-line
helper: nothing happens until you press it, you see the change first, and Uninstall undoes it.
Because `~/.claude.json` is large, rewritten by Claude Code all the time, and holds other
servers' settings (often API keys), the installer is careful:

- it edits the file in place: only the `mcpServers.myaistats` entry (or the `mcpServers` key
  holding it) is inserted or replaced, every other byte stays as it was, including indentation
  and line endings;
- the preview shows only the changed lines, and string values on the context lines are masked;
- the change is computed again on the file as it is when you confirm (Claude Code may have
  rewritten it meanwhile) and must match what you saw, otherwise you are asked to review again;
- the backup in `<app data>/mcp/backups/` holds the undo edit and a hash of the file as
  written, never a copy of the file;
- Uninstall restores the file byte for byte if it was not touched since; otherwise it removes
  only the `myaistats` entry (or puts back the entry it replaced).

With `CLAUDE_CONFIG_DIR` set, each `.claude.json` in those folders is offered too.

## Command line

```text
myaistats-mcp [--db <path>]
```

The database path is, in order: `--db`, the `MYAISTATS_DB` environment variable, then the app's
default data folder (`<local data dir>/app.myaistats.desktop/myaistats.db`). For the portable
build pass `--db` (the Settings command already does).

The server's working directory matters: Claude Code starts it in your project folder, and
`get_session_cost` without a session id uses it to find the session you are in.

## Tools

All tools are annotated read-only. Every result is JSON (`structuredContent`, also sent as text)
and has a `warnings` array. Amounts are USD numbers (`costUsd`) plus a formatted string in your
display currency (`cost`). `costBasis` says whether costs are API-equivalent list prices or the
tools' reported cost, following the cost mode in Settings.

| Tool | Arguments | Returns |
|---|---|---|
| `get_spend` | `period`: `today` (default), `week`, `month`, `range`, `all`; `from`/`to` (`YYYY-MM-DD`) for `range`; `group_by`: `tool`, `model`, `project` | cost, tokens by bucket, request count; `groups` when grouped |
| `get_limits` | none | each limit window as the tool reported it: percent used, `resetsAt`, `observedAt`, plan |
| `get_resets` | `kind` (`scheduled`, `unscheduled`, `banked`; optional), `days` 1–365 (default 30) | saved resets that can be spent now (label, left, end, windows they clear), bonus from early resets (7 days, 30 days, all time), reset history and hints to spend a saved reset |
| `get_extra_usage` | none | extra usage this month: spent, monthly cap, percent and the month-end projection; `enabled: false` without data |
| `get_forecast` | `tool` (optional tool id) | month-end spend (low/expected/high) and when each limit window runs out at the current pace (F6) |
| `get_session_cost` | `session_id` (full or prefix), or `cwd`; neither: the server's working directory | the session's cost, tokens, model, project, start/end, `active` (activity in the last 30 minutes) |
| `top_sessions` | `period` (default `week`), `from`/`to`, `limit` 1–50 (default 5) | most expensive sessions |
| `get_savings` | `period` (default `month`), `from`/`to` | prompt-cache savings, cache hit rate, cheaper-model savings and recommendations (F2) |

Weeks start on the day chosen in Settings; days follow your time zone setting.

Bad arguments come back as tool errors (`isError: true`) with a short reason, so the model can
correct itself.

## Warnings

Every result carries `warnings`, so Claude Code sees them without asking:

- **Session:** the caller's current session (matched by working directory) has cost at least
  the *Session cost warning* from Settings → Status line (default $5). Example:
  `This Claude session already cost $12.40 (warning threshold $5.00).`
- **Day:** today's spend reached *Daily spend warning* from Settings → Add to Claude Code
  (0, the default, turns it off).
- **Limits:** a limit window is at or above the *Warn at* percentage from Settings → Limits,
  with the reset time.

## Privacy

The server returns numbers, model ids, timestamps, session ids and project paths only, the same
fields the app stores. It has no access to prompt or response text because MyAIStats never
stores any.

## Tests

- `crates/core/src/mcp/tests.rs`: every tool against a fixture database written by the app and
  opened read-only (totals per period and group, session matching by folder and id, warnings,
  errors); writes through the API and raw SQL fail and the file is unchanged.
- `crates/mcp/tests/stdio.rs`: spawns the real binary, speaks JSON-RPC over stdio
  (`initialize`, `tools/list`, `tools/call` for each tool) and checks the database bytes are
  unchanged afterwards.
- `crates/core/src/mcp/install.rs`: in-place edit, byte-exact restore, merge after later edits,
  missing / empty / minified / CRLF files, masking, and that backups hold no file contents.

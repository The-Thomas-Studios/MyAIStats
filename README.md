# MyAIStats

A local desktop dashboard for your AI coding usage. MyAIStats reads the logs that Claude Code,
Codex CLI, Gemini CLI, Google Antigravity, GitHub Copilot, Cline, Roo Code, Kilo Code, OpenCode
and other tools already leave on your computer. It shows how many tokens you used, what that
would cost at API prices, which tools and models you prefer, when you work, and how close you
are to your subscription limits.

Fully local: no account, no telemetry, nothing uploaded. Runs on Windows 10/11, macOS and Linux.

English · [Русский](README.ru.md) · [Deutsch](README.de.md) · [Español](README.es.md)

![Overview, dark theme](docs/screenshots/overview-dark.png)

## Features

- **Overview:** today, week, month and all time in tokens and dollars, subscription payback
  ("Claude Max costs $100, you used $640 at API prices"), streaks, most expensive session,
  forecast for the month and anomaly hints.
- **Tokens & cost:** input, output, reasoning, cache read and cache write over time, and cost by
  tool or model. Shows reported cost next to the API-equivalent cost, with a "what if" panel: re-price
  everything on one model, or replace one model with another.
- **Tools & models:** favourites by tokens, cost or sessions, and how your preferences shifted
  month by month.
- **Time:** a year heatmap, active hours per day, hour × weekday, streaks, and a night-owl or
  early-bird badge.
- **Projects and sessions:** spend per repo (worktrees collapse into their repo). Sessions sit in
  a virtualised, searchable table with a per-request timeline, tags and notes. The optional
  **git link** ties sessions to commits, branches and PRs.
- **Savings:** where a cheaper model, better caching or a smaller context would have saved money.
- **Efficiency:** session health (A–F with reasons), money lost on failed, refused and interrupted
  calls, the weight of CLAUDE.md, MCP servers and skills in every request, compactions,
  permission prompts with copyable rule suggestions, unused MCP servers and skills, and the
  subagent tree of each session.
- **Time and pace:** how long the AI works while you wait and how long it waits for you, model
  speed by day with slow days marked, and the best hours to start heavy work.
- **Code:** the type of work of each session (feature, bug fix, refactoring, tests, docs) from
  its branch, commit messages and edited files, correctable by hand; how much AI-written code is
  still there after 7, 30 and 90 days; cost by folder and file as a treemap; languages and the
  detected stack of each project.
- **Accounts:** a personal and a work login of Claude Code, Codex or Gemini CLI are told apart
  from their config folders; filter every screen by account, name them, and see limits per
  account.
- **Local models:** Ollama and LM Studio requests, counted by an opt-in proxy on 127.0.0.1:
  tokens, speed, time to the first token, and what the same tokens would cost on a similar cloud
  model.
- **Phone view:** a read-only page for your phone on the same network, paired with a one-time QR
  code; incognito applies, and one button disconnects every device.
- **Limits:**
  - Claude Code 5-hour and weekly windows, from the official status-line data
    (status-line helper) or a request to Anthropic (on by default); never estimated;
  - Codex limits from its own logs and Antigravity quota buckets;
  - budgets with tray alerts and notifications.
- **Wrapped:** monthly and yearly recap cards, exported as PNG, ZIP or video.
- **Achievements:** more than 20 badges, all retroactive.
- **3D city** of your year at night: a district per month, a building per day, quality tuned to
  your device; exportable as STL for 3D printing.
- **Weekly report** as Markdown or HTML, plus an SVG **stats card** for your GitHub README.
- **MCP server:** ask your AI tool about your own usage, read-only. See [docs/mcp.md](docs/mcp.md).
- **Source plugins:** add a new tool as a sandboxed WebAssembly plugin. See
  [docs/plugins.md](docs/plugins.md).
- **Command palette** (`Ctrl/Cmd+K`) for screens, settings, sessions and actions.
- **Incognito mode** (`Ctrl+Shift+H` or the tray): project, repo and machine names become
  "Project A" and "Machine 1" everywhere, including exports and notifications. Use it for screen
  sharing.
- **Themes:** dark, light, neon, terminal and pastel, plus your own accent colour (adjusted
  for contrast automatically).
- **Portable version** for a USB drive. See [docs/portable.md](docs/portable.md).
- Import from and export to **ccusage** and **Tokscale**. CSV and JSON export, backup and restore.
- English, Russian, German and Spanish.

| | | |
| --- | --- | --- |
| ![Tokens](docs/screenshots/tokens.png) | ![Time](docs/screenshots/time.png) | ![Sessions](docs/screenshots/sessions.png) |
| ![Limits](docs/screenshots/limits.png) | ![City](docs/screenshots/city.png) | ![Command palette](docs/screenshots/palette.png) |

### Themes

| Dark | Light | Neon | Terminal | Pastel |
| --- | --- | --- | --- | --- |
| ![Dark](docs/screenshots/theme-dark.png) | ![Light](docs/screenshots/theme-light.png) | ![Neon](docs/screenshots/theme-neon.png) | ![Terminal](docs/screenshots/theme-terminal.png) | ![Pastel](docs/screenshots/theme-pastel.png) |

All screenshots come from demo mode with synthetic data.

## Privacy

- **Local only.** By default the app makes three kinds of network requests, and you can turn off
  each in Settings:
  - the public LiteLLM model price list, once a day (a bundled snapshot is used when off);
  - "Ask Anthropic for my Claude limits": your Claude plan limits from Anthropic's unofficial
    usage endpoint, at most once a minute, with the Claude Code or Claude app login. Without a
    login nothing is sent; when off, Claude limits come from the status-line helper;
  - "Count my Claude Code cloud sessions": the token and cost totals of Claude Code sessions that
    run in Anthropic's cloud (claude.ai/code, GitHub, the Claude app), every 10 minutes, from the
    unofficial sessions API with the same login and host. Titles and conversations are never
    read.

  Every other network feature is off until you turn it on and accept a consent dialog:
  - the local Antigravity language server on `127.0.0.1`;
  - the Ollama and LM Studio recording proxy on `127.0.0.1` (numbers only, never prompts);
  - the read-only phone view on your local network (one-time QR link, LAN devices only);
  - "Count my Codex cloud tasks": the number of Codex cloud tasks, every 30 minutes, from
    chatgpt.com with Codex CLI's ChatGPT login (task ids, times and status only);
  - "Check for new versions": once a day, GitHub's public releases API. It only shows a link to
    the release page; nothing is downloaded or installed.
- **Read-only towards your tools.** Other tools' files and databases are opened read-only. The
  only exceptions are the status-line helper and the MCP install, and both happen only when you
  press Install after seeing the change. A backup is made first, and Uninstall restores it
  exactly.
- **No prompt or response text.** Parsers keep only numbers, model ids, timestamps, session ids
  and project paths, plus tool names, the paths of files read or edited, and the names and sizes of
  loaded instruction files, MCP servers and skills (never their content).
- **No stored login tokens.** The Claude limits request reads Claude Code's token at request
  time, keeps it in memory only and never refreshes or writes it.

## Supported tools

| Tool | Status | Where the data comes from |
| --- | --- | --- |
| Claude Code | stable | `~/.claude/projects/**/*.jsonl` (`CLAUDE_CONFIG_DIR`) |
| Codex CLI | stable | `~/.codex/sessions/**/rollout-*.jsonl` (`CODEX_HOME`) |
| Gemini CLI | stable | `~/.gemini/tmp/*/chats/*.json` |
| Google Antigravity | beta | `~/.gemini/antigravity*/conversations/**/*.db` |
| Claude Code cloud sessions | beta | Anthropic sessions API with Claude Code's login (on by default) |
| Codex cloud tasks | beta | task count from chatgpt.com with Codex's login (opt-in) |
| Ollama, LM Studio | beta | no logs: an opt-in recording proxy on 127.0.0.1 |
| Cursor | stable | CSV export from cursor.com (Settings → Usage) |
| GitHub Copilot | stable | `~/.copilot/session-store.db`, OTEL export |
| Cline / Roo Code / Kilo Code | stable | VS Code `globalStorage/<extension>/tasks/` |
| Cline CLI, Kilo CLI | stable | `~/.cline/data/sessions/`, `~/.local/share/kilo/kilo.db` |
| OpenCode | stable | `~/.local/share/opencode/` |
| Zed Agent, Qwen CLI, Droid, Goose, Kimi | stable | see [docs/data-sources.md](docs/data-sources.md) |
| Grok Build, Amp | beta | see [docs/data-sources.md](docs/data-sources.md) |
| Anything else | | generic CSV / JSON import, ccusage and Tokscale files, or a [plugin](docs/plugins.md) |

On Windows, WSL distros that are running are scanned as well.

## Install

Download the file for your system from the
[Releases](https://github.com/the-thomas-studios/myaistats/releases) page:

- **Windows:** `…-windows-x64-setup.exe` (installer), or `…-windows-x64-portable.zip`. Unzip it
  anywhere; all data stays in `.\data`.
- **Linux:** `…-linux-x86_64.AppImage` (`chmod +x`, then run; add `--portable` to keep data
  next to it) or `…-linux-amd64.deb`.
- **macOS:** `…-macos.dmg`. The build is not signed yet: right-click → Open the first time.

### Build from source

You need Rust (stable), Node.js 22, pnpm and the
[Tauri prerequisites](https://tauri.app/start/prerequisites/) for your OS.

```bash
pnpm install
```

```bash
node scripts/build-sidecar.mjs
```

```bash
pnpm tauri build
```

For development, run `pnpm tauri dev`. To work on the UI in a plain browser with synthetic data,
start the demo bridge first:

```bash
cargo run -p myaistats-core --example serve -- --demo
```

```bash
pnpm --dir ui dev
```

## Documentation

- [Data sources](docs/data-sources.md): every path and format
- [Pricing](docs/pricing.md): price list, matching, overrides, tiers
- [Limits and alerts](docs/limits-and-alerts.md): status-line helper, budgets,
  forecast, anomalies
- [Code and savings](docs/code-and-savings.md): git link, savings, tags, search, compare
- [Agents and models](docs/agents-and-models.md): action spend, loops, heavy files, errors,
  model speed, cost per line, plan advice
- [Efficiency](docs/efficiency.md): session health, losses, context weight, compactions,
  permissions, unused MCP servers and skills, subagent tree
- [Time and pace](docs/time-and-pace.md): waiting time, speed by day, best start time, limit ETA
- [Code and projects](docs/code-and-projects.md): work type, code survival, cost by folder,
  languages and stack
- [Accounts](docs/accounts.md): detection, filter, names, limits per account
- [Local models](docs/local-models.md): the Ollama / LM Studio proxy and the cloud equivalent
- [Phone view](docs/phone.md): pairing, what the phone sees, security notes
- [Wrapped and data](docs/wrapped-and-data.md): recap, achievements, export, backup
- [Reports and sharing](docs/reports-and-sharing.md): weekly report, README stats card, 3D city,
  ccusage/Tokscale
- [MCP server](docs/mcp.md)
- [Source plugins](docs/plugins.md)
- [Portable mode and packages](docs/portable.md)

## Licence

MIT, see [LICENSE](LICENSE). Parts are ported from [ccusage](https://github.com/ryoppippi/ccusage)
and [Tokscale](https://github.com/junhoyeo/tokscale) (both MIT); see
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

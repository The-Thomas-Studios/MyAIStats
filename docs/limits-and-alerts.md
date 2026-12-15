# Limits, forecasts and alerts

Everything on this page runs locally on data MyAIStats already has. The only network request
involved is the optional Claude limits endpoint (Settings → Network, off by default).

## Where limit values come from

| Origin (`limit_snapshot.origin`) | Tool | How |
|---|---|---|
| `codex_log` | Codex CLI | `rate_limits` in the session JSONL (`token_count` events) |
| `claude_transcript` | Claude Code | rate-limit notices in transcripts |
| `claude_statusline` | Claude Code | the status-line helper (below) records `rate_limits.five_hour` / `seven_day` from the JSON Claude Code passes to status-line commands |
| `antigravity_statusline` | Antigravity CLI | the status-line helper records the `quota` buckets |
| `claude_oauth` | Claude Code | opt-in request to Anthropic's usage endpoint, at most once a minute with back-off; the login token is read at request time, kept in memory and never refreshed or stored |
| `estimate` | Claude Code | computed from your usage (below), labelled "estimate" everywhere |

A real value always wins over an estimate unless the estimate is more than 10 minutes newer.

### Claude estimate

Without the status line or the network opt-in, MyAIStats estimates the 5-hour and weekly Claude
windows:

- 5-hour blocks start at the first request after the previous block ended, floored to the hour
  (the rule ccusage uses); usage is the API-equivalent USD spent in the current block. The weekly
  window is aligned to the last real weekly reset when one was ever seen, otherwise it is the last
  7 days.
- The ceiling of a window, in API-equivalent USD, comes from (first that exists): the value you
  set in Settings, a calibration from real snapshots of the last 30 days (median of
  usage ÷ reported percent), or a rough plan default (Pro $6 / $60, Max 5× $30 / $300,
  Max 20× $120 / $1200 per 5 hours / week). The defaults are guesses; calibration and manual values
  are better.
- The plan is the one chosen in Settings. When none is chosen, it comes from the active Claude Code
  subscription on the Limits page: by name (Pro, Max 5×, Max 20×), else by its monthly price
  (under $60 Pro, under $150 Max 5×, otherwise Max 20×). A free plan gives no estimate.
- Estimates are stored at most every 5 minutes and only while no real Claude 5-hour value is
  current.

The Limits page shows one card per tool with all of its windows (5-hour, weekly, per-model weekly,
whichever the tool reports). Windows of an older plan are hidden once the tool reports a newer one.
When Claude Code is used but no window is known, the page says how to get them: the status line
helper, a plan for the estimate, or the network opt-in.

## Forecast (F6)

**Month end.** Daily totals of the current month plus the 28 days before it. With at least 14 days
of history each weekday gets a factor (that weekday's average ÷ overall average); with less, a flat
average is used. The remaining days are projected with those factors; the range is the 10th–90th
percentile of 600 bootstrap resamples of past daily values (same weekday factors). Shown for all
tools and per tool, in tokens and money, together with the day a monthly budget would be exceeded.

**Limit pace.** For every window with a percentage: the least-squares slope of the observations of
the current window in the last 60 minutes (needs at least 5 minutes between first and last), else
the share of the window's spend made in the last hour. The pace is projected to 100%; when that is
after the reset the UI says "will not hit 100% before the reset". A pace built on an estimated
window is labelled as an estimate. Full windows show the reset time instead of a pace.

## Unusual spend (F23)

For each day (and live for today), for all tools together and for each tool:

- baseline = median spend of the same weekday over the last 8 weeks; spread = MAD × 1.4826;
- flagged when spend ≥ 3 × baseline, ≥ baseline + 3 × spread, and ≥ the minimum from Settings
  (default $5);
- no day is flagged with less than 14 days of history before it.

The explanation names the single session that made at least 40% of the day's spend, else the project
with at least 50%, else the biggest model. A day marked "Expected" is hidden and never notified
again; it still counts in later baselines, because it did happen.

## Bloated context (F10)

For each request the prompt size is input + cache read + cache writes. The model's context window
comes from the LiteLLM price list (`max_input_tokens`) or a per-model override in Settings. A session
is flagged when:

- a prompt passes the share of the window set in Settings (default 60%), or
- the average cost of the last five requests is at least 3× that of the first five (sessions with
  10+ requests) while output per request stayed small (at most 1.5× the start, or under 2,000
  tokens).

Advice, using only commands the tools really have:

| Tool | Advice | Why |
|---|---|---|
| Claude Code | `/compact` | built-in command that summarises the conversation in place |
| Codex CLI | `/compact` | built-in command with the same purpose |
| all others (Gemini CLI, Antigravity, Copilot, Cursor, OpenCode, Cline, Grok, …) | start a new session | no documented in-place compaction command that applies to every version, so MyAIStats does not invent one |

## Notifications

| Kind | When | Dedup |
|---|---|---|
| Limit warning | a window reaches the threshold (default 80%) | once per window cycle |
| Limit reached | a window reaches 100% | once per window cycle |
| Limit reset (off by default) | a real window that was above the threshold reset within the last hour | once per reset |
| Budget | spend passes a budget | once per budget period |
| Unusual spend | today is flagged | once per day per tool (and once for all tools) |
| Bloated context | a session active in the last two hours is flagged | once per session |

Sent notifications are recorded in `notification_log` (keys only, no text) and pruned after 60
days. During quiet hours nothing is sent and nothing is recorded, so conditions that still hold
afterwards are reported then. Texts follow the UI language (ru, en, de, es).

## Status-line helper

`myaistats-statusline` is a tiny sidecar that Claude Code and Antigravity CLI can run as their
status-line command. Installing it is an explicit action in Settings:

1. MyAIStats shows the exact diff of the tool's `settings.json`.
2. On confirmation it saves a backup of the original file in its own data folder and writes the
   change atomically. Key order, line endings and unknown fields are kept.
3. Your previous status-line command is chained: the helper runs it with the same input and prints
   its output.
4. Uninstall restores the file byte for byte; if you edited the file since, only the `statusLine`
   entry is put back.

On every refresh the helper prints a short line (`Opus · 5h 62% · 7d 21% · $1.23`), appends the
limit values to `<data>/snapshots/<tool>.jsonl` only when they changed, and never fails loudly (it
always exits 0). It reads no transcripts and stores no prompt text: only the session id, limit
numbers, model id, plan tier and the session cost.

**Warning prefix.** When the session cost passes the threshold from Settings (default $5) or the
current session is flagged for its context (live from the status-line JSON, or from
`<data>/statusline/flags.json`, which the app refreshes), the line starts with a warning such as
`! $7.40 · context 72% → /compact`. Antigravity gets "new session" instead of `/compact`.

## Live updates

The app watches the tools' log folders (2-second debounce, at most 10 seconds of delay during a
burst of writes) and re-parses only the changed files. A full incremental scan runs every 5 minutes
as a safety net, or every minute when the file watcher cannot start. Every 15 seconds the app
reads new status-line snapshots, stores estimates, works out notifications and refreshes the tray
(`Claude 5h: 62% · at this pace 100% at 16:40`).

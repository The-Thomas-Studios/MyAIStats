# Limits, forecasts and alerts

Everything on this page runs locally on data MyAIStats already has. The only network request
involved is the Claude limits endpoint (Settings → Network, on by default), which also reports
extra usage and saved resets. The usage of Claude Code cloud sessions comes from a separate
request described in [data-sources.md](data-sources.md#13-cloud-sessions-and-tasks).

## Where limit values come from

| Origin (`limit_snapshot.origin`) | Tool | How |
|---|---|---|
| `codex_log` | Codex CLI | `rate_limits` in the session JSONL (`token_count` events) |
| `claude_transcript` | Claude Code | rate-limit notices in transcripts |
| `claude_statusline` | Claude Code | the status-line helper (below) records `rate_limits.five_hour` / `seven_day` from the JSON Claude Code passes to status-line commands |
| `antigravity_statusline` | Antigravity CLI | the status-line helper records the `quota` buckets |
| `claude_oauth` | Claude Code | request to Anthropic's usage endpoint (on by default, Settings → Network turns it off; nothing is sent without a Claude Code login), at most once a minute with back-off; the login token is read at request time, kept in memory and never refreshed or stored |

**Claude: Anthropic first, status line as fallback.** With "Ask Anthropic for my Claude limits"
on (the default since 0.3.0; settings saved by 0.2 had it off and turn it on once), Anthropic's
answer is the main source of Claude windows: an API value younger than 10 minutes wins over newer
status-line values. When there is no login, the login expired, the request fails or the response
no longer has the expected windows, the status-line helper's values are used, and the Limits card
says which source is shown. The login token comes from `CLAUDE_CODE_OAUTH_TOKEN` first; then every
store Claude Code uses is read, the login that expires last first: the macOS Keychain, the
Windows Credential Manager (generic items `Claude Code-credentials/claude-code-user`, or pieces
`…#0`, `…#1` with an index `…#m`, which newer Claude Code builds use on Windows) and
`.credentials.json` in every Claude config dir. On Windows the Claude desktop app's own login is
read too: Claude Code inside the app (its Code tab) uses the app's login, not these stores. The
app keeps its tokens in `config.json` (`oauth:tokenCacheV2`, older builds `oauth:tokenCache`) in
`%LOCALAPPDATA%\Claude-Data\claude_<id>`, `%APPDATA%\Claude` or the Microsoft Store folder,
encrypted like Chromium's OSCrypt: AES-256-GCM with a key in the sibling `Local State` that only
your Windows account can unwrap (DPAPI). MyAIStats decrypts it in memory for one request, reads
only those two keys and writes nothing. Claude Code can leave an old copy behind when it moves its
login, so a stale file does not hide a fresh login elsewhere; a login with the `user:profile`
scope is preferred. A login Anthropic refuses (401 or 403) gives way to the next one, at most four
per request. When every login found is
past its `expiresAt`, it is treated as expired without a request. MyAIStats never renews a
login. Claude Code logins end on a fixed date and using Claude Code does not extend them, so an
expired Claude Code login needs `claude /login` in a terminal; the Claude app renews its own login
while it runs. On macOS the app's login is not read (its key is in the app's own Keychain item,
which would ask for your password), so working only in the app there leaves Claude Code's login to
expire, and the app's sessions do not run the status line. Cloud sessions are counted by the cloud sessions request, which needs the
same login. The request sends the same headers as Claude Code
(`claude-cli/<version> (external, cli)` and `anthropic-beta: oauth-2025-04-20`) to
`/api/oauth/usage?cedar_ember=1`.

MyAIStats does not estimate limits: every value comes from the tool itself. Claude Code does not
write its limits to its logs, so its windows need the Anthropic request or the status-line helper.
When Claude Code was used in the last 30 days and no window is known, the Limits page asks you to
install the helper, with the install button right there. Estimates stored by earlier versions are
deleted on upgrade.

The Limits page shows one card per tool with all of its windows (5-hour, weekly, per-model weekly,
whichever the tool reports). Windows of an older plan are hidden once the tool reports a newer one.
A tool's limits are hidden when it was not used in the last 30 days and has no active subscription
on the Limits page; notifications, the tray and the MCP server follow the same rule.

## Saved resets, extra usage and bonus value

The same Anthropic answer carries:

- `five_hour`, `seven_day`, `seven_day_opus`, `seven_day_sonnet` and `limits[]`: the windows.
  `limits[]` repeats the first two as `session` and `weekly_all`; each window is kept once. Entries
  with an unknown `kind` still show up, under that kind's name.
- `extra_usage` (`is_enabled`, `monthly_limit`, `used_credits`, `utilization`): pay-as-you-go use
  beyond the plan. Anthropic reports money in cents; MyAIStats stores dollars. Numeric fields of
  `spend` are kept alongside.
- `cedar_ember` (only sent to Claude Code's client string): saved resets with `eligible` and
  `grants[]` (`label`, `resets_total`, `resets_left`, `starts_at`, `ends_at`, `clears`, `paused`,
  `usable_now`, `unavailable_reason`). Every unpaused reset that has not run out counts as saved,
  also one Anthropic holds until you hit a limit (`needs_limit`). A reset can be spent when the account is eligible and the grant is `usable_now`,
  not `paused` and has `resets_left > 0`.

Anthropic can refuse to share saved resets with a login (`ineligible_reason: "surface"`); the card
then says that the app does not know whether there are any. If this computer has other Claude logins
(for example Claude Code's own next to the Claude app's), they are asked as well, at most every 30
minutes and only when `/api/oauth/profile` shows the same account and organisation. The login that
gets the resets is used first from then on.

Extra usage and saved resets are stored only when they change (and once an hour otherwise), so
polling does not grow the database.

**Resets.** Every tool's snapshot history is checked for resets (`limit_reset`):

| Kind | Rule |
|---|---|
| `scheduled` | the window reached its `resets_at` (2 minutes of clock slack) and dropped or moved on to a new reset time |
| `banked` | the window dropped by at least 10 points, to at most half, before its reset time, and a saved reset's `resets_left` went down within 10 minutes of the drop |
| `unscheduled` | the same early drop with no saved reset spent: a reset the provider granted |

One reset per window is kept within 10 minutes, however many sources reported it.

**Bonus value.** An early reset gave back the percent used just before it. Its value at API prices
is the API-price spend of that tool in the window so far; for a window younger or quieter than 5 %
it is the price of a percent in the last 10 closed windows of the same kind times the percent given
back. The Limits page sums resets, percent per window and value for the last 7 days, 30 days and
all time. The percent is summed per tool and window, so Claude and Codex are never added together.

**Subscription payback.** Each billing period of a subscription also shows the value of the early
resets of that tool inside it (`bonusUsd`), and the tool row shows the multiple with that bonus:
(API-price usage + bonus) ÷ paid.

**Extra usage forecast.** The month-end amount at this month's pace: the rise between this month's
first and latest observation when they are at least a day apart, otherwise the amount so far spread
over the part of the month that has passed. Shown against the monthly cap.

**Unused limit.** For every window that closed (its `resets_at` passed) the highest percent
observed in that cycle is its use; 100 minus that is what was lost. The Limits page shows the
average unused percent and the sum of lost windows (unused percent ÷ 100) for the last 7 and 30
days, per tool and window.

**Reset timeline.** Every row of `limit_reset` from the last 90 days, newest first, with a filter
for scheduled, unscheduled and saved resets. Early ones show how early they came and what they were
worth.

**Limit heatmap.** For the window picked (Claude or Codex, 5 hours or weekly), the rise of the
percent between two consecutive observations of the same cycle is put in the local weekday and
hour of the later one, over the last 28 days. Drops and new cycles add nothing.

**When the limit comes from the status line.** With the Anthropic request on, a failed request is
stored as a reason (`signed_out`, `expired`, `rate_limited`, `http`, `network`, `format`). While
the Claude windows shown are not Anthropic's own, the Limits page and the tray say so and why.

## Forecast (F6)

**Month end.** Daily totals of the current month plus the 28 days before it. With at least 14 days
of history each weekday gets a factor (that weekday's average ÷ overall average); with less, a flat
average is used. The remaining days are projected with those factors; the range is the 10th–90th
percentile of 600 bootstrap resamples of past daily values (same weekday factors). Shown for all
tools and per tool, in tokens and money, together with the day a monthly budget would be exceeded.

**Limit pace.** For every window with a percentage: the least-squares slope of the observations of
the current window in the last 60 minutes (needs at least 5 minutes between first and last), else
the share of the window's spend made in the last hour. The pace is projected to 100%; when that is
after the reset the UI says "will not hit 100% before the reset". Weekly and other windows longer
than five hours use the last 24 hours (at least an hour between first and last observation). Full windows show the reset time instead of a pace.

**Use it before the reset.** When less than an hour is left to a window's reset and less than 50%
of it is used, the rest is lost at the reset: the Limits page and the tray suggest starting a heavy
task now.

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
| Limit runs out soon | at the current pace a window reaches 100% before its reset, within the lead time (30 min for 5-hour windows, 12 h for weekly ones; Settings) | once per window cycle; replaces the warning above ([time-and-pace.md](time-and-pace.md#limit-runs-out-soon)) |
| Limit reached | a window reaches 100% | once per window cycle |
| Limit reset (off by default) | a real window that was above the threshold reset within the last hour | once per reset |
| Budget | spend passes a budget | once per budget period |
| Unusual spend | today is flagged | once per day per tool (and once for all tools) |
| Bloated context | a session active in the last two hours is flagged | once per session |
| Saved reset runs out | a saved reset with resets left ends within 24 hours | once per grant and end time |
| Spend a saved reset | a Claude window is at or above the hint threshold (default 85%, Settings), more than 2 hours from its scheduled reset, and a saved reset that clears it can be spent | once per window cycle |
| Unscheduled reset | a window reset early with no saved reset spent (seen in the last 6 hours) | once per reset |
| Session summary | a session got no request for 15 minutes, had at least the minimum active time (default 5 minutes, Settings) and ended within the last 2 hours | once per session |
| New version (opt-in) | the update check found a newer release | once per version |

The saved-reset and unscheduled-reset rows are one setting, "Saved and unscheduled resets" (on
by default).

The session summary (on by default, "Session summary" in Settings) reads "Session finished:
Claude · atlas" with cost, tokens, length and active time, e.g. "$2.50 · 160K tokens · 40m (40m
active)". Only sessions that ended in the last two hours are summed up, so the first scan after
install does not announce old sessions. In incognito mode the project name is replaced by its
alias.

### Update check (opt-in)

"Check for new versions" (Settings → Network, off by default, consent dialog) asks
`api.github.com/repos/the-thomas-studios/myaistats/releases/latest` once a day, or three hours
after a failed check. Drafts and pre-releases are ignored. The request carries no token and no
data about you beyond what any HTTPS request does. When a newer version exists the sidebar shows a
banner, Settings → About shows the version and a notification is sent once. Nothing is downloaded
or installed: the button opens the release page in the browser, and only links under the
project's releases are opened.

The tray lists each window with its pace, the fallback reason when Claude limits come from the
status line, and "Saved resets: N · next runs out …" while the account has any.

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
reads new status-line snapshots, works out notifications and refreshes the tray
(`Claude 5h: 62% · at this pace 100% at 16:40`).

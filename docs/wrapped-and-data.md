# Wrapped, achievements and your data

## Achievements

24 badges in five groups. They are computed from the daily rollups and the session table, so
they are retroactive: a fresh install with a year of logs unlocks everything earned in that year,
each with the date it was actually earned. Unlock times are stored in the `achievement` table and
never taken back, even if data is later deleted or filtered.

| Group | Badges |
| --- | --- |
| Milestones | first session; 100 and 1,000 sessions; 1M, 10M, 100M and 1B tokens |
| Spend (API prices) | $100, $1,000, $10,000 all time; a $100 day; "subscription crusher" (one tool used 10× its subscription price at API prices in a calendar month) |
| Habits | 7-, 30- and 100-day streaks; night coder (10 days with most tokens between 00:00 and 05:00); early bird (10 days started between 05:00 and 08:00); weekend warrior (20 weekend days); comeback (a break of more than 30 days) |
| Variety | 5 tools, 10 models, 10 projects |
| Skill | marathon (a session longer than 4 hours); cache master (80% of prompt tokens from the cache, after at least 1M prompt tokens) |

A subscription only counts towards "subscription crusher" when its price is in USD or in the
display currency with a set exchange rate; MyAIStats never guesses a rate.

New unlocks are found by the background tick (at most once a minute) and shown as an in-app toast
and, when "Notify about new achievements" is on, a system notification (quiet hours respected).

## Wrapped

The Wrapped screen summarises any calendar month or year that has data as 8–13 animated cards:
total tokens (with a novels/pages comparison and the change against the period before), the API
price against what the subscriptions cost, top tool, top model, top project, busiest day, the
hour-of-day "rhythm" (night owl / early bird / daytime builder / evening hacker), the longest
streak, the biggest session, the preference shift between the first and the second half of the
period (top model by tokens), achievements earned in the period, and a closing summary. Cards
without data (no sessions, no subscriptions…) are left out.

Cards are drawn on a `<canvas>` (`ui/src/wrapped/render.ts`) at 1080 px width, so the preview and
every export come from the same code. All text is localised (en, ru, de, es).

**Hide project names** (Wrapped screen or Settings → Data) replaces project names with
"Project A", "Project B"… in the cards and in every other export.

### Exports

| Export | Format | How |
| --- | --- | --- |
| This card | PNG 1080×1920 (story) or 1080×1080 (square) | `canvas.toBlob` |
| All cards | ZIP with `story/NN-card.png` and `square/NN-card.png` | JSZip, in the UI |
| Whole sequence | MP4 or WebM video, 3.6 s per card, 30 fps | `canvas.captureStream` + `MediaRecorder`, in real time |
| Whole sequence (fallback) | Animated GIF, 360 px wide, 6 fps animation | PNG frames → `gif_encode` command → `gif` crate in Rust |

The video path is chosen at runtime (`videoSupport()` in `ui/src/wrapped/export.ts`): MP4
(`video/mp4;codecs=avc1`) if the WebView can record it, else WebM (VP9/VP8), else the GIF fallback.
The Wrapped screen shows which path it will take. Identical consecutive GIF frames are merged into
one longer frame, so the hold time of each card costs one frame.

| Platform (WebView) | Expected path | Verified |
| --- | --- | --- |
| Linux, Chromium (dev bridge, Playwright) | MP4 (H.264); GIF fallback when `MediaRecorder` is removed | yes: a 2026 Wrapped exported as PNG, ZIP (26 PNGs), 47 s 1080×1920 H.264 MP4 and a 208-frame GIF |
| Windows (WebView2, Chromium) | MP4 or WebM, same engine as above | not yet, on a Windows machine |
| macOS (WKWebView) | MP4 (`MediaRecorder` since Safari 14.1) | not yet, on a Mac |
| Linux (WebKitGTK) | depends on the distribution's WebKitGTK and GStreamer build; GIF fallback when `MediaRecorder` is missing | not yet |

## Data export

Settings → Data → Export data writes requests (`usage_event`), sessions or daily rollups as CSV or
JSON (an array of objects). "Current view" applies the filters at the top (dates, tools, models,
projects, machines, tags); "All data" ignores them. Times are ISO 8601 UTC, days are local dates
(`YYYY-MM-DD`), costs are USD at API prices plus the tool-reported cost where there is one. No
prompt or response text exists in the database, so none can be exported.

Two more datasets cover limits: "Limit window history" (every limit reading: time, tool, window,
percent used, window length, reset time, origin, plan) and "Resets" (time, tool, window, kind,
percent before and after, expected reset time, value at API prices, saved reset label). Their
date range and tool filter follow the same scope.

## Backup and restore

"Back up now" writes `backups/myaistats-YYYYMMDD-HHMMSS.db` in the app data folder with
`VACUUM INTO` (a consistent, compacted snapshot; the live database is not locked for writing for
long). Restoring (from the list, or from any file in the app) first checks the file is a MyAIStats
database no newer than this version, backs up the current database as
`backups/before-restore-….db`, then copies the backup in with SQLite's backup API and runs any
pending migrations.

## Delete all MyAIStats data

Restores any status line MyAIStats installed (exactly as it was before), empties every table of
the MyAIStats database (settings included) and removes MyAIStats' own folders in its data folder
(`statusline/`, `backups/`, `reports/`). Logs of the AI tools are never touched, so the next scan
reads them again. The confirmation dialog requires typing a word.

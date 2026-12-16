# Git link, savings, tags, search and compare

Everything on this page is computed locally from data MyAIStats already stores. None of it makes
a network request.

## Git link (Projects → Code, session drawer → Code)

MyAIStats links sessions to the commits you made in the same project folder.

**What is read.** For every distinct project folder of local sessions, `git rev-parse` finds the
repository root and `git config user.email` your email. Then `git log --all --no-merges` reads
your commits (author email must match) with their numstat, and `git rev-list` maps merge commits
to the commits they brought in. Branch names come from the reflog files under `.git/logs`, which
are read as plain files.

**Read-only.** Every git call runs with `--no-optional-locks`, `GIT_OPTIONAL_LOCKS=0`,
`core.fsmonitor=false` and `core.untrackedCache=false`, and never runs a command that writes. A
test builds a temporary repository, links it and checks that every file in it, `.git` included,
is byte-for-byte unchanged afterwards (also after toggling "hide commit messages").

**What is stored.** Per commit: hash, author time, first line of the message (empty when
"Hide commit messages" is on), lines added and deleted, PR number, branch, and whether it has an
AI trailer. Nothing else: no diffs, no file names, no other authors' commits. Code survival
([code-and-projects.md](code-and-projects.md#code-survival)) adds line counts per commit.
Turning the link off in Settings deletes all of it.

**Matching.**

- A commit belongs to a session when its time falls between the session start and 30 minutes
  after the session end.
- Confidence is *high* when the commit carries an AI trailer (`Co-authored-by`, `Assisted-by`,
  `Generated-by` … naming an AI assistant), otherwise *medium*.
- When several commits fall into one session, the session's cost is split between them by
  changed lines (equally when none has line counts).
- When several sessions match one commit, each pays its own share; the commit also shows each
  session's share of the active time.
- The PR comes from `(#123)` at the end of the subject or `Merge pull request #123`; otherwise
  the branch from the reflog is used, a feature branch winning over `main`/`master`.
- Lockfiles (`Cargo.lock`, `package-lock.json`, `pnpm-lock.yaml`, …), minified files, source maps,
  snapshots and `dist/`, `build/`, `vendor/`, `node_modules/`, `target/` are not counted as
  changed lines.

**Metrics.** Cost per commit, per PR and per changed line divide the linked cost by the number
of linked commits, PRs and counted lines in the filtered range. "Most expensive features" groups
the linked cost by PR, or by branch for commits without a PR.

The sync runs after each scan, at most every 10 minutes, or from Settings → Git link → Sync now.

## Savings

- **Saved by caching** = Σ cache-read tokens × (input price − cache-read price), per model.
  The hit rate is cache-read tokens ÷ all prompt tokens (input + cache read + cache writes).
- **Cheaper model on simple requests.** A request is simple when its output is at most 600
  tokens and its prompt at most 30,000 tokens (both in Settings). Simple requests are priced again
  on the small model of the same vendor (Claude Haiku, GPT mini, Gemini Flash) and the difference
  is shown as an estimate, labelled "estimate, quality not taken into account".
- **Recommendations** (top five by $/month, scaled from the selected range to 30.44 days):
  - *Low cache hit rate*: a model with at least 1M prompt tokens and a hit rate below 50%;
    the gain assumes an 80% hit rate.
  - *Rarely read 1-hour cache*: 1-hour cache writes read fewer than twice on average; the gain is
    the price difference to 5-minute writes.
  - *Fast mode*: the premium paid over the normal rate.
  - *Long context*: requests whose prompt is above the context warning level of the model's
    window (Settings → Notifications, 60% by default); the gain assumes the context had been
    compacted to 10% of the window.
  - *Newer model costs less*: a newer model of the same tier with a lower price for the same
    tokens.

A model is never suggested when it has no price, only a fuzzy price match, or a zero price, and
never an older generation than the one in use.

## Tags and notes

Six built-in tags (bug, feature, refactor, experiment, learning, docs) plus your own tags with a
colour. Tag one session in its drawer or many at once from the Sessions table. Auto-tag rules
match by project, branch prefix (from the git link) or tool and run whenever sessions are rebuilt;
removing a rule removes the tags it set. Notes are free text you write yourself; they stay in the
local database.

Tags work as a filter in the top bar (a session matches when it has any selected tag) and the
"Work types" card on Tools & models shows cost per tag. A session with several tags counts under
each of them.

## Global search (Ctrl+K)

The command palette searches screens, actions, sessions, projects, tags and session notes in one
box. Projects match by name or path and show their session count and cost; tags show how many
sessions carry them; a note match shows the text around the match and opens that session. Notes
and tags are MyAIStats' own metadata, so this never touches prompt text. At least two characters
are needed; `%` and `_` are matched literally.

## Session search

The search box matches word prefixes over tool, project, path, model, machine, tags, note,
commit subjects and session id (SQLite FTS5 over MyAIStats' own metadata; prompt text is never
stored, so it cannot be searched). The filter button adds cost and active-time ranges. On 100,000
sessions every search runs in under 100 ms (`search_over_100k_sessions_is_fast`).

The drawer shows spend per minute (idle stretches over 5 minutes are collapsed and marked), the
list of requests with their cost, and the linked commits.

## Compare

Compare mode (top bar) puts the selected range next to another one:

- **Previous period** — a whole month is compared with the previous whole month, a whole year with
  the previous year, a whole week with the previous week; any other range with the same number of
  days right before it.
- **Same period last year** — a whole month is compared with the same month a year earlier, a
  whole week with the week 364 days earlier (same weekdays), any other range with the same dates a
  year earlier (29 February maps to 28 February).
- **Custom** — any two ranges.

Each metric shows the % change; when the earlier value is zero the change reads "new" (or 0% when
both are zero). The Overview card compares this month so far with the same days a year earlier and
says so when there is no data for last year.

## Active hours (Time)

The Time screen charts active hours per day for the selected filters. Requests of all tools are
put on one timeline; the gap between two neighbouring requests counts as active when it is under
15 minutes, and longer gaps are breaks. Two tools working in parallel therefore count once, so a
day never has more than 24 active hours. The tooltip splits the day by tool (each tool's own
requests, measured the same way; these can add up to more than the day) and gives the number of
sessions. The card shows the total, the daily average over active days and the busiest day.
Session active time in the drawer and the weekly report uses the same 15-minute rule within one
session.

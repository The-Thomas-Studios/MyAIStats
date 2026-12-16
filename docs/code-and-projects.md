# Code and projects

Four views of what the AI did to your code. Everything is computed locally from data MyAIStats
already stores; nothing is sent anywhere.

| View | Where | Command | Needs |
|---|---|---|---|
| Work type | Tools page, session drawer | `work_kinds`, `session_work`, `session_work_set` | git link or file paths |
| Code survival | Projects → Code | `survival` | git link |
| Cost by folder | Projects → Code | `folder_costs` | file paths |
| Languages and stack | Projects → Code | `languages` | file paths; project folders on this machine for the stack |

*File paths* are the paths of the files a session read or edited. Only Claude Code and Codex
write them to their logs. For other tools the cards say "this tool does not write file paths"
and leave them out instead of showing zeros.

## Work type

Every session gets one of six types: **feature**, **bug fix**, **refactoring**, **tests**,
**docs** or **other**. The type is decided at query time from the first signal that says
something:

1. **Branch name.** The first part of the branch of the session's linked commits:
   `fix/…`, `feature-…`, `docs_…`, `refactor/…`, `test/…`. `main`, `master` and names without a
   separator say nothing.
2. **Commit messages.** A conventional-commit type (`fix(api)!: …`) or the first word of the
   subject (`Fix …`, `Add …`, `Rename …`). "Update README" counts as docs, "Improve tests" as
   tests. With several commits the most frequent type wins. With "Hide commit messages" on,
   no subjects are stored and this signal is skipped.
3. **Edited files.** When at least 70% of the files a session edited are docs (`.md`, `.rst`,
   `docs/`) or tests (`tests/`, `*.test.ts`, `*_test.go`, `test_*.py` …), the session is docs or
   tests. Edits alone cannot tell a bug fix from a feature, so other edits say nothing.

Sessions with no signal, or none that matched, count as **other**. The card's note says how many
sessions each signal decided.

Words used: *feature* — feat, feature, add, implement, introduce, support, allow, enable, new,
create, show; *bug fix* — fix, bug, bugfix, hotfix, patch, resolve, correct, repair, revert;
*refactoring* — refactor, rename, move, extract, simplify, cleanup, tidy, restructure,
reorganize, split, perf, optimize, speed, style; *docs* — docs, doc, documentation, readme,
changelog; *tests* — test, tests, testing, spec; *other* — chore, ci, build, deps, release,
bump, merge.

**Correcting by hand.** In the session drawer, pick a type under "Work type". The choice is
stored in the table `session_work` (source, session id, type) and wins over the automatic type.
"Automatic" removes it. Hand-set types are counted in the card's note.

The Tools page shows cost per type by month and a table with sessions, cost and cost per session.
The same card switches to the old view by tag.

Work types and tags are separate: auto-tag rules and hand-set types never overwrite each other.

## Code survival

The share of lines added in commits linked to AI sessions that are still in the repository
**7, 30 and 90 days** after each commit, in total, by project and by tool.

**How it is measured.** For a commit C and a horizon of N days:

1. The repository as it was N days after C: `git rev-list -1 --first-parent --before=<C + N days> HEAD`.
2. The files C added lines to: `git show --numstat --no-renames C`. Binary files, lockfiles and
   generated files (the same list the git link leaves out) are skipped; at most the 40 files with
   the most added lines are looked at.
3. If C is not an ancestor of that commit (`git merge-base --is-ancestor`), C never reached the
   main line by then and is **left out** of the rate. The card counts these commits.
4. Otherwise `git blame --root -l -s <that commit> -- <file>` counts the lines still attributed to
   C. Lines alive are capped at lines added.

**When.** In the background after each git link sync (at most every 10 minutes), about 15 seconds
at a time, oldest commits first; "Sync now" on the git link runs it at once. A horizon is measured
only once the commit is old enough, so in a short period the 30- and 90-day columns say "Not 30
days old yet". A measurement never changes once made, so it is stored (`code_survival`: repo,
hash, horizon, lines added, lines alive) and never repeated. Only counts are stored, never file
names or content.

**Weighting.** A commit shared by several sessions counts in each with the session's share of
it, so a project's or tool's rate is `Σ share × alive / Σ share × added`.

**Read-only.** Every call runs with the same read-only settings as the git link
(`--no-optional-locks`, no fsmonitor, no untracked cache); the repository test checks that the
working tree and `.git` are unchanged afterwards. Turning the git link off deletes the stored
measurements with the rest of the git data.

## Cost by folder

A treemap of cost by project, folder and file, three levels deep (click to zoom in, the
breadcrumb to go back; the table view lists the same). Built from the read and edit tool calls of
Claude Code and Codex:

* The cost of each request is split evenly over the distinct files it read or edited. A request
  that touched no file is not in the treemap, so its total is less than the period's cost.
* Paths are made relative to the session's project folder. Files outside it (`~/.claude/…`,
  other repositories) sit under "Outside the project". Relative paths (Codex patches) are inside.
* Per level the 12 most expensive entries are shown; the rest fold into "Other files". At most 12
  projects.

## Languages and stack

**Languages** come from the extensions of the files a session edited (`.rs` → Rust, `.tsx` →
TypeScript (JSX), `Dockerfile`, `Makefile` …). JSON, YAML, TOML, XML and INI count as "Config";
unknown extensions as "Other". A request's cost is split over its edited files as above. The card
shows cost, edits, files and sessions per language.

**Stack** is detected from the project folders of this machine's sessions (up to 4 folders per
project): the root and its direct subfolders (at most 30, skipping hidden folders,
`node_modules`, `target`, `dist`, `build`, `vendor` and virtualenvs) are checked for build files:

| File | Adds |
|---|---|
| `package.json` | Node.js, and from its dependencies: Next.js, React, Vue, Svelte, Angular, Solid, Tauri, Electron, Express, Fastify, NestJS, Vite, Tailwind CSS, TypeScript |
| `tsconfig.json` (next to `package.json`) | TypeScript |
| `Cargo.toml` | Rust; Tauri, Tokio, Axum, Actix from its dependencies |
| `pyproject.toml`, `requirements.txt`, `setup.py`, `Pipfile` | Python; Django, Flask, FastAPI, PyTorch, pandas, NumPy |
| `go.mod` | Go |
| `pom.xml`, `build.gradle`, `build.gradle.kts` | Java (Maven), Java (Gradle), Kotlin (Gradle) |
| `Gemfile`, `composer.json` | Ruby (Rails), PHP (Laravel) |
| `Package.swift`, `pubspec.yaml`, `mix.exs` | Swift, Dart (Flutter), Elixir |
| `CMakeLists.txt`, `*.csproj` / `*.sln` | C/C++ (CMake), .NET |
| `tauri.conf.json` | Tauri |
| `Dockerfile`, `docker-compose.yml`, `compose.yaml` | Docker |

Frameworks are listed first, then languages and runtimes, then tools.

Only manifests up to 512 KB are read, and only dependency names are looked at. Nothing is
stored: the stack is detected when the card is computed and cached like every other query.
Projects whose folders are not on this machine (other machines, deleted folders) have no stack.

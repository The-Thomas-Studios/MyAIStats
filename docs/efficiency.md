# Efficiency

The **Efficiency** page shows where tokens go besides the work itself: the fixed context every
request carries, compactions, calls that failed, permission prompts and loaded tools that are
never used. The session drawer has an **Agents & health** tab with the session's grade and its
subagent tree.

Everything here comes from *session marks* the Claude Code and Codex parsers keep next to the
usage (see data-sources.md): names, sizes, counts and times. The content of instruction files,
skill lists, MCP instructions, prompts and answers is measured (≈ 4 bytes per token) and never
stored.

All cards follow the global filters (period, tools, models, projects). A card that needs data a
tool does not write says so under the card ("this tool does not write …") instead of counting
that tool as zero.

## What each tool writes

| | Claude Code | Codex | Other tools |
|---|---|---|---|
| Tool calls (losses, health) | yes | yes | no |
| Context parts | CLAUDE.md files, MCP servers, skill list, agent list | AGENTS.md (session instructions) | no |
| Compactions | yes, auto or manual | yes, kind unknown | no |
| Interrupted turns | yes | yes | no |
| Permission requests | yes | no | no |
| Skills and slash commands | yes | no | no |
| Subagent tree | yes | no | no |

## Session health

A score from 100 down, for sessions with at least 5 requests and some tool calls:

| Penalty | Points | Cap |
|---|---|---|
| Repeated identical call (beyond the second) | 4 each | 25 |
| File read again (beyond the second read) | 2 each | 20 |
| Compaction | 8 each | 24 |
| Failed tool calls above 5 % of calls | 1 per percentage point | 20 |
| API error | 2 each | 10 |
| Interrupted turn | 5 each | 15 |

Grades: 90+ A, 80+ B, 70+ C, 60+ D, else F. The page shows the mix of grades and the worst
sessions with the reasons; click one to open it.

## Losses on failures

Each request's cost is split evenly between the tool calls it made. The share of a call that
failed (`is_error`), was refused by you, or belongs to an interrupted turn is a loss. The tokens
a failed call's error message brought back into the context are added at the cache-read price.
API errors and rate-limit hits are counted, not priced: the tool retries them and the retry is
the request that is billed.

## Context weight

For each session, the latest size of each fixed part (each instruction file, each MCP server's
instructions, the skill list, the agent list). A part's cost is its tokens × the session's
requests × the cache-read price of the session's model: the fixed context is re-read from the
cache on every request. *Per month* scales the period to 30 days.

*First request of a session* is the whole prompt of a session's first main-agent request: the
system prompt, tool definitions, instructions and the first message. The known parts are shown
against it.

Tips:
- an instruction file of 2,000+ tokens: move rarely needed parts out (saving estimated at half
  of its cost);
- an MCP server loaded in 5+ sessions and called in at most 1 in 20: turn it off where unused;
- a skill list of 3,000+ tokens: disable unused skills;
- a first request of 30,000+ tokens.

## Compactions

Count (auto, manual, unknown), the share of sessions that compacted, the projects that compact
most, and the cost: the tokens summarised at the cache-read price plus the summary at the output
price.

## Permission requests

Requests that you answered (Claude Code's `permissionDecision` with a user source, or a refusal).
Waiting time is from the tool call to the answer, capped at 30 minutes per answer.

Suggested settings rules are only shown and copied, never written:
- `allow`: a tool asked about 3+ times and denied in at most 5 % of answers;
- `deny`: a tool denied 2+ times and never allowed.

Shell tools (`Bash`, `shell`, …) are left out: a rule for them needs the exact command.

## Unused MCP servers, skills and commands

For each MCP server and skill: in how many sessions it was loaded, how often it was used and
what its context cost. It is *idle* when loaded in 5+ sessions and used in at most 1 in 20.
Slash commands you typed are listed with their use count.

## Subagent tree

The session drawer's **Agents & health** tab: the main agent and each subagent it started, with
type (`Explore`, `general-purpose`, …), model, requests, tokens, time and cost, and the share of
the session's cost the subagents took. Older Claude Code logs only flag subagent requests
without saying which subagent made them; those show as one "subagents" node.

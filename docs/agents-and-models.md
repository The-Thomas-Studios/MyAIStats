# Agents and models

The **Agents** page shows what the coding agents spend tokens on. Its data comes from the tool
calls, tool results, API errors and response times in Claude Code and Codex logs (see
data-sources.md). Other tools do not log tool calls in a form MyAIStats reads; their usage still
counts everywhere else.

What is stored for each tool call: tool name, action kind, a hash of its input, the size of its
result in tokens, whether it failed, and, for reads and edits only, the file path. Tool inputs,
results and the text of prompts and answers are never stored.

All cards follow the global filters (period, tools, models, projects).

## Spend by action

| Kind | Tools |
|---|---|
| read | `Read`, `NotebookRead`, `ReadFile`, `read_file`, `read_many_files`, `view_image` |
| edit | `Edit`, `MultiEdit`, `Write`, `NotebookEdit`, `apply_patch`, `write_file`, `edit_file`, `replace` |
| command | `Bash`, `BashOutput`, `KillShell`, `shell`, `local_shell`, `exec_command`, `unified_exec`, `run_shell_command` … |
| search | `Grep`, `Glob`, `LS`, `ToolSearch`, `grep_files`, `glob`, `list_dir`, `list_directory`, `search_file_content` |
| web | `WebFetch`, `WebSearch`, `web_search`, `web_fetch`, `google_web_search` |
| agent | `Task`, `Agent`, `spawn_agent` (sub-agents) |
| mcp | any `mcp__…` tool |
| other | every other tool |
| plain reply | a response that called no tool |

A response's tokens and cost are split evenly between the kinds of tools it called: a response
that read a file and ran a command counts half as read and half as command. *Brought back* is
the estimated size of the tool results that entered the context.

## Loops

A loop is a run of calls in one session where the agent repeats itself:

* **3 or more identical calls in a row**: same tool, same input hash; or
* **5 or more calls of the same tool on the same file in a row** (different inputs).

Its cost is the cost of the responses that made those calls. The 50 most expensive loops are
listed.

## Heavy files

Files read at least twice in the period. *Tokens* is the estimated size of what all their reads
returned; *cost* prices those tokens at the input price of the model that read them. Only paths
are kept, never the contents. In incognito mode project paths are aliased.

## Errors and retries

API errors from the logs, by day and by tool: `overloaded` (HTTP 529), `rate_limit` (429),
`limit` (usage limit reached) and `api_error` (anything else). The share is
errors ÷ (requests + errors).

## Model speed

Per model, with at least 3 timed responses:

* **First part**: median time from the request (last user message or tool result) to the first
  part of the answer;
* **Whole answer**: median time to the last part of the answer;
* **Speed**: output tokens ÷ answering time, summed over responses.

Answers that took longer than 15 minutes (a pause, not generation) are left out.

## Cost per added line

Through the git link (code-and-savings.md): each commit's share of its sessions' cost, divided
among the session's models by their share of the cost, against the lines the commit added, in
the same shares. Only models with linked commits are listed.

## Other models for a session

The **Other models** tab of a session prices the session's exact tokens (input, output,
reasoning, cache reads and writes) at each model in the price catalog. Another model may need a
different number of tokens for the same work, so this is a price comparison, not a forecast.

## Which plan is cheaper

On the Limits page, for Claude Code and Codex: the last 30 days at API prices against each
subscription tier.

| Tool | Tier | Price / month | Capacity |
|---|---|---|---|
| Claude Code | Pro | $20 | 1× |
| Claude Code | Max 5x | $100 | 5× |
| Claude Code | Max 20x | $200 | 20× |
| Codex | Plus | $20 | 1× |
| Codex | Pro 5x | $100 | 5× |
| Codex | Pro 20x | $200 | 20× |

The current plan is the active subscription whose name matches a tier, else the plan the limits
report. The busiest week (highest weekly-window percent in the 30 days) times the current plan's
capacity is the capacity needed. A tier *fits* if its capacity covers that (with a full weekly
window, it must be larger). The advice is the cheapest tier that fits, or API prices when they
cost less. Without weekly-limit history the fit is unknown and only API prices are compared.
Tier prices and capacities are fixed in `core::plans`; check them when vendors change plans.

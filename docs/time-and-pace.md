# Time and pace

Three views of the time spent around the AI, and one notification. All of them are computed
locally from data already in the database; nothing is sent anywhere.

| View | Where | Command |
|---|---|---|
| Who waits for whom | Time page | `waiting` |
| Speed by day | Agents page | `speed_days` |
| Best time to start heavy work | Limits page | `best_start` |
| Limit runs out soon | notification, Settings → Notifications | — |

## Who waits for whom

Built from the times of your prompts (session marks of kind `prompt`) and the times of the
main agent's requests in the same session (subagent requests are left out).

A session is split into **turns**. A turn starts at a prompt and ends at the last response before
the next prompt:

* **AI working** — from the prompt to the last response of its turn.
* **Waiting for you** — from the end of a turn to your next prompt.
* **Permission prompts** — from the response that asked to run a tool to your decision. This time
  moves from the AI's side to yours (at most 30 minutes each). Only Claude Code logs them.
* **Pauses** — any gap over 30 minutes, inside a turn or before the next prompt, is a pause and is
  left out of both sides. Their count is shown under the chart.

The card shows both totals, their share, the median turn and the median reply time, a column per
day (several sessions can run at once, so a day can hold more than 24 hours) and the split per
project.

What counts as a prompt:

* **Claude Code** — a `type: "user"` line typed by you: not a tool result, not `isMeta`, not a
  compaction summary, not a subagent's line, not local command output. A slash command counts.
  An interrupt is not a prompt.
* **Codex** — `event_msg` `user_message`, except in subagent sessions.

Other tools do not write prompt times; the card names them instead of drawing zeros.

## Speed by day

For each model with at least 10 timed requests in the period: the median time to the first token
and the median output speed (output + reasoning tokens ÷ answer time) per day. A day needs at least
3 timed requests to be judged. Answers over 15 minutes are left out (same rule as model speed on
the Agents page).

A day is **slow** when, against the model's median over the whole period:

* the first token came at least 1.5× later **and** at least 1 second later, or
* output was at least 1.5× slower.

Slow days are marked on the chart and the last five are listed under it. The six models with the
most requests are offered. Only tools with response times have data
([agents-and-models.md](agents-and-models.md#model-speed)).

## Best time to start heavy work

From the last 8 weeks (the period filter does not apply; tool and project filters do), every
weekday × hour slot gets a score from 0 to 100:

| Part | Weight | How |
|---|---|---|
| Room in the 5-hour window | 60% | 1 − (average spend in the 5 hours before this hour ÷ the 95th percentile of all 5-hour spends) |
| Speed | 25% | your usual first-token time ÷ the median first-token time at this slot, at most 1 (needs 5 timed requests; otherwise neutral) |
| Few overloads | 15% | 1 − overload and rate-limit errors per 100 requests ÷ 10 (needs 20 requests; otherwise neutral) |

Spend is API-price cost (or the tool's reported cost). The three best slots are suggested among the
hours you work in at least a quarter of the weeks (or any hour you have worked, if fewer than three
qualify), with the reasons: *fresh window* (room ≥ 80%), *fast answers* (speed ≥ 95%) and *few
overloads* (under 1 error per 100 requests). The heatmap shows the score of every slot you have
worked in.

## Limit runs out soon

The [limit pace](limits-and-alerts.md#forecast-f6) projects when a window reaches 100%. When that
moment is before the window's reset and no further away than the lead time, a notification says
so: "Claude 5h runs out 14:20" — "At the current pace (18% an hour). 72% used now. Resets at
15:30."

* Lead time (Settings → Notifications): 30 minutes for the 5-hour windows (off, 15, 30, 60 or 120)
  and 12 hours for weekly windows (off, 3, 6, 12, 24 or 48). Off turns this notice off for that
  kind of window.
* Weekly windows use the pace of the last 24 hours instead of the last hour.
* It is sent once per window cycle. It replaces the threshold warning of the same cycle: if it
  comes first, the "80% used" warning is not sent; if the warning came first, this one is not.
  "Limit reached" is still sent at 100%.

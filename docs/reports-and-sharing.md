# Weekly reports and sharing

Everything on this page is built on your machine from the local database. Nothing is uploaded.

## Weekly report

Once a week MyAIStats builds a report for the week that just finished and compares it with the week
before.

### When it runs

- **Default:** Sunday at 20:00 local time. You can change the day and hour under
  *Settings → Weekly report*.
- **Week start:** the week follows your week-start setting. With Monday weeks, the Sunday report
  covers Monday to Sunday, including the day it runs on. With Sunday weeks, the week ends on
  Saturday, so the next report day after that is the trigger.
- **Due weeks:** a week is due once its first report day on or after its last day has reached the
  report hour.
- **Missed reports:** if the app was not running at that time, it builds the missed reports on the
  next launch, but only for the last **four** due weeks.
  - Weeks that end before your first recorded usage are skipped.
  - Weeks that already have a report are never rebuilt automatically.
  - *Reports → Build last week now* rebuilds last week on demand.
- **Notification:** a finished report is announced once and respects quiet hours, like the other
  alerts.

### Contents

| Section | Source |
|---|---|
| Tokens, cost, sessions, active time vs. the week before | daily rollups and sessions; cost uses your cost mode |
| Tokens per day | both weeks side by side, as a bar chart |
| Top tools and top models | with the change against the week before |
| Biggest session | the session with the most tokens |
| Most expensive feature | the top PR or branch from the git link (only when the git link is on) |
| Savings | possible monthly saving from the savings analysis of that week |
| Month forecast | expected month total as of the week's last day, with its range |
| New achievements | badges unlocked during the week |

The *hide project names* privacy switch (Settings → Data) also applies here. Projects, repos and
branches then show as "Project A", "Project B" and so on.

### Files

Reports are stored in the database and shown on the *Reports* screen. To also get files, choose a
folder under *Settings → Weekly report*. Each report then writes two files there, in the app
language (en, ru, de or es):

- `MyAIStats-week-YYYY-Www.md`: plain Markdown tables.
- `MyAIStats-week-YYYY-Www.html`: a self-contained page.
  - CSS is inline and the charts are inline SVG.
  - It has no scripts and loads no external resources.
  - It follows the reader's light or dark preference.

Week ids are ISO weeks (`2026-W50`), named after the Thursday inside the seven days. You can also
save any report as `.md` or `.html` from the *Reports* screen.

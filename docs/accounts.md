# Accounts

If you use more than one account with a tool (a personal and a work Claude login, say), MyAIStats
splits sessions, totals and limits by account. Nothing is sent anywhere.

| Where | What |
|---|---|
| Top bar → Accounts | filter every screen by account (shown once there are two accounts) |
| Settings → Accounts | every account found, with sessions, cost, last use and a name of your own |
| Limits | a card per account; accounts not signed in now show their last values |
| Session drawer | the account of the session |

Commands: `accounts`, `account_rename`, `session_account`, `limits_accounts`; the filter is
`filters.accounts` (account ids) on every dashboard command.

## How accounts are found

The tools' logs do not say which account a request ran under. What they do say is which config
folder a log is in, and every config folder has a login file that names the signed-in account:

| Tool | Config folders | Login file | Read from it |
|---|---|---|---|
| Claude Code | `~/.claude`, `~/.config/claude`, every folder in `CLAUDE_CONFIG_DIR` | `.claude.json` in the folder (`~/.claude.json` for the default folders) | `oauthAccount`: account id, email, organisation name |
| Codex | `~/.codex` or `CODEX_HOME` | `auth.json` | the email and plan from the ChatGPT id token's claims (the token itself is not checked or kept), or that an API key is used |
| Gemini CLI | `~/.gemini` or `GEMINI_CLI_HOME` | `google_accounts.json` | the active Google account's email |

The files are opened read-only after each scan (at most once a minute after file-watcher
scans). Only the email, organisation and plan are stored, plus a hash of the account id; never a
token, never the rest of the file.

Cursor, GitHub Copilot, Cline, OpenCode and Antigravity do not write which account they use, so
their sessions have no account and are left out when the account filter is on.

## Which session belongs to which account

MyAIStats keeps a timeline per config folder: the login it saw there and since when.

* The first login seen in a folder counts for everything before it, so existing history is
  assigned at once.
* When the login file names another account, the new account starts at the file's modification
  time. Sessions that start after that belong to it.
* A session belongs to the account its folder had when the session started.
* Sessions from other machines (synced or imported) have no account.

So two accounts in two folders (`CLAUDE_CONFIG_DIR=~/.claude-work` for work) are split exactly.
Switching accounts in one folder (`/login`) is split from the moment MyAIStats notices the
switch; sessions run under the old login before a scan saw the change may count for the new
one.

## Limits per account

Every limit observation gets the account that was signed in, in the tool's main config folder,
when it was made (Claude: the first folder, whose login the limits request and the status-line
helper use; Codex and Gemini CLI: their only folder). The Limits page shows the current account's
windows as before, with the account's name when there are several, and a card per other account
with its last values. A window whose reset time has passed shows 0%. Other accounts not seen for
30 days are hidden.

Notifications and forecasts use only the account signed in now.

## Names and incognito

An account is shown by the name you give it in Settings, else its email, else its organisation.
In incognito mode emails, organisations and names become "Account 1", "Account 2" …, and config
folders show only their own name.

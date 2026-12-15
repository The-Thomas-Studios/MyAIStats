# Portable mode and packages

MyAIStats can run from a USB drive or any folder and keep all of its own data next to the
program. Nothing changes in what it reads: the AI tools' logs are still read from where those
tools keep them on the current machine, read-only.

## What gets built

`.github/workflows/build.yml` builds on every push, and `release.yml` builds from a `v*` tag and
attaches the files to a **draft** GitHub release:

| File | Platform | Notes |
| --- | --- | --- |
| `MyAIStats-<ver>-windows-x64-setup.exe` | Windows 10/11 | NSIS installer, per-user, no admin rights |
| `MyAIStats-<ver>-windows-x64-portable.zip` | Windows 10/11 | Portable: exe, both helpers, `portable` marker |
| `MyAIStats-<ver>-linux-x86_64.AppImage` | Linux x86_64 | Runs portable with `--portable` or a `MyAIStats.data` folder |
| `MyAIStats-<ver>-linux-amd64.deb` | Debian / Ubuntu | Normal install |
| `MyAIStats-<ver>-macos.dmg` | macOS | Not signed or notarised (see below) |

`scripts/package.mjs <windows|linux|macos>` collects the bundles into `dist/` under these names
and assembles the portable ZIP. Run it after `node scripts/build-sidecar.mjs` and
`pnpm tauri build`.

## When the app runs portable

The rules live in `core::portable::data_dir` and are unit-tested.

| Platform | Portable when | Data folder |
| --- | --- | --- |
| Windows | a file named `portable` is next to `MyAIStats.exe`, or `--portable` is given | `.\data` next to the exe |
| Linux | `--portable` is given, or a `MyAIStats.data` folder is next to the AppImage (or the binary) | that `MyAIStats.data` folder |
| macOS | `--portable` is given, or a `MyAIStats.data` folder is next to `MyAIStats.app` | that `MyAIStats.data` folder |

On Linux the AppImage runs from a temporary mount, so the folder is placed next to the image
file itself (`$APPIMAGE`), not next to the mounted binary. Once the folder exists, the flag is not
needed any more.

## What lives in the data folder

Everything MyAIStats writes:

- `myaistats.db`: the database, which holds settings, the price cache, tags, notes, budgets
  and achievements;
- `plugins/`: WebAssembly source plugins;
- `reports/` and `backups/`;
- `statusline/`: the helper's limit snapshots and the installer's backups of the files it
  changed;
- `webview/`: the WebView2 (Windows) or WebKitGTK (Linux) data folder, holding its cache, local
  storage and GPU cache.

In portable mode:

- **No autostart.** The "Launch at login" switch is disabled with a hint, and the autostart
  plugin is not even loaded, so no registry `Run` key, login item or `.desktop` autostart file
  is created.
- **No saved window position.** The window-state plugin is not loaded either, because it writes
  to the app config folder.
- **Linux:** the app sets `GSETTINGS_BACKEND=memory` and points Mesa's shader cache into the data
  folder. This keeps GTK and the GPU driver from writing under `~/.config/dconf` and
  `~/.cache/mesa_shader_cache`.

A test (`portable::tests::portable_run_writes_nothing_outside_the_data_folder`) opens the core in
a portable folder inside a fake home. It scans, builds every report, makes a backup, checks the
status-line and MCP states and runs the background tick. Then it asserts that the home folder is
byte-for-byte unchanged and that only the data folder was added next to the program. On Linux,
CI also starts the real AppImage with `--portable` under Xvfb, using a temporary `HOME`. It
checks that the database was created next to the image and that no file appeared in the home
folder.

### What the OS may still write

Some writes belong to the operating system and are outside the app's control:

- **Windows:** the first time a notification is shown, Windows records the app in its own
  notification settings (`HKCU\…\Notifications\Settings`). Windows also keeps its usual
  Prefetch and jump-list records. MyAIStats itself writes no registry keys and nothing under
  `%APPDATA%` or `%LOCALAPPDATA%`.
- **Linux:** the AppImage's bundled GTK start-up script reads the desktop colour scheme with
  `gsettings` before MyAIStats starts, and dconf creates its cache file
  `~/.cache/dconf/user` if it is not there yet. That file belongs to dconf, holds no MyAIStats
  data and exists on almost every desktop already.

## WebView2 on Windows

The portable ZIP uses the **WebView2 runtime that is already installed**. It is part of
Windows 11, and Windows 10 gets it through Windows Update (Microsoft Edge brings it too). The
ZIP does not ship a fixed-version runtime, because that would add about 150 MB to a download
that is now about 21 MB. On a machine without WebView2 the app shows Windows' standard error.
Install the "Evergreen Standalone Installer" from Microsoft in that case.

## Status-line helper and MCP server

Both are installed by writing the helper's absolute path into Claude Code's
`~/.claude/settings.json` (status line) or into an MCP client config. In portable mode that path
points to the USB drive. Settings shows a warning next to both installers: if the drive is
removed, or gets another letter (`E:` → `F:`), the status line and the MCP server stop working
until you install them again from the new location. Uninstall them from Settings before you
unplug the drive for good. The installer restores the exact backup it made.

## macOS and Gatekeeper

The macOS build is not signed or notarised. The first launch needs right-click → Open, or
`xattr -dr com.apple.quarantine MyAIStats.app`. Portable mode adds one more catch: an app
downloaded with the quarantine flag runs from a random read-only location
("App Translocation"), so the folder next to it cannot be found. Clear the quarantine flag (or
move the app once in Finder) before using `--portable` or a `MyAIStats.data` folder. Start it
with:

```bash
open -a ./MyAIStats.app --args --portable
```

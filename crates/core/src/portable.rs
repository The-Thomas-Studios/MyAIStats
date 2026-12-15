//! Portable mode (F24): all data next to the program instead of the user's app data folders.
//!
//! - Windows: a file named `portable` next to `MyAIStats.exe` → data in `.\data`.
//! - Linux: `--portable`, or a `MyAIStats.data` folder next to the AppImage (`$APPIMAGE`) or the
//!   binary → data in that folder.
//! - macOS: `--portable` → data in `MyAIStats.data` next to `MyAIStats.app`.
//!
//! `--portable` works on every platform (on Windows it uses `.\data` like the marker). The shell
//! uses the result for the database (and with it settings, price cache, plugins, reports and
//! backups) and the webview's own data folder, and turns off autostart and the saved window state.

use std::path::{Path, PathBuf};

use crate::env::Os;

/// Marker file name next to the Windows exe.
pub const MARKER: &str = "portable";
/// Data folder next to the exe on Windows.
pub const WINDOWS_DATA: &str = "data";
/// Data folder next to the AppImage / binary (Linux) or the `.app` (macOS).
pub const DATA_FOLDER: &str = "MyAIStats.data";
pub const FLAG: &str = "--portable";

/// Where portable data lives, or `None` for a normal install.
///
/// `exe` is the running binary, `appimage` the value of `$APPIMAGE` (Linux), `args` the command
/// line (without the program name).
pub fn data_dir(exe: &Path, appimage: Option<&Path>, args: &[String], os: Os) -> Option<PathBuf> {
    let flag = args.iter().any(|a| a == FLAG);
    let exe_dir = exe.parent()?;
    match os {
        Os::Windows => (flag || exe_dir.join(MARKER).is_file()).then(|| exe_dir.join(WINDOWS_DATA)),
        Os::Linux => {
            // Inside an AppImage the binary runs from a temporary mount: use the image's folder.
            let base = appimage.and_then(Path::parent).unwrap_or(exe_dir);
            let dir = base.join(DATA_FOLDER);
            (flag || dir.is_dir()).then_some(dir)
        }
        Os::MacOs => {
            // …/MyAIStats.app/Contents/MacOS/myaistats → folder holding MyAIStats.app.
            let app = exe
                .ancestors()
                .find(|p| p.extension().is_some_and(|e| e == "app"));
            let base = app.and_then(Path::parent).unwrap_or(exe_dir);
            let dir = base.join(DATA_FOLDER);
            (flag || dir.is_dir()).then_some(dir)
        }
    }
}

/// Webview data (cache, local storage) inside the portable folder.
pub fn webview_dir(data: &Path) -> PathBuf {
    data.join("webview")
}

#[cfg(test)]
mod tests;

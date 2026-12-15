use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{json, Value};

use super::*;
use crate::api::Core;
use crate::env::Env;

fn touch(p: &Path) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, b"").unwrap();
}

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

#[test]
fn windows_uses_the_marker_or_the_flag() {
    let t = tempfile::tempdir().unwrap();
    let exe = t.path().join("usb/MyAIStats.exe");
    touch(&exe);
    assert_eq!(data_dir(&exe, None, &[], Os::Windows), None);
    assert_eq!(
        data_dir(&exe, None, &args(&["--portable"]), Os::Windows),
        Some(t.path().join("usb/data"))
    );
    touch(&t.path().join("usb/portable"));
    assert_eq!(
        data_dir(&exe, None, &[], Os::Windows),
        Some(t.path().join("usb/data"))
    );
    // A folder named "portable" is not the marker.
    let exe2 = t.path().join("other/MyAIStats.exe");
    touch(&exe2);
    std::fs::create_dir_all(t.path().join("other/portable")).unwrap();
    assert_eq!(data_dir(&exe2, None, &[], Os::Windows), None);
}

#[test]
fn linux_uses_the_appimage_folder() {
    let t = tempfile::tempdir().unwrap();
    // The binary runs from a temporary mount; the AppImage sits on the drive.
    let exe = t.path().join("tmp/.mount_abc/usr/bin/myaistats");
    let image = t.path().join("usb/MyAIStats.AppImage");
    touch(&exe);
    touch(&image);
    assert_eq!(data_dir(&exe, Some(&image), &[], Os::Linux), None);
    let want = t.path().join("usb/MyAIStats.data");
    assert_eq!(
        data_dir(&exe, Some(&image), &args(&["--portable"]), Os::Linux),
        Some(want.clone())
    );
    std::fs::create_dir_all(&want).unwrap();
    assert_eq!(data_dir(&exe, Some(&image), &[], Os::Linux), Some(want));
    // Without an AppImage: next to the binary.
    assert_eq!(
        data_dir(&exe, None, &args(&["--portable"]), Os::Linux),
        Some(t.path().join("tmp/.mount_abc/usr/bin/MyAIStats.data"))
    );
}

#[test]
fn macos_uses_the_folder_holding_the_app() {
    let t = tempfile::tempdir().unwrap();
    let exe = t.path().join("usb/MyAIStats.app/Contents/MacOS/myaistats");
    touch(&exe);
    assert_eq!(data_dir(&exe, None, &[], Os::MacOs), None);
    assert_eq!(
        data_dir(&exe, None, &args(&["--portable"]), Os::MacOs),
        Some(t.path().join("usb/MyAIStats.data"))
    );
}

fn tree(root: &Path) -> BTreeSet<String> {
    walkdir::WalkDir::new(root)
        .into_iter()
        .flatten()
        .map(|e| {
            e.path()
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

fn copy_dir(from: &Path, to: &Path) {
    for e in walkdir::WalkDir::new(from).into_iter().flatten() {
        let dest = to.join(e.path().strip_prefix(from).unwrap());
        if e.file_type().is_dir() {
            std::fs::create_dir_all(&dest).unwrap();
        } else {
            std::fs::copy(e.path(), &dest).unwrap();
        }
    }
}

/// The app run in portable mode writes only into the portable folder: the user's home (where
/// app data folders live) is left exactly as it was.
#[test]
fn portable_run_writes_nothing_outside_the_data_folder() {
    let t = tempfile::tempdir().unwrap();
    let home = t.path().join("home");
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/claude_code");
    copy_dir(&fixtures, &home.join(".claude"));
    let exe = t.path().join("usb/MyAIStats.exe");
    touch(&exe);
    touch(&t.path().join("usb/portable"));
    let data = data_dir(&exe, None, &[], Os::Windows).unwrap();
    let before = tree(&home);

    let mut core =
        Core::open(&data.join("myaistats.db"), Env::with_home(&home, Os::Linux)).unwrap();
    core.portable = true;
    core.now_override = Some(1_765_000_000_000);
    let report = core.call("scan", Value::Null).unwrap();
    assert!(
        report["events"].as_i64().unwrap_or(0) > 0 || report.to_string().contains("claude_code")
    );
    for (cmd, a) in [
        ("overview", json!({})),
        (
            "sessions",
            json!({ "query": { "sort": "start", "ascending": false, "offset": 0, "limit": 10 } }),
        ),
        ("report_build", json!({})),
        ("backup_create", json!({})),
        ("statusline_status", Value::Null),
        ("mcp_status", Value::Null),
    ] {
        core.call(cmd, a).unwrap_or_else(|e| panic!("{cmd}: {e}"));
    }
    let info = core.call("app_info", Value::Null).unwrap();
    assert_eq!(info["portable"], true);
    core.tick().unwrap();
    #[cfg(feature = "plugins")]
    assert!(crate::plugins::discover(&core.data_dir()).is_empty());
    drop(core);

    assert_eq!(tree(&home), before, "the home folder was changed");
    let written = tree(&data);
    assert!(written.contains("myaistats.db"));
    assert!(written.iter().any(|p| p.starts_with("backups")));
    // Nothing else appeared next to the program.
    let usb: BTreeSet<String> = tree(&t.path().join("usb"));
    assert!(usb
        .iter()
        .all(|p| p.is_empty() || p == "MyAIStats.exe" || p == "portable" || p.starts_with("data")));
}

//! The environment a scan runs in: home directory, environment variables and platform.
//!
//! Everything path-related goes through [`Env`] so tests can point sources at fixture homes
//! and so WSL homes can be scanned with Linux semantics from Windows.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Os {
    Linux,
    MacOs,
    Windows,
}

impl Os {
    pub fn current() -> Self {
        if cfg!(target_os = "windows") {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::MacOs
        } else {
            Os::Linux
        }
    }
}

#[derive(Debug, Clone)]
pub struct Env {
    pub home: PathBuf,
    pub vars: HashMap<String, String>,
    pub os: Os,
    /// Machine label for events found under this env (`None` = this computer).
    pub machine: Option<String>,
    /// True when this env describes a WSL distro seen from Windows: env vars of the host do
    /// not apply.
    pub is_wsl: bool,
}

impl Env {
    /// The real environment of this process.
    pub fn from_system() -> Self {
        Self {
            home: dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")),
            vars: std::env::vars().collect(),
            os: Os::current(),
            machine: None,
            is_wsl: false,
        }
    }

    /// A fake environment rooted at `home` (tests, WSL distros, copied logs).
    pub fn with_home(home: impl Into<PathBuf>, os: Os) -> Self {
        Self {
            home: home.into(),
            vars: HashMap::new(),
            os,
            machine: None,
            is_wsl: false,
        }
    }

    /// A non-empty, trimmed environment variable.
    pub fn var(&self, key: &str) -> Option<&str> {
        self.vars
            .get(key)
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
    }

    pub fn home_join(&self, rel: &str) -> PathBuf {
        join_rel(&self.home, rel)
    }

    /// `$XDG_CONFIG_HOME` or `~/.config` (all platforms, used by CLI tools that follow XDG).
    pub fn xdg_config(&self) -> PathBuf {
        self.var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| self.home.join(".config"))
    }

    /// `$XDG_DATA_HOME` or `~/.local/share`.
    pub fn xdg_data(&self) -> PathBuf {
        self.var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| self.home.join(".local").join("share"))
    }

    /// Per-OS application config dir: `%APPDATA%`, `~/Library/Application Support`, `~/.config`.
    pub fn app_config(&self) -> PathBuf {
        match self.os {
            Os::Windows => self
                .var("APPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| self.home.join("AppData").join("Roaming")),
            Os::MacOs => self.home.join("Library").join("Application Support"),
            Os::Linux => self.xdg_config(),
        }
    }

    /// Per-OS local application data: `%LOCALAPPDATA%`, `~/Library/Application Support`,
    /// `~/.local/share`.
    pub fn app_local_data(&self) -> PathBuf {
        match self.os {
            Os::Windows => self
                .var("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| self.home.join("AppData").join("Local")),
            Os::MacOs => self.home.join("Library").join("Application Support"),
            Os::Linux => self.xdg_data(),
        }
    }

    /// VS Code-family `User/globalStorage` folders (all editors that host Cline/Roo/Kilo).
    pub fn vscode_global_storage_dirs(&self) -> Vec<PathBuf> {
        let editors = [
            "Code",
            "Code - Insiders",
            "VSCodium",
            "Cursor",
            "Windsurf",
            "Kiro",
            "Trae",
        ];
        let base = self.app_config();
        let mut out: Vec<PathBuf> = editors
            .iter()
            .map(|e| base.join(e).join("User").join("globalStorage"))
            .collect();
        out.push(
            self.home
                .join(".vscode-server")
                .join("data")
                .join("User")
                .join("globalStorage"),
        );
        out.push(
            self.home
                .join(".cursor-server")
                .join("data")
                .join("User")
                .join("globalStorage"),
        );
        out
    }
}

/// Join a `/`-separated relative path.
pub fn join_rel(base: &Path, rel: &str) -> PathBuf {
    let mut p = base.to_path_buf();
    for part in rel.split('/').filter(|s| !s.is_empty()) {
        p.push(part);
    }
    p
}

/// Expand a leading `~` against `env.home`.
pub fn expand_tilde(env: &Env, raw: &str) -> PathBuf {
    if raw == "~" {
        return env.home.clone();
    }
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        return join_rel(&env.home, &rest.replace('\\', "/"));
    }
    PathBuf::from(raw)
}

/// An extra folder the user added for a source, with an optional machine label.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ExtraPath {
    pub path: PathBuf,
    pub machine: Option<String>,
}

/// List WSL homes visible from Windows (`\\wsl.localhost\<distro>\home\<user>`).
///
/// Never starts a distro: only distros whose filesystem is already reachable are returned.
#[cfg(target_os = "windows")]
pub fn wsl_homes() -> Vec<(String, PathBuf)> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = match std::process::Command::new("wsl.exe")
        .args(["-l", "-q", "--running"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        Ok(o) if o.status.success() => o.stdout,
        _ => return Vec::new(),
    };
    // wsl.exe prints UTF-16LE.
    let u16s: Vec<u16> = out
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let text = String::from_utf16_lossy(&u16s);
    let mut homes = Vec::new();
    for distro in text
        .lines()
        .map(|l| l.trim().trim_matches('\0'))
        .filter(|l| !l.is_empty())
    {
        let base = PathBuf::from(format!(r"\\wsl.localhost\{distro}\home"));
        if let Ok(rd) = std::fs::read_dir(&base) {
            for user in rd.flatten() {
                if user.path().is_dir() {
                    homes.push((distro.to_string(), user.path()));
                }
            }
        }
    }
    homes
}

#[cfg(not(target_os = "windows"))]
pub fn wsl_homes() -> Vec<(String, PathBuf)> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tilde_expansion() {
        let env = Env::with_home("/h", Os::Linux);
        assert_eq!(expand_tilde(&env, "~/a/b"), PathBuf::from("/h/a/b"));
        assert_eq!(expand_tilde(&env, "/x"), PathBuf::from("/x"));
    }

    #[test]
    fn xdg_defaults() {
        let mut env = Env::with_home("/h", Os::Linux);
        assert_eq!(env.xdg_config(), PathBuf::from("/h/.config"));
        env.vars.insert("XDG_CONFIG_HOME".into(), "/cfg".into());
        assert_eq!(env.xdg_config(), PathBuf::from("/cfg"));
        assert_eq!(env.app_config(), PathBuf::from("/cfg"));
    }
}

//! Project naming: derive a repository name from a working directory and collapse git
//! worktrees into their repository.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

/// Path segments below which everything is a worktree of the repo before the marker.
const WORKTREE_MARKERS: [&str; 4] = [
    "/.claude/worktrees/",
    "/.git/worktrees/",
    "/.worktrees/",
    "/worktrees/",
];

static CACHE: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

fn last_segment(path: &str) -> String {
    path.trim_end_matches('/')
        .rsplit('/')
        .find(|s| !s.is_empty())
        .unwrap_or(path)
        .to_string()
}

/// Repo root from a `.git` *file* (worktrees): `gitdir: /repo/.git/worktrees/<name>`.
fn worktree_root_from_git_file(dir: &str) -> Option<String> {
    let git = Path::new(dir).join(".git");
    let md = std::fs::metadata(&git).ok()?;
    if !md.is_file() {
        return None;
    }
    let text = std::fs::read_to_string(&git).ok()?;
    let gitdir = text
        .lines()
        .find_map(|l| l.strip_prefix("gitdir:"))?
        .trim()
        .replace('\\', "/");
    let idx = gitdir.find("/.git/worktrees/")?;
    Some(gitdir[..idx].to_string())
}

/// Display name of a project folder: the repository name, worktrees collapsed.
///
/// Uses only string rules plus a read of `<dir>/.git` when it is a worktree pointer file.
pub fn project_name(path: &str) -> String {
    let norm = path.replace('\\', "/");
    if let Some(name) = CACHE
        .lock()
        .ok()
        .and_then(|c| c.as_ref().and_then(|m| m.get(&norm).cloned()))
    {
        return name;
    }
    let name = compute(&norm);
    if let Ok(mut c) = CACHE.lock() {
        c.get_or_insert_with(HashMap::new)
            .insert(norm, name.clone());
    }
    name
}

fn compute(norm: &str) -> String {
    for marker in WORKTREE_MARKERS {
        if let Some(idx) = norm.find(marker) {
            let repo = &norm[..idx];
            if !repo.is_empty() {
                return last_segment(repo);
            }
        }
    }
    if let Some(root) = worktree_root_from_git_file(norm) {
        return last_segment(&root);
    }
    last_segment(norm)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(project_name("/home/demo/myrepo"), "myrepo");
        assert_eq!(project_name("C:\\code\\proj\\"), "proj");
        assert_eq!(
            project_name("/home/demo/myrepo/.claude/worktrees/feature-x"),
            "myrepo"
        );
        assert_eq!(project_name("/home/demo/myrepo/.worktrees/fix"), "myrepo");
    }

    #[test]
    fn git_file_worktree() {
        let d = tempfile::tempdir().unwrap();
        let wt = d.path().join("wt-1");
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::write(
            wt.join(".git"),
            "gitdir: /srv/repos/bigrepo/.git/worktrees/wt-1\n",
        )
        .unwrap();
        assert_eq!(project_name(&wt.to_string_lossy()), "bigrepo");
    }
}

//! Incognito mode (F18): hide everything that identifies the user's work in what the app shows.
//!
//! Masking happens on the way out of [`crate::api::Core::call`], so every screen, export,
//! report and the 3D city see the same aliases; stored data is never changed. Project names
//! and paths become stable aliases ("Project A", …), machine names become "Machine 1", …,
//! account emails, organisations and names become "Account 1", …,
//! session ids are shortened, and commit subjects, branch names and notes are hidden. Aliases
//! that come back from the UI (filters, a session id) are mapped back to the real values.

use std::collections::HashMap;

use rusqlite::Connection;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;

use crate::query::Filters;

/// Shortened session ids keep this many characters.
const SESSION_CHARS: usize = 8;
/// Shown for a project or path that is not in the alias table.
pub const UNKNOWN_PROJECT: &str = "Project ?";

/// Keys whose string values are free text written by the user or taken from git: hidden.
const HIDDEN: &[&str] = &["subject", "note", "branch", "title"];
/// Keys whose values are tool or model ids: never masked, even if they equal a project name.
const SKIP: &[&str] = &[
    "source",
    "tool",
    "topSource",
    "model",
    "mainModel",
    "kind",
    "metric",
];

/// Alias tables built from the database.
#[derive(Debug, Default, Clone)]
pub struct Mask {
    /// Project or repository folder name → alias.
    names: HashMap<String, String>,
    /// Project or repository path → alias, longest first (prefix matching).
    paths: Vec<(String, String)>,
    machines: HashMap<String, String>,
    /// Alias → real project name or machine.
    reverse: HashMap<String, String>,
    /// The home folder, replaced by `~` in any other path.
    home: Option<String>,
}

/// "Project A" … "Project Z", "Project AA" …
pub fn project_letter(i: usize) -> String {
    let mut n = i;
    let mut s = String::new();
    loop {
        s.insert(0, (b'A' + (n % 26) as u8) as char);
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    format!("Project {s}")
}

/// Project names in a stable order: by the first day they were used, then by name. A new
/// project gets the next letter and never renames the ones before it.
pub fn ranked_projects(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut st = conn.prepare(
        "SELECT project_name FROM session WHERE project_name IS NOT NULL AND project_name <> ''
         GROUP BY project_name ORDER BY min(start_day), project_name",
    )?;
    let rows = st.query_map([], |r| r.get::<_, String>(0))?;
    rows.collect()
}

fn last_segment(p: &str) -> &str {
    p.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(p)
}

impl Mask {
    pub fn build(conn: &Connection, home: Option<&str>) -> anyhow::Result<Mask> {
        let mut m = Mask {
            home: home
                .map(|h| h.trim_end_matches(['/', '\\']).to_string())
                .filter(|h| h.len() > 1),
            ..Mask::default()
        };
        for (i, name) in ranked_projects(conn)?.into_iter().enumerate() {
            let alias = project_letter(i);
            m.reverse.insert(alias.clone(), name.clone());
            m.names.insert(name, alias);
        }
        let mut next = m.names.len();
        let mut paths: HashMap<String, String> = HashMap::new();
        {
            let mut st = conn.prepare(
                "SELECT DISTINCT project_path, project_name FROM session
                 WHERE project_path IS NOT NULL AND project_path <> ''",
            )?;
            let rows = st.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
            })?;
            for r in rows {
                let (path, name) = r?;
                let alias = name
                    .and_then(|n| m.names.get(&n).cloned())
                    .unwrap_or_else(|| UNKNOWN_PROJECT.to_string());
                paths.insert(path, alias);
            }
        }
        // Repository roots (git link): the alias of a project inside or equal to the root, else
        // a new letter. The root's folder name gets the same alias.
        {
            let mut st = conn.prepare("SELECT root FROM git_repo ORDER BY id")?;
            let roots: Vec<String> = st
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<_>>()?;
            for root in roots {
                let inside = paths
                    .iter()
                    .filter(|(p, a)| a.as_str() != UNKNOWN_PROJECT && under(p, &root))
                    .min_by_key(|(p, _)| p.len())
                    .map(|(_, a)| a.clone());
                let alias = inside.unwrap_or_else(|| {
                    next += 1;
                    project_letter(next - 1)
                });
                let folder = last_segment(&root).to_string();
                if !folder.is_empty() && !m.names.contains_key(&folder) {
                    m.names.insert(folder, alias.clone());
                }
                paths.entry(root).or_insert(alias);
            }
        }
        m.paths = paths.into_iter().collect();
        m.paths
            .sort_by(|a, b| b.0.len().cmp(&a.0.len()).then(a.0.cmp(&b.0)));
        {
            let mut st = conn.prepare(
                "SELECT machine FROM session WHERE machine <> '' AND machine NOT LIKE '@%'
                 GROUP BY machine ORDER BY min(start_ts), machine",
            )?;
            let rows = st.query_map([], |r| r.get::<_, String>(0))?;
            for (i, r) in rows.enumerate() {
                let machine = r?;
                let alias = format!("Machine {}", i + 1);
                m.reverse.insert(alias.clone(), machine.clone());
                m.machines.insert(machine, alias);
            }
        }
        // Accounts: the email, organisation and name given become "Account 1", ….
        {
            let mut st = conn.prepare("SELECT email, org, name FROM account ORDER BY id")?;
            let rows = st.query_map([], |r| {
                Ok([
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ])
            })?;
            for (i, r) in rows.enumerate() {
                let alias = format!("Account {}", i + 1);
                for v in r?.into_iter().flatten() {
                    m.machines.entry(v).or_insert_with(|| alias.clone());
                }
            }
        }
        Ok(m)
    }

    /// Alias of a project name (`None` when the name is unknown).
    pub fn project(&self, name: &str) -> Option<&str> {
        self.names.get(name).map(String::as_str)
    }

    /// Mask one string value: a project or repository name, a known path (or anything below
    /// it), a machine name, or a path under the home folder.
    pub fn string(&self, s: &str) -> Option<String> {
        if s.is_empty() {
            return None;
        }
        if let Some(a) = self.names.get(s).or_else(|| self.machines.get(s)) {
            return Some(a.clone());
        }
        if let Some((_, a)) = self.paths.iter().find(|(p, _)| under(s, p)) {
            return Some(a.clone());
        }
        if looks_like_path(s) {
            if let Some(h) = &self.home {
                if under(s, h) {
                    return Some(format!("~{}", &s[h.len()..]));
                }
            }
        }
        None
    }

    /// Mask a JSON value in place. `sessions` collects shortened → full session ids.
    pub fn apply(&self, v: &mut Value, sessions: &mut HashMap<String, String>) {
        self.walk(v, None, sessions);
    }

    fn walk(&self, v: &mut Value, key: Option<&str>, sessions: &mut HashMap<String, String>) {
        match v {
            Value::Object(map) => {
                for (k, child) in map.iter_mut() {
                    self.walk(child, Some(k.as_str()), sessions);
                }
            }
            Value::Array(items) => {
                // Elements inherit the array's key (e.g. `paths`, `projects`).
                for child in items {
                    self.walk(child, key, sessions);
                }
            }
            Value::String(s) => match key {
                Some(k) if SKIP.contains(&k) => {}
                Some(k) if HIDDEN.contains(&k) => *v = Value::Null,
                Some("sessionId") => *s = shorten_session(s, sessions),
                _ => {
                    if let Some(m) = self.string(s) {
                        *s = m;
                    }
                }
            },
            _ => {}
        }
    }

    /// Mask a typed value by round-tripping it through JSON.
    pub fn typed<T: Serialize + DeserializeOwned>(&self, t: &T) -> anyhow::Result<T> {
        let mut v = serde_json::to_value(t)?;
        self.apply(&mut v, &mut HashMap::new());
        Ok(serde_json::from_value(v)?)
    }

    /// Replace names, paths and machines inside free text (notifications, the tray), only
    /// where they stand as whole words.
    pub fn text(&self, s: &str) -> String {
        let mut out = s.to_string();
        for (p, a) in &self.paths {
            out = out.replace(p.as_str(), a);
        }
        let mut words: Vec<(&String, &String)> =
            self.names.iter().chain(self.machines.iter()).collect();
        words.sort_by_key(|w| std::cmp::Reverse(w.0.len()));
        for (w, a) in words {
            out = replace_word(&out, w, a);
        }
        out
    }

    /// Map aliases in the filters back to real project names and machines.
    pub fn unmask_filters(&self, f: &mut Filters) {
        for p in f.projects.iter_mut().chain(f.machines.iter_mut()) {
            if let Some(real) = self.reverse.get(p.as_str()) {
                *p = real.clone();
            }
        }
    }
}

/// `s` is `base` or a path below it.
fn under(s: &str, base: &str) -> bool {
    !base.is_empty()
        && s.starts_with(base)
        && (s.len() == base.len() || matches!(s.as_bytes()[base.len()], b'/' | b'\\'))
}

fn looks_like_path(s: &str) -> bool {
    let b = s.as_bytes();
    s.starts_with('/')
        || s.starts_with("\\\\")
        || (b.len() > 2
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && matches!(b[2], b'/' | b'\\'))
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-' || c == '.'
}

fn replace_word(text: &str, word: &str, with: &str) -> String {
    if word.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(word) {
        let before = rest[..i].chars().next_back();
        let after = rest[i + word.len()..].chars().next();
        let whole = !before.is_some_and(is_word_char)
            && !after.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-');
        out.push_str(&rest[..i]);
        out.push_str(if whole { with } else { word });
        rest = &rest[i + word.len()..];
    }
    out.push_str(rest);
    out
}

/// First characters of a session id plus "…"; longer when two sessions would collide.
fn shorten_session(id: &str, sessions: &mut HashMap<String, String>) -> String {
    let chars: Vec<char> = id.chars().collect();
    if chars.len() <= SESSION_CHARS + 1 {
        return id.to_string();
    }
    let mut n = SESSION_CHARS;
    loop {
        if n >= chars.len() {
            return id.to_string();
        }
        let short = format!("{}…", chars[..n].iter().collect::<String>());
        match sessions.get(&short) {
            Some(full) if full != id => n += 2,
            _ => {
                sessions.insert(short.clone(), id.to_string());
                return short;
            }
        }
    }
}

#[cfg(test)]
mod tests;

//! Model-name → catalog-key candidates, in matching order:
//! exact → provider-prefix variants → version normalisation → tier-suffix stripping → alias
//! table. Fuzzy word-boundary matching is the last resort.
//!
// Matching order ported from Tokscale crates/tokscale-core/src/pricing/lookup.rs (MIT); the
// implementation is a much smaller re-write.

pub const MIN_FUZZY_LEN: usize = 5;

/// Prefixes that name a host or reseller, stripped to reach the model id.
const STRIP_PREFIXES: &[&str] = &[
    "us.anthropic.",
    "eu.anthropic.",
    "apac.anthropic.",
    "global.anthropic.",
    "anthropic.",
    "us.",
    "eu.",
];

/// Catalog namespaces tried in front of a bare model id.
const ADD_PREFIXES: &[&str] = &[
    "anthropic/",
    "openai/",
    "gemini/",
    "xai/",
    "deepseek/",
    "mistral/",
    "vertex_ai/",
    "openrouter/",
];

/// Reasoning-effort / mode suffixes that do not change the price.
const TIER_SUFFIXES: &[&str] = &[
    "-thinking",
    "-xhigh",
    "-high",
    "-medium",
    "-low",
    "-minimal",
    "-max",
    "-fast",
    "-none",
    "-extra-low",
    ":thinking",
    ":free",
    "-latest",
    "-reasoning",
];

/// Keys too generic to be fuzzy targets.
const FUZZY_BLOCKLIST: &[&str] = &[
    "default", "claude", "gemini", "openai", "chatgpt", "custom", "auto",
];

/// Last path segment, without `[1m]`-style context markers.
pub fn bare(model: &str) -> String {
    let mut m = model.trim().to_ascii_lowercase();
    if let Some(i) = m.find('[') {
        m.truncate(i);
    }
    if let Some((_, rest)) = m.rsplit_once('/') {
        m = rest.to_string();
    }
    for p in STRIP_PREFIXES {
        if let Some(r) = m.strip_prefix(p) {
            m = r.to_string();
            break;
        }
    }
    // Bedrock version suffix: `-v1:0`, `-v2`.
    if let Some(i) = m.rfind("-v") {
        let tail = &m[i + 2..];
        if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit() || c == ':') {
            m.truncate(i);
        }
    }
    m.trim().to_string()
}

/// Remove `-YYYYMMDD`, `-YYYY-MM-DD`, `@YYYYMMDD` and `-MMDD`-free date suffixes.
pub fn strip_date(m: &str) -> String {
    let b = m.as_bytes();
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit());
    if m.len() > 9 && matches!(b[m.len() - 9], b'-' | b'@') && digits(&m[m.len() - 8..]) {
        return m[..m.len() - 9].to_string();
    }
    if m.len() > 11 {
        let t = &m[m.len() - 10..];
        let tb = t.as_bytes();
        if b[m.len() - 11] == b'-'
            && tb[4] == b'-'
            && tb[7] == b'-'
            && digits(&t[..4])
            && digits(&t[5..7])
            && digits(&t[8..])
        {
            return m[..m.len() - 11].to_string();
        }
    }
    m.to_string()
}

/// `claude-3-5-sonnet` ↔ `claude-3.5-sonnet`: swap the separator between two single digits.
fn version_variants(m: &str) -> Vec<String> {
    let b = m.as_bytes();
    let mut dots = String::with_capacity(m.len());
    let mut dashes = String::with_capacity(m.len());
    for (i, &c) in b.iter().enumerate() {
        let between =
            i > 0 && i + 1 < b.len() && b[i - 1].is_ascii_digit() && b[i + 1].is_ascii_digit();
        // Only a single digit after the separator (a minor version), never a date or size.
        let minor = between && (i + 2 >= b.len() || !b[i + 2].is_ascii_digit());
        let major = between && (i < 2 || !b[i - 2].is_ascii_digit());
        if (c == b'-' || c == b'.') && minor && major {
            dots.push('.');
            dashes.push('-');
        } else {
            dots.push(c as char);
            dashes.push(c as char);
        }
    }
    vec![dots, dashes]
}

fn strip_tier_suffix(m: &str) -> Option<String> {
    TIER_SUFFIXES.iter().find_map(|s| {
        m.strip_prefix("")
            .and_then(|m| m.strip_suffix(s))
            .map(str::to_string)
    })
}

/// Model aliases: internal / marketing ids → catalog ids.
// Ported from Tokscale crates/tokscale-core/src/pricing/aliases.rs (MIT): general aliases.
const ALIASES: &[(&str, &str)] = &[
    ("big-pickle", "glm-4.7"),
    ("big pickle", "glm-4.7"),
    ("bigpickle", "glm-4.7"),
    ("k2p5", "kimi-k2-thinking"),
    ("k2-p5", "kimi-k2-thinking"),
    ("k2p6", "kimi-k2.6"),
    ("k2-p6", "kimi-k2.6"),
    ("kimi-k2p6", "kimi-k2.6"),
    ("kimi-k2.5-thinking", "kimi-k2-thinking"),
    ("kimi-for-coding", "kimi-k2.7-code"),
    ("kimi-for-coding-highspeed", "kimi-k2.7-code-highspeed"),
    ("k3", "kimi-k3"),
    ("k3-256k", "kimi-k3"),
    ("k3.1-pro", "kimi-k3.1-pro"),
    ("k3.1-pro-highspeed", "kimi-k3.1-pro-highspeed"),
    ("minimax-m3", "minimax/minimax-m3"),
    ("composer 1", "composer-1"),
    ("composer 1.5", "composer-1.5"),
    ("composer 2", "composer-2"),
    ("composer 2 fast", "composer-2-fast"),
    ("grok-composer-2.5", "composer-2.5"),
    ("grok-composer-2.5-fast", "composer-2.5-fast"),
    ("cursor-grok-4.6-high", "grok-4.6"),
    ("cursor-grok-4.6-high-fast", "grok-4.6"),
    ("cursor-grok-4.6-low", "grok-4.6"),
    ("cursor-grok-4.6-low-fast", "grok-4.6"),
    ("cursor-grok-4.6-medium", "grok-4.6"),
    ("cursor-grok-4.6-medium-fast", "grok-4.6"),
    ("cursor-grok-4.6-xhigh", "grok-4.6"),
    ("claude-opus-4-0", "claude-opus-4"),
    ("claude-sonnet-4-0", "claude-sonnet-4"),
    ("claude-opus-41", "claude-opus-4-1"),
];

pub fn alias(m: &str) -> Option<&'static str> {
    ALIASES
        .iter()
        .find(|(k, _)| *k == m)
        .map(|(_, v)| *v)
        .or_else(|| crate::sources::antigravity::resolve_alias(m))
}

fn push(out: &mut Vec<(String, &'static str)>, s: String, how: &'static str) {
    if !s.is_empty() && !out.iter().any(|(c, _)| *c == s) {
        out.push((s, how));
    }
}

/// Bare-id expansions shared by every stage: the id itself, its date-less form and the
/// version-separator variants.
fn forms(b: &str) -> Vec<String> {
    let mut v = vec![b.to_string()];
    let nd = strip_date(b);
    if nd != b {
        v.push(nd.clone());
    }
    for x in [b.to_string(), nd] {
        for vv in version_variants(&x) {
            if !v.contains(&vv) {
                v.push(vv);
            }
        }
    }
    v
}

/// Ordered candidate keys for a lower-cased model id.
pub fn candidates(m: &str) -> Vec<(String, &'static str)> {
    let mut out = Vec::new();
    push(&mut out, m.to_string(), "exact");
    let b = bare(m);
    push(&mut out, b.clone(), "prefix");
    for p in ADD_PREFIXES {
        push(&mut out, format!("{p}{b}"), "prefix");
    }
    for f in forms(&b).into_iter().skip(1) {
        push(&mut out, f.clone(), "version");
        for p in ADD_PREFIXES.iter().take(3) {
            push(&mut out, format!("{p}{f}"), "version");
        }
    }
    // Tier suffixes, up to three in a row (`-thinking-high`).
    let mut cur = strip_date(&b);
    for _ in 0..3 {
        let Some(s) = strip_tier_suffix(&cur) else {
            break;
        };
        for f in forms(&s) {
            push(&mut out, f, "suffix");
        }
        cur = s;
    }
    // Aliases on the raw, bare and suffix-stripped ids.
    for k in [m.to_string(), b.clone(), cur] {
        if let Some(t) = alias(&k) {
            push(&mut out, t.to_string(), "alias");
            for f in forms(&bare(t)) {
                push(&mut out, f, "alias");
            }
        }
    }
    out
}

fn boundary(c: Option<u8>) -> bool {
    matches!(c, None | Some(b'-' | b'.' | b'_' | b':' | b'@'))
}

/// Longest first-party key that is a word-boundary prefix of the model (e.g. a new dated or
/// suffixed variant of a known model); else the shortest key that contains the whole model at
/// word boundaries. `keys` must be sorted longest first.
pub fn fuzzy(m: &str, keys: &[String]) -> Option<String> {
    let b = strip_date(&bare(m));
    if b.len() < MIN_FUZZY_LEN || FUZZY_BLOCKLIST.contains(&b.as_str()) {
        return None;
    }
    let ok = |k: &str| !FUZZY_BLOCKLIST.contains(&k);
    if let Some(k) = keys.iter().find(|k| {
        ok(k)
            && b.len() > k.len()
            && b.starts_with(k.as_str())
            && boundary(b.as_bytes().get(k.len()).copied())
    }) {
        return Some(k.clone());
    }
    keys.iter()
        .rev()
        .filter(|k| ok(k) && k.len() > b.len())
        .find(|k| {
            k.match_indices(b.as_str()).any(|(i, _)| {
                (i == 0 || boundary(Some(k.as_bytes()[i - 1])))
                    && boundary(k.as_bytes().get(i + b.len()).copied())
            })
        })
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_and_dates() {
        assert_eq!(bare("anthropic/claude-sonnet-4-5"), "claude-sonnet-4-5");
        assert_eq!(
            bare("us.anthropic.claude-3-5-sonnet-20241022-v2:0"),
            "claude-3-5-sonnet-20241022"
        );
        assert_eq!(bare("claude-opus-4-6[1m]"), "claude-opus-4-6");
        assert_eq!(
            strip_date("claude-3-5-sonnet-20241022"),
            "claude-3-5-sonnet"
        );
        assert_eq!(strip_date("gpt-4o-2024-08-06"), "gpt-4o");
        assert_eq!(strip_date("gpt-5"), "gpt-5");
    }

    #[test]
    fn version_swaps_only_minor_digits() {
        assert_eq!(
            version_variants("claude-3-5-sonnet"),
            vec!["claude-3.5-sonnet", "claude-3-5-sonnet"]
        );
        assert_eq!(
            version_variants("gemini-2.5-pro"),
            vec!["gemini-2.5-pro", "gemini-2-5-pro"]
        );
        // A date or a multi-digit number is left alone.
        assert_eq!(
            version_variants("model-2024-08"),
            vec!["model-2024-08", "model-2024-08"]
        );
    }

    #[test]
    fn candidate_order() {
        let c: Vec<String> = candidates("gpt-5-codex-high")
            .into_iter()
            .map(|c| c.0)
            .collect();
        assert_eq!(c[0], "gpt-5-codex-high");
        assert!(c.contains(&"gpt-5-codex".to_string()));
        let c: Vec<String> = candidates("model_placeholder_m26")
            .into_iter()
            .map(|c| c.0)
            .collect();
        assert!(c.contains(&"claude-opus-4-6".to_string()));
    }

    #[test]
    fn fuzzy_boundaries() {
        let mut keys = vec![
            "claude-sonnet-4".to_string(),
            "gpt-4o".to_string(),
            "gpt-4o-mini".to_string(),
        ];
        keys.sort_by_key(|k| std::cmp::Reverse(k.len()));
        assert_eq!(
            fuzzy("claude-sonnet-4-experimental", &keys).as_deref(),
            Some("claude-sonnet-4")
        );
        assert_eq!(fuzzy("gpt-4omni", &keys), None);
        assert_eq!(
            fuzzy("gpt-4o-mini-tts-preview", &keys).as_deref(),
            Some("gpt-4o-mini")
        );
    }
}

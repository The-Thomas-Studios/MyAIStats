//! Model pricing: LiteLLM catalog (downloaded or bundled), user overrides, a small Cursor table,
//! model-name matching, above-200k tiers and fast-mode multipliers.
//!
//! All prices are USD per token.

use std::collections::HashMap;
use std::sync::RwLock;
use ts_rs::TS;

use serde::{Deserialize, Serialize};

use crate::model::Tokens;

pub mod fetch;
pub mod litellm;
pub mod matching;

/// Long-context tier: rates that apply once a request's prompt exceeds `threshold` tokens.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Tier {
    pub threshold: i64,
    pub input: Option<f64>,
    pub output: Option<f64>,
    pub cache_read: Option<f64>,
    pub cache_write: Option<f64>,
    pub cache_write_1h: Option<f64>,
}

/// Per-token prices in USD.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Price {
    pub provider: Option<String>,
    pub input: f64,
    pub output: f64,
    pub cache_read: Option<f64>,
    pub cache_write: Option<f64>,
    pub cache_write_1h: Option<f64>,
    pub tier: Option<Tier>,
    /// Largest prompt the model accepts (LiteLLM `max_input_tokens`), when known.
    #[serde(default)]
    #[ts(optional)]
    pub context_window: Option<i64>,
}

/// Where a resolved price came from (stored in `usage_event.price_source`).
pub type PriceOrigin = &'static str;
pub const ORIGIN_CUSTOM: PriceOrigin = "custom";
pub const ORIGIN_LITELLM: PriceOrigin = "litellm";
pub const ORIGIN_BUNDLED: PriceOrigin = "bundled";
pub const ORIGIN_UNKNOWN: PriceOrigin = "unknown";

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct Resolved {
    /// Catalog key that matched.
    pub key: String,
    #[ts(type = "string")]
    pub origin: PriceOrigin,
    /// How it matched: `override`, `exact`, `prefix`, `version`, `suffix`, `alias`, `fuzzy`.
    #[ts(type = "string")]
    pub how: &'static str,
}

/// Cache multipliers used when a catalog row has no explicit cache rate.
// Ported from ccusage rust/crates/ccusage-core/src/pricing/data.rs (MIT): provider defaults.
struct CacheDefaults {
    write: f64,
    write_1h: f64,
    read: f64,
}

fn cache_defaults(provider: Option<&str>, model: &str) -> CacheDefaults {
    let m = model.to_ascii_lowercase();
    let p = provider.unwrap_or("").to_ascii_lowercase();
    if p.contains("anthropic") || m.contains("claude") {
        CacheDefaults {
            write: 1.25,
            write_1h: 2.0,
            read: 0.1,
        }
    } else if p.contains("deepseek") || m.contains("deepseek") {
        CacheDefaults {
            write: 1.0,
            write_1h: 1.0,
            read: 0.02,
        }
    } else if p.contains("openai")
        || p.contains("gemini")
        || p.contains("vertex")
        || m.starts_with("gpt")
        || m.contains("gemini")
    {
        CacheDefaults {
            write: 1.0,
            write_1h: 1.0,
            read: 0.1,
        }
    } else {
        // Unknown vendor: Anthropic-style multipliers (most agents use Anthropic-compatible APIs).
        CacheDefaults {
            write: 1.25,
            write_1h: 2.0,
            read: 0.1,
        }
    }
}

/// Families billed on the whole request once the prompt crosses the threshold (Anthropic,
/// Google, xAI) and OpenAI's 272k tier. Other tiers are marginal: only tokens beyond the
/// threshold pay the higher rate.
// Ported from ccusage rust/crates/ccusage-core/src/pricing/data.rs (MIT):
// WHOLE_REQUEST_LONG_CONTEXT_VENDORS.
fn whole_request_tier(model: &str, threshold: i64) -> bool {
    let bare = matching::bare(model);
    threshold == 272_000
        || ["claude", "gemini", "grok"].iter().any(|f| {
            bare.starts_with(f)
                && matches!(
                    bare.as_bytes().get(f.len()),
                    Some(b'-' | b'.' | b'@') | None
                )
        })
}

/// Fast-mode price multipliers.
// Ported from ccusage rust/crates/ccusage-core/src/fast-multiplier-overrides.json (MIT).
const FAST_EXACT: &[(&str, f64)] = &[
    ("gpt-5.6-sol", 2.0),
    ("gpt-5.6-terra", 2.0),
    ("gpt-5.6-luna", 2.0),
    ("gpt-5.5", 2.5),
    ("gpt-5.4", 2.0),
    ("gpt-5.3-codex", 2.0),
    ("gpt-6-astra", 2.0),
    ("gpt-6-sol", 2.0),
    ("gpt-6.1-sol", 2.0),
    ("gpt-6.1-terra", 2.0),
    ("gpt-6-luna", 2.0),
];
const FAST_PREFIX: &[(&str, f64)] = &[
    ("claude-opus-4-6", 6.0),
    ("claude-opus-4-7", 6.0),
    ("claude-opus-4-8", 2.0),
];

pub fn fast_multiplier(model: &str) -> Option<f64> {
    let bare = matching::strip_date(&matching::bare(model)).replace('.', "-");
    let dotted = matching::strip_date(&matching::bare(model));
    FAST_EXACT
        .iter()
        .find(|(k, _)| *k == dotted)
        .or_else(|| {
            FAST_PREFIX.iter().find(|(k, _)| {
                bare.starts_with(k) && matches!(bare.as_bytes().get(k.len()), Some(b'-') | None)
            })
        })
        .map(|(_, m)| *m)
}

/// `(model id, input, output, cache read, cache write)` per token.
type CursorRow = (&'static str, f64, f64, Option<f64>, Option<f64>);

/// Cursor-only models absent from LiteLLM.
// Ported from Tokscale crates/tokscale-core/src/pricing/mod.rs (MIT): Cursor rate rows.
fn cursor_prices() -> Vec<(String, Price)> {
    let rows: &[CursorRow] = &[
        ("gpt-5.3", 1.75e-6, 14e-6, Some(1.75e-7), None),
        ("gpt-5.3-codex", 1.75e-6, 14e-6, Some(1.75e-7), None),
        ("gpt-5.3-codex-spark", 1.75e-6, 14e-6, Some(1.75e-7), None),
        ("composer-1", 1.25e-6, 10e-6, Some(1.25e-7), None),
        ("composer-1.5", 3.5e-6, 17.5e-6, Some(3.5e-7), None),
        ("composer-2", 0.5e-6, 2.5e-6, Some(2e-7), Some(0.0)),
        ("composer-2-fast", 1.5e-6, 7.5e-6, Some(3.5e-7), Some(0.0)),
        ("composer-2.5", 0.5e-6, 2.5e-6, Some(2e-7), Some(0.0)),
        ("composer-2.5-fast", 1.5e-6, 7.5e-6, Some(3.5e-7), Some(0.0)),
    ];
    let mut out: Vec<(String, Price)> = rows
        .iter()
        .map(|&(k, i, o, cr, cw)| {
            (
                k.to_string(),
                Price {
                    provider: Some("cursor".into()),
                    input: i,
                    output: o,
                    cache_read: cr,
                    cache_write: cw,
                    ..Default::default()
                },
            )
        })
        .collect();
    out.push((
        "grok-4.6".into(),
        Price {
            provider: Some("xai".into()),
            input: 2e-6,
            output: 6e-6,
            cache_read: Some(5e-7),
            tier: Some(Tier {
                threshold: 200_000,
                input: Some(4e-6),
                output: Some(12e-6),
                cache_read: Some(1e-6),
                ..Default::default()
            }),
            ..Default::default()
        },
    ));
    out
}

#[derive(Debug)]
struct Entry {
    price: Price,
    origin: PriceOrigin,
}

/// The price catalog plus user overrides, with a resolution cache. Cheap to share across threads.
#[derive(Debug, Default)]
pub struct PriceBook {
    entries: HashMap<String, Entry>,
    overrides: HashMap<String, Price>,
    /// First-party keys (no `/`), longest first, for fuzzy matching.
    fuzzy_keys: Vec<String>,
    /// Bare model id → preferred catalog key, for ids only listed under a host or reseller
    /// (e.g. `claude-3-5-sonnet-20241022` → `anthropic.claude-3-5-sonnet-20241022-v2:0`).
    by_bare: HashMap<String, String>,
    cache: RwLock<HashMap<String, Option<Resolved>>>,
    /// Local model id → cloud key it is priced as (see `crate::local::equivalent`).
    local: RwLock<HashMap<String, String>>,
}

impl Clone for PriceBook {
    fn clone(&self) -> Self {
        let mut b = PriceBook::default();
        for (k, e) in &self.entries {
            b.entries.insert(
                k.clone(),
                Entry {
                    price: e.price.clone(),
                    origin: e.origin,
                },
            );
        }
        b.overrides = self.overrides.clone();
        b.fuzzy_keys = self.fuzzy_keys.clone();
        b.by_bare = self.by_bare.clone();
        b
    }
}

impl PriceBook {
    pub fn empty() -> Self {
        Self::default()
    }

    /// Build from a catalog (key, price, origin) plus user overrides. Cursor rows fill gaps.
    pub fn new(
        catalog: Vec<(String, Price, PriceOrigin)>,
        overrides: Vec<(String, Price)>,
    ) -> Self {
        let mut entries: HashMap<String, Entry> = HashMap::with_capacity(catalog.len() + 16);
        for (k, price, origin) in catalog {
            entries.insert(k.trim().to_ascii_lowercase(), Entry { price, origin });
        }
        for (k, price) in cursor_prices() {
            entries.entry(k).or_insert(Entry {
                price,
                origin: ORIGIN_BUNDLED,
            });
        }
        let mut fuzzy_keys: Vec<String> = entries
            .keys()
            .filter(|k| !k.contains('/') && k.len() >= matching::MIN_FUZZY_LEN)
            .cloned()
            .collect();
        fuzzy_keys.sort_by(|a, b| b.len().cmp(&a.len()).then(a.cmp(b)));
        // Prefer keys without a host path, then the shortest.
        let mut by_bare: HashMap<String, String> = HashMap::new();
        for k in entries.keys() {
            let b = matching::bare(k);
            if b == *k || b.len() < 2 {
                continue;
            }
            let better = |cur: &String| {
                (k.contains('/'), k.len(), k.as_str())
                    < (cur.contains('/'), cur.len(), cur.as_str())
            };
            match by_bare.get(&b) {
                Some(cur) if !better(cur) => {}
                _ => {
                    by_bare.insert(b, k.clone());
                }
            }
        }
        let overrides = overrides
            .into_iter()
            .map(|(k, p)| (k.trim().to_ascii_lowercase(), p))
            .collect();
        Self {
            entries,
            overrides,
            fuzzy_keys,
            by_bare,
            cache: RwLock::new(HashMap::new()),
            local: RwLock::new(HashMap::new()),
        }
    }

    /// The bundled LiteLLM snapshot (works offline from the first launch).
    pub fn bundled_catalog() -> Vec<(String, Price, PriceOrigin)> {
        litellm::parse(litellm::BUNDLED)
            .unwrap_or_default()
            .into_iter()
            .map(|(k, p)| (k, p, ORIGIN_BUNDLED))
            .collect()
    }

    /// Bundled snapshot without overrides.
    pub fn load_default() -> Self {
        Self::new(Self::bundled_catalog(), Vec::new())
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn has_key(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    /// Price for a resolved model.
    pub fn price_of(&self, r: &Resolved) -> Option<&Price> {
        if r.origin == ORIGIN_CUSTOM {
            self.overrides.get(&r.key)
        } else {
            self.entries.get(&r.key).map(|e| &e.price)
        }
    }

    /// Resolve a raw model id to a catalog key (cached).
    /// Context window (max prompt tokens) of a model, when the catalog knows it.
    pub fn context_window(&self, model: &str) -> Option<i64> {
        let r = self.resolve(model)?;
        self.price_of(&r)
            .and_then(|p| p.context_window)
            .or_else(|| {
                self.entries
                    .get(&r.key)
                    .and_then(|e| e.price.context_window)
            })
    }

    pub fn resolve(&self, model: &str) -> Option<Resolved> {
        if let Some(hit) = self.cache.read().ok().and_then(|c| c.get(model).cloned()) {
            return hit;
        }
        let r = self.resolve_uncached(model);
        if let Ok(mut c) = self.cache.write() {
            if c.len() > 10_000 {
                c.clear();
            }
            c.insert(model.to_string(), r.clone());
        }
        r
    }

    fn resolve_uncached(&self, model: &str) -> Option<Resolved> {
        let m = model.trim().to_ascii_lowercase();
        if m.is_empty() || m == "unknown" {
            return None;
        }
        // 1. User override: raw id, then its normalised name.
        for k in [m.clone(), normalize_model(&m)] {
            if self.overrides.contains_key(&k) {
                return Some(Resolved {
                    key: k,
                    origin: ORIGIN_CUSTOM,
                    how: "override",
                });
            }
        }
        let found = |key: &str, how: &'static str| {
            self.entries.get(key).map(|e| Resolved {
                key: key.to_string(),
                origin: e.origin,
                how,
            })
        };
        // 2-6. Exact, provider prefixes, version normalisation, tier suffixes, aliases.
        for (cand, how) in matching::candidates(&m) {
            if let Some(r) =
                found(&cand, how).or_else(|| self.by_bare.get(&cand).and_then(|k| found(k, how)))
            {
                return Some(r);
            }
        }
        // 7. Fuzzy word-boundary match on first-party keys.
        matching::fuzzy(&m, &self.fuzzy_keys).and_then(|k| found(&k, "fuzzy"))
    }

    /// The cloud model a local model (Ollama, LM Studio) is priced as (cached).
    pub fn local_equivalent(&self, model: &str) -> String {
        if let Some(hit) = self.local.read().ok().and_then(|c| c.get(model).cloned()) {
            return hit;
        }
        let key = crate::local::equivalent(model, self.entries.iter().map(|(k, e)| (k, &e.price)));
        if let Ok(mut c) = self.local.write() {
            c.insert(model.to_string(), key.clone());
        }
        key
    }

    /// (cost in USD, price source)
    pub fn cost_for(
        &self,
        source: &str,
        model: &str,
        tokens: &Tokens,
        is_fast: bool,
    ) -> (Option<f64>, PriceOrigin) {
        let resolved = if crate::local::is_local(source) {
            // A local model costs what the same tokens cost on a similar cloud model, unless the
            // user set a price for the local id itself.
            self.resolve(model)
                .filter(|r| r.origin == ORIGIN_CUSTOM)
                .or_else(|| {
                    let key = self.local_equivalent(model);
                    self.entries.get(&key).map(|e| Resolved {
                        key,
                        origin: e.origin,
                        how: "local",
                    })
                })
        } else {
            self.resolve(model)
        };
        let Some(r) = resolved else {
            return (None, ORIGIN_UNKNOWN);
        };
        let Some(price) = self.price_of(&r) else {
            return (None, ORIGIN_UNKNOWN);
        };
        let fast = if is_fast {
            fast_multiplier(model).or_else(|| fast_multiplier(&r.key))
        } else {
            None
        };
        (Some(cost(price, &r.key, tokens, fast)), r.origin)
    }
}

/// A model that can be picked as a "what if" target: first-party chat models of the main
/// providers plus the user's own price overrides.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CatalogModel {
    /// Id to pass back (resolves to this price).
    pub id: String,
    /// Display group: anthropic, openai, google, deepseek, xai, mistral, … or `custom`.
    pub provider: String,
    /// USD per million input tokens.
    pub input: f64,
    /// USD per million output tokens.
    pub output: f64,
}

/// LiteLLM provider → display group, for providers that sell their own models.
const FIRST_PARTY: &[(&str, &str)] = &[
    ("anthropic", "anthropic"),
    ("openai", "openai"),
    ("gemini", "google"),
    ("vertex_ai-language-models", "google"),
    ("deepseek", "deepseek"),
    ("xai", "xai"),
    ("mistral", "mistral"),
    ("moonshot", "moonshot"),
    ("zai", "zai"),
    ("dashscope", "qwen"),
    ("cursor", "cursor"),
];

/// Variants that are not general chat models (audio, search, realtime, fine-tunes, …).
const NOT_TARGETS: &[&str] = &[
    "ft:",
    "audio",
    "realtime",
    "search",
    "tts",
    "transcribe",
    "computer-use",
    "image",
    "embedding",
    "moderation",
    "-exp",
    "preview",
    "latest",
    "vision",
    "instruct",
    "live",
    "healthcare",
    "-law",
    "-beta",
    "cyber",
];

/// Model families each provider group lists as its own (hosts also sell other labs' models).
const FAMILIES: &[(&str, &[&str])] = &[
    ("anthropic", &["claude"]),
    (
        "openai",
        &["gpt", "o1", "o3", "o4", "o5", "codex", "chatgpt"],
    ),
    ("google", &["gemini", "gemma"]),
    ("xai", &["grok"]),
    ("deepseek", &["deepseek"]),
    (
        "mistral",
        &["mistral", "ministral", "magistral", "codestral", "devstral"],
    ),
    ("moonshot", &["kimi", "moonshot"]),
    ("zai", &["glm"]),
    ("qwen", &["qwen", "qwq"]),
    ("cursor", &["composer", "cursor"]),
];

fn own_family(group: &str, id: &str) -> bool {
    FAMILIES
        .iter()
        .find(|(g, _)| *g == group)
        .is_none_or(|(_, fams)| fams.iter().any(|f| id.starts_with(f)))
}

/// Order of the provider groups in the "what if" list.
const GROUP_ORDER: &[&str] = &[
    "anthropic",
    "openai",
    "google",
    "xai",
    "deepseek",
    "mistral",
    "moonshot",
    "zai",
    "qwen",
    "cursor",
    "custom",
];

/// Version numbers in a model id, in order: `claude-opus-4-6` → [4, 6], `gpt-6.2-astra` → [6, 2],
/// `o3` → [3], `kimi-k2` → [2]. Dates (`20250929`, `0825`) and sizes (`120b`) are skipped.
pub(crate) fn model_version(id: &str) -> Vec<u32> {
    let mut out = Vec::new();
    for part in id.split(|c: char| !c.is_ascii_alphanumeric()) {
        // Letters, then digits, then letters: `qwen3`, `o3`, `4o`, `v4`; a size like `30b` is not a version.
        let lead = part.chars().take_while(|c| c.is_ascii_alphabetic()).count();
        let digits: String = part[lead..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        let tail = &part[lead + digits.len()..];
        if digits.is_empty() || digits.len() > 2 || tail.starts_with(['b', 'k', 'm', 'x']) {
            continue;
        }
        if let Ok(n) = digits.parse() {
            out.push(n);
        }
    }
    out
}

impl PriceBook {
    /// Models offered as "what if" targets, grouped by provider, newest version first. Dated
    /// snapshots are dropped when the undated id is listed too, and so are generations more
    /// than one major version behind the provider's newest (`gpt-4o` once `gpt-6` exists).
    pub fn catalog_models(&self) -> Vec<CatalogModel> {
        let mut out: HashMap<String, CatalogModel> = HashMap::new();
        for (key, e) in &self.entries {
            let Some(group) = e
                .price
                .provider
                .as_deref()
                .and_then(|p| FIRST_PARTY.iter().find(|(lp, _)| *lp == p).map(|(_, g)| *g))
            else {
                continue;
            };
            // `gemini/gemini-2.5-pro` → `gemini-2.5-pro`; other hosts' paths are skipped.
            let id = match key.split_once('/') {
                None => key.clone(),
                Some((prefix, rest))
                    if !rest.contains('/') && e.price.provider.as_deref() == Some(prefix) =>
                {
                    rest.to_string()
                }
                Some(_) => continue,
            };
            if id.contains(':')
                || !own_family(group, &id)
                || NOT_TARGETS.iter().any(|n| id.contains(n))
                || e.price.input <= 0.0
                || e.price.output <= 0.0
            {
                continue;
            }
            if matching::strip_date(&id) != id {
                continue;
            }
            out.entry(id.clone()).or_insert(CatalogModel {
                id,
                provider: group.to_string(),
                input: e.price.input * 1e6,
                output: e.price.output * 1e6,
            });
        }
        // Dated-only models: keep the newest snapshot when no undated id exists.
        for (key, e) in &self.entries {
            if key.contains('/') || key.contains(':') {
                continue;
            }
            let Some(group) = e
                .price
                .provider
                .as_deref()
                .and_then(|p| FIRST_PARTY.iter().find(|(lp, _)| *lp == p).map(|(_, g)| *g))
            else {
                continue;
            };
            let undated = matching::strip_date(key);
            if undated == *key
                || !own_family(group, key)
                || out.contains_key(&undated)
                || NOT_TARGETS.iter().any(|n| key.contains(n))
                || e.price.input <= 0.0
                || e.price.output <= 0.0
            {
                continue;
            }
            match out.get(key) {
                Some(_) => {}
                None => {
                    let newer = out.values().any(|m| {
                        matching::strip_date(&m.id) == undated && m.id.as_str() > key.as_str()
                    });
                    if !newer {
                        out.retain(|_, m| matching::strip_date(&m.id) != undated);
                        out.insert(
                            key.clone(),
                            CatalogModel {
                                id: key.clone(),
                                provider: group.to_string(),
                                input: e.price.input * 1e6,
                                output: e.price.output * 1e6,
                            },
                        );
                    }
                }
            }
        }
        for (key, p) in &self.overrides {
            out.insert(
                key.clone(),
                CatalogModel {
                    id: key.clone(),
                    provider: "custom".to_string(),
                    input: p.input * 1e6,
                    output: p.output * 1e6,
                },
            );
        }
        // Short dated snapshots (`grok-4.20-0309`) when the id without the date is listed.
        let short_dated: Vec<String> = out
            .keys()
            .filter(|id| {
                let parts: Vec<&str> = id.split('-').collect();
                parts.iter().enumerate().any(|(i, p)| {
                    p.len() == 4 && p.chars().all(|c| c.is_ascii_digit()) && {
                        let mut rest = parts.clone();
                        rest.remove(i);
                        out.contains_key(&rest.join("-"))
                    }
                })
            })
            .cloned()
            .collect();
        for id in short_dated {
            out.remove(&id);
        }
        let mut newest: HashMap<String, u32> = HashMap::new();
        for m in out.values() {
            if let Some(&major) = model_version(&m.id).first() {
                let e = newest.entry(m.provider.clone()).or_insert(major);
                *e = (*e).max(major);
            }
        }
        let mut v: Vec<CatalogModel> = out
            .into_values()
            .filter(|m| {
                m.provider == "custom"
                    || match (model_version(&m.id).first(), newest.get(&m.provider)) {
                        (Some(&major), Some(&top)) => major + 1 >= top,
                        _ => true,
                    }
            })
            .collect();
        let rank = |p: &str| {
            GROUP_ORDER
                .iter()
                .position(|g| *g == p)
                .unwrap_or(GROUP_ORDER.len())
        };
        v.sort_by(|a, b| {
            rank(&a.provider)
                .cmp(&rank(&b.provider))
                .then_with(|| model_version(&b.id).cmp(&model_version(&a.id)))
                .then_with(|| a.id.cmp(&b.id))
        });
        v
    }
}

/// Cost of one event at `price`. `fast` is the fast-mode multiplier when the event ran fast.
///
/// Fast mode multiplies every rate and is billed flat (no long-context tier), as in ccusage.
pub fn cost(price: &Price, model: &str, t: &Tokens, fast: Option<f64>) -> f64 {
    let d = cache_defaults(price.provider.as_deref(), model);
    let base_cr = price.cache_read.unwrap_or(price.input * d.read);
    let base_cw = price.cache_write.unwrap_or(price.input * d.write);
    let base_cw1h = price
        .cache_write_1h
        .unwrap_or(price.input * d.write_1h)
        .max(base_cw);
    let base = [
        price.input,
        price.output,
        price.output,
        base_cr,
        base_cw,
        base_cw1h,
    ];
    let amounts = [
        t.input,
        t.output,
        t.reasoning,
        t.cache_read,
        t.cache_write_5m,
        t.cache_write_1h,
    ]
    .map(|x| x.max(0) as f64);

    let tier = price.tier.as_ref().filter(|_| fast.is_none());
    let prompt = t.input + t.cache_read + t.cache_write_5m + t.cache_write_1h;
    let raw = match tier {
        Some(tier) if prompt > tier.threshold => {
            let ti = tier.input.unwrap_or(price.input);
            // Missing tier cache rates follow the tier's input rate (ccusage rule).
            let scale = if price.input > 0.0 {
                ti / price.input
            } else {
                1.0
            };
            let to = tier.output.unwrap_or(price.output);
            let high = [
                ti,
                to,
                to,
                tier.cache_read.unwrap_or(base_cr * scale),
                tier.cache_write.unwrap_or(base_cw * scale),
                tier.cache_write_1h.unwrap_or(base_cw1h * scale),
            ];
            if whole_request_tier(model, tier.threshold) {
                (0..6).map(|i| amounts[i] * high[i]).sum::<f64>()
            } else {
                let th = tier.threshold as f64;
                (0..6)
                    .map(|i| amounts[i].min(th) * base[i] + (amounts[i] - th).max(0.0) * high[i])
                    .sum::<f64>()
            }
        }
        _ => (0..6).map(|i| amounts[i] * base[i]).sum::<f64>(),
    };
    raw * fast.unwrap_or(1.0)
}

/// Display/grouping name of a model: lower-case, provider prefix and date suffix removed.
pub fn normalize_model(raw: &str) -> String {
    let m = matching::strip_date(&matching::bare(&raw.trim().to_ascii_lowercase()));
    if m.is_empty() {
        "unknown".into()
    } else {
        m
    }
}

#[cfg(test)]
mod tests;

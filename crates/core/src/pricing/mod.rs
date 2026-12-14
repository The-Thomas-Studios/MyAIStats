//! Model pricing (filled in by the pricing phase).

use std::collections::HashMap;

use crate::model::Tokens;

/// Per-token prices in USD.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Price {
    pub input: f64,
    pub output: f64,
    pub cache_read: Option<f64>,
    pub cache_write: Option<f64>,
    pub cache_write_1h: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub struct PriceBook {
    pub entries: HashMap<String, Price>,
}

impl PriceBook {
    pub fn empty() -> Self {
        Self::default()
    }

    /// Bundled prices (filled in by the pricing module).
    pub fn load_default() -> Self {
        Self::default()
    }

    /// (cost in USD, price source)
    pub fn cost_for(
        &self,
        _source: &str,
        model: &str,
        tokens: &Tokens,
        _is_fast: bool,
    ) -> (Option<f64>, &'static str) {
        match self.entries.get(model) {
            Some(p) => {
                let c = tokens.input as f64 * p.input
                    + (tokens.output + tokens.reasoning) as f64 * p.output
                    + tokens.cache_read as f64 * p.cache_read.unwrap_or(p.input)
                    + tokens.cache_write_5m as f64 * p.cache_write.unwrap_or(p.input)
                    + tokens.cache_write_1h as f64
                        * p.cache_write_1h.or(p.cache_write).unwrap_or(p.input);
                (Some(c), "litellm")
            }
            None => (None, "unknown"),
        }
    }
}

/// Display/grouping name of a model: lower-case, provider prefix and date suffix removed.
pub fn normalize_model(raw: &str) -> String {
    let mut m = raw.trim().to_ascii_lowercase();
    if let Some((_, rest)) = m.rsplit_once('/') {
        m = rest.to_string();
    }
    // Strip -YYYYMMDD / -YYYY-MM-DD / @YYYYMMDD date suffixes.
    let bytes = m.as_bytes();
    if bytes.len() > 9 {
        let tail = &m[m.len() - 8..];
        let sep = bytes[m.len() - 9];
        if (sep == b'-' || sep == b'@') && tail.chars().all(|c| c.is_ascii_digit()) {
            m.truncate(m.len() - 9);
        }
    }
    if m.len() > 11 {
        let tail = &m[m.len() - 10..];
        let sep = m.as_bytes()[m.len() - 11];
        let is_date = tail.len() == 10
            && tail.as_bytes()[4] == b'-'
            && tail.as_bytes()[7] == b'-'
            && tail.chars().filter(|c| c.is_ascii_digit()).count() == 8;
        if sep == b'-' && is_date {
            m.truncate(m.len() - 11);
        }
    }
    if m.is_empty() {
        "unknown".into()
    } else {
        m
    }
}

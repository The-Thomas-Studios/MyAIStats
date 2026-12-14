//! Merging two copies of the same event (same dedup key).
//!
//! Ported from Tokscale `crates/tokscale-core/src/sessions/claudecode.rs`
//! (`merge_claude_duplicate`, `merge_message_completeness`) and ccusage
//! `rust/adapters/claude/src/dedupe.rs` (`reports_more_of_the_request`) (MIT).
//!
//! * A copy with a higher `quality` rank (e.g. Claude `speed: fast`, then a copy that reports
//!   the cache split) wins outright for every bucket except `output`, which only grows while a
//!   response streams and therefore always takes the maximum.
//! * Equal ranks merge with a per-field maximum. `input` is special: a copy that reports cache
//!   buckets carries the uncached remainder, while a copy without them may count the whole
//!   prompt, so the cache-bearing copy wins outright.
//! * `cache_write_1h` never exceeds the total cache write.

use crate::model::{Tokens, UsageEvent};

fn has_cache(t: &Tokens) -> bool {
    t.cache_read > 0 || t.cache_write() > 0
}

pub fn merge_tokens(existing: &Tokens, existing_q: i64, cand: &Tokens, cand_q: i64) -> Tokens {
    use std::cmp::Ordering::*;
    match cand_q.cmp(&existing_q) {
        Greater => Tokens {
            output: existing.output.max(cand.output),
            ..*cand
        },
        Less => Tokens {
            output: existing.output.max(cand.output),
            ..*existing
        },
        Equal => {
            let input = match (has_cache(existing), has_cache(cand)) {
                (true, false) if existing.input > 0 => existing.input,
                (false, true) if cand.input > 0 => cand.input,
                _ => existing.input.max(cand.input),
            };
            let cw_total = existing.cache_write().max(cand.cache_write());
            let cw_1h = existing
                .cache_write_1h
                .max(cand.cache_write_1h)
                .min(cw_total);
            Tokens {
                input,
                output: existing.output.max(cand.output),
                reasoning: existing.reasoning.max(cand.reasoning),
                cache_read: existing.cache_read.max(cand.cache_read),
                cache_write_5m: cw_total - cw_1h,
                cache_write_1h: cw_1h,
            }
        }
    }
}

/// Merge `cand` into `existing` (both describe the same dedup key).
pub fn merge_event(existing: &mut UsageEvent, cand: &UsageEvent) {
    if cand.replace {
        *existing = cand.clone();
        return;
    }
    existing.tokens = merge_tokens(
        &existing.tokens,
        existing.quality,
        &cand.tokens,
        cand.quality,
    );
    if cand.quality > existing.quality {
        existing.is_fast = cand.is_fast;
        existing.quality = cand.quality;
        if !cand.model_raw.is_empty() && cand.model_raw != "unknown" {
            existing.model_raw = cand.model_raw.clone();
        }
    }
    existing.ts = existing.ts.min(cand.ts);
    if existing.session_id.is_none() {
        existing.session_id = cand.session_id.clone();
    }
    if existing.project_path.is_none() {
        existing.project_path = cand.project_path.clone();
    }
    if existing.provider.is_none() {
        existing.provider = cand.provider.clone();
    }
    if existing.cost_reported.is_none() {
        existing.cost_reported = cand.cost_reported;
    }
    if existing.model_raw == "unknown" && cand.model_raw != "unknown" {
        existing.model_raw = cand.model_raw.clone();
    }
    existing.is_subagent &= cand.is_subagent;
}

/// Merge duplicates inside one batch, keeping first-seen order.
pub fn dedup_in_place(events: Vec<UsageEvent>) -> (Vec<UsageEvent>, u64) {
    let mut index: std::collections::HashMap<String, usize> =
        std::collections::HashMap::with_capacity(events.len());
    let mut out: Vec<UsageEvent> = Vec::with_capacity(events.len());
    let mut dups = 0;
    for e in events {
        if let Some(&i) = index.get(&e.dedup_key) {
            merge_event(&mut out[i], &e);
            dups += 1;
        } else {
            index.insert(e.dedup_key.clone(), out.len());
            out.push(e);
        }
    }
    (out, dups)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(input: i64, output: i64, cr: i64, cw5: i64, cw1: i64) -> Tokens {
        Tokens {
            input,
            output,
            reasoning: 0,
            cache_read: cr,
            cache_write_5m: cw5,
            cache_write_1h: cw1,
        }
    }

    #[test]
    fn streaming_copies_take_max() {
        let m = merge_tokens(&t(10, 5, 100, 20, 0), 1, &t(10, 50, 100, 20, 0), 1);
        assert_eq!(m, t(10, 50, 100, 20, 0));
    }

    #[test]
    fn higher_quality_wins_but_output_grows() {
        // existing: no split, standard; candidate: fast
        let m = merge_tokens(&t(10, 80, 100, 20, 0), 1, &t(10, 50, 100, 5, 15), 3);
        assert_eq!(m, t(10, 80, 100, 5, 15));
    }

    #[test]
    fn cache_bearing_input_wins() {
        let m = merge_tokens(&t(5000, 5, 0, 0, 0), 0, &t(10, 5, 4990, 0, 0), 0);
        assert_eq!(m.input, 10);
        assert_eq!(m.cache_read, 4990);
    }

    #[test]
    fn one_hour_clamped_to_total() {
        let m = merge_tokens(&t(1, 1, 0, 10, 0), 1, &t(1, 1, 0, 0, 30), 1);
        assert_eq!(m.cache_write_1h + m.cache_write_5m, 30);
        assert_eq!(m.cache_write_1h, 30);
    }
}

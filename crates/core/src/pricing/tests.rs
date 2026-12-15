use super::*;

fn t(input: i64, output: i64, reasoning: i64, cr: i64, cw: i64, cw1h: i64) -> Tokens {
    Tokens {
        input,
        output,
        reasoning,
        cache_read: cr,
        cache_write_5m: cw,
        cache_write_1h: cw1h,
    }
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} != {b}");
}

#[test]
fn bundled_snapshot_parses() {
    let b = PriceBook::load_default();
    assert!(b.len() > 1000, "{}", b.len());
    for m in [
        "claude-sonnet-4-5",
        "gpt-5",
        "gemini-2.5-pro",
        "claude-opus-4-6",
    ] {
        assert!(b.resolve(m).is_some(), "{m}");
    }
}

#[test]
fn exact_cost_known_models() {
    let b = PriceBook::load_default();
    // Claude Sonnet 4.5: $3 in, $15 out, $0.30 cache read, $3.75 5m write, $6 1h write per 1M.
    let (c, src) = b.cost_for(
        "claude_code",
        "claude-sonnet-4-5-20250929",
        &t(1_000_000, 1_000_000, 0, 1_000_000, 1_000_000, 1_000_000),
        false,
    );
    assert_eq!(src, ORIGIN_BUNDLED);
    close(c.unwrap(), 3.0 + 15.0 + 0.30 + 3.75 + 6.0);
    // Reasoning is billed at the output rate.
    let (c, _) = b.cost_for(
        "codex",
        "gpt-5",
        &t(1_000_000, 0, 1_000_000, 1_000_000, 0, 0),
        false,
    );
    close(c.unwrap(), 1.25 + 10.0 + 0.125);
}

#[test]
fn tier_switches_above_200k() {
    let b = PriceBook::load_default();
    // Gemini 2.5 Pro: $1.25/$10 up to 200k prompt, $2.50/$15 above (whole request).
    let (low, _) = b.cost_for(
        "gemini",
        "gemini-2.5-pro",
        &t(200_000, 1_000, 0, 0, 0, 0),
        false,
    );
    close(low.unwrap(), 200_000.0 * 1.25e-6 + 1_000.0 * 10e-6);
    let (high, _) = b.cost_for(
        "gemini",
        "gemini-2.5-pro",
        &t(150_000, 1_000, 0, 60_000, 0, 0),
        false,
    );
    close(
        high.unwrap(),
        150_000.0 * 2.5e-6 + 1_000.0 * 15e-6 + 60_000.0 * 0.25e-6,
    );
}

#[test]
fn marginal_tier_for_other_vendors() {
    let p = Price {
        input: 1e-6,
        output: 2e-6,
        cache_read: Some(0.1e-6),
        tier: Some(Tier {
            threshold: 200_000,
            input: Some(2e-6),
            output: Some(4e-6),
            ..Default::default()
        }),
        ..Default::default()
    };
    let c = cost(&p, "qwen3-coder-plus", &t(250_000, 10, 0, 0, 0, 0), None);
    close(c, 200_000.0 * 1e-6 + 50_000.0 * 2e-6 + 10.0 * 2e-6);
}

#[test]
fn unknown_model_has_no_cost() {
    let b = PriceBook::load_default();
    let (c, src) = b.cost_for(
        "x",
        "totally-made-up-model-zz9",
        &t(10, 10, 0, 0, 0, 0),
        false,
    );
    assert_eq!((c, src), (None, ORIGIN_UNKNOWN));
    assert_eq!(
        b.cost_for("x", "unknown", &t(1, 1, 0, 0, 0, 0), false).0,
        None
    );
}

#[test]
fn override_wins() {
    let b = PriceBook::new(
        PriceBook::bundled_catalog(),
        vec![(
            "claude-sonnet-4-5".into(),
            Price {
                input: 1e-6,
                output: 1e-6,
                ..Default::default()
            },
        )],
    );
    let (c, src) = b.cost_for(
        "claude_code",
        "claude-sonnet-4-5-20250929",
        &t(1_000_000, 1_000_000, 0, 0, 0, 0),
        false,
    );
    assert_eq!(src, ORIGIN_CUSTOM);
    close(c.unwrap(), 2.0);
}

#[test]
fn matching_order() {
    let b = PriceBook::load_default();
    let how = |m: &str| b.resolve(m).map(|r| (r.key, r.how));
    assert_eq!(how("claude-sonnet-4-5").unwrap().1, "exact");
    assert_eq!(
        how("anthropic/claude-sonnet-4-5").unwrap(),
        ("claude-sonnet-4-5".into(), "prefix")
    );
    assert_eq!(
        how("my-proxy/claude-sonnet-4-5-20250929").unwrap(),
        ("claude-sonnet-4-5-20250929".into(), "prefix")
    );
    assert_eq!(how("claude-3.5-sonnet-20241022").unwrap().1, "version");
    assert_eq!(how("gpt-5-codex-high").unwrap().0, "gpt-5-codex");
    assert_eq!(how("model_placeholder_m26").unwrap().0, "claude-opus-4-6");
    assert_eq!(how("composer 2").unwrap().0, "composer-2");
    assert_eq!(
        how("claude-sonnet-4-5-experimental-build").unwrap().1,
        "fuzzy"
    );
}

#[test]
fn fast_mode_multiplier() {
    let b = PriceBook::load_default();
    let tok = t(1_000_000, 0, 0, 0, 0, 0);
    let (slow, _) = b.cost_for("claude_code", "claude-opus-4-6", &tok, false);
    let (fast, _) = b.cost_for("claude_code", "claude-opus-4-6", &tok, true);
    close(fast.unwrap(), slow.unwrap() * 6.0);
    assert_eq!(fast_multiplier("gpt-5.5"), Some(2.5));
    assert_eq!(fast_multiplier("claude-sonnet-4-5"), None);
}

#[test]
fn missing_cache_rates_use_provider_defaults() {
    let p = Price {
        provider: Some("anthropic".into()),
        input: 1e-6,
        output: 0.0,
        ..Default::default()
    };
    close(
        cost(
            &p,
            "claude-x",
            &t(0, 0, 0, 1_000_000, 1_000_000, 1_000_000),
            None,
        ),
        0.1 + 1.25 + 2.0,
    );
}

#[test]
fn refresh_keeps_previous_on_failure_and_respects_toggle() {
    let mut db = crate::db::Db::open_in_memory().unwrap();
    let now = 1_800_000_000_000;
    let out = fetch::refresh_if_stale(&mut db, now, false, || anyhow::bail!("offline")).unwrap();
    assert_eq!(out.status, fetch::RefreshStatus::Failed);
    assert!(out.models > 1000, "bundled catalog stays");
    let good = litellm::BUNDLED.to_string();
    let out = fetch::refresh_if_stale(&mut db, now, false, move || Ok(good)).unwrap();
    assert_eq!(out.status, fetch::RefreshStatus::Downloaded);
    let out = fetch::refresh_if_stale(&mut db, now + 1000, false, || panic!("must not download"))
        .unwrap();
    assert_eq!(out.status, fetch::RefreshStatus::Fresh);
    let out = fetch::refresh_if_stale(&mut db, now + 2 * fetch::MAX_AGE_MS, false, || {
        Ok("{}".into())
    })
    .unwrap();
    assert_eq!(
        out.status,
        fetch::RefreshStatus::Failed,
        "implausibly small list is rejected"
    );
    db.set_setting(fetch::SETTING_DOWNLOAD, "false").unwrap();
    let out = fetch::refresh_if_stale(&mut db, now + 3 * fetch::MAX_AGE_MS, true, || {
        panic!("disabled")
    })
    .unwrap();
    assert_eq!(out.status, fetch::RefreshStatus::Disabled);
    // Overrides round-trip and win.
    db.set_price_override(
        "my-model",
        &Price {
            input: 1e-6,
            output: 2e-6,
            ..Default::default()
        },
    )
    .unwrap();
    let book = fetch::load_book(&mut db).unwrap();
    let (c, src) = book.cost_for("x", "My-Model", &t(1, 1, 0, 0, 0, 0), false);
    assert_eq!(src, ORIGIN_CUSTOM);
    close(c.unwrap(), 3e-6);
    assert_eq!(
        book.resolve("gemini-2.5-pro").unwrap().origin,
        ORIGIN_LITELLM
    );
}

#[test]
fn model_versions_skip_dates_and_sizes() {
    use super::model_version as v;
    assert_eq!(v("claude-opus-4-6"), vec![4, 6]);
    assert_eq!(v("claude-sonnet-4-5-20250929"), vec![4, 5]);
    assert_eq!(v("gpt-6.2-astra"), vec![6, 2]);
    assert_eq!(v("o3-mini"), vec![3]);
    assert_eq!(v("gpt-4o"), vec![4]);
    assert_eq!(v("qwen3-30b-a3b"), vec![3]);
    assert_eq!(v("kimi-k2"), vec![2]);
    assert_eq!(v("deepseek-chat"), Vec::<u32>::new());
}

#[test]
fn catalog_models_lists_first_party_chat_models() {
    let b = PriceBook::load_default();
    let models = b.catalog_models();
    let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
    for m in [
        "claude-opus-5-5",
        "claude-sonnet-5",
        "gpt-6.2-astra",
        "gpt-5",
    ] {
        assert!(ids.contains(&m), "{m} missing");
    }
    assert!(models.len() > 30, "{}", models.len());
    // Older generations, dated duplicates, fine-tunes, host paths and audio/search variants are out.
    for old in [
        "claude-3-5-sonnet",
        "gpt-4o",
        "gpt-4.1",
        "o3",
        "claude-sonnet-4-5-20250929",
    ] {
        assert!(!ids.contains(&old), "{old} listed");
    }
    assert!(ids
        .iter()
        .all(|i| !i.starts_with("ft:") && !i.contains('/')));
    assert!(ids
        .iter()
        .all(|i| !i.contains("audio") && !i.contains("search")));
    // Every listed id resolves back to a price.
    for m in &models {
        assert!(b.resolve(&m.id).is_some(), "{} does not resolve", m.id);
        assert!(m.input > 0.0 && m.output > 0.0);
    }
    // Anthropic first; newest version first within a provider.
    assert_eq!(models[0].provider, "anthropic");
    let pos = |id: &str| ids.iter().position(|i| *i == id).unwrap();
    assert!(pos("claude-opus-5-5") < pos("claude-opus-4-6"));
    assert!(pos("gpt-6.2-astra") < pos("gpt-5"));
    // Overrides are listed under `custom`.
    let o = PriceBook::new(
        PriceBook::bundled_catalog(),
        vec![(
            "my-model".into(),
            Price {
                input: 1e-6,
                output: 2e-6,
                ..Default::default()
            },
        )],
    );
    let m = o
        .catalog_models()
        .into_iter()
        .find(|m| m.id == "my-model")
        .unwrap();
    assert_eq!(m.provider, "custom");
    assert!((m.output - 2.0).abs() < 1e-9);
}

# Pricing

MyAIStats shows what your usage would cost at public API prices ("API equivalent"). Prices are
USD per token; the display currency and its exchange rate are set by hand in Settings (there is
no FX API).

## Price list

* **Source.** LiteLLM `model_prices_and_context_window.json`
  (`https://raw.githubusercontent.com/BerriAI/litellm/main/model_prices_and_context_window.json`).
  This download is the app's only default network request. Settings → "Download fresh prices"
  turns it off.
* **When.** On launch, when the stored list is older than 24 h. A failed download, or one with
  fewer than 500 chat models, keeps the previous list. The last error is shown in Settings.
* **Offline.** A filtered snapshot (`crates/core/data/litellm-prices.json`, chat / responses /
  completion models with a per-token input price, only the fields below) is bundled, so the app
  prices everything from the first launch. Regenerate it with
  `node scripts/update-prices.mjs` before a release.
* **Fields used.** `input_cost_per_token`, `output_cost_per_token`,
  `cache_read_input_token_cost`, `cache_creation_input_token_cost`,
  `cache_creation_input_token_cost_above_1hr`, the `*_above_200k_tokens` tier variants and,
  for OpenAI models that only publish them, the `*_above_272k_tokens` variants.
* **Cursor table.** Cursor-only models (Composer 1 / 1.5 / 2 / 2.5 and their fast variants,
  GPT-5.3 Codex Spark, Grok 4.6 as served by Cursor) come from a small table ported from
  Tokscale. For Cursor rows a numeric reported cost is preferred when the cost mode is
  "reported".
* **Overrides.** Any model can be given a custom price in Settings → Prices, or with one click
  from the "Models without price" panel. Overrides always win.

## Model matching

For each raw model id, first hit wins (results are cached per id):

1. **User override**: the raw id, then its normalised name.
2. **Exact** catalog key.
3. **Provider prefix**: the bare id (path and host prefixes such as `anthropic/`,
   `us.anthropic.`, Bedrock `-v1:0` suffixes and `[1m]` markers removed), then
   `anthropic/`, `openai/`, `gemini/`, `xai/`, `deepseek/`, `mistral/`, `vertex_ai/`,
   `openrouter/` + bare id.
4. **Version normalisation**: date suffixes dropped (`-20250929`, `-2024-08-06`, `@20250929`),
   minor-version separators swapped (`claude-3-5-sonnet` ↔ `claude-3.5-sonnet`).
5. **Tier suffixes** stripped (up to three): `-thinking`, `-xhigh`, `-high`, `-medium`, `-low`,
   `-minimal`, `-max`, `-fast`, `-none`, `-extra-low`, `:thinking`, `:free`, `-latest`,
   `-reasoning`.
6. **Alias table**: Antigravity placeholder / internal ids, Kimi, GLM ("big pickle") and
   Cursor aliases (from Tokscale).
7. **Fuzzy**: the longest first-party key that is a word-boundary prefix of the id, else the
   shortest key that contains the whole id at word boundaries. Generic keys (`claude`,
   `gemini`, `auto`, …) are never fuzzy targets.

At steps 2–6 a candidate also matches a key that is only listed under a host (LiteLLM no
longer lists first-party `claude-3-5-sonnet-*`, only `anthropic.claude-3-5-sonnet-*-v2:0`
on Bedrock); keys without a `/` path, then the shortest, are preferred.

**Δ vs Tokscale.** Tokscale's lookup is far larger (models.dev and OpenRouter catalogs,
per-provider tie-breaks, dated price schedules). MyAIStats implements the order above on the
LiteLLM catalog only. Unknown models get no cost ("—") and are listed under "Models without
price".

## Formula

Buckets are disjoint, so each is billed once:

```
cost = input × in + output × out + reasoning × out
     + cache_read × cache_read + cache_write_5m × cache_write + cache_write_1h × cache_write_1h
```

* **Missing cache rates** use per-provider multipliers of the input rate (from ccusage):
  Anthropic and unknown vendors read 0.1×, write 1.25×, 1-hour write 2×; OpenAI and Gemini read
  0.1×, write 1×; DeepSeek read 0.02×. A 1-hour write never costs less than a 5-minute write.
* **Long-context tiers.** When a request's prompt (`input + cache_read + cache_write_5m +
  cache_write_1h`) exceeds the tier threshold (200k, or 272k where only that is published):
  * Claude, Gemini and Grok models and the OpenAI 272k tier bill the **whole request** at the
    tier rates (ccusage's `WHOLE_REQUEST_LONG_CONTEXT_VENDORS`).
  * Other models bill **marginally**: within each bucket, tokens up to the threshold at the
    base rate and the rest at the tier rate.
  * Missing tier cache rates scale with the tier's input rate.
* **Fast mode** (Claude Code `speed: "fast"`, `is_fast`). Every rate is multiplied by the model's
  fast multiplier, and fast requests are billed flat (no long-context tier), as in ccusage. The
  bundled multipliers (from ccusage `fast-multiplier-overrides.json`): Claude Opus 4.6 / 4.7
  ×6, Opus 4.8 ×2, GPT-5.5 ×2.5, GPT-5.4 / 5.3 Codex / 5.6 / 6.x ×2. Models without a
  multiplier are billed at the normal rate.

## Reported vs API-equivalent cost

OpenCode, Cline / Roo / Kilo, Amp, Copilot CLI and the Cursor CSV report their own cost
(`cost_reported`). Every event also gets `cost_api` (the formula above). Totals use a
user-selectable mode; the default is API equivalent everywhere so tools are comparable.

Ollama and LM Studio (counted by the local proxy) report a cost of 0; their `cost_api` is the
price of a similar cloud model: the same open model at the median price of the hosts that sell
it, else an OpenAI model of similar size. See [local-models.md](local-models.md).

## What if

The Tokens page re-prices the selection with token totals per model (so long-context surcharges
are not applied). Two modes: every request on one target model, or only one of your models
replaced by the target while the rest keep their cost. The target list holds the first-party
chat models of the main providers from the price list (Anthropic, OpenAI, Google, DeepSeek, xAI,
Mistral, Moonshot, Z.ai, Qwen, Cursor), without fine-tunes, audio, image, embedding, preview or
dated duplicates and other labs' models sold by the same host, plus your own price overrides.
Each provider's list starts with its newest version; generations more than one major version
behind the newest are left out (they stay available under "Your models" when you used them, and
any other id can still be typed). The list follows the downloaded price list, so new models appear
without an app update.

## Check against ccusage

```
npx ccusage@latest daily --json > ccusage.json
cargo run -p myaistats-core --release --example scan -- --compare-ccusage ccusage.json
```

prints Claude Code tokens and API cost per day next to ccusage's numbers. On the development
machine both matched exactly (tokens and cost).

#!/usr/bin/env node
// Regenerate the bundled price snapshot (crates/core/data/litellm-prices.json) from LiteLLM.
//
//   node scripts/update-prices.mjs            # download from GitHub
//   node scripts/update-prices.mjs file.json  # use a local copy
//
// Keeps chat / responses / completion models that have a per-token input price, and only the
// fields MyAIStats reads, so the app can price everything offline from the first launch.

import { readFile, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const URL =
  "https://raw.githubusercontent.com/BerriAI/litellm/main/model_prices_and_context_window.json";
const OUT = join(dirname(fileURLToPath(import.meta.url)), "..", "crates", "core", "data", "litellm-prices.json");

const MODES = new Set(["chat", "responses", "completion"]);
const FIELDS = [
  "litellm_provider",
  "max_input_tokens",
  "input_cost_per_token",
  "output_cost_per_token",
  "cache_read_input_token_cost",
  "cache_creation_input_token_cost",
  "cache_creation_input_token_cost_above_1hr",
  "input_cost_per_token_above_200k_tokens",
  "output_cost_per_token_above_200k_tokens",
  "cache_read_input_token_cost_above_200k_tokens",
  "cache_creation_input_token_cost_above_200k_tokens",
  "cache_creation_input_token_cost_above_1hr_above_200k_tokens",
  "input_cost_per_token_above_272k_tokens",
  "output_cost_per_token_above_272k_tokens",
  "cache_read_input_token_cost_above_272k_tokens",
  "cache_creation_input_token_cost_above_272k_tokens",
];

const text = process.argv[2]
  ? await readFile(process.argv[2], "utf8")
  : await (await fetch(URL)).text();
const all = JSON.parse(text);
const out = {};
for (const key of Object.keys(all).sort()) {
  const v = all[key];
  if (key === "sample_spec" || typeof v !== "object" || v === null) continue;
  if (v.mode && !MODES.has(v.mode)) continue;
  if (typeof v.input_cost_per_token !== "number") continue;
  const row = {};
  for (const f of FIELDS) if (v[f] !== undefined && v[f] !== null) row[f] = v[f];
  out[key] = row;
}
const lines = Object.entries(out).map(([k, v]) => `${JSON.stringify(k)}:${JSON.stringify(v)}`);
await writeFile(OUT, `{\n${lines.join(",\n")}\n}\n`);
console.log(`wrote ${lines.length} models to ${OUT}`);

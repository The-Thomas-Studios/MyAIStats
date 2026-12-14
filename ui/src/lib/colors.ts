// Series colours for non-tool dimensions. A value keeps its colour for the whole session: the
// order comes from all-time facets (not from the current filter), so filtering never repaints.

import { toolColor } from "./tools";

export const SLOTS = 8;
export const slotVar = (i: number) => (i < SLOTS ? `var(--s${i + 1})` : "var(--s-other)");
export const OTHER = "__other";

const assigned = new Map<string, Map<string, number>>();

/** Fix colour slots for a dimension from its all-time ranking (largest first). */
export function seedColors(dimension: string, ranked: string[]) {
  const m = new Map<string, number>();
  ranked.slice(0, SLOTS).forEach((k, i) => m.set(k, i));
  assigned.set(dimension, m);
}

export function seriesColor(dimension: string, key: string): string {
  if (key === OTHER) return "var(--s-other)";
  if (dimension === "source") return toolColor(key);
  const i = assigned.get(dimension)?.get(key);
  return i === undefined ? "var(--s-other)" : slotVar(i);
}

/** Resolve `var(--x)` to a concrete colour (ECharts draws on canvas). */
export function cssColor(v: string): string {
  const m = /^var\((--[\w-]+)\)$/.exec(v);
  if (!m) return v;
  return getComputedStyle(document.documentElement).getPropertyValue(m[1]).trim() || "#888";
}

/** Token bucket colours (fixed slot order). */
export const BUCKET_COLORS = {
  input: "var(--s1)",
  output: "var(--s2)",
  reasoning: "var(--s3)",
  cacheRead: "var(--s4)",
  cacheWrite: "var(--s5)",
} as const;

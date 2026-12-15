// Command palette ranking (F19): fuzzy matching on the localised label, the English label and
// keywords, with recent items first.

export type PaletteKind = "screen" | "session" | "note" | "project" | "model" | "tool" | "tag" | "setting" | "action";

export interface PaletteItem {
  /** Stable id, used for "recent". */
  id: string;
  kind: PaletteKind;
  /** Label in the UI language. */
  label: string;
  /** English label, so items are found by their English name too. */
  en?: string;
  /** Extra words that should match (ids, paths, synonyms). */
  keywords?: string[];
  hint?: string;
  run: () => void | Promise<void>;
}

const norm = (s: string) =>
  s
    .toLocaleLowerCase()
    .normalize("NFD")
    .replace(/[̀-ͯ]/g, "");

const isBoundary = (text: string, i: number) => i === 0 || /[\s\-_/.:·(]/.test(text[i - 1]);

/**
 * Fuzzy score of `query` in `text`, or -1 when not every query character appears in order.
 * Higher is better: a prefix beats a word start, which beats a substring, which beats scattered
 * characters; shorter texts win ties.
 */
export function fuzzyScore(query: string, text: string): number {
  const q = norm(query.trim());
  const t = norm(text);
  if (!q) return 0;
  if (!t) return -1;
  if (t === q) return 1000;
  if (t.startsWith(q)) return 900 - t.length;
  const sub = t.indexOf(q);
  if (sub >= 0) {
    // Word-start substring ("par" in "tiny-parse") ranks above a mid-word one.
    let best = sub;
    for (let i = sub; i >= 0; i = t.indexOf(q, i + 1)) {
      if (isBoundary(t, i)) {
        best = i;
        break;
      }
    }
    return (isBoundary(t, best) ? 800 : 600) - best - t.length * 0.1;
  }
  // Scattered: every character in order, rewarding word starts and runs.
  let score = 300;
  let ti = 0;
  let prev = -2;
  for (const ch of q) {
    if (ch === " ") continue;
    const i = t.indexOf(ch, ti);
    if (i < 0) return -1;
    if (i === prev + 1) score += 8;
    else score -= Math.min(20, i - ti);
    if (isBoundary(t, i)) score += 10;
    prev = i;
    ti = i + 1;
  }
  return score - t.length * 0.1;
}

/** Best score of the item over its label, English label and keywords. */
export function itemScore(query: string, item: PaletteItem): number {
  let best = fuzzyScore(query, item.label);
  if (item.en) best = Math.max(best, fuzzyScore(query, item.en) - 5);
  for (const k of item.keywords ?? []) best = Math.max(best, fuzzyScore(query, k) - 10);
  return best;
}

/**
 * Rank items for `query`. With an empty query, recent items come first (most recent first), then
 * the rest in their given order. With a query, items that do not match are dropped; recent items
 * get a boost, so between similar matches the one used before wins.
 */
export function rank(query: string, items: PaletteItem[], recent: string[] = [], limit = 50): PaletteItem[] {
  const recentIdx = new Map(recent.map((id, i) => [id, i]));
  if (!query.trim()) {
    const r = items.filter((i) => recentIdx.has(i.id)).sort((a, b) => recentIdx.get(a.id)! - recentIdx.get(b.id)!);
    const rest = items.filter((i) => !recentIdx.has(i.id));
    return [...r, ...rest].slice(0, limit);
  }
  return items
    .map((item, order) => {
      const s = itemScore(query, item);
      const boost = recentIdx.has(item.id) ? 60 - Math.min(50, recentIdx.get(item.id)! * 5) : 0;
      return { item, order, score: s < 0 ? -1 : s + boost };
    })
    .filter((x) => x.score >= 0)
    .sort((a, b) => b.score - a.score || a.order - b.order)
    .slice(0, limit)
    .map((x) => x.item);
}

/** Recent item ids, newest first, de-duplicated and capped. */
export function pushRecent(recent: string[], id: string, max = 12): string[] {
  return [id, ...recent.filter((r) => r !== id)].slice(0, max);
}

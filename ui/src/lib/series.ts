import { fmtDay, fmtMonth, shortModel } from "./format";
import { seriesColor, OTHER } from "./colors";
import { toolMeta, toolName } from "./tools";
import type { Granularity } from "@/bindings/Granularity";
import type { SplitSeries } from "@/bindings/SplitSeries";
import type { Series } from "@/components/charts/builders";

export function bucketLabel(day: number, g: Granularity): string {
  return g === "month" ? fmtMonth(day) : fmtDay(day);
}

export function dimLabel(dim: string, key: string, other: string, unknown: string): string {
  if (key === OTHER) return other;
  if (!key) return unknown;
  if (dim === "source") return toolName(key);
  if (dim === "model") return shortModel(key);
  return key;
}

/** Split series → chart series, stacked in a stable order (tools by slot, others by size). */
export function toSeries(s: SplitSeries, other: string, unknown: string): Series[] {
  const lines = [...s.lines];
  if (s.dimension === "source") {
    lines.sort((a, b) => (a.key === OTHER ? 1 : b.key === OTHER ? -1 : toolMeta(a.key).order - toolMeta(b.key).order));
  }
  return lines.map((l) => ({
    key: l.key,
    label: dimLabel(s.dimension, l.key, other, unknown),
    color: seriesColor(s.dimension, l.key),
    values: l.values,
  }));
}

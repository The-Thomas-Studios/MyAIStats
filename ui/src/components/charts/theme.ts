import { cssColor } from "@/lib/colors";

/** Chart chrome from the current CSS theme (read at render time). */
export function chrome() {
  const v = (n: string) => cssColor(`var(--${n})`);
  return {
    text: v("text"),
    text2: v("text-2"),
    text3: v("text-3"),
    grid: v("grid"),
    axis: v("axis"),
    surface: v("surface"),
    surface2: v("surface-2"),
    line: v("line-strong"),
    accent: v("accent"),
  };
}

export const FONT = '"Inter Variable", system-ui, sans-serif';

/** Tooltip shell; values lead, labels follow, line keys mark the series. */
export function tooltipBase() {
  const c = chrome();
  return {
    backgroundColor: c.surface2,
    borderColor: c.line,
    borderWidth: 1,
    padding: [8, 10],
    textStyle: { color: c.text, fontFamily: FONT, fontSize: 12 },
    extraCssText: "border-radius:10px;box-shadow:0 12px 32px -12px rgba(0,0,0,.5);",
    confine: true,
  };
}

export interface TipRow {
  color: string;
  label: string;
  value: string;
}

const esc = (s: string) =>
  s.replace(/[&<>"']/g, (ch) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[ch] as string);

/** Tooltip HTML. Labels come from logs, so everything is escaped. */
export function tipHtml(title: string, rows: TipRow[], footer?: TipRow) {
  const c = chrome();
  const row = (r: TipRow, strong = false) =>
    `<div style="display:flex;align-items:center;gap:8px;line-height:20px">` +
    `<span style="width:10px;height:2px;border-radius:2px;background:${esc(r.color)}"></span>` +
    `<span style="font-weight:${strong ? 600 : 500};font-variant-numeric:tabular-nums">${esc(r.value)}</span>` +
    `<span style="color:${c.text2};margin-left:auto;padding-left:14px">${esc(r.label)}</span></div>`;
  return (
    `<div style="min-width:170px"><div style="color:${c.text2};margin-bottom:4px;font-size:11px">${esc(title)}</div>` +
    rows.map((r) => row(r)).join("") +
    (footer ? `<div style="border-top:1px solid ${c.line};margin-top:4px;padding-top:4px">${row(footer, true)}</div>` : "") +
    `</div>`
  );
}

export function axisLabel() {
  const c = chrome();
  return { color: c.text3, fontFamily: FONT, fontSize: 11 };
}

export function valueAxis(fmt: (n: number) => string) {
  const c = chrome();
  return {
    type: "value" as const,
    axisLabel: { ...axisLabel(), formatter: (n: number) => fmt(n) },
    splitLine: { lineStyle: { color: c.grid, width: 1 } },
    axisLine: { show: false },
    axisTick: { show: false },
  };
}

export function categoryAxis(data: string[]) {
  const c = chrome();
  return {
    type: "category" as const,
    data,
    axisLabel: { ...axisLabel(), hideOverlap: true },
    axisLine: { lineStyle: { color: c.axis } },
    axisTick: { show: false },
  };
}

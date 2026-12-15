// Turns a Wrapped summary into a list of cards made of simple layout blocks.

import type { TFunction } from "i18next";
import type { Wrapped } from "@/bindings/Wrapped";
import { fmtCompact, fmtDay, fmtDate, fmtDuration, fmtInt, fmtMoney, fmtPercent, shortModel } from "@/lib/format";
import { toolColor, toolName } from "@/lib/tools";
import { intlLocale } from "@/i18n";

export type Block =
  | { k: "kicker"; text: string }
  | { k: "hero"; value: number; fmt: (n: number) => string; size?: number }
  | { k: "title"; text: string; size?: number }
  | { k: "text"; text: string; size?: number; alpha?: number }
  | { k: "bars"; items: { label: string; value: string; share: number; color?: string }[] }
  | { k: "hours"; values: number[]; highlight: [number, number]; labels: string[] }
  | { k: "series"; values: number[]; labels: [string, string] }
  | { k: "stats"; items: { label: string; value: string }[] }
  | { k: "chips"; items: string[] }
  | { k: "gap"; h: number };

export interface Card {
  id: string;
  /** Background gradient: deep, mid, glow. */
  theme: [string, string, string];
  blocks: Block[];
}

export interface CardOptions {
  square: boolean;
  hideProjects: boolean;
}

const THEMES: Record<string, Card["theme"]> = {
  intro: ["#140f33", "#5b2bd6", "#ff5fa2"],
  tokens: ["#081a36", "#1667d9", "#2fd3c7"],
  money: ["#0b2419", "#0e8a5f", "#c8f169"],
  tool: ["#230c36", "#8f2bd6", "#ff9d5c"],
  model: ["#0d1f3b", "#3b4fe0", "#b388ff"],
  project: ["#330d1b", "#d6336c", "#ffc35c"],
  busiest: ["#261400", "#d9590b", "#ffd166"],
  hours: ["#060a24", "#24308f", "#7c5cff"],
  streak: ["#1b0a2b", "#a9168f", "#f72585"],
  session: ["#00202a", "#0a7d8c", "#5ce1e6"],
  shift: ["#18182b", "#d93a5a", "#f5a623"],
  achievements: ["#1f1700", "#a87b06", "#ffe66d"],
  outro: ["#110c29", "#5b2bd6", "#2fd3c7"],
};

/** Average novel ≈ 90k words ≈ 120k tokens; a printed page ≈ 500 tokens. */
const NOVEL_TOKENS = 120_000;
const PAGE_TOKENS = 500;

export function periodLabel(w: Wrapped): string {
  return w.month == null ? String(w.year) : fmtDay(w.fromDay, { month: "long", year: "numeric" });
}

/** Hour buckets used for the "rhythm" persona. */
const PERSONAS: { id: string; from: number; to: number }[] = [
  { id: "night", from: 0, to: 4 },
  { id: "morning", from: 5, to: 11 },
  { id: "day", from: 12, to: 17 },
  { id: "evening", from: 18, to: 23 },
];

export function persona(hours: number[]): { id: string; from: number; to: number; peak: number } {
  let best = PERSONAS[0];
  let bestSum = -1;
  for (const p of PERSONAS) {
    let s = 0;
    for (let h = p.from; h <= p.to; h++) s += hours[h] ?? 0;
    // Night and morning are shorter windows: compare by average per hour.
    const avg = s / (p.to - p.from + 1);
    if (avg > bestSum) {
      bestSum = avg;
      best = p;
    }
  }
  const peak = hours.reduce((bi, v, i, a) => (v > a[bi] ? i : bi), 0);
  return { ...best, peak };
}

function hourLabel(h: number): string {
  return new Intl.DateTimeFormat(intlLocale(), { hour: "numeric" }).format(new Date(2000, 0, 1, h));
}

/** Masks project names consistently: the n-th distinct project becomes "Project A", "B"… */
function projectNamer(w: Wrapped, hide: boolean, t: TFunction) {
  const order = w.projects.map((p) => p.id);
  return (name: string | null | undefined): string => {
    if (!name) return t("wrapped.noProject");
    if (!hide) return name;
    let i = order.indexOf(name);
    if (i < 0) {
      order.push(name);
      i = order.length - 1;
    }
    let letter = "";
    for (let n = i; ; n = Math.floor(n / 26) - 1) {
      letter = String.fromCharCode(65 + (n % 26)) + letter;
      if (n < 26) break;
    }
    return t("wrapped.projectMask", { letter });
  };
}

export function buildCards(w: Wrapped, t: TFunction, o: CardOptions): Card[] {
  const cards: Card[] = [];
  const add = (id: string, blocks: Block[]) => cards.push({ id, theme: THEMES[id], blocks });
  const period = periodLabel(w);
  const top = o.square ? 3 : 5;
  const project = projectNamer(w, o.hideProjects, t);
  const share = (s: number) => t("wrapped.share", { share: fmtPercent(s) });

  add("intro", [
    { k: "kicker", text: t("wrapped.brand") },
    { k: "gap", h: 30 },
    { k: "title", text: w.month == null ? t("wrapped.intro.titleYear", { year: period }) : t("wrapped.intro.titleMonth", { period }), size: 120 },
    { k: "gap", h: 30 },
    { k: "text", text: t("wrapped.intro.text"), alpha: 0.8 },
  ]);

  const novels = w.tokens / NOVEL_TOKENS;
  const delta = w.prevTokens > 0 ? w.tokens / w.prevTokens - 1 : null;
  add("tokens", [
    { k: "kicker", text: t("wrapped.tokens.kicker") },
    { k: "hero", value: w.tokens, fmt: (n) => fmtCompact(n) },
    { k: "text", text: novels >= 1 ? t("wrapped.tokens.novels", { count: Math.round(novels), n: fmtInt(Math.round(novels)) }) : t("wrapped.tokens.pages", { count: Math.max(1, Math.round(w.tokens / PAGE_TOKENS)), n: fmtInt(Math.max(1, Math.round(w.tokens / PAGE_TOKENS))) }) },
    ...(delta != null ? [{ k: "text", text: t("wrapped.tokens.vsPrev", { pct: (delta >= 0 ? "+" : "") + fmtPercent(delta) }), alpha: 0.75, size: 38 } as Block] : []),
    { k: "gap", h: 40 },
    {
      k: "series",
      values: w.series,
      labels: w.month == null ? [fmtDay(w.fromDay, { month: "short" }), fmtDay(w.toDay, { month: "short" })] : [fmtDay(w.fromDay), fmtDay(w.toDay)],
    },
  ]);

  add("money", [
    { k: "kicker", text: t("wrapped.money.kicker") },
    { k: "hero", value: w.costApi, fmt: (n) => fmtMoney(n, { compact: true }) },
    { k: "text", text: t("wrapped.money.text") },
    { k: "gap", h: 30 },
    {
      k: "text",
      text:
        w.paid != null && w.paid > 0
          ? t("wrapped.money.paid", { paid: fmtMoney(w.paid), x: (w.costApi / w.paid).toFixed(1) })
          : t("wrapped.money.noPaid"),
      alpha: 0.8,
      size: 40,
    },
  ]);

  const bars = (items: Wrapped["tools"], label: (id: string) => string, color?: (id: string) => string): Block => ({
    k: "bars",
    items: items.slice(0, top).map((i) => ({ label: label(i.id), value: fmtCompact(i.tokens), share: i.share, color: color?.(i.id) })),
  });

  if (w.tools.length) {
    add("tool", [
      { k: "kicker", text: t("wrapped.tool.kicker") },
      { k: "title", text: toolName(w.tools[0].id), size: 130 },
      { k: "text", text: share(w.tools[0].share) },
      { k: "gap", h: 50 },
      bars(w.tools, toolName, toolColor),
    ]);
  }
  if (w.models.length) {
    add("model", [
      { k: "kicker", text: t("wrapped.model.kicker") },
      { k: "title", text: shortModel(w.models[0].id), size: 110 },
      { k: "text", text: share(w.models[0].share) },
      { k: "gap", h: 50 },
      bars(w.models, shortModel),
    ]);
  }
  if (w.projects.length) {
    add("project", [
      { k: "kicker", text: t("wrapped.project.kicker") },
      { k: "title", text: project(w.projects[0].id), size: 110 },
      { k: "text", text: share(w.projects[0].share) },
      { k: "gap", h: 50 },
      bars(w.projects, project),
    ]);
  }
  if (w.busiestDay) {
    add("busiest", [
      { k: "kicker", text: t("wrapped.busiest.kicker") },
      { k: "title", text: fmtDay(w.busiestDay.day, { weekday: "long", day: "numeric", month: "long" }), size: 100 },
      { k: "gap", h: 20 },
      { k: "hero", value: w.busiestDay.tokens, fmt: (n) => fmtCompact(n), size: 200 },
      { k: "text", text: t("wrapped.busiest.text", { cost: fmtMoney(w.busiestDay.cost) }) },
    ]);
  }
  if (w.tokens > 0) {
    const p = persona(w.hours);
    add("hours", [
      { k: "kicker", text: t("wrapped.hours.kicker") },
      { k: "title", text: t(`wrapped.hours.persona.${p.id}`), size: 120 },
      { k: "text", text: t(`wrapped.hours.body.${p.id}`), alpha: 0.85 },
      { k: "gap", h: 40 },
      { k: "hours", values: w.hours, highlight: [p.from, p.to], labels: [0, 6, 12, 18].map(hourLabel) },
      { k: "gap", h: 10 },
      { k: "text", text: t("wrapped.hours.peak", { hour: hourLabel(p.peak) }), alpha: 0.8, size: 38 },
    ]);
  }
  if (w.longestStreak > 0) {
    add("streak", [
      { k: "kicker", text: t("wrapped.streak.kicker") },
      { k: "hero", value: w.longestStreak, fmt: (n) => fmtInt(n), size: 300 },
      { k: "title", text: t("wrapped.streak.unit", { count: w.longestStreak }), size: 70 },
      { k: "gap", h: 20 },
      ...(w.streakFrom != null && w.streakTo != null && w.longestStreak > 1
        ? [{ k: "text", text: `${fmtDay(w.streakFrom)} – ${fmtDay(w.streakTo)}`, alpha: 0.8 } as Block]
        : []),
      { k: "text", text: t("wrapped.streak.active", { count: w.activeDays, n: fmtInt(w.activeDays) }), alpha: 0.8 },
    ]);
  }
  if (w.biggestSession) {
    const s = w.biggestSession;
    add("session", [
      { k: "kicker", text: t("wrapped.session.kicker") },
      { k: "hero", value: s.tokens, fmt: (n) => fmtCompact(n), size: 220 },
      { k: "text", text: t("wrapped.session.tokens") },
      { k: "gap", h: 30 },
      {
        k: "stats",
        items: [
          { label: t("wrapped.session.duration"), value: fmtDuration(s.durationMs) },
          { label: t("wrapped.session.cost"), value: fmtMoney(s.cost) },
          { label: t("wrapped.session.tool"), value: toolName(s.source) },
          { label: t("wrapped.session.model"), value: s.model ? shortModel(s.model) : "—" },
        ],
      },
      { k: "text", text: `${project(s.projectName)} · ${fmtDate(s.startTs)}`, alpha: 0.75, size: 36 },
    ]);
  }
  if (w.shift) {
    add("shift", [
      { k: "kicker", text: t("wrapped.shift.kicker") },
      { k: "title", text: shortModel(w.shift.from), size: 90 },
      { k: "text", text: "↓", size: 80, alpha: 0.7 },
      { k: "title", text: shortModel(w.shift.to), size: 90 },
      { k: "gap", h: 30 },
      {
        k: "text",
        text: t("wrapped.shift.text", { model: shortModel(w.shift.to), before: fmtPercent(w.shift.toShareBefore), after: fmtPercent(w.shift.toShareAfter) }),
        alpha: 0.85,
      },
    ]);
  } else if (w.models.length) {
    add("shift", [
      { k: "kicker", text: t("wrapped.shift.loyalKicker") },
      { k: "title", text: shortModel(w.models[0].id), size: 110 },
      { k: "gap", h: 20 },
      { k: "text", text: t("wrapped.shift.loyalText"), alpha: 0.85 },
    ]);
  }
  if (w.achievements.length) {
    const names = w.achievements.map((a) => t(`achievements.items.${a.id}.title`));
    const max = o.square ? 4 : 8;
    add("achievements", [
      { k: "kicker", text: t("wrapped.ach.kicker") },
      { k: "hero", value: w.achievements.length, fmt: (n) => fmtInt(n), size: 260 },
      { k: "title", text: t("wrapped.ach.unit", { count: w.achievements.length }), size: 64 },
      { k: "gap", h: 40 },
      { k: "chips", items: names.length > max ? [...names.slice(0, max - 1), t("wrapped.ach.more", { count: names.length - max + 1 })] : names },
    ]);
  }
  add("outro", [
    { k: "kicker", text: t("wrapped.outro.kicker") },
    { k: "title", text: period, size: 130 },
    { k: "gap", h: 40 },
    {
      k: "stats",
      items: [
        { label: t("wrapped.outro.tokens"), value: fmtCompact(w.tokens) },
        { label: t("wrapped.outro.cost"), value: fmtMoney(w.costApi, { compact: true }) },
        { label: t("wrapped.outro.sessions"), value: fmtInt(w.sessions) },
        { label: t("wrapped.outro.days"), value: fmtInt(w.activeDays) },
      ],
    },
    { k: "gap", h: 30 },
    { k: "text", text: t("wrapped.outro.footer"), alpha: 0.7, size: 34 },
  ]);
  return cards;
}

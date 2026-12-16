// Number, money and date formatting for the current language and display currency.

import i18n, { intlLocale } from "@/i18n";
import { dayToDate } from "./days";

let currency = "USD";
let rate = 1;

export function setCurrency(code: string, perUsd: number) {
  currency = code || "USD";
  rate = perUsd > 0 ? perUsd : 1;
}

const locale = () => intlLocale();

export function fmtInt(n: number): string {
  return new Intl.NumberFormat(locale(), { maximumFractionDigits: 0 }).format(n);
}

/** 1,284 / 12.9K / 4.2M / 1.3B */
export function fmtCompact(n: number, digits = 1): string {
  if (Math.abs(n) < 10_000) return fmtInt(n);
  return new Intl.NumberFormat(locale(), { notation: "compact", maximumFractionDigits: digits }).format(n);
}

export function fmtTokens(n: number): string {
  return fmtCompact(n);
}

/** Cost stored in USD, shown in the display currency. */
export function fmtMoney(usd: number, opts: { compact?: boolean } = {}): string {
  const v = usd * rate;
  const abs = Math.abs(v);
  const digits = abs >= 100 ? 0 : abs >= 1 ? 2 : abs >= 0.01 ? 2 : abs === 0 ? 0 : 4;
  try {
    return new Intl.NumberFormat(locale(), {
      style: "currency",
      currency,
      notation: opts.compact && abs >= 10_000 ? "compact" : "standard",
      maximumFractionDigits: opts.compact && abs >= 10_000 ? 1 : digits,
      minimumFractionDigits: opts.compact && abs >= 10_000 ? 0 : Math.min(digits, 2),
    }).format(v);
  } catch {
    return `${v.toFixed(2)} ${currency}`;
  }
}

export function fmtPercent(f: number, digits = 0): string {
  return new Intl.NumberFormat(locale(), { style: "percent", maximumFractionDigits: digits }).format(f);
}

export function fmtDay(day: number, opts: Intl.DateTimeFormatOptions = { day: "numeric", month: "short" }): string {
  return new Intl.DateTimeFormat(locale(), { ...opts, timeZone: "UTC" }).format(dayToDate(day));
}

export function fmtDayLong(day: number): string {
  return fmtDay(day, { day: "numeric", month: "long", year: "numeric" });
}

export function fmtMonth(day: number): string {
  return fmtDay(day, { month: "short", year: "numeric" });
}

/** Timestamp in the viewer's local time. */
export function fmtTs(ms: number, withDate = true): string {
  return new Intl.DateTimeFormat(locale(), {
    ...(withDate ? { day: "numeric", month: "short" } : {}),
    hour: "2-digit",
    minute: "2-digit",
  }).format(new Date(ms));
}

/** "14:00" today, "Fri 14:00" within the next six days, else the date and time. */
export function fmtWhen(ms: number, now = Date.now()): string {
  const d = new Date(ms);
  const n = new Date(now);
  const midnight = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const days = Math.round((midnight(d) - midnight(n)) / 86_400_000);
  if (days === 0) return fmtTs(ms, false);
  if (days > 0 && days < 7) return new Intl.DateTimeFormat(locale(), { weekday: "short", hour: "2-digit", minute: "2-digit" }).format(d);
  return fmtTs(ms);
}

/** Date of a timestamp in the viewer's local time, e.g. "14 December 2026". */
export function fmtDate(ms: number): string {
  return new Intl.DateTimeFormat(locale(), { day: "numeric", month: "long", year: "numeric" }).format(new Date(ms));
}

export function fmtDuration(ms: number): string {
  const t = i18n.t.bind(i18n);
  const min = Math.round(ms / 60_000);
  if (min < 1) return t("units.lessThanMinute");
  if (min < 60) return t("units.minutes", { count: min });
  const h = Math.floor(min / 60);
  const m = min % 60;
  if (h < 48) return m ? t("units.hoursMinutes", { h, m }) : t("units.hours", { count: h });
  return t("units.days", { count: Math.round(h / 24) });
}

export function fmtRelative(ms: number, now = Date.now()): string {
  const rtf = new Intl.RelativeTimeFormat(locale(), { numeric: "auto" });
  const diff = ms - now;
  const abs = Math.abs(diff);
  if (abs < 60_000) return rtf.format(Math.round(diff / 1000), "second");
  if (abs < 3_600_000) return rtf.format(Math.round(diff / 60_000), "minute");
  if (abs < 86_400_000) return rtf.format(Math.round(diff / 3_600_000), "hour");
  return rtf.format(Math.round(diff / 86_400_000), "day");
}

export function shortModel(m: string): string {
  return m.replace(/^(anthropic|openai|google|vertex_ai|bedrock|openrouter)\//, "").replace(/-\d{8}$/, "");
}

/** Weekday name for a Monday-based index (0 = Monday). */
export function weekdayName(i: number, lang: string): string {
  // 2024-01-01 was a Monday.
  return new Intl.DateTimeFormat(lang, { weekday: "long", timeZone: "UTC" }).format(new Date(Date.UTC(2024, 0, 1 + i)));
}

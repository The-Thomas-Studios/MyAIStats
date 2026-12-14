// Local day numbers (days since 1970-01-01 in the user's time zone), as the backend uses.

const DAY_MS = 86_400_000;

export const dayToDate = (day: number) => new Date(day * DAY_MS);
export const dateToDay = (d: Date) => Math.floor(Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate()) / DAY_MS);

export function isoToDay(iso: string): number | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(iso);
  if (!m) return null;
  return Math.floor(Date.UTC(+m[1], +m[2] - 1, +m[3]) / DAY_MS);
}

export const dayToIso = (day: number) => dayToDate(day).toISOString().slice(0, 10);

/** Monday-based weekday 0..6 (1970-01-01 was a Thursday). */
export const weekday = (day: number) => (((day + 3) % 7) + 7) % 7;

export function monthStart(day: number): number {
  const d = dayToDate(day);
  return dateToDay(new Date(Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), 1)));
}

export function yearStart(day: number): number {
  return dateToDay(new Date(Date.UTC(dayToDate(day).getUTCFullYear(), 0, 1)));
}

export type Preset = "today" | "7d" | "30d" | "90d" | "month" | "year" | "all" | "custom";

export const PRESETS: Preset[] = ["today", "7d", "30d", "90d", "month", "year", "all"];

export function presetRange(p: Preset, today: number): { from?: number; to?: number } {
  switch (p) {
    case "today":
      return { from: today, to: today };
    case "7d":
      return { from: today - 6, to: today };
    case "30d":
      return { from: today - 29, to: today };
    case "90d":
      return { from: today - 89, to: today };
    case "month":
      return { from: monthStart(today), to: today };
    case "year":
      return { from: yearStart(today), to: today };
    default:
      return {};
  }
}

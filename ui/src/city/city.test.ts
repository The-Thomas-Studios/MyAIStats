import { describe, expect, it } from "vitest";
import type { CityData } from "@/bindings/CityData";
import { dateToDay } from "@/lib/days";
import { cityLayout, FOOT, weekendColumns } from "./layout";
import { lower, PROFILES, qualityFor, type DeviceInfo } from "./quality";

const day = (y: number, m: number, d: number) => dateToDay(new Date(Date.UTC(y, m - 1, d)));

/** A year with usage on every third day up to `until`. */
function year(y: number, weekStartsMonday: boolean, until: number): CityData {
  const firstDay = day(y, 1, 1);
  const lastDay = day(y, 12, 31);
  // Grid start: the week start on or before 1 January (1970-01-01 was a Thursday).
  const dow = (((firstDay + 3) % 7) + 7) % 7; // Monday = 0
  const gridStart = firstDay - (weekStartsMonday ? dow : (dow + 1) % 7);
  const days = [];
  for (let d = firstDay; d <= Math.min(lastDay, until); d += 3)
    days.push({ day: d, week: Math.floor((d - gridStart) / 7), dow: (d - gridStart) % 7, tokens: d, cost: 1, tool: "codex" });
  return {
    year: y,
    firstDay,
    lastDay,
    gridStart,
    weeks: 53,
    weekStartsMonday,
    maxTokens: lastDay,
    maxCost: 1,
    totalTokens: 0,
    totalCost: 0,
    tools: [],
    years: [y],
    days,
  };
}

describe("city layout", () => {
  for (const monday of [true, false]) {
    const data = year(2026, monday, day(2026, 10, 15));
    const today = day(2026, 11, 1);
    const l = cityLayout(data, today);

    it(`gives every day of the year one lot (${monday ? "Monday" : "Sunday"} start)`, () => {
      expect(l.lots).toHaveLength(365);
      expect(new Set(l.lots.map((x) => x.day)).size).toBe(365);
      expect(l.districts).toHaveLength(12);
    });

    it("places buildings in the order of data.days, on their own lots", () => {
      expect(l.buildings).toHaveLength(data.days.length);
      data.days.forEach((d, i) => {
        const lot = l.lots.find((x) => x.day === d.day)!;
        expect(lot.kind).toBe("building");
        expect(lot.index).toBe(i);
        expect(l.buildings[i]).toEqual({ x: lot.x, z: lot.z });
      });
    });

    it("makes past days without use parks and future days empty lots", () => {
      for (const lot of l.lots) {
        if (lot.index >= 0) continue;
        expect(lot.kind).toBe(lot.day <= today ? "park" : "empty");
      }
      expect(l.lots.some((x) => x.kind === "park")).toBe(true);
      expect(l.lots.some((x) => x.kind === "empty")).toBe(true);
    });

    it("keeps lots apart and inside their month's district", () => {
      const seen = new Set<string>();
      for (const lot of l.lots) {
        const key = `${lot.x.toFixed(3)},${lot.z.toFixed(3)}`;
        expect(seen.has(key)).toBe(false);
        seen.add(key);
        const d = l.districts[lot.month];
        expect(lot.x - FOOT / 2).toBeGreaterThanOrEqual(d.x0);
        expect(lot.x + FOOT / 2).toBeLessThanOrEqual(d.x1);
        expect(lot.z - FOOT / 2).toBeGreaterThanOrEqual(d.z0);
        expect(lot.z + FOOT / 2).toBeLessThanOrEqual(d.z1);
        expect(lot.month).toBe(new Date(lot.day * 86_400_000).getUTCMonth());
      }
    });

    it("puts the weekdays of the 1st in the right column", () => {
      // 1 January 2026 is a Thursday: column 3 from Monday, 4 from Sunday.
      const jan = l.lots.filter((x) => x.month === 0);
      const xs = [...new Set(jan.map((x) => x.x))].sort((a, b) => a - b);
      expect(xs).toHaveLength(7);
      expect(xs.indexOf(jan[0].x)).toBe(monday ? 3 : 4);
    });
  }

  it("separates the weekend columns", () => {
    expect(weekendColumns(true)).toEqual(new Set([5, 6]));
    expect(weekendColumns(false)).toEqual(new Set([0, 6]));
  });

  it("does not overlap districts", () => {
    const l = cityLayout(year(2024, true, 0), 0);
    expect(l.lots).toHaveLength(366);
    for (const a of l.districts)
      for (const b of l.districts) {
        if (a === b) continue;
        const apart = a.x1 <= b.x0 || b.x1 <= a.x0 || a.z1 <= b.z0 || b.z1 <= a.z0;
        expect(apart).toBe(true);
      }
  });
});

describe("city quality", () => {
  const base: DeviceInfo = { renderer: "NVIDIA GeForce RTX 4070", cores: 16, memory: 8, coarse: false };

  it("follows what the device reports", () => {
    expect(qualityFor(base)).toBe("high");
    expect(qualityFor({ ...base, renderer: "ANGLE (Intel, Intel(R) UHD Graphics 620)" })).toBe("medium");
    expect(qualityFor({ ...base, renderer: "Apple M2" })).toBe("high");
    expect(qualityFor({ ...base, coarse: true })).toBe("medium");
    expect(qualityFor({ ...base, cores: 4 })).toBe("medium");
    expect(qualityFor({ ...base, renderer: "Google SwiftShader" })).toBe("low");
    expect(qualityFor({ ...base, renderer: "llvmpipe (LLVM 15.0.7, 256 bits)" })).toBe("low");
    expect(qualityFor({ ...base, renderer: null })).toBe("low");
    expect(qualityFor({ ...base, memory: 2 })).toBe("low");
  });

  it("steps down and gets lighter", () => {
    expect(lower("high")).toBe("medium");
    expect(lower("medium")).toBe("low");
    expect(lower("low")).toBe("low");
    expect(PROFILES.low.cars).toBeLessThan(PROFILES.medium.cars);
    expect(PROFILES.medium.cars).toBeLessThan(PROFILES.high.cars);
    expect(PROFILES.low.dpr[1]).toBeLessThanOrEqual(PROFILES.medium.dpr[1]);
  });
});

import { describe, expect, it } from "vitest";
import { toCsv } from "./csv";
import { dayToIso, isoToDay, monthStart, presetRange, weekday } from "./days";
import { fmtCompact, fmtDuration, fmtMoney, setCurrency, shortModel } from "./format";
import { toolMeta } from "./tools";
import { seedColors, seriesColor } from "./colors";

describe("days", () => {
  it("round-trips ISO dates", () => {
    const d = isoToDay("2026-12-14")!;
    expect(dayToIso(d)).toBe("2026-12-14");
    expect(weekday(d)).toBe(0); // Monday
    expect(dayToIso(monthStart(d))).toBe("2026-12-01");
    expect(isoToDay("nope")).toBeNull();
  });
  it("computes presets", () => {
    const t = isoToDay("2026-12-14")!;
    expect(presetRange("7d", t)).toEqual({ from: t - 6, to: t });
    expect(presetRange("all", t)).toEqual({});
    expect(dayToIso(presetRange("year", t).from!)).toBe("2026-01-01");
  });
});

describe("format", () => {
  it("formats numbers and money", () => {
    expect(fmtCompact(1234)).toBe("1,234");
    expect(fmtCompact(12_900)).toBe("12.9K");
    setCurrency("USD", 1);
    expect(fmtMoney(1.5)).toBe("$1.50");
    setCurrency("EUR", 2);
    expect(fmtMoney(10)).toContain("20");
    setCurrency("USD", 1);
    expect(fmtDuration(90 * 60_000)).toBe("1 h 30 min");
  });
  it("uses each language's big-number format", async () => {
    const { default: i18n } = await import("@/i18n");
    const nbsp = (s: string) => s.replace(/[\u00a0\u202f]/g, " ");
    await i18n.changeLanguage("de");
    expect(nbsp(fmtCompact(1_200_000))).toBe("1,2 Mio.");
    await i18n.changeLanguage("es");
    expect(nbsp(fmtCompact(1_200_000))).toBe("1,2 M");
    await i18n.changeLanguage("ru");
    expect(nbsp(fmtCompact(1_200_000))).toBe("1,2 млн");
    await i18n.changeLanguage("en");
    expect(fmtCompact(1_200_000)).toBe("1.2M");
  });
  it("shortens model ids", () => {
    expect(shortModel("anthropic/claude-sonnet-4-5-20250929")).toBe("claude-sonnet-4-5");
  });
});

describe("csv", () => {
  it("quotes and neutralises formulas", () => {
    expect(toCsv(["a", "b"], [["x,y", "=1+1"], [1, 'q"']])).toBe('a,b\r\n"x,y",\'=1+1\r\n1,"q"""\r\n');
  });
});

describe("colours", () => {
  it("follow the entity, not the rank", () => {
    seedColors("model", ["m1", "m2", "m3"]);
    expect(seriesColor("model", "m2")).toBe("var(--s2)");
    expect(seriesColor("model", "zzz")).toBe("var(--s-other)");
    expect(seriesColor("source", "claude_code")).toBe(toolMeta("claude_code").color);
    expect(toolMeta("custom:windsurf").name).toBe("windsurf");
  });
});

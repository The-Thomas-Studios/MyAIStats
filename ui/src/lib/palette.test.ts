import { describe, expect, it } from "vitest";
import { fuzzyScore, pushRecent, rank, type PaletteItem } from "./palette";

const item = (id: string, label: string, extra: Partial<PaletteItem> = {}): PaletteItem => ({
  id,
  kind: "screen",
  label,
  run: () => {},
  ...extra,
});

describe("fuzzyScore", () => {
  it("orders exact > prefix > word start > substring > scattered", () => {
    const exact = fuzzyScore("tokens", "Tokens");
    const prefix = fuzzyScore("tok", "Tokens");
    const word = fuzzyScore("par", "tiny-parse");
    const sub = fuzzyScore("ars", "tiny-parse");
    const scattered = fuzzyScore("tps", "tiny-parse");
    expect(exact).toBeGreaterThan(prefix);
    expect(prefix).toBeGreaterThan(word);
    expect(word).toBeGreaterThan(sub);
    expect(sub).toBeGreaterThan(scattered);
    expect(scattered).toBeGreaterThan(0);
  });

  it("rejects characters out of order and ignores case and accents", () => {
    expect(fuzzyScore("zyx", "xyz")).toBe(-1);
    expect(fuzzyScore("CONFIG", "configuración")).toBeGreaterThan(0);
    expect(fuzzyScore("configuracion", "Configuración")).toBe(1000);
    expect(fuzzyScore("übersicht", "Ubersicht")).toBe(1000);
  });

  it("prefers word starts among scattered matches", () => {
    expect(fuzzyScore("bs", "billing-service")).toBeGreaterThan(fuzzyScore("bs", "bluesky"));
  });
});

describe("rank", () => {
  const items = [
    item("screen:/", "Обзор", { en: "Overview" }),
    item("screen:/tokens", "Токены", { en: "Tokens" }),
    item("project:atlas-api", "atlas-api", { kind: "project", keywords: ["/home/demo/work/atlas-api"] }),
    item("project:atlas-web", "atlas-web", { kind: "project" }),
    item("session:1", "Claude Code · atlas-web", { kind: "session" }),
    item("action:theme-neon", "Тема: Неон", { en: "Theme: Neon", kind: "action" }),
  ];

  it("finds items by their English name in another UI language", () => {
    expect(rank("overview", items)[0].id).toBe("screen:/");
    expect(rank("neon", items)[0].id).toBe("action:theme-neon");
  });

  it("drops items that do not match and finds sessions by part of the project name", () => {
    const r = rank("atl web", items).map((i) => i.id);
    expect(r).toContain("project:atlas-web");
    expect(r).toContain("session:1");
    expect(r).not.toContain("screen:/tokens");
    expect(rank("web", items)[0].id).toBe("project:atlas-web");
  });

  it("matches keywords such as paths", () => {
    expect(rank("demo/work", items).map((i) => i.id)).toEqual(["project:atlas-api"]);
  });

  it("puts recent items first for an empty query and boosts them for a query", () => {
    const recent = ["project:atlas-web", "screen:/tokens"];
    expect(rank("", items, recent).slice(0, 3).map((i) => i.id)).toEqual(["project:atlas-web", "screen:/tokens", "screen:/"]);
    // Both "atlas-*" projects match equally; the recent one wins.
    expect(rank("atlas", items, ["project:atlas-web"])[0].id).toBe("project:atlas-web");
    expect(rank("atlas", items, [])[0].id).toBe("project:atlas-api");
  });

  it("keeps a capped, de-duplicated recent list", () => {
    let r: string[] = [];
    for (const id of ["a", "b", "a", "c"]) r = pushRecent(r, id, 2);
    expect(r).toEqual(["c", "a"]);
  });
});

// Every theme passes WCAG AA for its text/background pairs and keeps the eight chart series apart
// for colour-blind users (simulated protanopia, deuteranopia and tritanopia).
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { contrast, deltaE, fitAccent, inkFor, seenAs, type Vision } from "./contrast";
import { THEME_MODE } from "@/hooks/theme";

const css = readFileSync(resolve(__dirname, "../index.css"), "utf8");

function themes(): Record<string, Record<string, string>> {
  const out: Record<string, Record<string, string>> = {};
  for (const m of css.matchAll(/\[data-theme="(\w+)"\]\s*\{([^}]*)\}/g)) {
    const vars: Record<string, string> = {};
    for (const v of m[2].matchAll(/--([\w-]+):\s*(#[0-9a-fA-F]{6})\s*;/g)) vars[v[1]] = v[2];
    out[m[1]] = vars;
  }
  return out;
}

const ALL = themes();
const NAMES = Object.keys(THEME_MODE);
const TEXT = ["text", "text-2", "text-3", "accent", "good", "warn", "serious", "bad"];
const BACKGROUNDS = ["bg", "bg-elev", "surface", "surface-2"];
const SERIES = ["s1", "s2", "s3", "s4", "s5", "s6", "s7", "s8"];

describe("themes", () => {
  it("defines every theme the settings offer, at least three beyond dark and light", () => {
    expect(Object.keys(ALL).sort()).toEqual([...NAMES].sort());
    expect(NAMES.length).toBeGreaterThanOrEqual(5);
  });

  for (const name of NAMES) {
    const t = ALL[name] ?? {};
    describe(name, () => {
      it("has every token", () => {
        for (const k of [...TEXT, ...BACKGROUNDS, "surface-3", "accent-ink", "accent-strong", ...SERIES]) {
          expect(t[k], `${name} --${k}`).toMatch(/^#[0-9a-f]{6}$/i);
        }
      });

      it("passes AA (4.5:1) for every text colour on every background", () => {
        const fails: string[] = [];
        for (const fg of TEXT)
          for (const bg of BACKGROUNDS) {
            const c = contrast(t[fg], t[bg]);
            if (c < 4.5) fails.push(`--${fg} on --${bg}: ${c.toFixed(2)}`);
          }
        for (const fg of ["text", "text-2"]) {
          const c = contrast(t[fg], t["surface-3"]);
          if (c < 4.5) fails.push(`--${fg} on --surface-3: ${c.toFixed(2)}`);
        }
        for (const bg of ["accent", "accent-strong"]) {
          const c = contrast(t["accent-ink"], t[bg]);
          if (c < 4.5) fails.push(`--accent-ink on --${bg}: ${c.toFixed(2)}`);
        }
        expect(fails).toEqual([]);
      });

      it("keeps chart marks at 3:1 against the surface", () => {
        for (const s of SERIES) expect(contrast(t[s], t.surface), `${name} --${s}`).toBeGreaterThanOrEqual(3);
      });

      it("keeps neighbouring series apart for colour-blind vision", () => {
        const visions: [Vision, number][] = [
          ["normal", 15],
          ["protan", 8],
          ["deutan", 8],
          ["tritan", 5],
        ];
        const fails: string[] = [];
        for (const [v, min] of visions)
          for (let i = 0; i + 1 < SERIES.length; i++) {
            const d = deltaE(seenAs(t[SERIES[i]], v), seenAs(t[SERIES[i + 1]], v));
            if (d < min) fails.push(`${v}: --${SERIES[i]}/--${SERIES[i + 1]} ΔE ${d.toFixed(1)}`);
          }
        expect(fails).toEqual([]);
      });
    });
  }
});

describe("custom accent", () => {
  const picks = ["#ffff00", "#00ff00", "#ff0000", "#0000ff", "#777777", "#ffffff", "#000000", "#ff8800", "#14b8a6"];
  it("is moved until it reads at AA on every theme, with a readable ink", () => {
    for (const name of NAMES) {
      const t = ALL[name];
      const bgs = BACKGROUNDS.map((b) => t[b]);
      for (const p of picks) {
        const a = fitAccent(p, bgs);
        for (const b of bgs) expect(contrast(a, b), `${name} ${p} → ${a} on ${b}`).toBeGreaterThanOrEqual(4.5);
        expect(contrast(inkFor(a), a), `ink on ${a}`).toBeGreaterThanOrEqual(4.5);
      }
    }
  });

  it("is kept as it is when it already passes", () => {
    expect(fitAccent("#7650d4", ["#ffffff", "#f8f4f1"])).toBe("#7650d4");
  });
});

import { describe, expect, it } from "vitest";
import { readdirSync, readFileSync, statSync } from "node:fs";
import path from "node:path";
import de from "./locales/de.json";
import en from "./locales/en.json";
import es from "./locales/es.json";
import ru from "./locales/ru.json";

const LOCALES: Record<string, unknown> = { en, ru, de, es };
const PLURAL = /_(zero|one|two|few|many|other)$/;
// Plural suffixes each language needs (i18next / CLDR).
const PLURAL_FORMS: Record<string, string[]> = { en: ["one", "other"], de: ["one", "other"], es: ["one", "other"], ru: ["one", "few", "many", "other"] };

function entries(obj: unknown, prefix = ""): [string, unknown][] {
  if (Array.isArray(obj) || typeof obj !== "object" || obj === null) return [[prefix, obj]];
  return Object.entries(obj).flatMap(([k, v]) => entries(v, prefix ? `${prefix}.${k}` : k));
}
const keys = (obj: unknown) => entries(obj).map(([k]) => k);
const norm = (ks: string[]) => new Set(ks.map((k) => k.replace(PLURAL, "")));

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((f: string) => {
    const p = path.join(dir, f);
    if (statSync(p).isDirectory()) return f === "bindings" ? [] : sources(p);
    return /\.tsx?$/.test(f) && !f.endsWith(".test.ts") ? [p] : [];
  });
}

describe("locales", () => {
  it("every locale has every key that another locale has", () => {
    const all = Object.fromEntries(Object.entries(LOCALES).map(([l, d]) => [l, norm(keys(d))]));
    const union = new Set(Object.values(all).flatMap((s) => [...s]));
    for (const [lang, set] of Object.entries(all)) {
      expect([...union].filter((k) => !set.has(k)).map((k) => `${lang}: ${k}`)).toEqual([]);
    }
  });

  it("no value is empty", () => {
    for (const [lang, d] of Object.entries(LOCALES)) {
      const empty = entries(d).filter(([, v]) => v === "" || v === null || (Array.isArray(v) && (v.length === 0 || v.some((x) => !String(x).trim()))));
      expect(empty.map(([k]) => `${lang}: ${k}`)).toEqual([]);
    }
  });

  it("plural keys have every form the language needs", () => {
    for (const [lang, d] of Object.entries(LOCALES)) {
      const ks = new Set(keys(d));
      const bases = new Set([...ks].filter((k) => PLURAL.test(k)).map((k) => k.replace(PLURAL, "")));
      const missing = [...bases].flatMap((b) => PLURAL_FORMS[lang].filter((f) => !ks.has(`${b}_${f}`)).map((f) => `${lang}: ${b}_${f}`));
      expect(missing).toEqual([]);
    }
  });

  it("every literal key used in the code exists", () => {
    const known = norm(keys(en));
    const prefixes = new Set([...known].flatMap((k) => k.split(".").map((_, i, p) => p.slice(0, i + 1).join("."))));
    const missing: string[] = [];
    for (const file of sources(path.dirname(new URL(import.meta.url).pathname))) {
      const text = readFileSync(file, "utf8");
      for (const m of text.matchAll(/\bt\(\s*["'`]([^"'`]+)["'`]/g)) {
        const k = m[1];
        if (k.includes("${")) {
          // Dynamic tail: the static prefix must exist.
          const head = k.slice(0, k.indexOf("${")).replace(/\.$/, "");
          if (head && !prefixes.has(head)) missing.push(`${file}: ${k}`);
        } else if (!known.has(k)) missing.push(`${file}: ${k}`);
      }
      for (const m of text.matchAll(/label: "([a-z]+\.[a-zA-Z.]+)"/g)) if (!known.has(m[1])) missing.push(`${file}: ${m[1]}`);
    }
    expect(missing).toEqual([]);
  });
});

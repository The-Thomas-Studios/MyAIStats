import { describe, expect, it } from "vitest";
import { readdirSync, readFileSync, statSync } from "node:fs";
import path from "node:path";
import en from "./locales/en.json";
import ru from "./locales/ru.json";

const PLURAL = /_(zero|one|two|few|many|other)$/;

function keys(obj: unknown, prefix = ""): string[] {
  if (Array.isArray(obj) || typeof obj !== "object" || obj === null) return [prefix];
  return Object.entries(obj).flatMap(([k, v]) => keys(v, prefix ? `${prefix}.${k}` : k));
}
const norm = (ks: string[]) => new Set(ks.map((k) => k.replace(PLURAL, "")));

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((f: string) => {
    const p = path.join(dir, f);
    if (statSync(p).isDirectory()) return f === "bindings" ? [] : sources(p);
    return /\.tsx?$/.test(f) && !f.endsWith(".test.ts") ? [p] : [];
  });
}

describe("locales", () => {
  it("en and ru have the same keys", () => {
    const a = norm(keys(en));
    const b = norm(keys(ru));
    expect([...a].filter((k) => !b.has(k))).toEqual([]);
    expect([...b].filter((k) => !a.has(k))).toEqual([]);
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

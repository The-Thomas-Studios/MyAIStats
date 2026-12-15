import { useEffect, useState } from "react";
import { fitAccent, inkFor, parseHex } from "@/lib/contrast";

/** Theme setting values; `system` follows the OS between dark and light. */
export const THEMES = ["system", "dark", "light", "neon", "terminal", "pastel"] as const;
export type ThemeName = (typeof THEMES)[number];

/** Light or dark base of each concrete theme (charts and the `dark:` variant use it). */
export const THEME_MODE: Record<Exclude<ThemeName, "system">, "dark" | "light"> = {
  dark: "dark",
  light: "light",
  neon: "dark",
  terminal: "dark",
  pastel: "light",
};

/** Changes whenever the effective theme or accent changes, so charts can re-read colours. */
export function useThemeKey(): string {
  const read = () => `${document.documentElement.dataset.theme ?? "dark"}|${document.documentElement.style.getPropertyValue("--accent")}`;
  const [key, setKey] = useState(read);
  useEffect(() => {
    const mo = new MutationObserver(() => setKey(read()));
    mo.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "style"] });
    return () => mo.disconnect();
  }, []);
  return key;
}

export function effectiveTheme(setting: string): Exclude<ThemeName, "system"> {
  if (setting in THEME_MODE) return setting as Exclude<ThemeName, "system">;
  return window.matchMedia?.("(prefers-color-scheme: light)").matches ? "light" : "dark";
}

/** Apply a theme and an optional custom accent (fitted to AA contrast on the theme's surfaces). */
export function applyTheme(setting: string, accent = "") {
  const root = document.documentElement;
  const t = effectiveTheme(setting);
  root.dataset.theme = t;
  root.dataset.mode = THEME_MODE[t];
  const props = ["--accent", "--accent-strong", "--accent-ink", "--glow-1"];
  props.forEach((p) => root.style.removeProperty(p));
  if (!parseHex(accent)) return;
  const css = getComputedStyle(root);
  const bgs = ["--bg", "--bg-elev", "--surface", "--surface-2"].map((v) => css.getPropertyValue(v).trim()).filter((v) => parseHex(v));
  const a = fitAccent(accent, bgs);
  root.style.setProperty("--accent", a);
  root.style.setProperty("--accent-strong", a);
  root.style.setProperty("--accent-ink", inkFor(a));
  root.style.setProperty("--glow-1", `color-mix(in oklab, ${a} 18%, transparent)`);
}

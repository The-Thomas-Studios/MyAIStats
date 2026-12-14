import { useEffect, useState } from "react";

/** Changes whenever the effective theme changes, so charts can re-read colours. */
export function useThemeKey(): string {
  const [key, setKey] = useState(() => document.documentElement.dataset.theme ?? "dark");
  useEffect(() => {
    const mo = new MutationObserver(() => setKey(document.documentElement.dataset.theme ?? "dark"));
    mo.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    return () => mo.disconnect();
  }, []);
  return key;
}

export function applyTheme(setting: string) {
  const sys = window.matchMedia?.("(prefers-color-scheme: light)").matches ? "light" : "dark";
  const t = setting === "light" || setting === "dark" ? setting : sys;
  document.documentElement.dataset.theme = t;
}

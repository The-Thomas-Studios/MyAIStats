import { Check } from "lucide-react";
import { useTranslation } from "react-i18next";
import { THEMES, effectiveTheme } from "@/hooks/theme";
import { cn } from "@/lib/cn";
import { parseHex } from "@/lib/contrast";

/** One preview tile per theme, drawn with the theme's own tokens (`data-theme` scopes them). */
export function ThemePicker({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  const { t } = useTranslation();
  return (
    <div role="radiogroup" aria-label={t("settings.theme")} className="grid grid-cols-3 gap-2" data-testid="theme-picker">
      {THEMES.map((name) => {
        const preview = name === "system" ? effectiveTheme("system") : name;
        const active = value === name;
        return (
          <button
            key={name}
            role="radio"
            aria-checked={active}
            data-testid={`theme-${name}`}
            onClick={() => onChange(name)}
            className={cn(
              "group relative overflow-hidden rounded-xl border text-left transition-all",
              active ? "border-accent ring-2 ring-accent/30" : "border-line-strong hover:border-fg-3",
            )}
          >
            <div data-theme={preview} className="bg-bg p-2" style={name === "terminal" ? { fontFamily: "var(--font-mono)" } : undefined}>
              <div className="rounded-md border border-line bg-surface p-1.5">
                <div className="mb-1 h-1.5 w-10 rounded-full bg-fg-2/70" />
                <div className="flex h-5 items-end gap-0.5">
                  {[60, 90, 45, 75, 100, 55].map((h, i) => (
                    <span key={i} className="w-1.5 rounded-t-sm" style={{ height: `${h}%`, background: `var(--s${i + 1})` }} />
                  ))}
                  <span className="ml-auto h-2 w-2 rounded-full bg-accent" />
                </div>
              </div>
            </div>
            <div className="flex items-center justify-between border-t border-line bg-surface-2 px-2 py-1 text-[11px] text-fg-2">
              <span>{name === "system" ? t("settings.system") : t(`settings.themes.${name}`)}</span>
              {active && <Check size={12} className="text-accent" />}
            </div>
          </button>
        );
      })}
    </div>
  );
}

/** Custom accent colour; empty = the theme's own. The applied colour is fitted to AA contrast. */
export function AccentPicker({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  const { t } = useTranslation();
  const current = parseHex(value) ? value : getComputedStyle(document.documentElement).getPropertyValue("--accent").trim() || "#8f7bff";
  return (
    <div className="flex items-center gap-2">
      <label className="relative h-8 w-8 cursor-pointer overflow-hidden rounded-lg border border-line-strong" style={{ background: current }}>
        <input
          type="color"
          aria-label={t("settings.accent")}
          data-testid="accent-input"
          value={parseHex(current) ? current : "#8f7bff"}
          onChange={(e) => onChange(e.target.value)}
          className="absolute inset-0 cursor-pointer opacity-0"
        />
      </label>
      <span className="font-mono text-xs text-fg-2">{parseHex(value) ? value : t("settings.accentDefault")}</span>
      {parseHex(value) && (
        <button onClick={() => onChange("")} className="text-xs text-fg-3 underline-offset-2 hover:text-fg hover:underline" data-testid="accent-reset">
          {t("settings.accentReset")}
        </button>
      )}
    </div>
  );
}

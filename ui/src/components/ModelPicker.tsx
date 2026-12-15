import { Check, ChevronDown, Search } from "lucide-react";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { Popover } from "@/components/ui/overlay";
import { cn } from "@/lib/cn";
import type { CatalogModel } from "@/bindings/CatalogModel";

/** Brand names of the providers in the price catalog; `custom` is translated. */
const PROVIDERS: Record<string, string> = {
  anthropic: "Anthropic",
  openai: "OpenAI",
  google: "Google",
  deepseek: "DeepSeek",
  xai: "xAI",
  mistral: "Mistral",
  moonshot: "Moonshot",
  zai: "Z.ai",
  qwen: "Qwen",
  cursor: "Cursor",
};

const money = (n: number) => (n >= 10 ? n.toFixed(0) : n >= 1 ? n.toFixed(2).replace(/\.?0+$/, "") : n.toFixed(3).replace(/\.?0+$/, ""));

/**
 * A searchable model list grouped by provider. `yours` (the user's own models) come first;
 * `catalog` adds every priced model. A typed id that is not in the lists can be used as is.
 */
export function ModelPicker({
  value,
  onChange,
  yours,
  catalog = [],
  allowTyped = true,
  testId,
}: {
  value: string;
  onChange: (id: string) => void;
  yours: string[];
  catalog?: CatalogModel[];
  allowTyped?: boolean;
  testId?: string;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [q, setQ] = useState("");
  const price = useMemo(() => new Map(catalog.map((m) => [m.id, m])), [catalog]);
  const groups = useMemo(() => {
    const needle = q.trim().toLowerCase();
    const hit = (id: string) => !needle || id.toLowerCase().includes(needle);
    const out: { key: string; label: string; ids: string[] }[] = [];
    const own = yours.filter(hit);
    if (own.length) out.push({ key: "yours", label: t("tokens.whatIf.yours"), ids: own });
    const byProvider = new Map<string, string[]>();
    for (const m of catalog) {
      if (!hit(m.id)) continue;
      const list = byProvider.get(m.provider) ?? [];
      list.push(m.id);
      byProvider.set(m.provider, list);
    }
    for (const [p, ids] of byProvider) out.push({ key: p, label: p === "custom" ? t("tokens.whatIf.custom") : (PROVIDERS[p] ?? p), ids });
    return out;
  }, [q, yours, catalog, t]);
  const typed = q.trim();
  const showTyped = allowTyped && typed && !groups.some((g) => g.ids.includes(typed));
  const pick = (id: string) => {
    onChange(id);
    setOpen(false);
    setQ("");
  };
  const p = price.get(value);
  return (
    <Popover
      open={open}
      onOpenChange={setOpen}
      className="w-[min(360px,90vw)] p-0"
      trigger={
        <button
          type="button"
          data-testid={testId}
          className="flex h-8 w-full min-w-0 items-center gap-2 rounded-lg border border-line-strong bg-bg-elev px-2.5 text-left text-[13px] text-fg outline-none transition-colors hover:border-line-strong focus:border-accent/60"
        >
          <span className="min-w-0 flex-1 truncate">{value}</span>
          {p && <span className="tabular shrink-0 text-[11px] text-fg-3">${money(p.input)} / ${money(p.output)}</span>}
          <ChevronDown size={14} className="shrink-0 text-fg-3" />
        </button>
      }
    >
      <div className="flex items-center gap-2 border-b border-line px-3">
        <Search size={14} className="text-fg-3" />
        <input
          autoFocus
          value={q}
          onChange={(e) => setQ(e.target.value)}
          onKeyDown={(e) => {
            if (e.key !== "Enter") return;
            e.preventDefault();
            const first = groups[0]?.ids[0];
            if (first) pick(first);
            else if (showTyped) pick(typed);
          }}
          placeholder={t("tokens.whatIf.search")}
          className="h-9 w-full bg-transparent text-[13px] text-fg outline-none placeholder:text-fg-3"
          style={{ outline: "none" }}
        />
      </div>
      <div className="max-h-80 overflow-auto p-1" role="listbox">
        {groups.length === 0 && !showTyped && <div className="px-2 py-3 text-center text-xs text-fg-3">{t("tokens.whatIf.nothing")}</div>}
        {groups.map((g) => (
          <div key={g.key} className="pb-1">
            <div className="px-2 pb-0.5 pt-2 text-[10px] font-medium uppercase tracking-wider text-fg-3">{g.label}</div>
            {g.ids.map((id) => {
              const m = price.get(id);
              return (
                <button
                  key={`${g.key}:${id}`}
                  type="button"
                  role="option"
                  aria-selected={id === value}
                  onClick={() => pick(id)}
                  className={cn("flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-[13px] hover:bg-surface", id === value && "text-accent")}
                >
                  <Check size={12} className={cn("shrink-0", id === value ? "opacity-100" : "opacity-0")} />
                  <span className="min-w-0 flex-1 truncate">{id}</span>
                  {m && <span className="tabular shrink-0 text-[11px] text-fg-3">${money(m.input)} / ${money(m.output)}</span>}
                </button>
              );
            })}
          </div>
        ))}
        {showTyped && (
          <button type="button" onClick={() => pick(typed)} className="w-full rounded-md px-2 py-1.5 text-left text-[13px] text-accent hover:bg-surface">
            {t("tokens.whatIf.useTyped", { model: typed })}
          </button>
        )}
      </div>
      {catalog.length > 0 && <div className="border-t border-line px-3 py-1.5 text-[10px] text-fg-3">{t("tokens.whatIf.perM")}</div>}
    </Popover>
  );
}

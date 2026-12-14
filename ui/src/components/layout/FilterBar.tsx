import { AnimatePresence, motion } from "motion/react";
import { CalendarRange, Check, ChevronDown, Search, X } from "lucide-react";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { Popover } from "@/components/ui/overlay";
import { Segmented } from "@/components/ui/segmented";
import { Button } from "@/components/ui/button";
import { Dot, Input } from "@/components/ui/misc";
import { useFilterStore } from "@/store/filters";
import { useAppInfo, useFacets } from "@/hooks/api";
import { PRESETS, dayToIso, isoToDay, presetRange, type Preset } from "@/lib/days";
import { fmtCompact, fmtDay, shortModel } from "@/lib/format";
import { seriesColor } from "@/lib/colors";
import { toolName } from "@/lib/tools";
import { cn } from "@/lib/cn";
import type { FacetItem } from "@/bindings/FacetItem";

type Key = "sources" | "models" | "projects" | "machines";

function MultiSelect({ k, label, items, name }: { k: Key; label: string; items: FacetItem[]; name: (id: string) => string }) {
  const { t } = useTranslation();
  const selected = useFilterStore((s) => s[k]);
  const toggle = useFilterStore((s) => s.toggle);
  const clear = useFilterStore((s) => s.clear);
  const [q, setQ] = useState("");
  const dim = k === "sources" ? "source" : k === "models" ? "model" : k === "projects" ? "project" : "machine";
  const shown = useMemo(() => {
    const n = q.trim().toLowerCase();
    return items.filter((i) => !n || name(i.id).toLowerCase().includes(n) || i.id.toLowerCase().includes(n));
  }, [items, q, name]);
  return (
    <Popover
      className="w-72"
      trigger={
        <button
          className={cn(
            "inline-flex h-8 items-center gap-1.5 rounded-lg border px-2.5 text-xs transition-colors",
            selected.length ? "border-accent/40 bg-accent/10 text-fg" : "border-line bg-bg-elev text-fg-2 hover:text-fg",
          )}
        >
          {label}
          {selected.length > 0 && (
            <motion.span initial={{ scale: 0.5 }} animate={{ scale: 1 }} className="rounded-full bg-accent px-1.5 text-[10px] font-semibold text-accent-ink">
              {selected.length}
            </motion.span>
          )}
          <ChevronDown size={13} className="text-fg-3" />
        </button>
      }
    >
      <div className="relative p-1">
        <Search size={13} className="absolute left-3.5 top-1/2 -translate-y-1/2 text-fg-3" />
        <Input autoFocus value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("filters.search")} className="pl-8" />
      </div>
      <div className="max-h-72 overflow-y-auto py-1">
        {shown.length === 0 && <div className="px-3 py-4 text-center text-xs text-fg-3">{t("filters.nothing")}</div>}
        {shown.map((i) => {
          const on = selected.includes(i.id);
          return (
            <button
              key={i.id}
              onClick={() => toggle(k, i.id)}
              className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-left text-xs hover:bg-surface-3"
            >
              <span className={cn("grid h-4 w-4 place-items-center rounded border", on ? "border-accent bg-accent text-accent-ink" : "border-line-strong")}>
                {on && <Check size={11} strokeWidth={3} />}
              </span>
              {(k === "sources" || k === "models") && <Dot color={seriesColor(dim, i.id)} />}
              <span className="min-w-0 flex-1 truncate text-fg">{name(i.id) || t("common.unknown")}</span>
              <span className="tabular text-fg-3">{fmtCompact(i.tokens)}</span>
            </button>
          );
        })}
      </div>
      {selected.length > 0 && (
        <div className="border-t border-line p-1">
          <Button variant="ghost" size="sm" className="w-full" onClick={() => clear(k)}>
            {t("filters.clear")}
          </Button>
        </div>
      )}
    </Popover>
  );
}

function CustomRange() {
  const { t } = useTranslation();
  const s = useFilterStore();
  const today = useAppInfo().data?.today ?? 0;
  const facets = useFacets().data;
  const [from, setFrom] = useState(dayToIso(s.from ?? today - 29));
  const [to, setTo] = useState(dayToIso(s.to ?? today));
  const active = s.preset === "custom";
  return (
    <Popover
      align="end"
      className="w-64 p-3"
      trigger={
        <button
          className={cn(
            "inline-flex h-8 items-center gap-1.5 rounded-lg border px-2.5 text-xs transition-colors",
            active ? "border-accent/40 bg-accent/10 text-fg" : "border-line bg-bg-elev text-fg-2 hover:text-fg",
          )}
        >
          <CalendarRange size={13} />
          {active && s.from !== undefined && s.to !== undefined ? `${fmtDay(s.from)} – ${fmtDay(s.to)}` : t("filters.custom")}
        </button>
      }
    >
      <div className="space-y-2">
        <label className="block text-[11px] text-fg-3">
          {t("filters.from")}
          <Input type="date" value={from} min={facets?.minDay != null ? dayToIso(facets.minDay) : undefined} onChange={(e) => setFrom(e.target.value)} className="mt-1" />
        </label>
        <label className="block text-[11px] text-fg-3">
          {t("filters.to")}
          <Input type="date" value={to} onChange={(e) => setTo(e.target.value)} className="mt-1" />
        </label>
        <Button
          variant="primary"
          size="sm"
          className="w-full"
          onClick={() => {
            const a = isoToDay(from);
            const b = isoToDay(to);
            if (a !== null && b !== null) s.setCustom(Math.min(a, b), Math.max(a, b));
          }}
        >
          {t("filters.apply")}
        </Button>
      </div>
    </Popover>
  );
}

export function FilterBar() {
  const { t } = useTranslation();
  const s = useFilterStore();
  const facets = useFacets().data;
  const today = useAppInfo().data?.today;
  const presetOptions = PRESETS.map((p) => ({ value: p, label: t(`filters.presets.${p}`) }));
  const range = today !== undefined && s.preset !== "custom" && s.preset !== "all" ? presetRange(s.preset, today) : null;
  const chips: { k: Key; id: string; label: string }[] = [
    ...s.sources.map((id) => ({ k: "sources" as Key, id, label: toolName(id) })),
    ...s.models.map((id) => ({ k: "models" as Key, id, label: shortModel(id) })),
    ...s.projects.map((id) => ({ k: "projects" as Key, id, label: id || t("common.unknown") })),
    ...s.machines.map((id) => ({ k: "machines" as Key, id, label: id || t("filters.thisComputer") })),
  ];
  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center gap-2">
        <Segmented
          ariaLabel={t("filters.range")}
          value={(s.preset === "custom" ? "" : s.preset) as Preset}
          options={presetOptions}
          onChange={(p) => s.setPreset(p)}
        />
        <CustomRange />
        <div className="mx-1 h-5 w-px bg-line" />
        <MultiSelect k="sources" label={t("filters.tools")} items={facets?.sources ?? []} name={toolName} />
        <MultiSelect k="models" label={t("filters.models")} items={facets?.models ?? []} name={shortModel} />
        <MultiSelect k="projects" label={t("filters.projects")} items={facets?.projects ?? []} name={(x) => x} />
        {(facets?.machines.length ?? 0) > 1 && (
          <MultiSelect k="machines" label={t("filters.machines")} items={facets?.machines ?? []} name={(x) => x || t("filters.thisComputer")} />
        )}
        {range?.from !== undefined && (
          <span className="ml-auto hidden text-[11px] text-fg-3 lg:inline">
            {range.from === range.to ? fmtDay(range.from) : `${fmtDay(range.from)} – ${fmtDay(range.to!)}`}
          </span>
        )}
      </div>
      <AnimatePresence initial={false}>
        {chips.length > 0 && (
          <motion.div
            initial={{ height: 0, opacity: 0 }}
            animate={{ height: "auto", opacity: 1 }}
            exit={{ height: 0, opacity: 0 }}
            className="flex flex-wrap items-center gap-1.5 overflow-hidden"
          >
            <AnimatePresence>
              {chips.map((c) => (
                <motion.button
                  layout
                  key={`${c.k}:${c.id}`}
                  initial={{ opacity: 0, scale: 0.9 }}
                  animate={{ opacity: 1, scale: 1 }}
                  exit={{ opacity: 0, scale: 0.9 }}
                  onClick={() => s.toggle(c.k, c.id)}
                  className="inline-flex h-6 items-center gap-1 rounded-full border border-line-strong bg-surface px-2 text-[11px] text-fg-2 hover:text-fg"
                >
                  {c.label}
                  <X size={11} />
                </motion.button>
              ))}
            </AnimatePresence>
            <button onClick={() => s.clear()} className="px-1 text-[11px] text-fg-3 hover:text-fg">
              {t("filters.clearAll")}
            </button>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

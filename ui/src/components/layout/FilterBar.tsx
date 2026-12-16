import { AnimatePresence, motion } from "motion/react";
import { CalendarRange, Check, ChevronDown, GitCompareArrows, Search, Tag as TagIcon, X } from "lucide-react";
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
import { machineLabel, toolName } from "@/lib/tools";
import { cn } from "@/lib/cn";
import type { FacetItem } from "@/bindings/FacetItem";
import type { CompareMode } from "@/bindings/CompareMode";
import { TagMenu, tagLabel, useTagMap } from "@/components/Tags";
import { AccountFilter, accountLabel, useAccounts } from "@/components/Accounts";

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

function TagFilter() {
  const { t } = useTranslation();
  const selected = useFilterStore((s) => s.tags ?? []);
  const toggleTag = useFilterStore((s) => s.toggleTag);
  return (
    <TagMenu
      allowCreate={false}
      selected={selected}
      onToggle={(id) => toggleTag(id)}
      trigger={
        <button
          className={cn(
            "inline-flex h-8 items-center gap-1.5 rounded-lg border px-2.5 text-xs transition-colors",
            selected.length ? "border-accent/40 bg-accent/10 text-fg" : "border-line bg-bg-elev text-fg-2 hover:text-fg",
          )}
        >
          <TagIcon size={12} />
          {t("tags.filter")}
          {selected.length > 0 && (
            <motion.span initial={{ scale: 0.5 }} animate={{ scale: 1 }} className="rounded-full bg-accent px-1.5 text-[10px] font-semibold text-accent-ink">
              {selected.length}
            </motion.span>
          )}
          <ChevronDown size={13} className="text-fg-3" />
        </button>
      }
    />
  );
}

/** Compare the selected range with another one (F16). */
function CompareControl() {
  const { t } = useTranslation();
  const s = useFilterStore();
  const today = useAppInfo().data?.today ?? 0;
  const [from, setFrom] = useState(dayToIso(s.compareFrom ?? today - 59));
  const [to, setTo] = useState(dayToIso(s.compareTo ?? today - 30));
  const modes: (CompareMode | "off")[] = ["off", "previous", "year", "custom"];
  const on = s.compare !== "off";
  return (
    <Popover
      align="end"
      className="w-64 p-2"
      trigger={
        <button
          className={cn(
            "inline-flex h-8 items-center gap-1.5 rounded-lg border px-2.5 text-xs transition-colors",
            on ? "border-accent/40 bg-accent/10 text-fg" : "border-line bg-bg-elev text-fg-2 hover:text-fg",
          )}
        >
          <GitCompareArrows size={13} />
          {on ? t(`compare.${s.compare}`) : t("compare.label")}
        </button>
      }
    >
      <div className="space-y-0.5">
        {modes.map((m) => (
          <button
            key={m}
            onClick={() => {
              if (m === "custom") {
                const a = isoToDay(from);
                const b = isoToDay(to);
                if (a !== null && b !== null) s.setCompare(m, Math.min(a, b), Math.max(a, b));
              } else s.setCompare(m);
            }}
            className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-left text-xs hover:bg-surface-3"
          >
            <span className={cn("grid h-4 w-4 place-items-center rounded-full border", s.compare === m ? "border-accent bg-accent text-accent-ink" : "border-line-strong")}>
              {s.compare === m && <Check size={10} strokeWidth={3} />}
            </span>
            {t(`compare.${m}`)}
          </button>
        ))}
      </div>
      <div className="mt-1 space-y-1.5 border-t border-line p-1.5 pt-2">
        <div className="text-[11px] text-fg-3">{t("compare.customRange")}</div>
        <div className="flex gap-1.5">
          <Input type="date" value={from} onChange={(e) => setFrom(e.target.value)} aria-label={t("filters.from")} className="text-[11px]" />
          <Input type="date" value={to} onChange={(e) => setTo(e.target.value)} aria-label={t("filters.to")} className="text-[11px]" />
        </div>
        <Button
          size="sm"
          variant="primary"
          className="w-full"
          onClick={() => {
            const a = isoToDay(from);
            const b = isoToDay(to);
            if (a !== null && b !== null) s.setCompare("custom", Math.min(a, b), Math.max(a, b));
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
  const tagMap = useTagMap();
  const accounts = useAccounts().data ?? [];
  const chips: { k: Key | "tags" | "accounts"; id: string; label: string }[] = [
    ...s.sources.map((id) => ({ k: "sources" as Key, id, label: toolName(id) })),
    ...s.models.map((id) => ({ k: "models" as Key, id, label: shortModel(id) })),
    ...s.projects.map((id) => ({ k: "projects" as Key, id, label: id || t("common.unknown") })),
    ...s.machines.map((id) => ({ k: "machines" as Key, id, label: machineLabel(id, t) })),
    ...(s.tags ?? []).map((id) => {
      const tag = tagMap.get(id);
      return { k: "tags" as const, id: String(id), label: `# ${tag ? tagLabel(t, tag) : id}` };
    }),
    ...(s.accounts ?? []).map((id) => {
      const a = accounts.find((x) => Number(x.id) === id);
      return { k: "accounts" as const, id: String(id), label: a ? accountLabel(t, a, accounts) : `#${id}` };
    }),
  ];
  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center gap-2">
        <div className="flex flex-wrap items-center gap-2" data-tour="period">
          <Segmented
            ariaLabel={t("filters.range")}
            value={(s.preset === "custom" ? "" : s.preset) as Preset}
            options={presetOptions}
            onChange={(p) => s.setPreset(p)}
          />
          <CustomRange />
        </div>
        <div className="mx-1 h-5 w-px bg-line" />
        <div className="flex flex-wrap items-center gap-2" data-tour="filters">
          <MultiSelect k="sources" label={t("filters.tools")} items={facets?.sources ?? []} name={toolName} />
          <MultiSelect k="models" label={t("filters.models")} items={facets?.models ?? []} name={shortModel} />
          <MultiSelect k="projects" label={t("filters.projects")} items={facets?.projects ?? []} name={(x) => x} />
          {(facets?.machines.length ?? 0) > 1 && (
            <MultiSelect k="machines" label={t("filters.machines")} items={facets?.machines ?? []} name={(x) => machineLabel(x, t)} />
          )}
          <TagFilter />
          <AccountFilter />
        </div>
        <div className="ml-auto flex items-center gap-2" data-tour="compare">
          {range?.from !== undefined && (
            <span className="hidden text-[11px] text-fg-3 lg:inline">
              {range.from === range.to ? fmtDay(range.from) : `${fmtDay(range.from)} – ${fmtDay(range.to!)}`}
            </span>
          )}
          <CompareControl />
        </div>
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
                  onClick={() => (c.k === "tags" ? s.toggleTag(Number(c.id)) : c.k === "accounts" ? s.toggleAccount(Number(c.id)) : s.toggle(c.k, c.id))}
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

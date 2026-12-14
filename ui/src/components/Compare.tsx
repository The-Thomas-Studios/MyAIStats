import { ArrowDownRight, ArrowUpRight, CalendarSearch, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useCallback, useMemo } from "react";
import { useTranslation } from "react-i18next";
import { useQuery, keepPreviousData } from "@tanstack/react-query";
import { Card, CardHeader } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/misc";
import { EChart } from "@/components/charts/EChart";
import { Legend } from "@/components/charts/ChartCard";
import { axisLabel, chrome, tipHtml, tooltipBase, valueAxis } from "@/components/charts/theme";
import { useAppInfo, useFilters } from "@/hooks/api";
import { useFilterStore } from "@/store/filters";
import { call } from "@/lib/api";
import { cssColor } from "@/lib/colors";
import { monthStart } from "@/lib/days";
import { fmtCompact, fmtDay, fmtMoney, fmtPercent, fmtTokens } from "@/lib/format";
import { cn } from "@/lib/cn";
import type { Comparison } from "@/bindings/Comparison";
import type { DayRange } from "@/bindings/DayRange";
import type { Filters } from "@/bindings/Filters";
import type { Option } from "@/components/charts/echarts";

export function rangeText(r: DayRange): string {
  if (r.from === r.to) return fmtDay(r.from, { day: "numeric", month: "short", year: "numeric" });
  return `${fmtDay(r.from, { day: "numeric", month: "short", year: "numeric" })} – ${fmtDay(r.to, { day: "numeric", month: "short", year: "numeric" })}`;
}

/** Percent change badge; `undefined` change on a zero baseline reads "new". */
export function Change({ value, invert = false }: { value?: number; invert?: boolean }) {
  const { t } = useTranslation();
  if (value === undefined || value === null) return <span className="text-[11px] text-fg-3">{t("compare.new")}</span>;
  if (Math.abs(value) < 0.05) return <span className="tabular text-[11px] text-fg-3">±0%</span>;
  const up = value > 0;
  const Icon = up ? ArrowUpRight : ArrowDownRight;
  // Spending more is not "bad" per se; only the direction is shown, with neutral inks.
  return (
    <span className={cn("tabular inline-flex items-center gap-0.5 text-[11px] font-medium", up !== invert ? "text-fg" : "text-fg-2")}>
      <Icon size={12} />
      {fmtPercent(Math.abs(value) / 100)}
    </span>
  );
}

/** The comparison for the global filters and compare mode (null when compare is off). */
export function useComparison() {
  const filters = useFilters();
  const mode = useFilterStore((s) => s.compare);
  const from = useFilterStore((s) => s.compareFrom);
  const to = useFilterStore((s) => s.compareTo);
  const on = mode !== "off" && filters !== null;
  const compareRange = mode === "custom" && from !== undefined && to !== undefined ? { from, to } : undefined;
  return useQuery({
    queryKey: ["compare", filters, mode, compareRange],
    queryFn: () => call<Comparison>("compare", { filters, compareMode: mode, compareRange }),
    enabled: on,
    placeholderData: keepPreviousData,
  });
}

function compareOption(c: Comparison, labels: { now: string; before: string }): Option {
  const ch = chrome();
  const n = Math.max(c.current.dailyCost.length, c.previous.dailyCost.length);
  const now = cssColor("var(--s1)");
  const before = cssColor("var(--s-other)");
  const x = Array.from({ length: n }, (_, i) => (i < c.current.dailyCost.length ? fmtDay(c.current.range.from + i) : `+${i + 1}`));
  return {
    grid: { left: 8, right: 12, top: 12, bottom: 4, containLabel: true },
    tooltip: {
      ...tooltipBase(),
      trigger: "axis",
      axisPointer: { type: "line", lineStyle: { color: ch.axis, width: 1 } },
      formatter: (ps: { dataIndex: number }[]) => {
        const i = ps[0]?.dataIndex ?? 0;
        const rows = [];
        if (i < c.current.dailyCost.length)
          rows.push({ color: now, label: `${labels.now} · ${fmtDay(c.current.range.from + i)}`, value: fmtMoney(c.current.dailyCost[i]) });
        if (i < c.previous.dailyCost.length)
          rows.push({ color: before, label: `${labels.before} · ${fmtDay(c.previous.range.from + i)}`, value: fmtMoney(c.previous.dailyCost[i]) });
        return tipHtml(`#${i + 1}`, rows);
      },
    },
    xAxis: { type: "category", data: x, boundaryGap: false, axisLabel: { ...axisLabel(), hideOverlap: true }, axisLine: { lineStyle: { color: ch.axis } }, axisTick: { show: false } },
    yAxis: valueAxis((v: number) => fmtMoney(v, { compact: true })),
    series: [
      {
        type: "line",
        name: labels.before,
        data: c.previous.dailyCost,
        smooth: 0.25,
        showSymbol: false,
        symbolSize: 8,
        lineStyle: { width: 2, color: before, type: [4, 4] },
        itemStyle: { color: before },
      },
      {
        type: "line",
        name: labels.now,
        data: c.current.dailyCost,
        smooth: 0.25,
        showSymbol: false,
        symbolSize: 8,
        lineStyle: { width: 2, color: now },
        itemStyle: { color: now, borderColor: ch.surface, borderWidth: 2 },
        areaStyle: { color: now, opacity: 0.08 },
      },
    ],
  };
}

/** Side-by-side metrics with % change and both cost series on one chart. */
export function CompareStrip() {
  const { t } = useTranslation();
  const mode = useFilterStore((s) => s.compare);
  const setCompare = useFilterStore((s) => s.setCompare);
  const q = useComparison();
  const c = q.data;
  const labels = { now: t("compare.now"), before: t("compare.before") };
  const option = useCallback(() => (c ? compareOption(c, labels) : {}), [c, labels.now, labels.before]); // eslint-disable-line react-hooks/exhaustive-deps
  const perDay = (p: Comparison["current"]) => (p.activeDays > 0 ? p.totals.cost / p.activeDays : 0);
  const metrics = c
    ? [
        { k: "cost", now: fmtMoney(c.current.totals.cost), before: fmtMoney(c.previous.totals.cost), ch: c.changes.cost },
        { k: "tokens", now: fmtTokens(c.current.totals.tokens.total), before: fmtTokens(c.previous.totals.tokens.total), ch: c.changes.tokens },
        { k: "events", now: fmtCompact(c.current.totals.events), before: fmtCompact(c.previous.totals.events), ch: c.changes.events },
        { k: "sessions", now: fmtCompact(c.current.sessions), before: fmtCompact(c.previous.sessions), ch: c.changes.sessions },
        { k: "activeDays", now: String(c.current.activeDays), before: String(c.previous.activeDays), ch: c.changes.activeDays },
        { k: "costPerDay", now: fmtMoney(perDay(c.current)), before: fmtMoney(perDay(c.previous)), ch: c.changes.costPerActiveDay },
      ]
    : [];
  return (
    <AnimatePresence initial={false}>
      {mode !== "off" && (
        <motion.div initial={{ height: 0, opacity: 0 }} animate={{ height: "auto", opacity: 1 }} exit={{ height: 0, opacity: 0 }} className="overflow-hidden">
          <Card initial={false} className="mb-5" data-testid="compare-strip">
            <CardHeader
              title={c ? `${rangeText(c.current.range)}  ·  ${t("compare.vs", { range: rangeText(c.previous.range) })}` : t(`compare.${mode}`)}
              subtitle={t(`compare.${mode}`)}
              right={
                <button onClick={() => setCompare("off")} className="rounded-md p-1 text-fg-3 hover:bg-surface-2 hover:text-fg" aria-label={t("compare.close")}>
                  <X size={14} />
                </button>
              }
            />
            {!c ? (
              <Skeleton className="m-5 h-24" />
            ) : (
              <div className={cn("grid gap-4 p-5 pt-3 lg:grid-cols-[minmax(0,1fr)_minmax(0,1.2fr)]", q.isFetching && "opacity-70")}>
                <div>
                  {c.previousEmpty && (
                    <div className="mb-3 flex items-center gap-2 rounded-lg border border-line bg-surface-2/50 px-3 py-2 text-xs text-fg-2">
                      <CalendarSearch size={13} className="text-fg-3" />
                      {t("compare.noData", { range: rangeText(c.previous.range) })}
                    </div>
                  )}
                  <div className="grid grid-cols-[1fr_auto_auto_auto] items-center gap-x-4 gap-y-2 text-xs">
                    <span />
                    <span className="text-right text-[11px] text-fg-3">{labels.now}</span>
                    <span className="text-right text-[11px] text-fg-3">{labels.before}</span>
                    <span />
                    {metrics.map((m) => (
                      <Row key={m.k} label={t(`compare.metrics.${m.k}`)} now={m.now} before={m.before} ch={m.ch} />
                    ))}
                  </div>
                </div>
                <div>
                  <EChart option={option} height={170} />
                  <Legend
                    kind="line"
                    items={[
                      { key: "now", label: labels.now, color: "var(--s1)" },
                      { key: "before", label: labels.before, color: "var(--s-other)" },
                    ]}
                  />
                </div>
              </div>
            )}
          </Card>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

function Row({ label, now, before, ch }: { label: string; now: string; before: string; ch?: number }) {
  return (
    <>
      <span className="text-fg-2">{label}</span>
      <span className="tabular text-right font-medium text-fg">{now}</span>
      <span className="tabular text-right text-fg-3">{before}</span>
      <span className="text-right">
        <Change value={ch} />
      </span>
    </>
  );
}

/** "December 2026 vs December 2025": month to date against the same days a year earlier. */
export function YearOverYearCard() {
  const { t, i18n } = useTranslation();
  const filters = useFilters();
  const today = useAppInfo().data?.today;
  const f: Filters | null = useMemo(
    () => (filters && today !== undefined ? { ...filters, fromDay: monthStart(today), toDay: today } : null),
    [filters, today],
  );
  const q = useQuery({
    queryKey: ["compare", "yoy", f],
    queryFn: () => call<Comparison>("compare", { filters: f, compareMode: "year" }),
    enabled: f !== null,
  });
  const c = q.data;
  const month = (day: number) => new Intl.DateTimeFormat(i18n.language, { month: "long", year: "numeric", timeZone: "UTC" }).format(new Date(day * 86_400_000));
  const title = c ? t("compare.yoy.title", { now: month(c.current.range.from), then: month(c.previous.range.from) }) : t("compare.year");
  return (
    <Card data-testid="yoy-card">
      <CardHeader title={title} subtitle={c ? t("compare.yoy.sub", { count: c.current.range.to - c.current.range.from + 1, d: c.current.range.to - c.current.range.from + 1 }) : undefined} />
      <div className="p-5 pt-3">
        {!c ? (
          <Skeleton className="h-24" />
        ) : c.previousEmpty ? (
          <div className="flex items-start gap-2.5 rounded-xl border border-line/60 bg-surface-2/40 p-3.5 text-xs leading-relaxed text-fg-2">
            <CalendarSearch size={14} className="mt-0.5 shrink-0 text-fg-3" />
            {t("compare.yoy.noData", { then: month(c.previous.range.from) })}
          </div>
        ) : (
          <div className="grid grid-cols-2 gap-2.5">
            {[
              { k: "cost", now: fmtMoney(c.current.totals.cost), before: fmtMoney(c.previous.totals.cost), ch: c.changes.cost },
              { k: "tokens", now: fmtTokens(c.current.totals.tokens.total), before: fmtTokens(c.previous.totals.tokens.total), ch: c.changes.tokens },
              { k: "sessions", now: fmtCompact(c.current.sessions), before: fmtCompact(c.previous.sessions), ch: c.changes.sessions },
              { k: "activeDays", now: String(c.current.activeDays), before: String(c.previous.activeDays), ch: c.changes.activeDays },
            ].map((m) => (
              <div key={m.k} className="rounded-xl border border-line/60 bg-surface-2/40 p-3">
                <div className="text-[11px] text-fg-3">{t(`compare.metrics.${m.k}`)}</div>
                <div className="mt-1 flex items-baseline justify-between gap-2">
                  <span className="text-base font-semibold tracking-tight">{m.now}</span>
                  <Change value={m.ch} />
                </div>
                <div className="tabular mt-0.5 text-[11px] text-fg-3">{m.before}</div>
              </div>
            ))}
          </div>
        )}
      </div>
    </Card>
  );
}

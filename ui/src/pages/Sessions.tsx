import { useVirtualizer } from "@tanstack/react-virtual";
import { useInfiniteQuery, keepPreviousData } from "@tanstack/react-query";
import { AlertTriangle, ArrowDown, ArrowUp, Check, GitBranch, ListTree, Minus, Search, SlidersHorizontal, Tag as TagIcon, X, Zap } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useCallback, useEffect, useMemo, useRef, useState, type ChangeEvent, type KeyboardEvent, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { useUiStore } from "@/store/ui";
import { PageHeader } from "@/components/layout/AppShell";
import { Card, CardHeader } from "@/components/ui/card";
import { Badge, Dot, Empty, Input, Skeleton } from "@/components/ui/misc";
import { Drawer, Popover } from "@/components/ui/overlay";
import { Button } from "@/components/ui/button";
import { Segmented } from "@/components/ui/segmented";
import { RankList } from "@/components/RankList";
import { EChart } from "@/components/charts/EChart";
import { chrome, tipHtml, tooltipBase, valueAxis, axisLabel, categoryAxis } from "@/components/charts/theme";
import { call } from "@/lib/api";
import { useCall, useDash, useFilters } from "@/hooks/api";
import { anomalyText } from "@/components/Insights";
import { ContextPanel } from "@/components/ContextPanel";
import { SessionTagsEditor, TagDots, TagMenu, useTagMap, useTagSessions } from "@/components/Tags";
import { SessionCode } from "@/components/Code";
import { SessionModels } from "@/components/AgentExtras";
import type { Anomaly } from "@/bindings/Anomaly";
import { fmtCompact, fmtDuration, fmtMoney, fmtTs, fmtTokens, shortModel } from "@/lib/format";
import { seriesColor, cssColor } from "@/lib/colors";
import { IMPORT_MACHINE, toolColor, toolName } from "@/lib/tools";
import { cn } from "@/lib/cn";
import type { Option } from "@/components/charts/echarts";
import type { SessionPage } from "@/bindings/SessionPage";
import type { SessionRow } from "@/bindings/SessionRow";
import type { SessionSort } from "@/bindings/SessionSort";
import type { SessionDetail } from "@/bindings/SessionDetail";
import type { SessionKey } from "@/bindings/SessionKey";
import { SessionHealthTab } from "@/components/SessionTree";
import { SessionWorkType } from "@/components/CodeMore";
import { SessionAccount } from "@/components/Accounts";

const PAGE = 200;
const COLS: { key: SessionSort | null; label: string; cls: string }[] = [
  { key: "start", label: "sessions.cols.start", cls: "w-[130px]" },
  { key: null, label: "sessions.cols.tool", cls: "w-[130px]" },
  { key: null, label: "sessions.cols.project", cls: "flex-1 min-w-[140px]" },
  { key: null, label: "sessions.cols.model", cls: "w-[170px]" },
  { key: "duration", label: "sessions.cols.duration", cls: "w-[90px] text-right" },
  { key: "events", label: "sessions.cols.events", cls: "w-[70px] text-right" },
  { key: "tokens", label: "sessions.cols.tokens", cls: "w-[90px] text-right" },
  { key: "cost", label: "sessions.cols.cost", cls: "w-[90px] text-right" },
];

const keyOf = (r: { source: string; sessionId: string }) => `${r.source}:${r.sessionId}`;

/** Numeric search filters; kept as text so partial input stays editable. */
interface Ranges {
  minCost: string;
  maxCost: string;
  minMin: string;
  maxMin: string;
}
const NO_RANGES: Ranges = { minCost: "", maxCost: "", minMin: "", maxMin: "" };

function parseRangeNumber(s: string): number | undefined {
  if (s.trim() === "") return undefined;
  const n = Number(s.trim().replace(",", "."));
  return Number.isFinite(n) && n >= 0 ? n : undefined;
}

function Check3({ state, onClick, label }: { state: "on" | "off" | "some"; onClick: () => void; label: string }) {
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={state === "some" ? "mixed" : state === "on"}
      aria-label={label}
      onClick={(e) => {
        e.stopPropagation();
        onClick();
      }}
      onKeyDown={(e) => e.stopPropagation()}
      className={cn(
        "grid h-4 w-4 shrink-0 place-items-center rounded border transition-colors",
        state === "off" ? "border-line-strong hover:border-fg-3" : "border-accent bg-accent text-accent-ink",
      )}
    >
      {state === "on" && <Check size={11} strokeWidth={3} />}
      {state === "some" && <Minus size={11} strokeWidth={3} />}
    </button>
  );
}

function RangeRow({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  return (
    <div>
      <div className="mb-1.5 text-xs text-fg-2">{label}</div>
      <div className="flex items-center gap-2">{children}</div>
      {hint && <div className="mt-1 text-[11px] text-fg-3">{hint}</div>}
    </div>
  );
}

function SearchFilters({ value, onChange }: { value: Ranges; onChange: (r: Ranges) => void }) {
  const { t } = useTranslation();
  const active = Object.values(value).some((v) => v.trim() !== "");
  const set = (k: keyof Ranges) => (e: ChangeEvent<HTMLInputElement>) => onChange({ ...value, [k]: e.target.value });
  return (
    <Popover
      align="end"
      className="w-72 p-3"
      trigger={
        <Button variant="ghost" size="iconSm" aria-label={t("sessions.filters.title")} className={cn("relative", active && "text-fg")}>
          <SlidersHorizontal size={14} />
          {active && <span className="absolute right-1 top-1 h-1.5 w-1.5 rounded-full bg-accent" />}
        </Button>
      }
    >
      <div className="space-y-3" data-testid="session-filters">
        <RangeRow label={t("sessions.filters.cost")}>
          <Input inputMode="decimal" value={value.minCost} onChange={set("minCost")} placeholder={t("sessions.filters.min")} aria-label={t("sessions.filters.minCost")} />
          <span className="text-fg-3">–</span>
          <Input inputMode="decimal" value={value.maxCost} onChange={set("maxCost")} placeholder={t("sessions.filters.max")} aria-label={t("sessions.filters.maxCost")} />
        </RangeRow>
        <RangeRow label={t("sessions.filters.duration")} hint={t("sessions.filters.durationHint")}>
          <Input inputMode="numeric" value={value.minMin} onChange={set("minMin")} placeholder={t("sessions.filters.min")} aria-label={t("sessions.filters.minDuration")} />
          <span className="text-fg-3">–</span>
          <Input inputMode="numeric" value={value.maxMin} onChange={set("maxMin")} placeholder={t("sessions.filters.max")} aria-label={t("sessions.filters.maxDuration")} />
        </RangeRow>
        {active && (
          <Button variant="ghost" size="sm" onClick={() => onChange(NO_RANGES)}>
            <X size={13} />
            {t("sessions.filters.clear")}
          </Button>
        )}
      </div>
    </Popover>
  );
}

/** Bulk tagging bar shown while rows are selected. */
function BulkBar({ selected, rows, onClear }: { selected: Set<string>; rows: SessionRow[]; onClear: () => void }) {
  const { t } = useTranslation();
  const tagSessions = useTagSessions();
  const chosen = useMemo(() => [...new Map(rows.filter((r) => selected.has(keyOf(r))).map((r) => [keyOf(r), r])).values()], [rows, selected]);
  const keys: SessionKey[] = chosen.map((r) => ({ source: r.source, sessionId: r.sessionId }));
  // A tag shows as checked only when every selected session has it.
  const common = useMemo(() => (chosen.length === 0 ? [] : chosen[0].tags.filter((id) => chosen.every((r) => r.tags.includes(id)))), [chosen]);
  return (
    <motion.div
      initial={{ opacity: 0, y: 12, x: "-50%" }}
      animate={{ opacity: 1, y: 0, x: "-50%" }}
      exit={{ opacity: 0, y: 12, x: "-50%" }}
      transition={{ duration: 0.18, ease: [0.16, 1, 0.3, 1] }}
      className="fixed bottom-6 left-1/2 z-40 flex items-center gap-3 rounded-2xl border border-line-strong bg-surface-2 px-4 py-2.5 text-xs shadow-2xl"
      data-testid="bulk-bar"
    >
      <span className="font-medium text-fg">{t("sessions.selection.count", { count: selected.size })}</span>
      <TagMenu
        selected={common}
        align="center"
        onToggle={(id, on) => tagSessions.mutate({ keys, ...(on ? { add: [id] } : { remove: [id] }) })}
        trigger={
          <Button size="sm">
            <TagIcon size={13} />
            {t("sessions.selection.tag")}
          </Button>
        }
      />
      <Button size="sm" variant="ghost" onClick={onClear}>
        {t("sessions.selection.clear")}
      </Button>
    </motion.div>
  );
}

export default function Sessions() {
  const { t } = useTranslation();
  const filters = useFilters();
  const tagMap = useTagMap();
  const [sort, setSort] = useState<SessionSort>("start");
  const [asc, setAsc] = useState(false);
  const [search, setSearch] = useState("");
  const [ranges, setRanges] = useState<Ranges>(NO_RANGES);
  const [debounced, setDebounced] = useState({ search: "", ranges: NO_RANGES });
  const [open, setOpen] = useState<SessionRow | null>(null);
  const pending = useUiStore((u) => u.openSession);
  const setPending = useUiStore((u) => u.setOpenSession);
  useEffect(() => {
    if (pending) {
      setOpen(pending);
      setPending(null);
    }
  }, [pending, setPending]);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  useEffect(() => {
    const h = setTimeout(() => setDebounced({ search, ranges }), 250);
    return () => clearTimeout(h);
  }, [search, ranges]);

  const query = useMemo(() => {
    const r = debounced.ranges;
    const mins = (s: string) => {
      const n = parseRangeNumber(s);
      return n === undefined ? undefined : Math.round(n * 60_000);
    };
    return {
      search: debounced.search.trim() || undefined,
      minCost: parseRangeNumber(r.minCost),
      maxCost: parseRangeNumber(r.maxCost),
      minDurationMs: mins(r.minMin),
      maxDurationMs: mins(r.maxMin),
    };
  }, [debounced]);

  const q = useInfiniteQuery({
    queryKey: ["sessions", filters, sort, asc, query],
    enabled: filters !== null,
    initialPageParam: 0,
    placeholderData: keepPreviousData,
    queryFn: ({ pageParam }) => call<SessionPage>("sessions", { filters, query: { sort, ascending: asc, offset: pageParam, limit: PAGE, ...query } }),
    getNextPageParam: (last, all) => {
      const loaded = all.reduce((a, p) => a + p.rows.length, 0);
      return loaded < last.total ? loaded : undefined;
    },
  });
  const rows = useMemo(() => q.data?.pages.flatMap((p) => p.rows) ?? [], [q.data]);
  // The selection only covers rows that are still listed.
  useEffect(() => {
    setSelected((s) => {
      if (s.size === 0) return s;
      const live = new Set(rows.map(keyOf));
      const next = new Set([...s].filter((k) => live.has(k)));
      return next.size === s.size ? s : next;
    });
  }, [rows]);
  // Sessions named as the cause of an unusual day get a mark.
  const anomalies = useDash<Anomaly[]>("anomalies", {}, { ignoreDates: true });
  const causes = useMemo(() => {
    const m = new Map<string, Anomaly>();
    for (const a of anomalies.data ?? []) {
      const sref = a.cause?.session;
      if (sref) m.set(keyOf(sref), a);
    }
    return m;
  }, [anomalies.data]);
  const total = q.data?.pages[0]?.total ?? 0;

  const parent = useRef<HTMLDivElement>(null);
  const v = useVirtualizer({ count: rows.length, getScrollElement: () => parent.current, estimateSize: () => 44, overscan: 12 });
  const items = v.getVirtualItems();
  useEffect(() => {
    const last = items[items.length - 1];
    if (last && last.index >= rows.length - 30 && q.hasNextPage && !q.isFetchingNextPage) void q.fetchNextPage();
  }, [items, rows.length, q]);

  const clickSort = (k: SessionSort) => {
    if (k === sort) setAsc((a) => !a);
    else {
      setSort(k);
      setAsc(false);
    }
  };
  const toggle = (k: string) =>
    setSelected((s) => {
      const n = new Set(s);
      if (n.has(k)) n.delete(k);
      else n.add(k);
      return n;
    });
  const allState = selected.size === 0 || rows.length === 0 ? "off" : selected.size >= rows.length ? "on" : "some";
  const toggleAll = () => setSelected(allState === "off" ? new Set(rows.map(keyOf)) : new Set());
  const onRowKey = (e: KeyboardEvent, r: SessionRow) => {
    if (e.key === "Enter") setOpen(r);
    else if (e.key === " ") {
      e.preventDefault();
      toggle(keyOf(r));
    }
  };

  return (
    <>
      <PageHeader
        title={t("sessions.title")}
        subtitle={t("sessions.subtitle", { n: fmtCompact(total) })}
        right={
          <div className="flex items-center gap-1.5">
            <div className="relative w-80">
              <Search size={13} className="absolute left-2.5 top-1/2 -translate-y-1/2 text-fg-3" />
              <Input value={search} onChange={(e) => setSearch(e.target.value)} placeholder={t("sessions.search")} className="pl-8" />
            </div>
            <SearchFilters value={ranges} onChange={setRanges} />
          </div>
        }
      />
      <Card initial="hidden" animate="show" className="overflow-hidden">
        <div className="flex items-center gap-3 border-b border-line px-4 py-2.5 text-[11px] font-medium text-fg-3">
          <Check3 state={allState} onClick={toggleAll} label={t("sessions.selection.all")} />
          {COLS.map((c) => (
            <div key={c.label} className={c.cls}>
              {c.key ? (
                <button onClick={() => clickSort(c.key!)} className={cn("inline-flex items-center gap-1 hover:text-fg", sort === c.key && "text-fg")}>
                  {t(c.label)}
                  {sort === c.key && (asc ? <ArrowUp size={11} /> : <ArrowDown size={11} />)}
                </button>
              ) : (
                t(c.label)
              )}
            </div>
          ))}
        </div>
        {!q.data ? (
          <div className="space-y-2 p-4">
            {Array.from({ length: 8 }, (_, i) => (
              <Skeleton key={i} className="h-8" />
            ))}
          </div>
        ) : rows.length === 0 ? (
          <Empty icon={<ListTree size={18} />} title={t("sessions.empty")} />
        ) : (
          <div ref={parent} className={cn("h-[calc(100vh-230px)] min-h-[360px] overflow-y-auto transition-opacity", q.isFetching && !q.isFetchingNextPage && "opacity-60")}>
            <div style={{ height: v.getTotalSize(), position: "relative" }}>
              {items.map((it) => {
                const r = rows[it.index];
                const k = keyOf(r);
                const sel = selected.has(k);
                const anomaly = causes.get(k);
                return (
                  <div
                    key={k}
                    role="button"
                    tabIndex={0}
                    data-testid="session-row"
                    onClick={() => setOpen(r)}
                    onKeyDown={(e) => onRowKey(e, r)}
                    className={cn(
                      "tabular absolute left-0 flex w-full cursor-pointer items-center gap-3 border-b border-line px-4 text-left text-xs outline-none transition-colors hover:bg-surface-2 focus-visible:bg-surface-2",
                      sel && "bg-accent/5",
                    )}
                    style={{ top: it.start, height: it.size }}
                  >
                    <Check3 state={sel ? "on" : "off"} onClick={() => toggle(k)} label={t("sessions.selection.one")} />
                    <div className="w-[130px] text-fg-2">{fmtTs(r.startTs)}</div>
                    <div className="flex w-[130px] items-center gap-2 truncate">
                      <Dot color={toolColor(r.source)} />
                      <span className="truncate">{toolName(r.source)}</span>
                    </div>
                    <div className="min-w-[140px] flex-1 truncate font-medium text-fg">
                      {r.project ?? <span className="text-fg-3">{t("common.unknown")}</span>}
                      {r.hasSubagents && <GitBranch size={11} className="ml-1.5 inline text-fg-3" aria-label={t("sessions.subagents")} />}
                      {r.machine === IMPORT_MACHINE && (
                        <span data-testid="session-imported">
                          <Badge className="ml-1.5 h-4 px-1.5 text-[10px]">{t("interop.importedFromAny")}</Badge>
                        </span>
                      )}
                      <TagDots ids={r.tags} map={tagMap} />
                    </div>
                    <div className="w-[170px] truncate text-fg-2">{r.model ? shortModel(r.model) : "—"}</div>
                    <div className="w-[90px] text-right text-fg-2">{fmtDuration(r.durationMs)}</div>
                    <div className="w-[70px] text-right text-fg-2">{fmtCompact(r.events)}</div>
                    <div className="w-[90px] text-right">{fmtTokens(r.tokens.total)}</div>
                    <div className="flex w-[90px] items-center justify-end gap-1 font-medium">
                      {anomaly && (
                        <span title={anomalyText(t, anomaly)} className="text-serious">
                          <AlertTriangle size={11} aria-label={t("anomaly.sessionMark")} />
                        </span>
                      )}
                      {fmtMoney(r.cost)}
                    </div>
                  </div>
                );
              })}
            </div>
          </div>
        )}
      </Card>
      <AnimatePresence>{selected.size > 0 && !open && <BulkBar selected={selected} rows={rows} onClear={() => setSelected(new Set())} />}</AnimatePresence>
      <Drawer open={!!open} onOpenChange={(o) => !o && setOpen(null)} title={open ? `${toolName(open.source)} · ${open.project ?? t("common.unknown")}` : ""}>
        {open && <SessionDetailPanel key={keyOf(open)} row={open} />}
      </Drawer>
    </>
  );
}

type Tab = "overview" | "requests" | "code" | "models" | "health";

export function SessionDetailPanel({ row }: { row: SessionRow }) {
  const { t } = useTranslation();
  const [tab, setTab] = useState<Tab>("overview");
  const d = useCall<SessionDetail | null>("session_detail", { source: row.source, sessionId: row.sessionId });
  const det = d.data;
  const s = det?.session ?? row;
  return (
    <div className="space-y-5">
      <div className="grid grid-cols-3 gap-2.5">
        {[
          [t("sessions.cols.tokens"), fmtTokens(s.tokens.total)],
          [t("sessions.cols.cost"), fmtMoney(s.cost)],
          [t("sessions.cols.events"), fmtCompact(s.events)],
          [t("sessions.cols.duration"), fmtDuration(s.durationMs)],
          [t("sessions.active"), fmtDuration(s.activeMs)],
          [t("sessions.cols.start"), fmtTs(s.startTs)],
        ].map(([k, v]) => (
          <div key={k} className="rounded-xl border border-line bg-surface p-3">
            <div className="text-[11px] text-fg-3">{k}</div>
            <div className="mt-1 text-sm font-semibold tracking-tight">{v}</div>
          </div>
        ))}
      </div>
      <SessionTagsEditor source={row.source} sessionId={row.sessionId} />
      <SessionWorkType source={row.source} sessionId={row.sessionId} />
      <SessionAccount source={row.source} sessionId={row.sessionId} />
      <Segmented<Tab>
        value={tab}
        onChange={setTab}
        ariaLabel={t("sessions.tabs.label")}
        options={[
          { value: "overview", label: t("sessions.tabs.overview") },
          { value: "requests", label: t("sessions.tabs.requests") },
          { value: "code", label: t("sessions.tabs.code") },
          { value: "models", label: t("sessions.tabs.models") },
          { value: "health", label: t("sessions.tabs.health") },
        ]}
      />
      {tab === "overview" && <OverviewTab row={row} det={det} />}
      {tab === "requests" && <RequestsTab det={det} />}
      {tab === "code" && <SessionCode source={row.source} sessionId={row.sessionId} />}
      {tab === "models" && <SessionModels source={row.source} sessionId={row.sessionId} />}
      {tab === "health" && <SessionHealthTab source={row.source} sessionId={row.sessionId} />}
    </div>
  );
}

function OverviewTab({ row, det }: { row: SessionRow; det: SessionDetail | null | undefined }) {
  const { t } = useTranslation();
  const s = det?.session ?? row;
  const minutes = useCallback((): Option => {
    const c = chrome();
    const m = det?.minutes ?? [];
    return {
      grid: { left: 8, right: 12, top: 18, bottom: 4, containLabel: true },
      tooltip: {
        ...tooltipBase(),
        trigger: "axis",
        axisPointer: { type: "shadow", shadowStyle: { color: "rgba(127,127,127,0.08)" } },
        formatter: (ps: { dataIndex: number }[]) => {
          const p = m[ps[0]?.dataIndex ?? 0];
          if (!p) return "";
          const rows = [
            { color: c.accent, label: t("common.cost"), value: fmtMoney(p.cost) },
            { color: "transparent", label: t("common.tokens"), value: fmtTokens(p.tokens) },
          ];
          if (p.gapBefore > 0) rows.push({ color: "transparent", label: t("sessions.gapBefore"), value: fmtDuration(p.gapBefore * 60_000) });
          return tipHtml(fmtTs(p.ts), rows);
        },
      },
      xAxis: categoryAxis(m.map((p) => fmtTs(p.ts, false))),
      yAxis: valueAxis((n) => fmtMoney(n, { compact: true })),
      series: [
        {
          type: "bar",
          barMaxWidth: 10,
          data: m.map((p) => ({ value: p.cost, itemStyle: { color: c.accent, borderRadius: [3, 3, 0, 0] } })),
          // Collapsed idle stretches: a dashed rule with the idle time.
          markLine: {
            symbol: "none",
            silent: true,
            lineStyle: { color: c.text3, type: "dashed", width: 1 },
            label: { ...axisLabel(), position: "end", formatter: (p: { name: string }) => p.name },
            data: m.flatMap((p, i) => (p.gapBefore > 0 ? [{ xAxis: i, name: `⋯ ${fmtDuration(p.gapBefore * 60_000)}` }] : [])),
          },
        },
      ],
    };
  }, [det, t]);

  return (
    <div className="space-y-5">
      <div className="flex flex-wrap gap-1.5">
        {s.hasSubagents && <Badge tone="accent">{t("sessions.subagents")}</Badge>}
        {s.machine && <Badge>{s.machine === IMPORT_MACHINE ? t("interop.importedFromAny") : s.machine}</Badge>}
        <Badge className="font-mono">{s.sessionId.length > 24 ? `${s.sessionId.slice(0, 24)}…` : s.sessionId}</Badge>
      </div>
      {s.projectPath && <div className="break-all font-mono text-[11px] text-fg-3">{s.projectPath}</div>}
      <ContextPanel source={row.source} sessionId={row.sessionId} />
      <Card initial={false} className="p-1" data-testid="minute-chart">
        <CardHeader title={t("sessions.perMinute")} subtitle={t("sessions.perMinuteSub")} className="px-3 pt-2" />
        {det ? <EChart option={minutes} height={200} /> : <Skeleton className="m-3 h-48" />}
      </Card>
      <div>
        <div className="mb-3 text-[13px] font-medium">{t("sessions.models")}</div>
        {det ? (
          <RankList
            items={det.models.map((m) => ({
              key: m.model,
              label: shortModel(m.model),
              color: seriesColor("model", m.model),
              value: m.tokens,
              display: fmtTokens(m.tokens),
              sub: fmtMoney(m.cost),
            }))}
          />
        ) : (
          <Skeleton className="h-20" />
        )}
      </div>
    </div>
  );
}

function RequestsTab({ det }: { det: SessionDetail | null | undefined }) {
  const { t } = useTranslation();
  const ev = useMemo(() => det?.events ?? [], [det]);
  const max = useMemo(() => Math.max(1e-9, ...ev.map((e) => e.cost)), [ev]);
  const parent = useRef<HTMLDivElement>(null);
  const v = useVirtualizer({ count: ev.length, getScrollElement: () => parent.current, estimateSize: () => 34, overscan: 16 });
  if (!det) return <Skeleton className="h-64" />;
  if (ev.length === 0) return <Empty icon={<ListTree size={18} />} title={t("sessions.noRequests")} />;
  const accent = cssColor("var(--accent)");
  return (
    <div data-testid="request-list">
      {det.truncated && <p className="mb-2 text-[11px] text-fg-3">{t("sessions.truncated")}</p>}
      <div className="flex items-center gap-3 border-b border-line px-1 pb-2 text-[11px] font-medium text-fg-3">
        <span className="w-[64px]">{t("sessions.req.time")}</span>
        <span className="flex-1">{t("sessions.req.model")}</span>
        <span className="w-[70px] text-right">{t("sessions.req.tokens")}</span>
        <span className="w-[120px] text-right">{t("sessions.req.cost")}</span>
      </div>
      <div ref={parent} className="h-[420px] overflow-y-auto">
        <div style={{ height: v.getTotalSize(), position: "relative" }}>
          {v.getVirtualItems().map((it) => {
            const e = ev[it.index];
            return (
              <div
                key={it.index}
                className="tabular absolute left-0 flex w-full items-center gap-3 border-b border-line px-1 text-xs"
                style={{ top: it.start, height: it.size }}
                data-testid="request-row"
              >
                <span className="w-[64px] text-fg-3">{fmtTs(e.ts, false)}</span>
                <span className="flex min-w-0 flex-1 items-center gap-1.5 truncate">
                  <Dot color={seriesColor("model", e.model)} />
                  <span className="truncate">{shortModel(e.model)}</span>
                  {e.isSubagent && <GitBranch size={11} className="shrink-0 text-fg-3" aria-label={t("sessions.req.subagent")} />}
                  {e.isFast && <Zap size={11} className="shrink-0 text-fg-3" aria-label={t("sessions.req.fast")} />}
                </span>
                <span className="w-[70px] text-right text-fg-2">{fmtTokens(e.tokens.total)}</span>
                <span className="flex w-[120px] items-center justify-end gap-2">
                  <span className="h-1 w-10 overflow-hidden rounded-full bg-surface-3">
                    <span className="block h-full rounded-full" style={{ width: `${(e.cost / max) * 100}%`, background: accent }} />
                  </span>
                  <span className="w-[56px] text-right font-medium">{fmtMoney(e.cost)}</span>
                </span>
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}

import { useVirtualizer } from "@tanstack/react-virtual";
import { useInfiniteQuery, keepPreviousData } from "@tanstack/react-query";
import { AlertTriangle, ArrowDown, ArrowUp, GitBranch, ListTree, Search } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { PageHeader } from "@/components/layout/AppShell";
import { Card, CardHeader } from "@/components/ui/card";
import { Badge, Dot, Empty, Input, Skeleton } from "@/components/ui/misc";
import { Drawer } from "@/components/ui/overlay";
import { RankList } from "@/components/RankList";
import { EChart } from "@/components/charts/EChart";
import { chrome, tipHtml, tooltipBase, valueAxis, axisLabel } from "@/components/charts/theme";
import { call } from "@/lib/api";
import { useCall, useDash, useFilters } from "@/hooks/api";
import { anomalyText } from "@/components/Insights";
import { ContextPanel } from "@/components/ContextPanel";
import type { Anomaly } from "@/bindings/Anomaly";
import { fmtCompact, fmtDuration, fmtMoney, fmtTs, fmtTokens, shortModel } from "@/lib/format";
import { seriesColor, cssColor } from "@/lib/colors";
import { toolColor, toolName } from "@/lib/tools";
import { cn } from "@/lib/cn";
import type { Option } from "@/components/charts/echarts";
import type { SessionPage } from "@/bindings/SessionPage";
import type { SessionRow } from "@/bindings/SessionRow";
import type { SessionSort } from "@/bindings/SessionSort";
import type { SessionDetail } from "@/bindings/SessionDetail";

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

export default function Sessions() {
  const { t } = useTranslation();
  const filters = useFilters();
  const [sort, setSort] = useState<SessionSort>("start");
  const [asc, setAsc] = useState(false);
  const [search, setSearch] = useState("");
  const [debounced, setDebounced] = useState("");
  const [open, setOpen] = useState<SessionRow | null>(null);
  useEffect(() => {
    const h = setTimeout(() => setDebounced(search), 250);
    return () => clearTimeout(h);
  }, [search]);

  const q = useInfiniteQuery({
    queryKey: ["sessions", filters, sort, asc, debounced],
    enabled: filters !== null,
    initialPageParam: 0,
    placeholderData: keepPreviousData,
    queryFn: ({ pageParam }) =>
      call<SessionPage>("sessions", { filters, query: { sort, ascending: asc, offset: pageParam, limit: PAGE, search: debounced || undefined } }),
    getNextPageParam: (last, all) => {
      const loaded = all.reduce((a, p) => a + p.rows.length, 0);
      return loaded < last.total ? loaded : undefined;
    },
  });
  const rows = useMemo(() => q.data?.pages.flatMap((p) => p.rows) ?? [], [q.data]);
  // Sessions named as the cause of an unusual day get a mark.
  const anomalies = useDash<Anomaly[]>("anomalies", {}, { ignoreDates: true });
  const causes = useMemo(() => {
    const m = new Map<string, Anomaly>();
    for (const a of anomalies.data ?? []) {
      const sref = a.cause?.session;
      if (sref) m.set(`${sref.source}:${sref.sessionId}`, a);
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

  return (
    <>
      <PageHeader
        title={t("sessions.title")}
        subtitle={t("sessions.subtitle", { n: fmtCompact(total) })}
        right={
          <div className="relative w-64">
            <Search size={13} className="absolute left-2.5 top-1/2 -translate-y-1/2 text-fg-3" />
            <Input value={search} onChange={(e) => setSearch(e.target.value)} placeholder={t("sessions.search")} className="pl-8" />
          </div>
        }
      />
      <Card initial="hidden" animate="show" className="overflow-hidden">
        <div className="flex items-center gap-3 border-b border-line px-4 py-2.5 text-[11px] font-medium text-fg-3">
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
                const anomaly = causes.get(`${r.source}:${r.sessionId}`);
                return (
                  <button
                    key={`${r.source}:${r.sessionId}`}
                    onClick={() => setOpen(r)}
                    className="tabular absolute left-0 flex w-full items-center gap-3 border-b border-line px-4 text-left text-xs transition-colors hover:bg-surface-2"
                    style={{ top: it.start, height: it.size }}
                  >
                    <div className="w-[130px] text-fg-2">{fmtTs(r.startTs)}</div>
                    <div className="flex w-[130px] items-center gap-2 truncate">
                      <Dot color={toolColor(r.source)} />
                      <span className="truncate">{toolName(r.source)}</span>
                    </div>
                    <div className="min-w-[140px] flex-1 truncate font-medium text-fg">
                      {r.project ?? <span className="text-fg-3">{t("common.unknown")}</span>}
                      {r.hasSubagents && <GitBranch size={11} className="ml-1.5 inline text-fg-3" aria-label={t("sessions.subagents")} />}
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
                  </button>
                );
              })}
            </div>
          </div>
        )}
      </Card>
      <Drawer open={!!open} onOpenChange={(o) => !o && setOpen(null)} title={open ? `${toolName(open.source)} · ${open.project ?? t("common.unknown")}` : ""}>
        {open && <Detail row={open} />}
      </Drawer>
    </>
  );
}

function Detail({ row }: { row: SessionRow }) {
  const { t } = useTranslation();
  const d = useCall<SessionDetail | null>("session_detail", { source: row.source, sessionId: row.sessionId });
  const det = d.data;
  const option = useCallback((): Option => {
    const c = chrome();
    const ev = det?.events ?? [];
    return {
      grid: { left: 8, right: 12, top: 12, bottom: 4, containLabel: true },
      tooltip: {
        ...tooltipBase(),
        trigger: "item",
        formatter: (p: { dataIndex: number }) => {
          const e = ev[p.dataIndex];
          return tipHtml(fmtTs(e.ts), [
            { color: cssColor(seriesColor("model", e.model)), label: shortModel(e.model), value: fmtTokens(e.tokens.total) },
            { color: "transparent", label: t("common.cost"), value: fmtMoney(e.cost) },
          ]);
        },
      },
      xAxis: { type: "time", axisLabel: { ...axisLabel(), hideOverlap: true }, axisLine: { lineStyle: { color: c.axis } }, splitLine: { show: false } },
      yAxis: valueAxis(fmtTokens),
      series: [
        {
          type: "bar",
          barMaxWidth: 6,
          data: ev.map((e) => ({ value: [e.ts, e.tokens.total], itemStyle: { color: cssColor(seriesColor("model", e.model)), borderRadius: [3, 3, 0, 0], opacity: e.isSubagent ? 0.55 : 1 } })),
        },
      ],
    };
  }, [det, t]);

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
      <div className="flex flex-wrap gap-1.5">
        {s.hasSubagents && <Badge tone="accent">{t("sessions.subagents")}</Badge>}
        {s.machine && <Badge>{s.machine}</Badge>}
        <Badge className="font-mono">{s.sessionId.length > 24 ? `${s.sessionId.slice(0, 24)}…` : s.sessionId}</Badge>
      </div>
      {s.projectPath && <div className="break-all font-mono text-[11px] text-fg-3">{s.projectPath}</div>}
      <ContextPanel source={row.source} sessionId={row.sessionId} />
      <Card initial={false} className="p-1">
        <CardHeader title={t("sessions.timeline")} subtitle={det?.truncated ? t("sessions.truncated") : undefined} className="px-3 pt-2" />
        {det ? <EChart option={option} height={200} /> : <Skeleton className="m-3 h-48" />}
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

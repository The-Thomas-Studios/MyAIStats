import { Flame, CalendarCheck, Crown, Layers } from "lucide-react";
import { useCallback, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { useDisabledTools } from "@/components/TurnOn";
import { PageHeader } from "@/components/layout/AppShell";
import { Card, CardHeader, Grid } from "@/components/ui/card";
import { Empty, Skeleton } from "@/components/ui/misc";
import { Button } from "@/components/ui/button";
import { StatTile, Delta } from "@/components/StatTile";
import { RankList } from "@/components/RankList";
import { AnomalyBanner, ForecastCard } from "@/components/Insights";
import { YearOverYearCard } from "@/components/Compare";
import { SavingsCard } from "@/pages/Savings";
import { ChartCard, Legend } from "@/components/charts/ChartCard";
import { stackedColumns } from "@/components/charts/builders";
import { useAppInfo, useDash } from "@/hooks/api";
import { DetailDrawer, type Focus } from "@/components/DetailDrawer";
import { fmtCompact, fmtDay, fmtDayLong, fmtDuration, fmtMoney, fmtTokens, shortModel } from "@/lib/format";
import { bucketLabel, toSeries } from "@/lib/series";
import { seriesColor } from "@/lib/colors";
import { toolName } from "@/lib/tools";
import type { Overview as OverviewT } from "@/bindings/Overview";
import type { SplitSeries } from "@/bindings/SplitSeries";
import type { BreakdownRow } from "@/bindings/BreakdownRow";

export default function Overview() {
  const { t } = useTranslation();
  const disabled = useDisabledTools();
  const nav = useNavigate();
  const info = useAppInfo();
  const ov = useDash<OverviewT>("overview");
  const split = useDash<SplitSeries>("split_series", { granularity: "day", dimension: "source", metric: "tokens", top: 8 });
  const tools = useDash<BreakdownRow[]>("breakdown", { dimension: "source" });
  const models = useDash<BreakdownRow[]>("breakdown", { dimension: "model" });
  const [focus, setFocus] = useState<Focus | null>(null);
  const o = ov.data;
  const loading = !o;

  const series = useMemo(() => (split.data ? toSeries(split.data, t("common.other"), t("common.unknown")) : []), [split.data, t]);
  const option = useCallback(() => {
    const labels = split.data?.buckets.map((b) => bucketLabel(b, "day")) ?? [];
    return stackedColumns(labels, series, fmtTokens, { total: t("common.total") });
  }, [split.data, series, t]);

  if (info.data && info.data.events === 0) {
    return (
      <>
        <PageHeader title={t("nav.overview")} />
        <Card className="mt-8">
          <Empty
            icon={<Layers size={18} />}
            title={t(disabled?.all ? "overview.empty.offTitle" : "overview.empty.title")}
            body={disabled?.all ? t("turnOn.sources", { what: t("overview.empty.anyTool") }) : t("overview.empty.body")}
            action={
              <Button variant="primary" onClick={() => nav("/sources")}>
                {t("overview.empty.action")}
              </Button>
            }
          />
        </Card>
      </>
    );
  }

  return (
    <>
      <PageHeader
        title={t("overview.title")}
        subtitle={o?.firstDay != null ? t("overview.since", { date: fmtDayLong(o.firstDay) }) : undefined}
      />
      <AnomalyBanner />
      <Grid className="grid-cols-2 xl:grid-cols-4">
        {(["today", "week", "month"] as const).map((k) => (
          <StatTile
            key={k}
            loading={loading}
            label={t(`overview.cards.${k}`)}
            value={o?.[k].tokens ?? 0}
            format={fmtTokens}
            sub={<span className="tabular">{fmtMoney(o?.[k].cost ?? 0)}</span>}
            delta={o && <Delta now={o[k].tokens} prev={o[k].prevTokens} label={t(`overview.vs.${k}`)} />}
            spark={k === "month" ? o?.month.spark : o?.last30.slice(k === "today" ? -14 : -7).map((d) => d.tokens)}
            onClick={o ? () => setFocus({ kind: "period", title: t(`overview.cards.${k}`), from: o[k].fromDay, to: o[k].toDay }) : undefined}
          />
        ))}
        <StatTile
          loading={loading}
          label={t("overview.cards.all")}
          value={o?.allTime.tokens.total ?? 0}
          format={fmtTokens}
          sub={
            <>
              <span className="tabular">{fmtMoney(o?.allTime.cost ?? 0, { compact: true })}</span>
              <span className="text-fg-3">{t("overview.sessions", { count: o?.sessions ?? 0, n: fmtCompact(o?.sessions ?? 0) })}</span>
            </>
          }
          spark={o?.last30.map((d) => d.tokens)}
          onClick={o?.firstDay != null ? () => setFocus({ kind: "period", title: t("overview.cards.all"), from: o.firstDay!, to: o.today.toDay }) : undefined}
        />
      </Grid>

      <Grid className="mt-4 grid-cols-1 xl:grid-cols-3">
        <ChartCard
          className="xl:col-span-2"
          name="tokens-by-tool"
          title={t("overview.chart.title")}
          subtitle={t("overview.chart.subtitle")}
          height={280}
          loading={!split.data}
          fetching={split.isFetching}
          option={option}
          legend={series.length > 1 ? <Legend items={series} /> : undefined}
          table={
            split.data
              ? {
                  columns: [t("common.date"), ...series.map((s) => s.label)],
                  rows: split.data.buckets.map((b, i) => [fmtDay(b), ...series.map((s) => Math.round(s.values[i]))]),
                }
              : null
          }
        />
        <Card className="flex flex-col">
          <CardHeader title={t("overview.highlights")} />
          <div className="grid flex-1 grid-cols-2 grid-rows-2 gap-2.5 p-4 pt-3">
            {loading ? (
              <Skeleton className="col-span-2 row-span-2 h-full min-h-40" />
            ) : (
              <>
                <Highlight icon={<Flame size={14} />} label={t("overview.streak")} value={t("units.days", { count: Number(o.streaks.current) })} sub={t("overview.longest", { n: o.streaks.longest })} onClick={() => nav("/time")} />
                <Highlight
                  icon={<CalendarCheck size={14} />}
                  label={t("overview.activeDays")}
                  value={fmtCompact(Number(o.streaks.activeDays))}
                  sub={o.firstDay != null ? t("overview.since", { date: fmtDay(o.firstDay, { month: "short", year: "numeric" }) }) : ""}
                  onClick={() => nav("/time")}
                />
                <Highlight
                  icon={<Crown size={14} />}
                  label={t("overview.busiestDay")}
                  value={o.mostActiveDay ? fmtTokens(o.mostActiveDay.tokens) : "—"}
                  sub={o.mostActiveDay ? fmtDayLong(o.mostActiveDay.day) : ""}
                  onClick={o.mostActiveDay ? () => setFocus({ kind: "period", title: fmtDayLong(o.mostActiveDay!.day), from: o.mostActiveDay!.day, to: o.mostActiveDay!.day }) : undefined}
                />
                <Highlight
                  icon={<Layers size={14} />}
                  label={t("overview.priciestSession")}
                  value={o.mostExpensiveSession ? fmtMoney(o.mostExpensiveSession.cost) : "—"}
                  sub={
                    o.mostExpensiveSession
                      ? `${toolName(o.mostExpensiveSession.source)} · ${fmtDuration(o.mostExpensiveSession.durationMs)}`
                      : ""
                  }
                  onClick={o.mostExpensiveSession ? () => setFocus({ kind: "session", row: o.mostExpensiveSession! }) : undefined}
                />
              </>
            )}
          </div>
        </Card>
      </Grid>

      <Grid className="mt-4 grid-cols-1 lg:grid-cols-3">
        <ForecastCard />
        <Card>
          <CardHeader title={t("overview.topTools")} subtitle={t("overview.inRange")} right={<Button variant="ghost" size="sm" onClick={() => nav("/tools")}>{t("common.more")}</Button>} />
          <div className="p-5 pt-4">
            {!tools.data ? (
              <Skeleton className="h-40" />
            ) : tools.data.length === 0 ? (
              <p className="py-8 text-center text-xs text-fg-3">{t("common.noData")}</p>
            ) : (
              <RankList
                onSelect={(k) => setFocus({ kind: "source", key: k })}
                items={tools.data.slice(0, 6).map((r) => ({
                  key: r.key,
                  label: toolName(r.key),
                  color: seriesColor("source", r.key),
                  value: r.tokens.total,
                  display: fmtTokens(r.tokens.total),
                  sub: fmtMoney(r.cost),
                }))}
              />
            )}
          </div>
        </Card>
        <Card>
          <CardHeader title={t("overview.topModels")} subtitle={t("overview.inRange")} right={<Button variant="ghost" size="sm" onClick={() => nav("/tools")}>{t("common.more")}</Button>} />
          <div className="p-5 pt-4">
            {!models.data ? (
              <Skeleton className="h-40" />
            ) : models.data.length === 0 ? (
              <p className="py-8 text-center text-xs text-fg-3">{t("common.noData")}</p>
            ) : (
              <RankList
                onSelect={(k) => setFocus({ kind: "model", key: k })}
                items={models.data.slice(0, 6).map((r) => ({
                  key: r.key,
                  label: shortModel(r.key),
                  color: seriesColor("model", r.key),
                  value: r.tokens.total,
                  display: fmtTokens(r.tokens.total),
                  sub: fmtMoney(r.cost),
                }))}
              />
            )}
          </div>
        </Card>
      </Grid>

      <Grid className="mt-4 grid-cols-1 lg:grid-cols-2">
        <SavingsCard />
        <YearOverYearCard />
      </Grid>
      <DetailDrawer focus={focus} onClose={() => setFocus(null)} />
    </>
  );
}

function Highlight({ icon, label, value, sub, onClick }: { icon: React.ReactNode; label: string; value: string; sub: string; onClick?: () => void }) {
  return (
    <button
      onClick={onClick}
      disabled={!onClick}
      className="group flex flex-col justify-between rounded-xl border border-line/60 bg-surface-2/40 p-4 text-left transition-colors enabled:hover:border-line enabled:hover:bg-surface-2 disabled:cursor-default"
    >
      <div className="flex items-center gap-1.5 text-[11px] text-fg-3">
        <span className="text-accent">{icon}</span>
        {label}
      </div>
      <div>
        <div className="text-xl font-semibold tracking-tight">{value}</div>
        <div className="mt-0.5 truncate text-[11px] text-fg-3">{sub}</div>
      </div>
    </button>
  );
}

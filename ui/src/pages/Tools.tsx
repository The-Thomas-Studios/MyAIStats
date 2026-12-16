import { ArrowRightLeft, Crown, TrendingUp } from "lucide-react";
import { useCallback, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { PageHeader } from "@/components/layout/AppShell";
import { Card, CardHeader, Grid } from "@/components/ui/card";
import { Segmented } from "@/components/ui/segmented";
import { Dot, Skeleton } from "@/components/ui/misc";
import { ChartCard, Legend } from "@/components/charts/ChartCard";
import { stackedColumns, lines } from "@/components/charts/builders";
import { useDash } from "@/hooks/api";
import { useFilterStore } from "@/store/filters";
import { fmtCompact, fmtDay, fmtMoney, fmtMonth, fmtPercent, fmtTokens } from "@/lib/format";
import { bucketLabel, dimLabel, toSeries } from "@/lib/series";
import { seriesColor } from "@/lib/colors";
import { motion } from "motion/react";
import { cn } from "@/lib/cn";
import type { Dimension } from "@/bindings/Dimension";
import type { Metric } from "@/bindings/Metric";
import type { Preferences } from "@/bindings/Preferences";
import type { BreakdownRow } from "@/bindings/BreakdownRow";
import type { Insight } from "@/bindings/Insight";
import type { WorkTypes } from "@/bindings/WorkTypes";
import { tagColor, tagLabel, useTagMap } from "@/components/Tags";
import { CloudCard } from "@/components/Cloud";
import { cssColor } from "@/lib/colors";

export default function Tools() {
  const { t } = useTranslation();
  const [dim, setDim] = useState<Dimension>("source");
  const [metric, setMetric] = useState<Metric>("tokens");
  const [share, setShare] = useState<"abs" | "share">("abs");
  const prefs = useDash<Preferences>("preferences", { dimension: dim, metric });
  const rows = useDash<BreakdownRow[]>("breakdown", { dimension: dim });
  const toggle = useFilterStore((s) => s.toggle);
  const fmt = useMemo(() => (metric === "cost" ? (n: number) => fmtMoney(n) : metric === "events" ? fmtCompact : fmtTokens), [metric]);
  const other = t("common.other");
  const unknown = t("common.unknown");

  const series = useMemo(() => (prefs.data ? toSeries(prefs.data.series, other, unknown) : []), [prefs.data, other, unknown]);
  const shareSeries = useMemo(() => {
    const n = series[0]?.values.length ?? 0;
    const totals = Array.from({ length: n }, (_, i) => series.reduce((a, s) => a + s.values[i], 0));
    return series.map((s) => ({ ...s, values: s.values.map((v, i) => (totals[i] > 0 ? v / totals[i] : 0)) }));
  }, [series]);
  const labels = useMemo(() => prefs.data?.series.buckets.map((b) => bucketLabel(b, "month")) ?? [], [prefs.data]);
  const option = useCallback(
    () =>
      share === "share"
        ? lines(labels, shareSeries, (n) => fmtPercent(n), { area: true, stack: true, percent: true })
        : stackedColumns(labels, series, fmt, { total: t("common.total") }),
    [labels, series, shareSeries, share, fmt, t],
  );
  const dimKey = dim === "source" ? "sources" : "models";

  return (
    <>
      <PageHeader
        title={t("tools.title")}
        subtitle={t("tools.subtitle")}
        right={
          <>
            <Segmented<Dimension> value={dim} onChange={setDim} options={[{ value: "source", label: t("tools.dim.source") }, { value: "model", label: t("tools.dim.model") }]} />
            <Segmented<Metric>
              value={metric}
              onChange={setMetric}
              options={(["tokens", "cost", "events"] as Metric[]).map((m) => ({ value: m, label: t(`tools.metric.${m}`) }))}
            />
          </>
        }
      />
      <Grid className="grid-cols-1 xl:grid-cols-3">
        <ChartCard
          className="xl:col-span-2"
          name={`preferences-${dim}-${metric}`}
          title={t("tools.chart.title")}
          subtitle={t("tools.chart.subtitle")}
          height={320}
          loading={!prefs.data}
          fetching={prefs.isFetching}
          option={option}
          legend={<Legend items={series} />}
          right={<Segmented size="sm" value={share} onChange={setShare} options={[{ value: "abs", label: t("tools.abs") }, { value: "share", label: t("tools.share") }]} />}
          table={
            prefs.data
              ? {
                  columns: [t("common.month"), ...series.map((s) => s.label)],
                  rows: prefs.data.series.buckets.map((b, i) => [fmtMonth(b), ...series.map((s) => (metric === "cost" ? s.values[i].toFixed(2) : Math.round(s.values[i])))]),
                }
              : null
          }
        />
        <Card>
          <CardHeader title={t("tools.insights.title")} subtitle={t("tools.insights.subtitle")} />
          <div className="space-y-2.5 p-5 pt-4">
            {!prefs.data ? (
              <Skeleton className="h-48" />
            ) : prefs.data.insights.length === 0 ? (
              <p className="py-6 text-center text-xs text-fg-3">{t("tools.insights.none")}</p>
            ) : (
              prefs.data.insights.map((ins, i) => <InsightRow key={i} ins={ins} dim={dim} i={i} />)
            )}
          </div>
        </Card>
      </Grid>

      <Grid className="mt-4">
        <Card>
          <CardHeader title={t(`tools.table.${dim}`)} subtitle={t("tools.table.subtitle")} />
          <div className="overflow-x-auto p-2 pt-3">
            {!rows.data ? (
              <Skeleton className="m-3 h-40" />
            ) : (
              <table className="tabular w-full text-xs">
                <thead>
                  <tr className="text-fg-3">
                    <th className="px-3 py-2 text-left font-medium">{t(dim === "source" ? "common.tool" : "common.model")}</th>
                    <th className="px-3 py-2 text-right font-medium">{t("common.tokens")}</th>
                    <th className="px-3 py-2 text-right font-medium">{t("common.cost")}</th>
                    <th className="px-3 py-2 text-right font-medium">{t("common.sessions")}</th>
                    <th className="px-3 py-2 text-right font-medium">{t("common.events")}</th>
                    <th className="w-[22%] px-3 py-2 text-left font-medium">{t("common.share")}</th>
                    <th className="px-3 py-2 text-right font-medium">{t("common.lastUsed")}</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.data.map((r, i) => (
                    <motion.tr
                      key={r.key}
                      initial={{ opacity: 0, y: 4 }}
                      animate={{ opacity: 1, y: 0 }}
                      transition={{ delay: Math.min(i, 20) * 0.02 }}
                      onClick={() => toggle(dimKey, r.key)}
                      className="cursor-pointer border-t border-line transition-colors hover:bg-surface-2"
                    >
                      <td className="px-3 py-2.5">
                        <span className="flex items-center gap-2">
                          <Dot color={seriesColor(dim, r.key)} />
                          <span className="font-medium text-fg">{dimLabel(dim, r.key, "", unknown)}</span>
                        </span>
                      </td>
                      <td className="px-3 py-2.5 text-right">{fmtTokens(r.tokens.total)}</td>
                      <td className="px-3 py-2.5 text-right">{fmtMoney(r.cost)}</td>
                      <td className="px-3 py-2.5 text-right text-fg-2">{fmtCompact(r.sessions)}</td>
                      <td className="px-3 py-2.5 text-right text-fg-2">{fmtCompact(r.events)}</td>
                      <td className="px-3 py-2.5">
                        <div className="flex items-center gap-2">
                          <div className="h-1.5 flex-1 overflow-hidden rounded-full bg-surface-3">
                            <motion.div
                              className="h-full rounded-full"
                              style={{ background: seriesColor(dim, r.key) }}
                              initial={{ width: 0 }}
                              animate={{ width: `${r.share * 100}%` }}
                              transition={{ type: "spring", stiffness: 90, damping: 20 }}
                            />
                          </div>
                          <span className="w-10 text-right text-fg-3">{fmtPercent(r.share)}</span>
                        </div>
                      </td>
                      <td className="px-3 py-2.5 text-right text-fg-3">{fmtDay(r.lastDay)}</td>
                    </motion.tr>
                  ))}
                </tbody>
              </table>
            )}
          </div>
        </Card>
      </Grid>
      <Grid className="mt-4">
        <CloudCard />
      </Grid>
      <WorkTypesCard />
    </>
  );
}

/** Cost by work type (session tags); untagged sessions form their own row. */
function WorkTypesCard() {
  const { t } = useTranslation();
  const q = useDash<WorkTypes>("work_types", { granularity: "month" });
  const map = useTagMap();
  const toggleTag = useFilterStore((s) => s.toggleTag);
  const rows = useMemo(
    () =>
      (q.data?.rows ?? []).map((r) => {
        const tag = r.tagId == null ? undefined : map.get(r.tagId);
        return {
          ...r,
          key: r.tagId == null ? "none" : String(r.tagId),
          label: tag ? tagLabel(t, tag) : t("tags.workTypes.untagged"),
          color: tag ? cssColor(tagColor(tag)) : cssColor("var(--s-other)"),
        };
      }),
    [q.data, map, t],
  );
  const labels = useMemo(() => q.data?.buckets.map((b) => bucketLabel(b, "month")) ?? [], [q.data]);
  const option = useCallback(
    () => stackedColumns(labels, rows.map((r) => ({ key: r.key, label: r.label, color: r.color, values: r.series })), (n) => fmtMoney(n), { total: t("common.total") }),
    [labels, rows, t],
  );
  const tagged = rows.filter((r) => r.tagId != null);
  return (
    <Grid className="mt-4 grid-cols-1 xl:grid-cols-3">
      <ChartCard
        className="xl:col-span-2"
        name="work-types"
        title={t("tags.workTypes.title")}
        subtitle={t("tags.workTypes.subtitle")}
        height={280}
        loading={!q.data}
        fetching={q.isFetching}
        option={option}
        legend={<Legend items={rows.map((r) => ({ key: r.key, label: r.label, color: r.color, values: r.series }))} />}
        table={
          q.data
            ? {
                columns: [t("common.month"), ...rows.map((r) => r.label)],
                rows: q.data.buckets.map((b, i) => [fmtMonth(b), ...rows.map((r) => r.series[i].toFixed(2))]),
              }
            : null
        }
      />
      <Card data-testid="work-types">
        <CardHeader title={t("tags.workTypes.table")} subtitle={t("tags.workTypes.multi")} />
        <div className="p-2 pt-3">
          {!q.data ? (
            <Skeleton className="m-3 h-40" />
          ) : tagged.length === 0 ? (
            <p className="px-3 py-8 text-center text-xs leading-relaxed text-fg-3">{t("tags.workTypes.empty")}</p>
          ) : (
            <table className="tabular w-full text-xs">
              <thead>
                <tr className="text-fg-3">
                  <th className="px-3 py-2 text-left font-medium">{t("tags.workTypes.type")}</th>
                  <th className="px-3 py-2 text-right font-medium">{t("common.sessions")}</th>
                  <th className="px-3 py-2 text-right font-medium">{t("common.cost")}</th>
                  <th className="px-3 py-2 text-right font-medium">{t("tags.workTypes.avg")}</th>
                </tr>
              </thead>
              <tbody>
                {rows.map((r) => (
                  <tr
                    key={r.key}
                    onClick={() => r.tagId != null && toggleTag(r.tagId)}
                    className={cn("border-t border-line transition-colors", r.tagId != null && "cursor-pointer hover:bg-surface-2")}
                  >
                    <td className="px-3 py-2.5">
                      <span className="flex items-center gap-2">
                        <Dot color={r.color} />
                        <span className={cn("font-medium", r.tagId == null ? "text-fg-3" : "text-fg")}>{r.label}</span>
                      </span>
                    </td>
                    <td className="px-3 py-2.5 text-right text-fg-2">{fmtCompact(r.sessions)}</td>
                    <td className="px-3 py-2.5 text-right">{fmtMoney(r.cost)}</td>
                    <td className="px-3 py-2.5 text-right text-fg-2">{fmtMoney(r.avgCost)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      </Card>
    </Grid>
  );
}

function InsightRow({ ins, dim, i }: { ins: Insight; dim: Dimension; i: number }) {
  const { t } = useTranslation();
  const unknown = t("common.unknown");
  const name = dimLabel(dim, ins.key, t("common.other"), unknown);
  const Icon = ins.kind === "dominant_shift" ? ArrowRightLeft : ins.kind === "rising" ? TrendingUp : Crown;
  return (
    <motion.div
      initial={{ opacity: 0, x: 8 }}
      animate={{ opacity: 1, x: 0 }}
      transition={{ delay: 0.1 + i * 0.07 }}
      className="flex gap-3 rounded-xl border border-line bg-bg-elev p-3"
    >
      <div className="grid h-7 w-7 shrink-0 place-items-center rounded-lg bg-surface-3 text-accent">
        <Icon size={14} />
      </div>
      <div className="min-w-0 text-xs leading-relaxed">
        <div className="text-fg">
          {t(`tools.insights.${ins.kind}`, {
            name,
            prev: ins.previousKey ? dimLabel(dim, ins.previousKey, t("common.other"), unknown) : "",
            share: fmtPercent(ins.share),
          })}
        </div>
        <div className="mt-0.5 text-fg-3">
          {ins.fromBucket === ins.toBucket ? fmtMonth(ins.fromBucket) : `${fmtMonth(ins.fromBucket)} – ${fmtMonth(ins.toBucket)}`}
        </div>
      </div>
    </motion.div>
  );
}

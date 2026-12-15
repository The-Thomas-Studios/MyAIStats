import { useCallback, useMemo } from "react";
import { useTranslation } from "react-i18next";
import { ChartCard } from "@/components/charts/ChartCard";
import { categoryAxis, chrome, tipHtml, tooltipBase, valueAxis } from "@/components/charts/theme";
import type { Option } from "@/components/charts/echarts";
import { useDash } from "@/hooks/api";
import { cssColor } from "@/lib/colors";
import { fmtDay, fmtDayLong, fmtDuration } from "@/lib/format";
import { toolColor, toolName } from "@/lib/tools";
import type { ActiveHours } from "@/bindings/ActiveHours";

const HOUR = 3_600_000;

/** Active time per day: requests less than 15 minutes apart, all tools together. */
export function ActiveHoursCard() {
  const { t } = useTranslation();
  const q = useDash<ActiveHours>("active_hours");
  const a = q.data;
  const labels = useMemo(() => (a?.days ?? []).map((d) => fmtDay(d.day)), [a]);
  const hours = (ms: number) => t("time.active.h", { v: (ms / HOUR).toFixed(ms < 10 * HOUR ? 1 : 0) });
  const option = useCallback((): Option => {
    const c = chrome();
    const days = a?.days ?? [];
    return {
      grid: { left: 8, right: 12, top: 12, bottom: 4, containLabel: true },
      tooltip: {
        ...tooltipBase(),
        trigger: "axis",
        axisPointer: { type: "shadow", shadowStyle: { color: "rgba(127,127,127,0.08)" } },
        formatter: (ps: { dataIndex: number }[]) => {
          const d = days[ps[0]?.dataIndex ?? 0];
          if (!d) return "";
          return tipHtml(
            fmtDayLong(d.day),
            d.bySource.map(([s, ms]) => ({ color: cssColor(toolColor(s)), label: toolName(s), value: fmtDuration(ms) })),
            { color: "transparent", label: t("time.active.total"), value: fmtDuration(d.activeMs) },
          );
        },
      },
      xAxis: categoryAxis(labels),
      yAxis: valueAxis((v) => t("time.active.h", { v: Math.round(v * 10) / 10 })),
      series: [
        {
          type: "bar",
          name: t("time.active.total"),
          data: days.map((d) => Math.round((d.activeMs / HOUR) * 100) / 100),
          barMaxWidth: 24,
          barCategoryGap: "28%",
          itemStyle: { color: cssColor("var(--s1)"), borderRadius: [4, 4, 0, 0], borderColor: c.surface },
          emphasis: { itemStyle: { opacity: 0.85 } },
        },
      ],
    };
  }, [a, labels, t]);
  const subtitle = a && a.days.length > 0
    ? t("time.active.subtitle", { avg: fmtDuration(a.avgMs), max: fmtDuration(a.maxMs), day: a.maxDay != null ? fmtDay(a.maxDay) : "" })
    : t("time.active.subtitleEmpty");
  return (
    <ChartCard
      name="active-hours"
      title={t("time.active.title")}
      subtitle={subtitle}
      height={220}
      loading={!a}
      fetching={q.isFetching}
      option={option}
      empty={<span className="text-xs text-fg-3">{t("time.active.empty")}</span>}
      right={a && a.totalMs > 0 ? <span className="tabular text-xs text-fg-2" data-testid="active-total">{hours(a.totalMs)}</span> : undefined}
      table={
        a && a.days.length > 0
          ? {
              columns: [t("common.date"), t("time.active.hours"), t("time.active.sessions")],
              rows: a.days.map((d) => [fmtDayLong(d.day), Math.round((d.activeMs / HOUR) * 100) / 100, d.sessions]),
            }
          : null
      }
    />
  );
}

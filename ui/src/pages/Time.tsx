import { Clock3, Coffee, Flame, Moon, Sun, Sunrise, Sunset, Timer, Trophy } from "lucide-react";
import { motion } from "motion/react";
import { useCallback, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { PageHeader } from "@/components/layout/AppShell";
import { Card, CardHeader, Grid } from "@/components/ui/card";
import { Segmented } from "@/components/ui/segmented";
import { Skeleton } from "@/components/ui/misc";
import { StatTile } from "@/components/StatTile";
import { ChartCard } from "@/components/charts/ChartCard";
import { heatmap, sequentialRamp, stackedColumns } from "@/components/charts/builders";
import { chrome, tipHtml, tooltipBase, axisLabel } from "@/components/charts/theme";
import { useCall, useDash, useSettings } from "@/hooks/api";
import { anomalyText } from "@/components/Insights";
import { ActiveHoursCard } from "@/components/ActiveHours";
import { WaitingCard } from "@/components/Pace";
import type { Anomaly } from "@/bindings/Anomaly";
import { dayToIso } from "@/lib/days";
import { cssColor } from "@/lib/colors";
import { fmtDay, fmtDayLong, fmtDuration, fmtTokens } from "@/lib/format";
import { toolName } from "@/lib/tools";
import type { Option } from "@/components/charts/echarts";
import type { TimePatterns } from "@/bindings/TimePatterns";

const CHRONO_ICONS: Record<string, typeof Moon> = {
  night_owl: Moon,
  early_bird: Sunrise,
  nine_to_five: Coffee,
  evening: Sunset,
  around_the_clock: Clock3,
  none: Sun,
};

export default function Time() {
  const { t, i18n } = useTranslation();
  const [year, setYear] = useState<number | undefined>(undefined);
  const tp = useDash<TimePatterns>("time_patterns", { year });
  const weekStartsMonday = useSettings().data?.weekStartsMonday ?? true;
  const d = tp.data;
  const shownYear = d?.year ?? new Date().getFullYear();
  const anomalies = useCall<Anomaly[]>("anomalies", {
    filters: { fromDay: Date.UTC(shownYear, 0, 1) / 86_400_000, toDay: Date.UTC(shownYear, 11, 31) / 86_400_000 },
  });

  const weekdays = useMemo(() => {
    const base = new Date(Date.UTC(2024, 0, 1)); // a Monday
    return Array.from({ length: 7 }, (_, i) =>
      new Intl.DateTimeFormat(i18n.language, { weekday: "short", timeZone: "UTC" }).format(new Date(base.getTime() + i * 86_400_000)),
    );
  }, [i18n.language]);
  const hours = useMemo(() => Array.from({ length: 24 }, (_, h) => String(h).padStart(2, "0")), []);

  const calendarOption = useCallback((): Option => {
    const c = chrome();
    const ramp = sequentialRamp();
    const y = d?.year ?? new Date().getFullYear();
    const data = (d?.calendar ?? []).map((v) => [dayToIso(v.day), v.tokens]);
    const max = Math.max(1, ...(d?.calendar ?? []).map((v) => v.tokens));
    const marks = (anomalies.data ?? []).filter((a) => a.tool === null);
    return {
      tooltip: {
        ...tooltipBase(),
        formatter: (p: { seriesIndex: number; dataIndex: number; value: [string, number] }) => {
          if (p.seriesIndex === 1) {
            const a = marks[p.dataIndex];
            return tipHtml(fmtDayLong(a.day), [{ color: c.accent, label: t("anomaly.title"), value: `${a.ratio >= 10 ? Math.round(a.ratio) : a.ratio.toFixed(1)}×` }]) +
              `<div style="max-width:260px;white-space:normal;margin-top:4px;font-size:11px">${escapeHtml(anomalyText(t, a))}</div>`;
          }
          return tipHtml(fmtDayLong(Math.floor(Date.parse(p.value[0]) / 86_400_000)), [{ color: ramp[3], label: t("common.tokens"), value: fmtTokens(p.value[1]) }]);
        },
      },
      visualMap: { show: false, min: 0, max, inRange: { color: ramp.slice(1) } },
      calendar: {
        top: 22,
        left: 34,
        right: 8,
        bottom: 4,
        range: String(y),
        cellSize: ["auto", 14],
        splitLine: { show: false },
        itemStyle: { color: c.surface2, borderColor: c.surface, borderWidth: 3 },
        yearLabel: { show: false },
        dayLabel: { ...axisLabel(), firstDay: weekStartsMonday ? 1 : 0, nameMap: [weekdays[6], ...weekdays.slice(0, 6)].map((w) => w.slice(0, 2)) },
        monthLabel: { ...axisLabel(), nameMap: Array.from({ length: 12 }, (_, m) => new Intl.DateTimeFormat(i18n.language, { month: "short" }).format(new Date(2024, m, 1))) },
      },
      series: [
        { type: "heatmap", coordinateSystem: "calendar", data, itemStyle: { borderRadius: 3 } },
        {
          type: "scatter",
          coordinateSystem: "calendar",
          symbol: "circle",
          symbolSize: 13,
          itemStyle: { color: "transparent", borderColor: cssColor("var(--serious)"), borderWidth: 2 },
          data: marks.map((a) => [dayToIso(a.day), a.spend]),
          z: 3,
        },
      ],
    };
  }, [d, t, weekdays, i18n.language, weekStartsMonday, anomalies.data]);

  const hourDowOption = useCallback(() => {
    const data: [number, number, number][] = [];
    d?.hourDow.forEach((row, wd) => row.forEach((v, h) => data.push([h, wd, v])));
    return heatmap(hours, weekdays, data, fmtTokens);
  }, [d, hours, weekdays]);

  const hourOption = useCallback(
    () => stackedColumns(hours, [{ key: "h", label: t("common.tokens"), color: "var(--s1)", values: d?.hours ?? [] }], fmtTokens, { splitNumber: 2 }),
    [d, hours, t],
  );
  const dowOption = useCallback(
    () => stackedColumns(weekdays, [{ key: "w", label: t("common.tokens"), color: "var(--s1)", values: d?.weekday ?? [] }], fmtTokens, { splitNumber: 2 }),
    [d, weekdays, t],
  );

  const chrono = d?.chronotype ?? "none";
  const ChronoIcon = CHRONO_ICONS[chrono] ?? Sun;
  const peakHour = d ? d.hours.indexOf(Math.max(...d.hours)) : 0;

  return (
    <>
      <PageHeader
        title={t("time.title")}
        subtitle={t("time.subtitle")}
        right={
          d && d.years.length > 1 ? (
            <Segmented<string>
              value={String(d.year)}
              onChange={(v) => setYear(Number(v))}
              options={[...d.years].reverse().map((y) => ({ value: String(y), label: String(y) }))}
            />
          ) : undefined
        }
      />
      <Grid className="grid-cols-1 xl:grid-cols-3">
        <Card className="relative overflow-hidden xl:row-span-2">
          <div className="pointer-events-none absolute -right-10 -top-10 h-44 w-44 rounded-full bg-accent/20 blur-3xl" />
          <CardHeader title={t("time.chronotype.title")} />
          <div className="p-5 pt-3">
            {!d ? (
              <Skeleton className="h-40" />
            ) : (
              <>
                <motion.div
                  initial={{ rotate: -20, scale: 0.6, opacity: 0 }}
                  animate={{ rotate: 0, scale: 1, opacity: 1 }}
                  transition={{ type: "spring", stiffness: 200, damping: 14 }}
                  className="grid h-14 w-14 place-items-center rounded-2xl border border-accent/30 bg-accent/10 text-accent"
                >
                  <ChronoIcon size={26} />
                </motion.div>
                <div className="mt-4 text-xl font-semibold tracking-tight">{t(`time.chronotype.${chrono}.name`)}</div>
                <p className="mt-1.5 text-[13px] leading-relaxed text-fg-2">{t(`time.chronotype.${chrono}.body`)}</p>
                {chrono !== "none" && <p className="mt-3 text-xs text-fg-3">{t("time.peakHour", { hour: `${String(peakHour).padStart(2, "0")}:00` })}</p>}
              </>
            )}
          </div>
        </Card>
        <StatTile
          loading={!d}
          icon={<Flame size={13} className="text-accent" />}
          label={t("time.streak.current")}
          value={Number(d?.streaks.current ?? 0)}
          format={(n) => t("units.days", { count: Math.round(n) })}
          sub={<span className="text-fg-3">{t("time.streak.active", { n: d?.streaks.activeDays ?? 0 })}</span>}
        />
        <StatTile
          loading={!d}
          icon={<Trophy size={13} className="text-accent" />}
          label={t("time.streak.longest")}
          value={Number(d?.streaks.longest ?? 0)}
          format={(n) => t("units.days", { count: Math.round(n) })}
          sub={
            <span className="text-fg-3">
              {d?.streaks.longestFrom != null && d.streaks.longestTo != null ? `${fmtDay(d.streaks.longestFrom)} – ${fmtDay(d.streaks.longestTo)}` : "—"}
            </span>
          }
        />
        <StatTile
          loading={!d}
          icon={<Timer size={13} className="text-accent" />}
          label={t("time.session.avg")}
          value={d?.sessionAvgMs ?? 0}
          format={fmtDuration}
          sub={<span className="text-fg-3">{t("time.session.median", { v: fmtDuration(d?.sessionMedianMs ?? 0) })}</span>}
        />
        <StatTile
          loading={!d}
          icon={<Clock3 size={13} className="text-accent" />}
          label={t("time.session.longest")}
          value={d?.longestSession?.durationMs ?? 0}
          format={fmtDuration}
          sub={<span className="truncate text-fg-3">{d?.longestSession ? `${toolName(d.longestSession.source)} · ${d.longestSession.project ?? ""}` : "—"}</span>}
        />
      </Grid>

      <Grid className="mt-4">
        <ChartCard
          name={`calendar-${d?.year ?? ""}`}
          title={t("time.calendar.title", { year: d?.year ?? "" })}
          subtitle={
            anomalies.data?.some((a) => a.tool === null) ? `${t("time.calendar.subtitle")} · ${t("time.calendar.anomalyMark")}` : t("time.calendar.subtitle")
          }
          height={170}
          loading={!d}
          fetching={tp.isFetching}
          option={calendarOption}
          table={d ? { columns: [t("common.date"), t("common.tokens")], rows: d.calendar.map((v) => [dayToIso(v.day), v.tokens]) } : null}
        />
      </Grid>

      <Grid className="mt-4">
        <ActiveHoursCard />
      </Grid>

      <Grid className="mt-4">
        <WaitingCard />
      </Grid>

      <Grid className="mt-4 grid-cols-1 xl:grid-cols-5">
        <ChartCard
          className="xl:col-span-3"
          name="hour-weekday"
          title={t("time.heatmap.title")}
          subtitle={t("time.heatmap.subtitle")}
          height={250}
          loading={!d}
          option={hourDowOption}
          table={d ? { columns: [t("common.weekday"), ...hours], rows: d.hourDow.map((r, i) => [weekdays[i], ...r.map(Math.round)]) } : null}
        />
        <div className="grid gap-4 xl:col-span-2">
          <ChartCard name="hours" title={t("time.hours")} height={110} loading={!d} option={hourOption} table={d ? { columns: [t("common.hour"), t("common.tokens")], rows: d.hours.map((v, i) => [hours[i], Math.round(v)]) } : null} />
          <ChartCard name="weekdays" title={t("time.weekdays")} height={110} loading={!d} option={dowOption} table={d ? { columns: [t("common.weekday"), t("common.tokens")], rows: d.weekday.map((v, i) => [weekdays[i], Math.round(v)]) } : null} />
        </div>
      </Grid>
    </>
  );
}

function escapeHtml(s: string): string {
  return s.replace(/[&<>"']/g, (ch) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[ch] as string);
}

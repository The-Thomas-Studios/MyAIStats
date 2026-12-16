// Phase B cards: who waits for whom (Time), model speed by day (Agents) and the best time to
// start heavy work (Limits).

import { useCallback, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { ChartCard, Legend } from "@/components/charts/ChartCard";
import { heatmap, lines, stackedColumns } from "@/components/charts/builders";
import { chrome } from "@/components/charts/theme";
import type { Option } from "@/components/charts/echarts";
import { Card, CardHeader } from "@/components/ui/card";
import { Badge, Select, Skeleton } from "@/components/ui/misc";
import { Segmented } from "@/components/ui/segmented";
import { useDash } from "@/hooks/api";
import { cssColor } from "@/lib/colors";
import { fmtDay, fmtDuration, fmtPercent, shortModel } from "@/lib/format";
import { toolName } from "@/lib/tools";
import type { Waiting } from "@/bindings/Waiting";
import type { SpeedSeries } from "@/bindings/SpeedSeries";
import type { BestStart } from "@/bindings/BestStart";

const HOUR = 3_600_000;

function useWeekdays() {
  const { i18n } = useTranslation();
  return useMemo(() => {
    const base = new Date(Date.UTC(2024, 0, 1)); // a Monday
    return Array.from({ length: 7 }, (_, i) =>
      new Intl.DateTimeFormat(i18n.language, { weekday: "short", timeZone: "UTC" }).format(new Date(base.getTime() + i * 86_400_000)),
    );
  }, [i18n.language]);
}

/** "These tools do not write this": said plainly, never as zeros. */
function Silent({ tools, what }: { tools: string[]; what: string }) {
  const { t } = useTranslation();
  if (tools.length === 0) return null;
  return (
    <p className="px-5 pb-3 text-[11px] text-fg-3" data-testid="pace-silent">
      {t("eff.silent", { tools: tools.map(toolName).join(", "), what })}
    </p>
  );
}

// ------------------------------------------------------------------------------- waiting

export function WaitingCard() {
  const { t } = useTranslation();
  const q = useDash<Waiting>("waiting");
  const w = q.data;
  const labels = useMemo(() => (w?.days ?? []).map((d) => fmtDay(d.day)), [w]);
  const option = useCallback((): Option => {
    const days = w?.days ?? [];
    const base = stackedColumns(
      labels,
      [
        { key: "ai", label: t("pace.wait.ai"), color: "var(--s1)", values: days.map((d) => d.aiMs / HOUR) },
        { key: "user", label: t("pace.wait.user"), color: "var(--s2)", values: days.map((d) => d.userMs / HOUR) },
      ],
      (v) => fmtDuration(v * HOUR),
      { total: t("time.active.total") },
    );
    // Axis in whole hours: several sessions can run at once, so a day can hold more than 24 h.
    const y = base.yAxis as { axisLabel?: object };
    return { ...base, yAxis: { ...y, axisLabel: { ...y.axisLabel, formatter: (v: number) => (v <= 0 ? "0" : t("units.hours", { count: Math.round(v) })) } } };
  }, [w, labels, t]);
  const total = (w?.aiMs ?? 0) + (w?.userMs ?? 0);
  return (
    <div data-testid="waiting">
      <ChartCard
        name="waiting"
        title={t("pace.wait.title")}
        subtitle={
          w && w.turns > 0
            ? t("pace.wait.subtitle", {
                ai: fmtDuration(w.aiMs),
                user: fmtDuration(w.userMs),
                share: fmtPercent(total > 0 ? w.aiMs / total : 0),
                turn: fmtDuration(w.medianTurnMs),
                reply: fmtDuration(w.medianReplyMs),
              })
            : t("pace.wait.empty")
        }
        height={220}
        loading={!w}
        option={option}
        legend={
          <Legend
            items={[
              { key: "ai", label: t("pace.wait.ai"), color: "var(--s1)" },
              { key: "user", label: t("pace.wait.user"), color: "var(--s2)" },
            ]}
          />
        }
        table={w ? { columns: [t("common.date"), t("pace.wait.ai"), t("pace.wait.user")], rows: w.days.map((d) => [fmtDay(d.day), fmtDuration(d.aiMs), fmtDuration(d.userMs)]) } : null}
      />
      {w && (w.projects.length > 0 || w.silent.length > 0) && (
        <Card initial={false} className="mt-4">
          <CardHeader title={t("pace.wait.projects")} subtitle={t("pace.wait.note", { pauses: w.pauses, permission: fmtDuration(w.permissionMs) })} />
          <div className="px-5 pb-3 pt-1">
            {w.projects.map((p) => {
              const sum = p.aiMs + p.userMs;
              return (
                <div key={p.project} className="flex items-center gap-3 border-t border-line py-1.5 text-xs first:border-t-0" data-testid="wait-project">
                  <span className="w-40 min-w-0 truncate text-fg">{p.project || t("common.unknown")}</span>
                  <div className="flex h-2 flex-1 overflow-hidden rounded-full bg-surface-2">
                    <div style={{ width: `${sum > 0 ? (p.aiMs / sum) * 100 : 0}%`, background: "var(--s1)" }} className="border-r-2 border-surface" />
                    <div style={{ width: `${sum > 0 ? (p.userMs / sum) * 100 : 0}%`, background: "var(--s2)" }} />
                  </div>
                  <span className="tabular w-20 text-right text-fg-2">{fmtDuration(p.aiMs)}</span>
                  <span className="tabular w-20 text-right text-fg-3">{fmtDuration(p.userMs)}</span>
                </div>
              );
            })}
          </div>
          <Silent tools={w.silent} what={t("pace.wait.what")} />
        </Card>
      )}
    </div>
  );
}

// ----------------------------------------------------------------------------- speed days

type SpeedMetric = "first" | "tps";

export function SpeedDaysCard() {
  const { t } = useTranslation();
  const q = useDash<SpeedSeries[]>("speed_days");
  const rows = q.data;
  const [metric, setMetric] = useState<SpeedMetric>("first");
  const [pick, setPick] = useState<string>("");
  const models = rows ?? [];
  const current = models.find((m) => `${m.source}|${m.model}` === pick) ?? models[0];
  const slowDays = current?.days.filter((d) => d.slow) ?? [];
  const labels = useMemo(() => (current?.days ?? []).map((d) => fmtDay(d.day)), [current]);
  const option = useCallback((): Option => {
    const days = current?.days ?? [];
    const values = days.map((d) => (metric === "first" ? d.medianFirstMs / 1000 : (d.tokensPerSec ?? 0)));
    const fmt = (v: number) => (metric === "first" ? t("agents.speed.secs", { v: v.toFixed(1) }) : t("agents.speed.tpsValue", { v: Math.round(v) }));
    const base = lines(labels, [{ key: "v", label: metric === "first" ? t("agents.speed.first") : t("agents.speed.tps"), color: "var(--s1)", values }], fmt);
    const c = chrome();
    const usual = metric === "first" ? (current?.medianFirstMs ?? 0) / 1000 : (current?.tokensPerSec ?? 0);
    return {
      ...base,
      series: [
        ...(base.series as object[]),
        {
          type: "scatter",
          name: t("pace.speed.slow"),
          data: days.map((d, i) => (d.slow ? values[i] : null)),
          symbolSize: 9,
          itemStyle: { color: cssColor("var(--bad)"), borderColor: c.surface, borderWidth: 2 },
          z: 5,
        },
        {
          type: "line",
          name: t("pace.speed.usual"),
          data: days.map(() => usual),
          symbol: "none",
          lineStyle: { width: 1, type: "dashed", color: c.axis },
          tooltip: { show: false },
        },
      ],
    };
  }, [current, labels, metric, t]);
  return (
    <div data-testid="speed-days">
      <ChartCard
        name="speed-days"
        title={t("pace.speed.title")}
        subtitle={current ? t("pace.speed.subtitle", { count: slowDays.length, days: current.days.length }) : t("pace.speed.empty")}
        height={220}
        loading={!rows}
        option={option}
        legend={
          <div className="flex flex-wrap items-center justify-between gap-2">
            <Legend
              kind="line"
              items={[
                { key: "v", label: metric === "first" ? t("agents.speed.first") : t("agents.speed.tps"), color: "var(--s1)" },
                { key: "slow", label: t("pace.speed.slow"), color: "var(--bad)" },
                { key: "usual", label: t("pace.speed.usual"), color: "var(--axis)" },
              ]}
            />
          <div className="flex items-center gap-2">
              {models.length > 1 && (
                <Select value={current ? `${current.source}|${current.model}` : ""} onChange={(e) => setPick(e.target.value)} aria-label={t("pace.speed.model")} data-testid="speed-model">
                  {models.map((m) => (
                    <option key={`${m.source}|${m.model}`} value={`${m.source}|${m.model}`}>
                      {shortModel(m.model)}
                    </option>
                  ))}
                </Select>
              )}
              <Segmented<SpeedMetric>
                value={metric}
                onChange={setMetric}
                ariaLabel={t("pace.speed.metric")}
                options={[
                  { value: "first", label: t("pace.speed.firstShort") },
                  { value: "tps", label: t("pace.speed.tpsShort") },
                ]}
              />
            </div>
          </div>
        }
        footer={
          slowDays.length > 0 && (
            <p className="px-5 pb-3 text-[11px] text-fg-3" data-testid="slow-days">
              {t("pace.speed.slowList", { days: slowDays.slice(-5).map((d) => fmtDay(d.day)).join(", ") })}
            </p>
          )
        }
        table={current ? { columns: [t("common.date"), t("agents.speed.first"), t("agents.speed.tps"), t("pace.speed.slow")], rows: current.days.map((d) => [fmtDay(d.day), (d.medianFirstMs / 1000).toFixed(1), d.tokensPerSec == null ? "—" : Math.round(d.tokensPerSec), d.slow ? "✓" : ""]) } : null}
      />
    </div>
  );
}

// ------------------------------------------------------------------------------ best start

export function BestStartCard() {
  const { t } = useTranslation();
  const q = useDash<BestStart>("best_start");
  const b = q.data;
  const weekdays = useWeekdays();
  const hours = useMemo(() => Array.from({ length: 24 }, (_, h) => String(h).padStart(2, "0")), []);
  const option = useCallback((): Option => {
    const data: [number, number, number][] = [];
    b?.cells.forEach((row, wd) => row.forEach((c, h) => data.push([h, wd, c.usual > 0 ? c.score : 0])));
    return heatmap(hours, weekdays, data, (n) => t("pace.start.score", { n }));
  }, [b, hours, weekdays, t]);
  const empty = !!b && b.picks.length === 0;
  return (
    <Card data-testid="best-start">
      <CardHeader title={t("pace.start.title")} subtitle={t("pace.start.subtitle", { weeks: Math.max(1, Math.round(b?.weeks ?? 0)) })} />
      <div className="px-5 pb-4">
        {!b ? (
          <Skeleton className="h-40" />
        ) : empty ? (
          <p className="py-6 text-center text-xs text-fg-3">{t("pace.start.empty")}</p>
        ) : (
          <>
            <div className="mb-3 grid gap-2 sm:grid-cols-3">
              {b.picks.map((p, i) => (
                <div key={`${p.dow}:${p.hour}`} className="rounded-xl border border-line p-2.5 text-xs" data-testid="start-pick">
                  <div className="flex items-center justify-between">
                    <span className="font-semibold text-fg">
                      {weekdays[p.dow]} {hours[p.hour]}:00
                    </span>
                    <Badge tone={i === 0 ? "good" : "neutral"}>{t("pace.start.score", { n: p.score })}</Badge>
                  </div>
                  <div className="mt-1 flex flex-wrap gap-1 text-[10.5px] text-fg-3">
                    {p.reasons.map((r) => (
                      <span key={r}>{t(`pace.start.reason.${r}`)}</span>
                    ))}
                  </div>
                </div>
              ))}
            </div>
            <ChartCard
              name="best-start"
              title={t("pace.start.grid")}
              height={220}
              option={option}
              className="border-0 bg-transparent p-0 shadow-none"
              table={{ columns: [t("common.weekday"), ...hours], rows: b.cells.map((r, i) => [weekdays[i], ...r.map((c) => (c.usual > 0 ? c.score : ""))]) }}
            />
            <p className="mt-1 text-[11px] text-fg-3">{t("pace.start.how")}</p>
          </>
        )}
      </div>
    </Card>
  );
}

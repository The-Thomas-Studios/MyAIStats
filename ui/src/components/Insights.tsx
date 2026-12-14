// Forecast card, anomaly banner and limit pace (phase 8: F6, F23).

import { AlertTriangle, Check, TrendingUp, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { Card, CardHeader } from "@/components/ui/card";
import { Badge, Skeleton } from "@/components/ui/misc";
import { Button } from "@/components/ui/button";
import { Segmented } from "@/components/ui/segmented";
import { useAction, useAppInfo, useDash } from "@/hooks/api";
import { fmtDay, fmtMoney, fmtTokens, fmtTs, shortModel } from "@/lib/format";
import { toolName } from "@/lib/tools";
import { useState } from "react";
import type { Anomaly } from "@/bindings/Anomaly";
import type { Cause } from "@/bindings/Cause";
import type { LimitForecast } from "@/bindings/LimitForecast";
import type { MonthForecast } from "@/bindings/MonthForecast";

export type ForecastData = {
  month: MonthForecast | null;
  limits: LimitForecast[];
};

function ratio(r: number): string {
  return r >= 10 ? String(Math.round(r)) : r.toFixed(1).replace(/\.0$/, "");
}

/** One sentence naming what made the difference on an unusual day. */
export function causeText(t: TFunction, c: Cause): string {
  const share = Math.round(c.share * 100);
  const unknown = t("anomaly.noProject");
  if (c.kind === "session" && c.session) {
    return t("anomaly.cause.session", {
      share,
      tool: toolName(c.session.source),
      project: c.session.project ?? unknown,
      start: fmtTs(c.session.startTs, false),
      end: fmtTs(c.session.endTs, false),
    });
  }
  if (c.kind === "project")
    return t("anomaly.cause.project", { share, project: c.label ?? unknown });
  return t("anomaly.cause.model", { share, model: shortModel(c.label ?? "?") });
}

export function anomalyText(t: TFunction, a: Anomaly): string {
  const head = t(a.live ? "anomaly.todayBody" : "anomaly.dayBody", {
    ratio: ratio(a.ratio),
    spend: fmtMoney(a.spend),
    usual: fmtMoney(a.baseline),
    date: fmtDay(a.day),
  });
  return a.cause ? `${head} ${causeText(t, a.cause)}` : head;
}

/** Unusual-spend banner for the last 7 days (dismissable as "expected"). */
export function AnomalyBanner() {
  const { t } = useTranslation();
  const today = useAppInfo().data?.today;
  const q = useDash<Anomaly[]>("anomalies", {}, { ignoreDates: true });
  const dismiss = useAction<{ day: number; tool: string | null }>(
    "anomaly_dismiss",
    ["anomalies"],
  );
  const [hidden, setHidden] = useState<string[]>([]);
  const [expanded, setExpanded] = useState(false);
  const all = (q.data ?? [])
    .filter((a) => today !== undefined && a.day >= today - 6)
    // A tool's own flag adds nothing when the whole day is already flagged.
    .filter(
      (a, _, all) =>
        a.tool === null || !all.some((g) => g.tool === null && g.day === a.day),
    )
    .filter((a) => !hidden.includes(`${a.day}:${a.tool}`))
    .sort((a, b) => b.day - a.day || (a.tool === null ? -1 : 1));
  const recent = expanded ? all.slice(0, 6) : all.slice(0, 1);
  const more = all.length - recent.length;
  return (
    <>
      <AnimatePresence initial={false}>
        {recent.map((a) => (
          <motion.div
            key={`${a.day}:${a.tool}`}
            layout
            initial={{ opacity: 0, y: -6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, height: 0, marginBottom: 0 }}
            className="mb-3 overflow-hidden"
          >
            <div
              role="status"
              className="flex items-start gap-3 rounded-2xl border border-serious/40 bg-serious/10 px-4 py-3"
            >
              <AlertTriangle
                size={16}
                className="mt-0.5 shrink-0 text-serious"
                aria-hidden
              />
              <div className="min-w-0 flex-1">
                <div className="text-[13px] font-medium">
                  {a.tool
                    ? t("anomaly.titleTool", { tool: toolName(a.tool) })
                    : t("anomaly.title")}
                  <span className="ml-2 text-xs font-normal text-fg-3">
                    {a.live ? t("anomaly.today") : fmtDay(a.day)}
                  </span>
                </div>
                <p className="mt-0.5 text-xs text-fg-2">{anomalyText(t, a)}</p>
              </div>
              <Button
                size="sm"
                variant="ghost"
                onClick={() => {
                  setHidden((h) => [...h, `${a.day}:${a.tool}`]);
                  dismiss.mutate({ day: a.day, tool: a.tool });
                }}
              >
                <Check size={13} />
                {t("anomaly.expected")}
              </Button>
              <Button
                size="iconSm"
                variant="ghost"
                aria-label={t("common.close")}
                onClick={() => setHidden((h) => [...h, `${a.day}:${a.tool}`])}
              >
                <X size={13} />
              </Button>
            </div>
          </motion.div>
        ))}
      </AnimatePresence>
      {(more > 0 || (expanded && all.length > 1)) && (
        <button
          className="-mt-1 mb-3 text-xs text-fg-3 hover:text-fg"
          onClick={() => setExpanded((e) => !e)}
        >
          {expanded ? t("anomaly.less") : t("anomaly.more", { count: more })}
        </button>
      )}
    </>
  );
}

/** Spent / expected / range bar. */
function RangeBar({
  spent,
  expected,
  low,
  high,
}: {
  spent: number;
  expected: number;
  low: number;
  high: number;
}) {
  const max = Math.max(high, expected, spent) * 1.08 || 1;
  const pct = (v: number) => `${(Math.min(v, max) / max) * 100}%`;
  return (
    <div className="relative mt-3 h-2.5 rounded-full bg-surface-3" aria-hidden>
      <div
        className="absolute inset-y-0 rounded-full bg-accent/25"
        style={{ left: pct(low), width: `calc(${pct(high)} - ${pct(low)})` }}
      />
      <motion.div
        className="absolute inset-y-0 left-0 rounded-full bg-accent"
        initial={{ width: 0 }}
        animate={{ width: pct(spent) }}
        transition={{ type: "spring", stiffness: 70, damping: 20 }}
      />
      <div
        className="absolute -inset-y-1 w-0.5 rounded-full bg-fg"
        style={{ left: pct(expected) }}
      />
    </div>
  );
}

export function ForecastCard({ className }: { className?: string }) {
  const { t } = useTranslation();
  const [unit, setUnit] = useState<"cost" | "tokens">("cost");
  const q = useDash<ForecastData>("forecast", {}, { ignoreDates: true });
  const m = q.data?.month;
  const fmt = unit === "cost" ? (n: number) => fmtMoney(n) : fmtTokens;
  const r = m?.[unit];
  const budget = m?.budgets.find(
    (b) =>
      (unit === "cost" ? b.kind === "usd" : b.kind === "tokens") &&
      b.exceedDay != null,
  );
  return (
    <Card className={className}>
      <CardHeader
        title={t("forecast.title")}
        subtitle={
          m
            ? t("forecast.subtitle", {
                month: fmtDay(m.monthStart, { month: "long" }),
              })
            : undefined
        }
        right={
          <Segmented
            size="sm"
            value={unit}
            onChange={(v) => setUnit(v as "cost" | "tokens")}
            options={[
              { value: "cost", label: t("forecast.cost") },
              { value: "tokens", label: t("forecast.tokens") },
            ]}
          />
        }
      />
      <div className="p-5 pt-3">
        {!q.data ? (
          <Skeleton className="h-24" />
        ) : !m || !r ? (
          <p className="py-6 text-center text-xs text-fg-3">
            {t("forecast.noData")}
          </p>
        ) : (
          <>
            <div className="flex items-baseline gap-2">
              <TrendingUp
                size={15}
                className="self-center text-accent"
                aria-hidden
              />
              <span className="text-2xl font-semibold tracking-tight tabular">
                {fmt(r.expected)}
              </span>
              <span className="text-xs text-fg-3">
                {t("forecast.expected")}
              </span>
            </div>
            <div className="mt-1 text-xs text-fg-2">
              {t("forecast.range", { low: fmt(r.low), high: fmt(r.high) })} ·{" "}
              {t("forecast.spent", { v: fmt(r.spent) })}
            </div>
            <RangeBar {...r} />
            <div className="mt-3 flex flex-wrap items-center gap-1.5 text-[11px] text-fg-3">
              <Badge>
                {m.seasonal ? t("forecast.seasonal") : t("forecast.flat")}
              </Badge>
              <span>{t("forecast.history", { count: m.historyDays })}</span>
            </div>
            {budget && (
              <p
                className={`mt-2 text-xs ${budget.alreadyOver ? "text-bad" : "text-serious"}`}
              >
                {budget.alreadyOver
                  ? t("forecast.budgetOver", { amount: fmt(budget.amount) })
                  : t("forecast.budgetExceed", {
                      amount: fmt(budget.amount),
                      date: fmtDay(budget.exceedDay!),
                    })}
              </p>
            )}
          </>
        )}
      </div>
    </Card>
  );
}

/** "at this pace 100% at 16:40" / "will not hit 100% before reset". */
export function paceText(
  t: TFunction,
  f: LimitForecast | undefined,
): string | null {
  if (!f) return null;
  if (f.hitsBeforeReset && f.hitsAt != null) {
    return t(f.isEstimate ? "forecast.paceHitEstimate" : "forecast.paceHit", {
      time: fmtTs(f.hitsAt, new Date(f.hitsAt).toDateString() !== new Date().toDateString()),
    });
  }
  if (f.ratePerHour != null && f.ratePerHour > 0 && f.usedPercent < 100)
    return t("forecast.paceSafe");
  return null;
}

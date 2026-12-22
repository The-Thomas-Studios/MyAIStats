// Saved resets, extra usage, early-reset bonus, the reset timeline, unused limits and the
// limit heatmap (Limits screen).
import { AlertTriangle, Gift, History, RotateCcw, Sparkles, Zap } from "lucide-react";
import { useCallback, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { Card, CardHeader } from "@/components/ui/card";
import { Badge, Dot, Empty, Meter, Select, Skeleton } from "@/components/ui/misc";
import { Segmented } from "@/components/ui/segmented";
import { ChartCard } from "@/components/charts/ChartCard";
import { heatmap } from "@/components/charts/builders";
import { useAppInfo, useCall } from "@/hooks/api";
import { fmtDuration, fmtMoney, fmtPercent, fmtRelative, fmtTs } from "@/lib/format";
import { toolColor, toolName } from "@/lib/tools";
import type { Grant } from "@/bindings/Grant";
import type { ExtraUsage } from "@/bindings/ExtraUsage";
import type { ExtraForecast } from "@/bindings/ExtraForecast";
import type { Bonus } from "@/bindings/Bonus";
import type { BonusTotal } from "@/bindings/BonusTotal";
import type { Unused } from "@/bindings/Unused";
import type { Reset } from "@/bindings/Reset";
import type { ResetKind } from "@/bindings/ResetKind";
import type { LimitHeatmap } from "@/bindings/LimitHeatmap";
import type { LimitWindow } from "@/bindings/LimitWindow";

export interface ResetsData {
  banked: {
    observedAt: number;
    available: number;
    /** Every reset still there, usable now or only once a limit is hit. */
    saved: number;
    eligible: boolean;
    ineligibleReason: string | null;
    grants: { grant: Grant; available: boolean }[];
  } | null;
  extra: { observedAt: number; extra: ExtraUsage } | null;
  extraForecast: ExtraForecast | null;
  bonus: Bonus;
  unused: { week: Unused[]; month: Unused[] };
  spendHints: { tool: string; window: string; usedPercent: number | null; resetsIn: number }[];
  /** Why Claude limits come from the status line although the Anthropic opt-in is on. */
  fallbackReason: string | null;
}

export function windowName(t: TFunction, w: string) {
  if (w === "5h") return t("limits.windows.5h");
  if (w === "weekly") return t("limits.windows.weekly");
  if (w.startsWith("model_weekly:")) return t("limits.windows.modelWeekly", { model: w.slice(13) });
  return w;
}

/** Why a saved reset cannot be spent now. */
function holdText(t: TFunction, reason: string | null) {
  if (reason === "cooldown") return t("resets.saved.hold.cooldown");
  if (reason?.startsWith("blocked_") || reason === "cannot_clear") return t("resets.saved.hold.otherLimit");
  return t("resets.saved.hold.needsLimit");
}

/** "2 saved resets · use by …" under the Claude windows. */
export function SavedLine({ data }: { data: ResetsData | undefined }) {
  const { t } = useTranslation();
  const b = data?.banked;
  if (!b || b.saved === 0) return null;
  const ends = b.grants.filter(({ grant: g }) => !g.paused && g.resetsLeft > 0 && g.endsAt != null).map(({ grant: g }) => g.endsAt!);
  return (
    <div className="mt-3 flex items-center gap-1.5 border-t border-line pt-3 text-xs text-fg-2" data-testid="saved-line">
      <RotateCcw size={12} className="text-good" />
      {t("resets.saved.line", { count: b.saved })}
      {ends.length > 0 && <span className="text-fg-3">· {t("resets.saved.until", { date: fmtTs(Math.min(...ends)) })}</span>}
    </div>
  );
}

/** Saved resets of the Claude account. */
export function SavedResets({ data, network }: { data: ResetsData | undefined; network: boolean }) {
  const { t } = useTranslation();
  const now = useAppInfo().data?.now ?? Date.now();
  const b = data?.banked;
  return (
    <Card data-testid="saved-resets">
      <CardHeader
        title={t("resets.saved.title")}
        subtitle={t("resets.saved.subtitle")}
        right={b && b.saved > 0 ? <Badge tone="good">{t("resets.saved.count", { count: b.saved })}</Badge> : undefined}
      />
      <div className="space-y-2 p-5 pt-4">
        {!b ? (
          <Empty icon={<RotateCcw size={18} />} title={t("resets.saved.none")} body={network ? undefined : t("resets.saved.needApi")} />
        ) : b.grants.length === 0 && !b.eligible ? (
          <p className="text-xs text-fg-2" data-testid="saved-ineligible">
            {b.ineligibleReason === "surface" ? t("resets.saved.surface") : t("resets.saved.ineligible", { reason: b.ineligibleReason ?? "—" })}
          </p>
        ) : b.grants.length === 0 ? (
          <Empty icon={<RotateCcw size={18} />} title={t("resets.saved.none")} />
        ) : (
          b.grants.map(({ grant: g, available }) => (
            <div key={`${g.label}-${g.startsAt}`} className="rounded-xl border border-line bg-bg-elev px-3.5 py-3" data-testid="saved-reset">
              <div className="flex flex-wrap items-center gap-2 text-[13px]">
                <span className="font-medium">{g.label}</span>
                {g.paused ? (
                  <Badge tone="warn">{t("resets.saved.paused")}</Badge>
                ) : available ? (
                  <Badge tone="good">{t("resets.saved.ready")}</Badge>
                ) : g.resetsLeft > 0 ? (
                  <Badge>{holdText(t, g.unavailableReason)}</Badge>
                ) : null}
                <span className="ml-auto text-xs tabular text-fg-2">{t("resets.saved.left", { left: g.resetsLeft, total: g.resetsTotal })}</span>
              </div>
              <div className="mt-1 flex flex-wrap gap-x-3 text-[11px] text-fg-3">
                {g.endsAt != null && (
                  <span className={g.endsAt - now < 86_400_000 && g.resetsLeft > 0 ? "text-serious" : undefined}>
                    {t("resets.saved.ends", { when: fmtRelative(g.endsAt, now), date: fmtTs(g.endsAt) })}
                  </span>
                )}
                {g.clears.length > 0 && <span>{t("resets.saved.clears", { windows: g.clears.map((w) => windowName(t, w)).join(", ") })}</span>}
              </div>
            </div>
          ))
        )}
      </div>
    </Card>
  );
}

/** Pay-as-you-go use beyond the plan. */
export function ExtraUsageCard({ data }: { data: ResetsData | undefined }) {
  const { t } = useTranslation();
  const e = data?.extra?.extra;
  if (!e) return null;
  const frac = e.utilization != null ? e.utilization / 100 : e.used != null && e.monthlyLimit ? e.used / e.monthlyLimit : 0;
  return (
    <Card data-testid="extra-usage">
      <CardHeader title={t("resets.extra.title")} subtitle={t("resets.extra.subtitle")} />
      <div className="p-5 pt-4">
        {!e.isEnabled ? (
          <p className="text-xs text-fg-2">{t("resets.extra.off")}</p>
        ) : (
          <>
            <div className="flex items-baseline gap-1.5">
              <span className="text-lg font-semibold tracking-tight">{fmtMoney(e.used ?? 0)}</span>
              {e.monthlyLimit != null && <span className="text-xs text-fg-3">/ {fmtMoney(e.monthlyLimit)}</span>}
              <span className="ml-auto text-xs text-fg-2">{fmtPercent(frac)}</span>
            </div>
            <Meter fraction={frac} className="mt-2" />
            {data?.extraForecast && <ExtraForecastLine f={data.extraForecast} />}
          </>
        )}
      </div>
    </Card>
  );
}

function BonusColumn({ label, b }: { label: string; b: BonusTotal }) {
  const { t } = useTranslation();
  return (
    <div className="rounded-xl border border-line bg-bg-elev px-3.5 py-3" data-testid="bonus-period">
      <div className="text-[11px] text-fg-3">{label}</div>
      <div className="mt-1 text-lg font-semibold tracking-tight">{fmtMoney(b.valueUsd)}</div>
      <div className="mt-0.5 text-[11px] text-fg-2">
        {t("resets.bonus.count", { count: b.resets })}
      </div>
      {b.resets > 0 && <div className="text-[11px] text-fg-3">{t("resets.bonus.split", { banked: b.banked, unscheduled: b.unscheduled })}</div>}
      {b.percent.map(([tool, w, pct]) => (
        <div key={`${tool}-${w}`} className="mt-0.5 flex items-center gap-1.5 text-[11px] text-fg-3">
          <Dot color={toolColor(tool)} />
          {t("resets.bonus.windowPct", { pct: Math.round(pct), window: windowName(t, w) })}
        </div>
      ))}
    </div>
  );
}

/** What early (saved and unscheduled) resets gave back. */
export function BonusCard({ data }: { data: ResetsData | undefined }) {
  const { t } = useTranslation();
  const b = data?.bonus;
  return (
    <Card data-testid="reset-bonus">
      <CardHeader title={t("resets.bonus.title")} subtitle={t("resets.bonus.subtitle")} right={<Sparkles size={14} className="text-fg-3" />} />
      <div className="p-5 pt-4">
        {!b || b.all.resets === 0 ? (
          <Empty icon={<Gift size={18} />} title={t("resets.bonus.empty")} />
        ) : (
          <div className="grid grid-cols-3 gap-2">
            <BonusColumn label={t("resets.bonus.week")} b={b.week} />
            <BonusColumn label={t("resets.bonus.month")} b={b.month} />
            <BonusColumn label={t("resets.bonus.all")} b={b.all} />
          </div>
        )}
      </div>
    </Card>
  );
}

function ExtraForecastLine({ f }: { f: ExtraForecast }) {
  const { t } = useTranslation();
  const over = f.monthlyLimit != null && f.projected > f.monthlyLimit;
  return (
    <p className={`mt-2 text-[11px] ${over ? "text-serious" : "text-fg-3"}`} data-testid="extra-forecast">
      {f.projectedPct != null
        ? t("resets.extra.forecastPct", { v: fmtMoney(f.projected), pct: Math.round(f.projectedPct) })
        : t("resets.extra.forecast", { v: fmtMoney(f.projected) })}
      {over && ` · ${t("resets.extra.overCap")}`}
    </p>
  );
}

/** Limits come from the status line because the Anthropic request failed: say so, and why. */
export function FallbackBanner({
  reason,
  error,
  statusline,
}: {
  reason: string | null | undefined;
  error: string | null | undefined;
  /** The status-line helper has delivered Claude limits, so they are shown instead. */
  statusline: boolean;
}) {
  const { t } = useTranslation();
  if (!reason && !error) return null;
  return (
    <div role="status" className="mb-3 flex items-start gap-2.5 rounded-xl border border-warn/40 bg-warn/10 px-4 py-2.5 text-xs text-fg-2" data-testid="limits-fallback">
      <AlertTriangle size={14} className="mt-0.5 shrink-0 text-warn" />
      <div>
        <div className="font-medium text-fg">{t(statusline ? "limits.fallback.title" : "limits.fallback.titleNone")}</div>
        <div className="mt-0.5">
          {reason ? t(`limits.fallback.reasons.${reason}`, { defaultValue: reason }) : t("limits.netError", { error })}
          {/* The raw error only adds something to the reasons that are not self-explanatory. */}
          {reason && error && !["signed_out", "expired", "forbidden", "rate_limited"].includes(reason) && <span className="text-fg-3"> · {error}</span>}
        </div>
      </div>
    </div>
  );
}

/** A window nearly full with hours to go while a saved reset could be spent. */
export function SpendHints({ data }: { data: ResetsData | undefined }) {
  const { t } = useTranslation();
  const hints = data?.spendHints ?? [];
  if (hints.length === 0) return null;
  const count = data?.banked?.available ?? 0;
  return (
    <div className="mb-3 space-y-2">
      {hints.map((h) => (
        <div key={`${h.tool}-${h.window}`} role="status" className="flex items-start gap-2.5 rounded-xl border border-accent/40 bg-accent/10 px-4 py-2.5 text-xs text-fg-2" data-testid="spend-hint">
          <Zap size={14} className="mt-0.5 shrink-0 text-accent" />
          <div>
            <div className="font-medium text-fg">
              {t("resets.hint.title", { tool: toolName(h.tool), window: windowName(t, h.window), pct: Math.round(h.usedPercent ?? 0) })}
            </div>
            <div className="mt-0.5">{t("resets.hint.body", { dur: fmtDuration(h.resetsIn), count })}</div>
          </div>
        </div>
      ))}
    </div>
  );
}

/** How much of the windows that closed went unused. */
export function UnusedCard({ data }: { data: ResetsData | undefined }) {
  const { t } = useTranslation();
  const rows = useMemo(() => {
    const m = new Map<string, { tool: string; window: string; week?: Unused; month?: Unused }>();
    for (const [k, list] of [["week", data?.unused.week ?? []], ["month", data?.unused.month ?? []]] as const) {
      for (const u of list) {
        const key = `${u.tool}|${u.window}`;
        const r = m.get(key) ?? { tool: u.tool, window: u.window };
        r[k] = u;
        m.set(key, r);
      }
    }
    return [...m.values()];
  }, [data]);
  return (
    <Card data-testid="unused-limits">
      <CardHeader title={t("resets.unused.title")} subtitle={t("resets.unused.subtitle")} />
      <div className="p-5 pt-4">
        {!data ? (
          <Skeleton className="h-20" />
        ) : rows.length === 0 ? (
          <Empty icon={<History size={18} />} title={t("resets.unused.empty")} />
        ) : (
          <table className="w-full text-[12px]">
            <thead className="text-[11px] text-fg-3">
              <tr>
                <th className="pb-1.5 text-left font-normal">{t("resets.unused.window")}</th>
                <th className="pb-1.5 text-right font-normal">{t("resets.bonus.week")}</th>
                <th className="pb-1.5 text-right font-normal">{t("resets.bonus.month")}</th>
              </tr>
            </thead>
            <tbody className="tabular">
              {rows.map((r) => (
                <tr key={`${r.tool}-${r.window}`} className="border-t border-line" data-testid="unused-row">
                  <td className="py-1.5">
                    <span className="inline-flex items-center gap-1.5">
                      <Dot color={toolColor(r.tool)} />
                      {toolName(r.tool)} · {windowName(t, r.window)}
                    </span>
                  </td>
                  {[r.week, r.month].map((u, i) => (
                    <td key={i} className="whitespace-nowrap py-1.5 pl-3 text-right">
                      {u ? (
                        <>
                          <div>{t("resets.unused.avg", { pct: Math.round(u.avgUnusedPct) })}</div>
                          <div className="text-[11px] text-fg-3" title={t("resets.unused.lostTitle")}>
                            {t("resets.unused.lost", { n: u.windowsLost.toFixed(1), count: u.closed })}
                          </div>
                        </>
                      ) : (
                        <span className="text-fg-3">—</span>
                      )}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>
    </Card>
  );
}

type KindFilter = "all" | ResetKind;

/** Every reset of every window, newest first, filtered by kind. */
export function ResetTimeline() {
  const { t } = useTranslation();
  const now = useAppInfo().data?.now ?? Date.now();
  const [kind, setKind] = useState<KindFilter>("all");
  const rows = useCall<Reset[]>("reset_timeline", { days: 90, kind: kind === "all" ? undefined : kind });
  const kinds: KindFilter[] = ["all", "scheduled", "unscheduled", "banked"];
  return (
    <Card data-testid="reset-timeline">
      <CardHeader
        title={t("resets.timeline.title")}
        subtitle={t("resets.timeline.subtitle")}
        right={<Segmented size="sm" ariaLabel={t("resets.timeline.filter")} value={kind} onChange={setKind} options={kinds.map((k) => ({ value: k, label: t(`resets.kinds.${k}`) }))} />}
      />
      <div className="max-h-[540px] overflow-auto p-5 pt-4">
        {!rows.data ? (
          <Skeleton className="h-24" />
        ) : rows.data.length === 0 ? (
          <Empty icon={<RotateCcw size={18} />} title={t("resets.timeline.empty")} />
        ) : (
          <ol className="relative space-y-2 border-l border-line pl-4">
            {rows.data.slice(0, 200).map((r) => (
              <li key={`${r.tool}-${r.window}-${r.at}`} className="relative" data-testid="reset-row">
                <span
                  className={`absolute -left-[21px] top-1.5 h-2.5 w-2.5 rounded-full ring-2 ring-[var(--surface)] ${r.kind === "scheduled" ? "bg-fg-3" : r.kind === "banked" ? "bg-good" : "bg-accent"}`}
                  aria-hidden
                />
                <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5 text-[12px]">
                  <Dot color={toolColor(r.tool)} />
                  <span className="font-medium">
                    {toolName(r.tool)} · {windowName(t, r.window)}
                  </span>
                  <Badge tone={r.kind === "scheduled" ? "neutral" : r.kind === "banked" ? "good" : "accent"}>{t(`resets.kinds.${r.kind}`)}</Badge>
                  {r.label && <span className="text-fg-3">«{r.label}»</span>}
                  <span className="ml-auto text-[11px] text-fg-3" title={fmtTs(r.at)}>
                    {fmtRelative(r.at, now)}
                  </span>
                </div>
                <div className="mt-0.5 text-[11px] text-fg-3">
                  {r.usedBefore != null && t("resets.timeline.drop", { before: Math.round(r.usedBefore), after: Math.round(r.usedAfter ?? 0) })}
                  {r.kind !== "scheduled" && r.expectedAt != null && ` · ${t("resets.timeline.early", { dur: fmtDuration(r.expectedAt - r.at) })}`}
                  {r.kind !== "scheduled" && r.valueUsd != null && ` · ${t("resets.timeline.value", { v: fmtMoney(r.valueUsd) })}`}
                </div>
              </li>
            ))}
          </ol>
        )}
      </div>
    </Card>
  );
}

/** When the limit is spent: percent of a window used by weekday and hour. */
export function LimitHeatmapCard({ windows }: { windows: LimitWindow[] }) {
  const { t, i18n } = useTranslation();
  const choices = useMemo(() => {
    const seen = new Set<string>();
    return windows
      .filter((w) => w.window === "5h" || w.window === "weekly")
      .filter((w) => {
        const k = `${w.tool}|${w.window}`;
        if (seen.has(k)) return false;
        seen.add(k);
        return true;
      });
  }, [windows]);
  const [pick, setPick] = useState<string | null>(null);
  const current = pick ?? (choices[0] ? `${choices[0].tool}|${choices[0].window}` : "claude_code|5h");
  const [tool, window] = current.split("|");
  const hm = useCall<LimitHeatmap>("limit_heatmap", { tool, window, days: 28 });
  const weekdays = useMemo(() => {
    const base = new Date(Date.UTC(2024, 0, 1)); // a Monday
    return Array.from({ length: 7 }, (_, i) =>
      new Intl.DateTimeFormat(i18n.language, { weekday: "short", timeZone: "UTC" }).format(new Date(base.getTime() + i * 86_400_000)),
    );
  }, [i18n.language]);
  const hours = useMemo(() => Array.from({ length: 24 }, (_, h) => String(h).padStart(2, "0")), []);
  const option = useCallback(() => {
    const data: [number, number, number][] = [];
    hm.data?.cells.forEach((row, wd) => row.forEach((v, h) => data.push([h, wd, Math.round(v * 10) / 10])));
    return heatmap(hours, weekdays, data, (n) => `${n}%`);
  }, [hm.data, hours, weekdays]);
  if (choices.length === 0) return null;
  return (
    <ChartCard
      name="limit-heatmap"
      title={t("resets.heatmap.title")}
      subtitle={t("resets.heatmap.subtitle", { weeks: Math.max(1, Math.round(hm.data?.weeks ?? 0)) })}
      height={230}
      loading={!hm.data}
      empty={<span className="text-xs text-fg-3">{t("resets.heatmap.empty")}</span>}
      right={
        choices.length > 1 ? (
          <Select value={current} onChange={(e) => setPick(e.target.value)} aria-label={t("resets.heatmap.window")} data-testid="heatmap-window">
            {choices.map((w) => (
              <option key={`${w.tool}|${w.window}`} value={`${w.tool}|${w.window}`}>
                {toolName(w.tool)} · {windowName(t, w.window)}
              </option>
            ))}
          </Select>
        ) : undefined
      }
      option={option}
      table={hm.data && hm.data.max > 0 ? { columns: [t("common.weekday"), ...hours], rows: hm.data.cells.map((r, i) => [weekdays[i], ...r.map((v) => Math.round(v))]) } : null}
    />
  );
}

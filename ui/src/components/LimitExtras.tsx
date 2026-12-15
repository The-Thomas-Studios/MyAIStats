// Saved resets, extra usage and what early resets gave back (Limits screen).
import { Gift, RotateCcw, Sparkles } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { Card, CardHeader } from "@/components/ui/card";
import { Badge, Empty, Meter } from "@/components/ui/misc";
import { useAppInfo } from "@/hooks/api";
import { fmtMoney, fmtPercent, fmtRelative, fmtTs } from "@/lib/format";
import type { Grant } from "@/bindings/Grant";
import type { ExtraUsage } from "@/bindings/ExtraUsage";
import type { Bonus } from "@/bindings/Bonus";
import type { BonusTotal } from "@/bindings/BonusTotal";

export interface ResetsData {
  banked: {
    observedAt: number;
    available: number;
    eligible: boolean;
    ineligibleReason: string | null;
    grants: { grant: Grant; available: boolean }[];
  } | null;
  extra: { observedAt: number; extra: ExtraUsage } | null;
  bonus: Bonus;
}

export function windowName(t: TFunction, w: string) {
  if (w === "5h") return t("limits.windows.5h");
  if (w === "weekly") return t("limits.windows.weekly");
  if (w.startsWith("model_weekly:")) return t("limits.windows.modelWeekly", { model: w.slice(13) });
  return w;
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
        right={b && b.available > 0 ? <Badge tone="good">{t("resets.saved.available", { count: b.available })}</Badge> : undefined}
      />
      <div className="space-y-2 p-5 pt-4">
        {!b ? (
          <Empty icon={<RotateCcw size={18} />} title={t("resets.saved.none")} body={network ? undefined : t("resets.saved.needApi")} />
        ) : !b.eligible ? (
          <p className="text-xs text-fg-2">{t("resets.saved.ineligible", { reason: b.ineligibleReason ?? "—" })}</p>
        ) : b.grants.length === 0 ? (
          <Empty icon={<RotateCcw size={18} />} title={t("resets.saved.none")} />
        ) : (
          b.grants.map(({ grant: g, available }) => (
            <div key={`${g.label}-${g.startsAt}`} className="rounded-xl border border-line bg-bg-elev px-3.5 py-3" data-testid="saved-reset">
              <div className="flex flex-wrap items-center gap-2 text-[13px]">
                <span className="font-medium">{g.label}</span>
                {g.paused ? (
                  <Badge tone="warn">{t("resets.saved.paused")}</Badge>
                ) : !g.usableNow ? (
                  <Badge>{t("resets.saved.notYet")}</Badge>
                ) : available ? (
                  <Badge tone="good">{t("resets.saved.ready")}</Badge>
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
      {b.percent.map(([w, pct]) => (
        <div key={w} className="mt-0.5 text-[11px] text-fg-3">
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

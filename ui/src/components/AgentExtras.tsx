import { Check, Scale, Sparkles } from "lucide-react";
import { motion } from "motion/react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Card, CardHeader } from "@/components/ui/card";
import { Badge, Dot, Empty, Select, Skeleton } from "@/components/ui/misc";
import { Button } from "@/components/ui/button";
import { PROVIDERS } from "@/components/ModelPicker";
import { useCall } from "@/hooks/api";
import { fmtMoney, fmtPercent, shortModel } from "@/lib/format";
import { toolColor, toolName } from "@/lib/tools";
import { cn } from "@/lib/cn";
import type { PlanAdvice } from "@/bindings/PlanAdvice";
import type { SessionWhatIf } from "@/bindings/SessionWhatIf";

/** Which plan is cheapest for the last 30 days: each tier, and API prices. */
export function PlanAdviceCard() {
  const { t } = useTranslation();
  const q = useCall<PlanAdvice[]>("plan_advice");
  if (q.data && q.data.length === 0) return null;
  return (
    <Card>
      <CardHeader title={t("plans.title")} subtitle={t("plans.subtitle")} right={<Scale size={14} className="text-fg-3" />} />
      <div className="grid gap-3 p-5 pt-4 lg:grid-cols-2">
        {!q.data ? <Skeleton className="h-32 lg:col-span-2" /> : q.data.map((a) => <PlanTool key={a.tool} a={a} />)}
      </div>
    </Card>
  );
}

function verdict(t: ReturnType<typeof useTranslation>["t"], a: PlanAdvice): string {
  if (a.best == null) return t("plans.verdict.unknown");
  if (a.best === "api") return t("plans.verdict.api", { v: fmtMoney(a.apiCost) });
  if (a.currentPlan && a.best === a.currentPlan) return t("plans.verdict.keep", { plan: a.best });
  if (a.currentPrice != null && a.bestPrice != null && a.bestPrice < a.currentPrice)
    return t("plans.verdict.cheaper", { plan: a.best, v: fmtMoney(a.currentPrice - a.bestPrice) });
  return t("plans.verdict.switch", { plan: a.best });
}

function PlanTool({ a }: { a: PlanAdvice }) {
  const { t } = useTranslation();
  const rows = [...a.options.map((o) => ({ key: o.name, label: o.name, price: o.price, fits: o.fits })), { key: "api", label: t("plans.api"), price: a.apiCost, fits: true as boolean | null }];
  const max = Math.max(1e-9, ...rows.map((r) => r.price));
  return (
    <div className="rounded-xl border border-line bg-bg-elev p-3.5" data-testid="plan-advice">
      <div className="flex flex-wrap items-center gap-2 text-[13px] font-medium">
        <Dot color={toolColor(a.tool)} />
        {toolName(a.tool)}
        {a.currentPlan && <span className="font-normal text-fg-3">{t("plans.now", { plan: a.currentPlan })}</span>}
      </div>
      <div className="mt-1 text-xs text-fg-2">{verdict(t, a)}</div>
      <div className="mt-0.5 text-[11px] text-fg-3">
        {a.peakWeekly != null ? t(a.capped ? "plans.peakCapped" : "plans.peak", { pct: fmtPercent(a.peakWeekly / 100) }) : t("plans.noPeak")}
      </div>
      <div className="mt-3 space-y-1.5">
        {rows.map((r) => {
          const best = a.best === r.key;
          return (
            <div key={r.key} className="flex items-center gap-2 text-xs">
              <span className={cn("w-16 shrink-0 truncate", best ? "font-medium text-fg" : "text-fg-2")}>{r.label}</span>
              <div className="h-1.5 flex-1 overflow-hidden rounded-full bg-surface-3">
                <motion.div
                  className="h-full rounded-full"
                  style={{ background: best ? "var(--accent)" : r.fits === false ? "var(--s-other)" : toolColor(a.tool), opacity: r.fits === false ? 0.5 : 1 }}
                  initial={{ width: 0 }}
                  animate={{ width: `${(r.price / max) * 100}%` }}
                  transition={{ duration: 0.5, ease: [0.16, 1, 0.3, 1] }}
                />
              </div>
              <span className="tabular w-16 shrink-0 text-right">{fmtMoney(r.price)}</span>
              <span className="w-20 shrink-0 text-right text-[10.5px]">
                {best ? (
                  <Badge tone="good">
                    <Check size={10} />
                    {t("plans.best")}
                  </Badge>
                ) : r.fits === false ? (
                  <span className="text-fg-3">{t("plans.tooSmall")}</span>
                ) : null}
              </span>
            </div>
          );
        })}
      </div>
      <p className="mt-2.5 text-[10.5px] text-fg-3">{t("plans.perMonth")}</p>
    </div>
  );
}

const SHOWN = 15;

/** A session priced on other models (drawer tab). */
export function SessionModels({ source, sessionId }: { source: string; sessionId: string }) {
  const { t } = useTranslation();
  const q = useCall<SessionWhatIf>("session_what_if", { source, sessionId });
  const [provider, setProvider] = useState("all");
  const [all, setAll] = useState(false);
  const d = q.data;
  if (!d) return <Skeleton className="h-40" />;
  if (d.alternatives.length === 0) return <Empty icon={<Sparkles size={18} />} title={t("sessionModels.none")} />;
  const providers = [...new Set(d.alternatives.map((a) => a.provider))];
  const picked = d.alternatives.filter((a) => provider === "all" || a.provider === provider);
  const shown = all ? picked : picked.slice(0, SHOWN);
  const max = Math.max(1e-9, d.actual, ...picked.map((a) => a.cost));
  const cheapest = d.alternatives[0];
  return (
    <div data-testid="session-models">
      <div className="mb-2 flex flex-wrap items-center justify-between gap-2 text-xs text-fg-2">
        <span>{t("sessionModels.actual", { v: fmtMoney(d.actual), models: d.models.map(shortModel).join(", ") })}</span>
        {cheapest.delta < 0 && <Badge tone="good">{t("sessionModels.save", { v: fmtMoney(-cheapest.delta), model: shortModel(cheapest.model) })}</Badge>}
      </div>
      <div className="mb-2 flex items-center justify-end">
        <Select value={provider} onChange={(e) => setProvider(e.target.value)} aria-label={t("sessionModels.provider")} data-testid="session-models-provider">
          <option value="all">{t("sessionModels.allProviders")}</option>
          {providers.map((p) => (
            <option key={p} value={p}>
              {PROVIDERS[p] ?? p}
            </option>
          ))}
        </Select>
      </div>
      <div className="max-h-[360px] overflow-y-auto">
        {shown.map((a, i) => {
          const own = d.models.includes(a.model);
          return (
            <motion.div
              key={a.model}
              initial={{ opacity: 0, y: 4 }}
              animate={{ opacity: 1, y: 0 }}
              transition={{ delay: Math.min(i, 12) * 0.02 }}
              className="flex items-center gap-2 border-t border-line py-1.5 text-xs first:border-t-0"
              data-testid="session-model-row"
            >
              <span className={cn("w-40 shrink-0 truncate", own ? "font-medium text-fg" : "text-fg-2")}>{shortModel(a.model)}</span>
              <div className="h-1.5 flex-1 overflow-hidden rounded-full bg-surface-3">
                <div className="h-full rounded-full" style={{ width: `${(a.cost / max) * 100}%`, background: own ? "var(--accent)" : a.delta < 0 ? "var(--s1)" : "var(--s-other)" }} />
              </div>
              <span className="tabular w-16 shrink-0 text-right font-medium">{fmtMoney(a.cost)}</span>
              <span className={cn("tabular w-16 shrink-0 text-right text-[11px]", a.delta < 0 ? "text-good" : a.delta > 0 ? "text-fg-3" : "text-fg-3")}>
                {own ? t("sessionModels.used") : `${a.delta < 0 ? "−" : "+"}${fmtMoney(Math.abs(a.delta))}`}
              </span>
            </motion.div>
          );
        })}
      </div>
      {picked.length > shown.length && (
        <Button variant="ghost" size="sm" className="mt-1" onClick={() => setAll(true)}>
          {t("sessionModels.showAll", { count: picked.length })}
        </Button>
      )}
      <p className="mt-2 text-[10.5px] text-fg-3">{t("sessionModels.note")}</p>
    </div>
  );
}

import { Gauge, Pencil, Plus, Trash2, Wallet } from "lucide-react";
import { motion } from "motion/react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { PageHeader } from "@/components/layout/AppShell";
import { Card, CardHeader, Grid } from "@/components/ui/card";
import { Badge, Dot, Empty, Input, Meter, Select, Skeleton } from "@/components/ui/misc";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/overlay";
import { Sparkline } from "@/components/Sparkline";
import { paceText, type ForecastData } from "@/components/Insights";
import { useAction, useAppInfo, useCall, useDash } from "@/hooks/api";
import { fmtCompact, fmtDay, fmtMoney, fmtPercent, fmtRelative, fmtTokens } from "@/lib/format";
import { TOOLS, toolColor, toolName } from "@/lib/tools";
import type { LimitWindow } from "@/bindings/LimitWindow";
import type { BudgetStatus } from "@/bindings/BudgetStatus";
import type { Budget } from "@/bindings/Budget";
import type { Subscription } from "@/bindings/Subscription";
import type { SubscriptionValue } from "@/bindings/SubscriptionValue";

function Ring({ fraction, size = 64 }: { fraction: number; size?: number }) {
  const f = Math.max(0, Math.min(1, fraction));
  const r = size / 2 - 5;
  const c = 2 * Math.PI * r;
  const color = f >= 0.95 ? "var(--bad)" : f >= 0.8 ? "var(--serious)" : f >= 0.6 ? "var(--warn)" : "var(--accent)";
  return (
    <svg width={size} height={size} className="-rotate-90" aria-hidden>
      <circle cx={size / 2} cy={size / 2} r={r} fill="none" stroke="var(--surface-3)" strokeWidth={5} />
      <motion.circle
        cx={size / 2}
        cy={size / 2}
        r={r}
        fill="none"
        stroke={color}
        strokeWidth={5}
        strokeLinecap="round"
        strokeDasharray={c}
        initial={{ strokeDashoffset: c }}
        animate={{ strokeDashoffset: c * (1 - f) }}
        transition={{ type: "spring", stiffness: 60, damping: 18 }}
      />
    </svg>
  );
}

function windowLabel(t: TFunction, w: string) {
  if (w === "5h") return t("limits.windows.5h");
  if (w === "weekly") return t("limits.windows.weekly");
  if (w.startsWith("model_weekly:")) return t("limits.windows.modelWeekly", { model: w.slice(13) });
  return w;
}

export default function Limits() {
  const { t } = useTranslation();
  const limits = useCall<LimitWindow[]>("limits");
  const fc = useCall<ForecastData>("forecast");
  const netError = useCall<string | null>("claude_limits_error");
  const now = useAppInfo().data?.now ?? Date.now();
  return (
    <>
      <PageHeader title={t("limits.title")} subtitle={t("limits.subtitle")} />
      {netError.data && (
        <p role="status" className="mb-3 rounded-xl border border-warn/40 bg-warn/10 px-4 py-2 text-xs text-fg-2">
          {t("limits.netError", { error: netError.data })}
        </p>
      )}
      <Grid className="grid-cols-1 md:grid-cols-2 xl:grid-cols-3">
        {!limits.data ? (
          Array.from({ length: 3 }, (_, i) => <Skeleton key={i} className="h-40 rounded-2xl" />)
        ) : limits.data.length === 0 ? (
          <Card className="md:col-span-2 xl:col-span-3">
            <Empty icon={<Gauge size={18} />} title={t("limits.empty.title")} body={t("limits.empty.body")} />
          </Card>
        ) : (
          limits.data.map((w) => {
            const used = (w.usedPercent ?? 0) / 100;
            const f = fc.data?.limits.find((x) => x.tool === w.tool && x.window === w.window);
            const pace = paceText(t, f);
            return (
              <Card key={`${w.tool}:${w.window}`} className="p-4">
                <div className="flex items-start gap-4">
                  <div className="relative">
                    <Ring fraction={used} />
                    <div className="absolute inset-0 grid place-items-center text-[13px] font-semibold">{w.usedPercent == null ? "—" : fmtPercent(used)}</div>
                  </div>
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2 text-[13px] font-medium">
                      <Dot color={toolColor(w.tool)} />
                      {toolName(w.tool)}
                    </div>
                    <div className="mt-0.5 text-xs text-fg-2">{windowLabel(t, w.window)}</div>
                    <div className="mt-2 flex flex-wrap gap-1.5">
                      {w.plan && <Badge>{w.plan}</Badge>}
                      {w.isEstimate && <Badge tone="warn">{t("limits.estimate")}</Badge>}
                    </div>
                  </div>
                </div>
                {pace && (
                  <div className={`mt-3 text-xs ${f?.hitsBeforeReset ? "text-serious" : "text-fg-2"}`}>
                    {pace}
                    {f?.basis === "usage" && <span className="text-fg-3"> · {t("forecast.basisUsage")}</span>}
                  </div>
                )}
                <div className="mt-3 space-y-1 text-[11px] text-fg-3">
                  {w.resetsAt != null && <div>{t("limits.resets", { when: fmtRelative(w.resetsAt, now) })}</div>}
                  <div>{t("limits.observed", { when: fmtRelative(w.observedAt, now), origin: t(`limits.origins.${w.origin}`, { defaultValue: w.origin }) })}</div>
                </div>
                {w.history.length > 1 && (
                  <div className="-mx-4 -mb-4 mt-2">
                    <Sparkline values={w.history.map((p) => p.usedPercent)} height={34} />
                  </div>
                )}
              </Card>
            );
          })
        )}
      </Grid>
      <Grid className="mt-4 grid-cols-1 xl:grid-cols-2">
        <Budgets />
        <Subscriptions />
      </Grid>
    </>
  );
}

function Budgets() {
  const { t } = useTranslation();
  const b = useCall<BudgetStatus[]>("budgets");
  const del = useAction<{ id: number }>("budget_delete", ["budgets"]);
  const [edit, setEdit] = useState<Budget | null>(null);
  return (
    <Card>
      <CardHeader
        title={t("budgets.title")}
        subtitle={t("budgets.subtitle")}
        right={
          <Button size="sm" onClick={() => setEdit({ period: "monthly", kind: "usd", amount: 100 })}>
            <Plus size={13} />
            {t("budgets.add")}
          </Button>
        }
      />
      <div className="space-y-3 p-5 pt-4">
        {!b.data ? (
          <Skeleton className="h-24" />
        ) : b.data.length === 0 ? (
          <Empty icon={<Wallet size={18} />} title={t("budgets.empty")} />
        ) : (
          b.data.map((s) => {
            const fmt = s.budget.kind === "usd" ? (n: number) => fmtMoney(n) : fmtTokens;
            const over = s.projected > s.budget.amount;
            return (
              <div key={s.budget.id} className="group rounded-xl border border-line bg-bg-elev p-3.5">
                <div className="flex items-center gap-2 text-[13px]">
                  <span className="font-medium">{t(`budgets.periods.${s.budget.period}`)}</span>
                  <span className="text-fg-3">· {s.budget.tool ? toolName(s.budget.tool) : t("budgets.allTools")}</span>
                  <div className="ml-auto flex opacity-0 transition-opacity group-hover:opacity-100">
                    <Button variant="ghost" size="iconSm" aria-label={t("common.edit")} onClick={() => setEdit(s.budget)}>
                      <Pencil size={13} />
                    </Button>
                    <Button variant="ghost" size="iconSm" aria-label={t("common.delete")} onClick={() => s.budget.id != null && del.mutate({ id: s.budget.id })}>
                      <Trash2 size={13} />
                    </Button>
                  </div>
                </div>
                <div className="mt-2 flex items-baseline gap-1.5">
                  <span className="text-lg font-semibold tracking-tight">{fmt(s.used)}</span>
                  <span className="text-xs text-fg-3">/ {fmt(s.budget.amount)}</span>
                  <span className="ml-auto text-xs text-fg-2">{fmtPercent(s.fraction)}</span>
                </div>
                <Meter fraction={s.fraction} className="mt-2" />
                <div className={`mt-2 text-[11px] ${over ? "text-serious" : "text-fg-3"}`}>
                  {t("budgets.projected", { v: fmt(s.projected) })} · {fmtDay(s.fromDay)} – {fmtDay(s.toDay)}
                </div>
              </div>
            );
          })
        )}
      </div>
      {edit && <BudgetDialog budget={edit} onClose={() => setEdit(null)} />}
    </Card>
  );
}

function BudgetDialog({ budget, onClose }: { budget: Budget; onClose: () => void }) {
  const { t } = useTranslation();
  const [b, setB] = useState(budget);
  const save = useAction<{ budget: Budget }>("budget_save", ["budgets"]);
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={budget.id ? t("budgets.edit") : t("budgets.add")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" disabled={!(b.amount > 0)} onClick={() => save.mutate({ budget: b }, { onSuccess: onClose })}>
            {t("common.save")}
          </Button>
        </>
      }
    >
      <div className="grid grid-cols-2 gap-3">
        <label className="text-xs text-fg-3">
          {t("budgets.period")}
          <Select className="mt-1 w-full" value={b.period} onChange={(e) => setB({ ...b, period: e.target.value as Budget["period"] })}>
            {(["daily", "weekly", "monthly"] as const).map((p) => (
              <option key={p} value={p}>
                {t(`budgets.periods.${p}`)}
              </option>
            ))}
          </Select>
        </label>
        <label className="text-xs text-fg-3">
          {t("budgets.kind")}
          <Select className="mt-1 w-full" value={b.kind} onChange={(e) => setB({ ...b, kind: e.target.value as Budget["kind"] })}>
            <option value="usd">{t("budgets.kinds.usd")}</option>
            <option value="tokens">{t("budgets.kinds.tokens")}</option>
          </Select>
        </label>
        <label className="text-xs text-fg-3">
          {t("budgets.amount")}
          <Input className="mt-1" type="number" min={0} step="any" value={b.amount} onChange={(e) => setB({ ...b, amount: Number(e.target.value) })} />
        </label>
        <label className="text-xs text-fg-3">
          {t("budgets.tool")}
          <Select className="mt-1 w-full" value={b.tool ?? ""} onChange={(e) => setB({ ...b, tool: e.target.value || undefined })}>
            <option value="">{t("budgets.allTools")}</option>
            {Object.entries(TOOLS).map(([id, m]) => (
              <option key={id} value={id}>
                {m.name}
              </option>
            ))}
          </Select>
        </label>
      </div>
      <p className="mt-3 text-[11px] text-fg-3">{t("budgets.usdNote")}</p>
    </Dialog>
  );
}

function Subscriptions() {
  const { t } = useTranslation();
  const s = useDash<{ plans: Subscription[]; value: SubscriptionValue[] }>("subscriptions");
  const del = useAction<{ id: number }>("subscription_delete", ["subscriptions"]);
  const [edit, setEdit] = useState<Subscription | null>(null);
  return (
    <Card>
      <CardHeader
        title={t("subs.title")}
        subtitle={t("subs.subtitle")}
        right={
          <Button size="sm" onClick={() => setEdit({ tool: "claude_code", plan: "Pro", monthlyPrice: 20, currency: "USD" })}>
            <Plus size={13} />
            {t("subs.add")}
          </Button>
        }
      />
      <div className="space-y-3 p-5 pt-4">
        {!s.data ? (
          <Skeleton className="h-24" />
        ) : s.data.plans.length === 0 ? (
          <Empty icon={<Wallet size={18} />} title={t("subs.empty.title")} body={t("subs.empty.body")} />
        ) : (
          <>
            {s.data.value.map((v) => (
              <div key={v.tool} className="rounded-xl border border-line bg-bg-elev p-3.5">
                <div className="flex items-center gap-2 text-[13px] font-medium">
                  <Dot color={toolColor(v.tool)} />
                  {toolName(v.tool)}
                  {v.multiple != null && (
                    <motion.span initial={{ scale: 0.8, opacity: 0 }} animate={{ scale: 1, opacity: 1 }} className="ml-auto text-lg font-semibold tracking-tight text-accent">
                      {v.multiple >= 10 ? fmtCompact(v.multiple) : v.multiple.toFixed(1)}×
                    </motion.span>
                  )}
                </div>
                <div className="mt-1 text-xs text-fg-3">
                  {t("subs.value", { api: fmtMoney(v.apiCost), paid: fmtMoney(v.monthlyPrice * v.months), months: v.months.toFixed(1) })}
                </div>
              </div>
            ))}
            <div className="divide-y divide-line rounded-xl border border-line">
              {s.data.plans.map((p) => (
                <div key={p.id} className="group flex items-center gap-2 px-3 py-2 text-xs">
                  <Dot color={toolColor(p.tool)} />
                  <span className="font-medium">{toolName(p.tool)}</span>
                  <span className="text-fg-3">{p.plan}</span>
                  <span className="tabular ml-auto">
                    {p.monthlyPrice} {p.currency}
                    {t("subs.perMonth")}
                  </span>
                  <Button variant="ghost" size="iconSm" aria-label={t("common.edit")} onClick={() => setEdit(p)}>
                    <Pencil size={12} />
                  </Button>
                  <Button variant="ghost" size="iconSm" aria-label={t("common.delete")} onClick={() => p.id != null && del.mutate({ id: p.id })}>
                    <Trash2 size={12} />
                  </Button>
                </div>
              ))}
            </div>
          </>
        )}
      </div>
      {edit && <SubDialog sub={edit} onClose={() => setEdit(null)} />}
    </Card>
  );
}

function SubDialog({ sub, onClose }: { sub: Subscription; onClose: () => void }) {
  const { t } = useTranslation();
  const [s, setS] = useState(sub);
  const save = useAction<{ subscription: Subscription }>("subscription_save", ["subscriptions"]);
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={sub.id ? t("subs.edit") : t("subs.add")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" onClick={() => save.mutate({ subscription: s }, { onSuccess: onClose })}>
            {t("common.save")}
          </Button>
        </>
      }
    >
      <div className="grid grid-cols-2 gap-3">
        <label className="text-xs text-fg-3">
          {t("budgets.tool")}
          <Select className="mt-1 w-full" value={s.tool} onChange={(e) => setS({ ...s, tool: e.target.value })}>
            {Object.entries(TOOLS).map(([id, m]) => (
              <option key={id} value={id}>
                {m.name}
              </option>
            ))}
          </Select>
        </label>
        <label className="text-xs text-fg-3">
          {t("subs.plan")}
          <Input className="mt-1" value={s.plan} onChange={(e) => setS({ ...s, plan: e.target.value })} />
        </label>
        <label className="text-xs text-fg-3">
          {t("subs.price")}
          <Input className="mt-1" type="number" min={0} step="any" value={s.monthlyPrice} onChange={(e) => setS({ ...s, monthlyPrice: Number(e.target.value) })} />
        </label>
        <label className="text-xs text-fg-3">
          {t("subs.currency")}
          <Input className="mt-1" value={s.currency} maxLength={3} onChange={(e) => setS({ ...s, currency: e.target.value.toUpperCase() })} />
        </label>
        <label className="text-xs text-fg-3">
          {t("subs.start")}
          <Input className="mt-1" type="date" value={s.startDate ?? ""} onChange={(e) => setS({ ...s, startDate: e.target.value || undefined })} />
        </label>
        <label className="text-xs text-fg-3">
          {t("subs.end")}
          <Input className="mt-1" type="date" value={s.endDate ?? ""} onChange={(e) => setS({ ...s, endDate: e.target.value || undefined })} />
        </label>
      </div>
    </Dialog>
  );
}

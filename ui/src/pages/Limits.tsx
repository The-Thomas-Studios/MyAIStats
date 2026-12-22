import { ChevronRight, Gauge, Pencil, Plus, PlugZap, Trash2, Wallet } from "lucide-react";
import { BestStartCard } from "@/components/Pace";
import { AnimatePresence, motion } from "motion/react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { TurnOn } from "@/components/TurnOn";
import { PageHeader } from "@/components/layout/AppShell";
import { Card, CardHeader, Grid } from "@/components/ui/card";
import { Badge, Dot, Empty, Input, Meter, Select, Skeleton } from "@/components/ui/misc";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/overlay";
import { Sparkline } from "@/components/Sparkline";
import { paceText, type ForecastData } from "@/components/Insights";
import { StatuslineHelpers } from "@/components/StatuslineSettings";
import { PlanAdviceCard } from "@/components/AgentExtras";
import {
  BonusCard,
  ExtraUsageCard,
  FallbackBanner,
  LimitHeatmapCard,
  ResetTimeline,
  SavedLine,
  SavedResets,
  SpendHints,
  UnusedCard,
  type ResetsData,
} from "@/components/LimitExtras";
import { useAction, useAppInfo, useCall, useDash } from "@/hooks/api";
import { fmtCompact, fmtDay, fmtDuration, fmtMoney, fmtPercent, fmtRelative, fmtTokens } from "@/lib/format";
import { TOOLS, toolColor, toolName } from "@/lib/tools";
import type { HelperStatus } from "@/bindings/HelperStatus";
import type { LimitWindow } from "@/bindings/LimitWindow";
import type { BudgetStatus } from "@/bindings/BudgetStatus";
import type { Budget } from "@/bindings/Budget";
import type { Subscription } from "@/bindings/Subscription";
import type { SubscriptionValue } from "@/bindings/SubscriptionValue";
import type { PlanStatus } from "@/bindings/PlanStatus";
import { cn } from "@/lib/cn";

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
  const m = /^(\d+)m$/.exec(w);
  if (m) {
    const minutes = Number(m[1]);
    if (minutes % 1440 === 0) return t("limits.windows.days", { count: minutes / 1440 });
    if (minutes % 60 === 0) return t("limits.windows.hours", { count: minutes / 60 });
  }
  return w;
}

/** 5-hour first, then weekly, per-model weeks, anything else. */
function windowOrder(w: string) {
  if (w === "5h") return 0;
  if (w === "weekly") return 1;
  if (w.startsWith("model_weekly:")) return 2;
  return 3;
}

export interface ClaudeStatus {
  recentUsage: boolean;
  statusline: boolean;
  network: boolean;
  /** Where the Claude windows shown come from. */
  source: "api" | "statusline" | "none";
  error: string | null;
  errorKind: string | null;
  okAt: number | null;
}

export default function Limits() {
  const { t } = useTranslation();
  const limits = useCall<LimitWindow[]>("limits");
  const others = useCall<LimitWindow[]>("limits_accounts").data ?? [];
  // Windows of accounts not signed in now: one card per tool and account.
  const byAccount = new Map<string, LimitWindow[]>();
  for (const w of others) {
    const k = `${w.tool}|${w.accountId ?? ""}`;
    byAccount.set(k, [...(byAccount.get(k) ?? []), w]);
  }
  for (const ws of byAccount.values()) ws.sort((a, b) => windowOrder(a.window) - windowOrder(b.window));
  const multi = new Set(others.map((w) => w.tool));
  const netError = useCall<string | null>("claude_limits_error");
  const claude = useCall<ClaudeStatus>("claude_limits_status").data;
  const resets = useCall<ResetsData>("resets").data;
  const byTool = new Map<string, LimitWindow[]>();
  for (const w of limits.data ?? []) byTool.set(w.tool, [...(byTool.get(w.tool) ?? []), w]);
  for (const ws of byTool.values()) ws.sort((a, b) => windowOrder(a.window) - windowOrder(b.window));
  const claudeWindows = byTool.get("claude_code");
  // Claude Code does not write its limits to its logs: without the helper (or the network
  // opt-in) there is nothing to show, so the helper is required.
  const needHelper = !!claude?.recentUsage && !claudeWindows;
  return (
    <>
      <PageHeader title={t("limits.title")} subtitle={t("limits.subtitle")} />
      {needHelper && <ClaudeHelperRequired network={claude!.network} />}
      <FallbackBanner reason={resets?.fallbackReason} error={netError.data} statusline={claude?.source === "statusline"} />
      <SpendHints data={resets} />
      <Grid className="grid-cols-1 lg:grid-cols-2">
        {!limits.data ? (
          Array.from({ length: 2 }, (_, i) => <Skeleton key={i} className="h-48 rounded-2xl" />)
        ) : byTool.size === 0 ? (
          !needHelper && (
          <Card className="lg:col-span-2">
            <Empty icon={<Gauge size={18} />} title={t("limits.empty.title")} body={t("limits.empty.body")} />
          </Card>
          )
        ) : (
          <>
            {[...byTool.entries()].map(([tool, ws]) => (
              <ToolLimits key={tool} tool={tool} windows={ws} source={tool === "claude_code" ? claude?.source : undefined} resets={tool === "claude_code" ? resets : undefined} account={multi.has(tool) ? ws[0]?.account : undefined} />
            ))}
            {[...byAccount.entries()].map(([k, ws]) => (
              <ToolLimits key={k} tool={ws[0].tool} windows={ws} account={ws[0].account} other />
            ))}
          </>
        )}
      </Grid>
      {(claudeWindows || resets?.banked || resets?.extra) && (
        <Grid className="mt-4 grid-cols-1 lg:grid-cols-3">
          <SavedResets data={resets} network={!!claude?.network} />
          <div className="space-y-4 lg:col-span-2">
            <BonusCard data={resets} />
            <ExtraUsageCard data={resets} />
          </div>
        </Grid>
      )}
      {(limits.data?.length ?? 0) > 0 && (
        <Grid className="mt-4 grid-cols-1 lg:grid-cols-2">
          <ResetTimeline />
          <div className="space-y-4">
            <UnusedCard data={resets} />
            <LimitHeatmapCard windows={limits.data ?? []} />
          </div>
        </Grid>
      )}
      <Grid className="mt-4 grid-cols-1">
        <BestStartCard />
      </Grid>
      <Grid className="mt-4 grid-cols-1">
        <Subscriptions />
        <PlanAdviceCard />
        <Budgets />
      </Grid>
    </>
  );
}

/** Claude Code keeps its limits to itself: the status-line helper is the way to read them. */
function ClaudeHelperRequired({ network }: { network: boolean }) {
  const { t } = useTranslation();
  const helpers = useCall<{ available: boolean; helpers: HelperStatus[] }>("statusline_status").data;
  // Installed but silent: Claude Code only feeds the helper when it runs in a terminal or IDE
  // on this computer, never from cloud sessions or the Claude app.
  const waiting = !!helpers?.helpers.some((h) => h.tool === "claude" && h.installed);
  return (
    <Card className="mb-4 border-warn/40 p-5" data-testid="claude-helper-required">
      <div className="flex items-start gap-3">
        <span className="mt-0.5 rounded-lg bg-warn/15 p-1.5 text-warn">
          <PlugZap size={16} />
        </span>
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2 text-[13px] font-semibold">
            <Dot color={toolColor("claude_code")} />
            {t(waiting ? "limits.claude.waitingTitle" : "limits.claude.title")}
          </div>
          <p className="mt-1 text-xs leading-relaxed text-fg-2" data-testid="claude-helper-text">
            {t(waiting ? "limits.claude.waiting" : "limits.claude.required")}
          </p>
          <div className="mt-3 rounded-xl border border-line bg-bg-elev px-3">
            <StatuslineHelpers only="claude" />
          </div>
          {!network && <TurnOn className="mt-3" where="settings" anchor="network" what={t("settings.optin.claudeOauthLimits.label")} />}
        </div>
      </div>
    </Card>
  );
}

function ToolLimits({
  tool,
  windows,
  source,
  resets,
  account,
  other = false,
}: {
  tool: string;
  windows: LimitWindow[];
  source?: ClaudeStatus["source"];
  /** Claude only: its saved resets are named under the windows. */
  resets?: ResetsData;
  /** The account's name, when the tool has several. */
  account?: string | null;
  /** An account not signed in now: no forecast, last values as seen. */
  other?: boolean;
}) {
  const { t } = useTranslation();
  const forecast = useCall<ForecastData>("forecast");
  const fc = other ? { data: undefined } : forecast;
  const now = useAppInfo().data?.now ?? Date.now();
  const plan = windows.find((w) => w.plan)?.plan;
  return (
    <Card className="p-4" data-testid={other ? "limit-card-other" : "limit-card"}>
      <div className="flex flex-wrap items-center gap-2 text-[13px] font-medium">
        <Dot color={toolColor(tool)} />
        {toolName(tool)}
        {account !== undefined && <span className="font-normal text-fg-2" data-testid="limit-account">· {account ?? t("accounts.unknown")}</span>}
        {plan && <Badge>{plan}</Badge>}
        {other && <span className="text-[11px] font-normal text-fg-3">{t("accounts.notNow")}</span>}
        {source && source !== "none" && (
          <span className="ml-auto" data-testid="limit-source">
            <Badge tone={source === "api" ? "accent" : "neutral"}>{t(`limits.source.${source}`)}</Badge>
          </span>
        )}
      </div>
      <div className="mt-3 divide-y divide-line">
        {windows.map((w) => {
          const used = (w.usedPercent ?? 0) / 100;
          const f = fc.data?.limits.find((x) => x.tool === w.tool && x.window === w.window);
          const pace = paceText(t, f);
          return (
            <div key={w.window} className="flex items-start gap-4 py-3 first:pt-0 last:pb-0" data-testid="limit-window">
              <div className="relative shrink-0">
                <Ring fraction={used} size={56} />
                <div className="absolute inset-0 grid place-items-center text-[12px] font-semibold">{w.usedPercent == null ? "—" : fmtPercent(used)}</div>
              </div>
              <div className="min-w-0 flex-1">
                <div className="text-xs font-medium text-fg">{windowLabel(t, w.window)}</div>
                {pace && (
                  <div className={`mt-1 text-xs ${f?.hitsBeforeReset ? "text-serious" : "text-fg-2"}`}>
                    {pace}
                    {f?.basis === "usage" && <span className="text-fg-3"> · {t("forecast.basisUsage")}</span>}
                  </div>
                )}
                {f?.useNow && w.resetsAt != null && (
                  <div className="mt-1 text-xs text-accent" data-testid="use-now">
                    {t("limits.useNow", { dur: fmtDuration(w.resetsAt - now), pct: Math.round(w.usedPercent ?? 0) })}
                  </div>
                )}
                <div className="mt-1 space-y-0.5 text-[11px] text-fg-3">
                  {w.resetsAt != null && <div>{t("limits.resets", { when: fmtRelative(w.resetsAt, now) })}</div>}
                  <div>{t("limits.observed", { when: fmtRelative(w.observedAt, now), origin: t(`limits.origins.${w.origin}`, { defaultValue: w.origin }) })}</div>
                </div>
              </div>
              {w.history.length > 1 && (
                <div className="w-28 shrink-0 self-center">
                  <Sparkline values={w.history.map((p) => p.usedPercent)} height={30} />
                </div>
              )}
            </div>
          );
        })}
      </div>
      <SavedLine data={resets} />
    </Card>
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

const PERIODS = [1, 3, 6, 12, 24] as const;
const isoToday = () => new Date().toISOString().slice(0, 10);

function multipleText(m: number) {
  return `${m >= 10 ? fmtCompact(m) : m.toFixed(1)}×`;
}

function PlanStatusBadge({ status }: { status: PlanStatus }) {
  const { t } = useTranslation();
  const tone = status === "active" ? "good" : status === "upcoming" ? "accent" : "neutral";
  return <Badge tone={tone}>{t(`subs.status.${status}`)}</Badge>;
}

function Subscriptions() {
  const { t } = useTranslation();
  const s = useDash<{ plans: Subscription[]; value: SubscriptionValue[] }>("subscriptions");
  const [edit, setEdit] = useState<Subscription | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const fresh = (tool = "claude_code"): Subscription => ({ tool, plan: "Pro", price: 20, periodMonths: 1, currency: "USD", startDate: isoToday() });
  return (
    <Card>
      <CardHeader
        title={t("subs.title")}
        subtitle={t("subs.subtitle")}
        right={
          <Button size="sm" onClick={() => setEdit(fresh())}>
            <Plus size={13} />
            {t("subs.add")}
          </Button>
        }
      />
      <div className="space-y-2 p-5 pt-4">
        {!s.data ? (
          <Skeleton className="h-24" />
        ) : s.data.plans.length === 0 ? (
          <Empty icon={<Wallet size={18} />} title={t("subs.empty.title")} body={t("subs.empty.body")} />
        ) : (
          s.data.value.map((v) => (
            <ToolSubscriptions
              key={v.tool}
              value={v}
              plans={s.data!.plans.filter((p) => p.tool === v.tool)}
              open={open === v.tool}
              onToggle={() => setOpen(open === v.tool ? null : v.tool)}
              onEdit={setEdit}
              onAdd={() => setEdit(fresh(v.tool))}
            />
          ))
        )}
      </div>
      {edit && <SubDialog sub={edit} onClose={() => setEdit(null)} />}
    </Card>
  );
}

function ToolSubscriptions({
  value: v,
  plans,
  open,
  onToggle,
  onEdit,
  onAdd,
}: {
  value: SubscriptionValue;
  plans: Subscription[];
  open: boolean;
  onToggle: () => void;
  onEdit: (s: Subscription) => void;
  onAdd: () => void;
}) {
  const { t } = useTranslation();
  const del = useAction<{ id: number }>("subscription_delete", ["subscriptions"]);
  // The plan shown on the collapsed row: the running one, else the latest.
  const lead = v.plans.find((p) => p.status === "active") ?? v.plans[v.plans.length - 1];
  const leadPlan = plans.find((p) => p.id === lead?.id);
  return (
    <div className="overflow-hidden rounded-xl border border-line bg-bg-elev">
      <button type="button" onClick={onToggle} aria-expanded={open} className="flex w-full items-center gap-3 p-3.5 text-left transition-colors hover:bg-surface-2">
        <ChevronRight size={14} className={cn("shrink-0 text-fg-3 transition-transform", open && "rotate-90")} />
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2 text-[13px] font-medium">
            <Dot color={toolColor(v.tool)} />
            {toolName(v.tool)}
            {leadPlan && <span className="font-normal text-fg-3">{leadPlan.plan}</span>}
            <Badge tone={v.active ? "good" : "neutral"}>{t(v.active ? "subs.status.active" : "subs.status.expired")}</Badge>
            {plans.length > 1 && <span className="text-[11px] font-normal text-fg-3">{t("subs.plans", { count: plans.length })}</span>}
          </div>
          <div className="mt-1 text-xs text-fg-3">
            {v.paid > 0 ? t("subs.summary", { api: fmtMoney(v.apiCost), paid: fmtMoney(v.paid) }) : t("subs.summaryFree", { api: fmtMoney(v.apiCost) })}
            {v.nextChargeDay != null && ` · ${t("subs.nextCharge", { date: fmtDay(v.nextChargeDay!) })}`}
          </div>
          {v.bonusUsd > 0 && (
            <div className="mt-0.5 text-[11px] text-good" data-testid="sub-bonus">
              {t("subs.bonus", { v: fmtMoney(v.bonusUsd) })}
              {v.multipleWithBonus != null && ` · ${t("subs.withBonus", { m: multipleText(v.multipleWithBonus) })}`}
            </div>
          )}
        </div>
        {v.multiple != null ? (
          <span className="text-lg font-semibold tracking-tight text-accent">{multipleText(v.multiple)}</span>
        ) : (
          <Badge tone="accent">{t("subs.free")}</Badge>
        )}
      </button>
      <AnimatePresence initial={false}>
        {open && (
          <motion.div initial={{ height: 0, opacity: 0 }} animate={{ height: "auto", opacity: 1 }} exit={{ height: 0, opacity: 0 }} transition={{ duration: 0.2 }}>
            <div className="space-y-3 border-t border-line p-3.5">
              {[...v.plans].reverse().map((pv) => {
                const p = plans.find((x) => x.id === pv.id);
                if (!p) return null;
                const per = PERIODS.includes(p.periodMonths as (typeof PERIODS)[number]) ? t(`subs.per.${p.periodMonths}`) : `/${p.periodMonths}`;
                return (
                  <div key={pv.id} className="rounded-lg border border-line">
                    <div className="group flex flex-wrap items-center gap-2 px-3 py-2 text-xs">
                      <span className="font-medium">{p.plan || toolName(p.tool)}</span>
                      <PlanStatusBadge status={pv.status} />
                      <span className="text-fg-3">
                        {pv.fromDay != null && `${fmtDay(pv.fromDay, { day: "numeric", month: "short", year: "numeric" })} – ${p.endDate ? fmtDay(pv.toDay!, { day: "numeric", month: "short", year: "numeric" }) : "…"}`}
                      </span>
                      <span className="tabular ml-auto">
                        {p.price > 0 ? `${p.price} ${p.currency}${per}` : t("subs.free")}
                      </span>
                      <Button variant="ghost" size="iconSm" aria-label={t("common.edit")} onClick={() => onEdit(p)}>
                        <Pencil size={12} />
                      </Button>
                      <Button variant="ghost" size="iconSm" aria-label={t("common.delete")} onClick={() => p.id != null && del.mutate({ id: p.id })}>
                        <Trash2 size={12} />
                      </Button>
                    </div>
                    {pv.cycles.length === 0 ? (
                      <div className="border-t border-line px-3 py-2 text-[11px] text-fg-3">{t("subs.noCharges")}</div>
                    ) : (
                      <div className="max-h-56 overflow-auto border-t border-line">
                        <table className="w-full text-[11.5px]">
                          <thead className="sticky top-0 bg-surface-2 text-fg-3">
                            <tr>
                              <th className="px-3 py-1.5 text-left font-normal">{t("subs.cols.period")}</th>
                              <th className="px-3 py-1.5 text-left font-normal">{t("subs.cols.charged")}</th>
                              <th className="px-3 py-1.5 text-right font-normal">{t("subs.cols.price")}</th>
                              <th className="px-3 py-1.5 text-right font-normal">{t("subs.cols.tokens")}</th>
                              <th className="px-3 py-1.5 text-right font-normal">{t("subs.cols.api")}</th>
                              {pv.bonusUsd > 0 && <th className="px-3 py-1.5 text-right font-normal">{t("subs.cols.bonus")}</th>}
                              <th className="px-3 py-1.5 text-right font-normal">{t("subs.cols.multiple")}</th>
                            </tr>
                          </thead>
                          <tbody className="tabular">
                            {pv.cycles.map((c) => (
                              <tr key={c.chargeDay} className="border-t border-line">
                                <td className="px-3 py-1.5">
                                  {fmtDay(c.fromDay)} – {fmtDay(c.current ? c.periodEndDay : c.toDay, { day: "numeric", month: "short", year: "numeric" })}
                                  {c.current && <span className="ml-1.5 text-accent">· {t("subs.current")}</span>}
                                </td>
                                <td className="px-3 py-1.5 text-fg-2">{fmtDay(c.chargeDay, { day: "numeric", month: "short", year: "numeric" })}</td>
                                <td className="px-3 py-1.5 text-right">{c.price > 0 ? `${c.price} ${p.currency}` : t("subs.free")}</td>
                                <td className="px-3 py-1.5 text-right text-fg-2">{fmtTokens(c.tokens)}</td>
                                <td className="px-3 py-1.5 text-right">{fmtMoney(c.apiCost)}</td>
                                {pv.bonusUsd > 0 && <td className="px-3 py-1.5 text-right text-good">{c.bonusUsd > 0 ? `+${fmtMoney(c.bonusUsd)}` : "—"}</td>}
                                <td className="px-3 py-1.5 text-right font-medium text-accent">{c.multiple != null ? multipleText(c.multiple) : "—"}</td>
                              </tr>
                            ))}
                          </tbody>
                        </table>
                      </div>
                    )}
                  </div>
                );
              })}
              <Button size="sm" variant="ghost" onClick={onAdd}>
                <Plus size={13} />
                {t("subs.add")}
              </Button>
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

function SubDialog({ sub, onClose }: { sub: Subscription; onClose: () => void }) {
  const { t } = useTranslation();
  const [s, setS] = useState(sub);
  const active = !s.endDate;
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
          <Input className="mt-1" type="number" min={0} step="any" value={s.price} onChange={(e) => setS({ ...s, price: Number(e.target.value) })} />
        </label>
        <label className="text-xs text-fg-3">
          {t("subs.currency")}
          <Input className="mt-1" value={s.currency} maxLength={3} onChange={(e) => setS({ ...s, currency: e.target.value.toUpperCase() })} />
        </label>
        <label className="col-span-2 text-xs text-fg-3">
          {t("subs.periodLabel")}
          <Select className="mt-1 w-full" value={s.periodMonths} onChange={(e) => setS({ ...s, periodMonths: Number(e.target.value) })} data-testid="sub-period">
            {PERIODS.map((n) => (
              <option key={n} value={n}>
                {t(`subs.every.${n}`)}
              </option>
            ))}
          </Select>
        </label>
        <label className="text-xs text-fg-3">
          {t("subs.start")}
          <Input className="mt-1" type="date" value={s.startDate ?? ""} onChange={(e) => setS({ ...s, startDate: e.target.value || undefined })} />
        </label>
        <label className="text-xs text-fg-3">
          {t("subs.end")}
          <Input
            type="date"
            disabled={active}
            min={s.startDate}
            value={s.endDate ?? ""}
            onChange={(e) => setS({ ...s, endDate: e.target.value || undefined })}
            className="mt-1 disabled:opacity-40"
            data-testid="sub-end"
          />
        </label>
        <label className="col-span-2 flex items-center gap-2 text-xs text-fg-2">
          <input
            type="checkbox"
            className="accent-[var(--accent)]"
            checked={active}
            onChange={(e) => setS({ ...s, endDate: e.target.checked ? undefined : (s.endDate ?? isoToday()) })}
            data-testid="sub-active"
          />
          {t("subs.status.active")}
        </label>
        {active && <p className="col-span-2 -mt-1 text-[11px] text-fg-3">{t("subs.activeHint")}</p>}
      </div>
    </Dialog>
  );
}

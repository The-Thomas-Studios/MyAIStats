import { useCallback, useMemo, type ReactNode } from "react";
import { AlertTriangle, FileText, Gauge, Repeat, Timer, Wrench } from "lucide-react";
import { motion } from "motion/react";
import { useTranslation } from "react-i18next";
import { intlLocale } from "@/i18n";
import { TurnOn, useDisabledTools } from "@/components/TurnOn";
import { PageHeader } from "@/components/layout/AppShell";
import { Card, CardHeader, Grid } from "@/components/ui/card";
import { Badge, Dot, Meter, Skeleton } from "@/components/ui/misc";
import { StatTile } from "@/components/StatTile";
import { ChartCard, Legend } from "@/components/charts/ChartCard";
import { stackedColumns } from "@/components/charts/builders";
import { useDash } from "@/hooks/api";
import { fmtCompact, fmtDay, fmtMoney, fmtPercent, fmtTokens, fmtTs, shortModel } from "@/lib/format";
import { slotVar } from "@/lib/colors";
import { toolColor, toolName } from "@/lib/tools";
import type { ActionSpend } from "@/bindings/ActionSpend";
import type { Loop } from "@/bindings/Loop";
import type { HeavyFile } from "@/bindings/HeavyFile";
import type { ErrorStats } from "@/bindings/ErrorStats";
import type { ModelSpeed } from "@/bindings/ModelSpeed";
import { SpeedDaysCard } from "@/components/Pace";
import type { LineCost } from "@/bindings/LineCost";

/** Fixed colour per action kind (categorical order, never by rank). */
const KIND_SLOT: Record<string, number> = { read: 0, edit: 1, command: 2, search: 3, web: 4, agent: 5, mcp: 6, other: 7, reply: 7 };
export const kindColor = (k: string) => (k === "reply" ? "var(--s-other)" : slotVar(KIND_SLOT[k] ?? 7));

const ERROR_KINDS = ["overloaded", "rateLimit", "apiError", "limit"] as const;
const ERROR_KEY: Record<string, (typeof ERROR_KINDS)[number]> = { overloaded: "overloaded", rate_limit: "rateLimit", api_error: "apiError", limit: "limit" };


/** Seconds with one decimal below 10 s. */
const secs = (ms: number) => (ms / 1000).toLocaleString(intlLocale(), { maximumFractionDigits: ms < 10_000 ? 1 : 0 });

/** A path with the file name in front and its folder dimmed. */
function PathText({ path }: { path: string }) {
  const i = path.lastIndexOf("/");
  const dir = i > 0 ? path.slice(0, i + 1) : "";
  return (
    <span className="flex min-w-0 items-baseline gap-1.5" title={path}>
      <span className="shrink-0 font-mono text-[12px] text-fg">{path.slice(i + 1)}</span>
      {dir && <span className="truncate font-mono text-[10.5px] text-fg-3">{dir}</span>}
    </span>
  );
}

function ListCard({ title, subtitle, icon, loading, empty, children, className }: { title: string; subtitle: string; icon: ReactNode; loading: boolean; empty: boolean; children: ReactNode; className?: string }) {
  const { t } = useTranslation();
  return (
    <Card className={className}>
      <CardHeader title={title} subtitle={subtitle} right={icon} />
      <div className="max-h-[420px] overflow-y-auto px-4 pb-3 pt-2">
        {loading ? <Skeleton className="h-48" /> : empty ? <p className="py-8 text-center text-xs text-fg-3">{t("agents.none")}</p> : children}
      </div>
    </Card>
  );
}

function ActionsCard({ rows }: { rows: ActionSpend[] | undefined }) {
  const { t } = useTranslation();
  const total = rows?.reduce((a, r) => a + r.cost, 0) ?? 0;
  const max = Math.max(1e-9, ...(rows?.map((r) => r.cost) ?? [0]));
  return (
    <ListCard title={t("agents.actions.title")} subtitle={t("agents.actions.subtitle")} icon={<Wrench size={14} className="text-fg-3" />} loading={!rows} empty={!!rows && total === 0} className="xl:col-span-2">
      {rows?.map((r, i) => (
        <motion.div key={r.kind} initial={{ opacity: 0, y: 4 }} animate={{ opacity: 1, y: 0 }} transition={{ delay: i * 0.03 }} className="py-1.5" data-testid="action-row">
          <div className="flex items-center gap-2 text-xs">
            <Dot color={kindColor(r.kind)} />
            <span className="font-medium text-fg">{t(`agents.kind.${r.kind}`)}</span>
            <span className="min-w-0 flex-1 truncate text-[11px] text-fg-3">
              {r.kind === "reply" ? t("agents.actions.replySub", { n: fmtCompact(r.requests) }) : t("agents.actions.calls", { n: fmtCompact(r.calls) })}
              {r.resultTokens > 0 && ` · ${t("agents.actions.results", { v: fmtTokens(r.resultTokens) })}`}
            </span>
            <span className="tabular shrink-0 text-[11px] text-fg-3">{fmtPercent(total > 0 ? r.cost / total : 0)}</span>
            <span className="tabular w-16 shrink-0 text-right font-medium">{fmtMoney(r.cost)}</span>
          </div>
          <Meter fraction={r.cost / max} color={kindColor(r.kind)} className="mt-1 h-1" />
        </motion.div>
      ))}
    </ListCard>
  );
}

function LoopsCard({ rows }: { rows: Loop[] | undefined }) {
  const { t } = useTranslation();
  return (
    <ListCard title={t("agents.loops.title")} subtitle={t("agents.loops.subtitle")} icon={<Repeat size={14} className="text-fg-3" />} loading={!rows} empty={!!rows && rows.length === 0} className="xl:col-span-3">
      {rows?.map((l) => (
        <div key={`${l.source}:${l.sessionId}:${l.from}`} className="flex items-center gap-3 border-t border-line px-1 py-2 text-xs first:border-t-0" data-testid="loop-row">
          <Dot color={toolColor(l.source)} />
          <div className="min-w-0 flex-1">
            <div className="flex min-w-0 items-center gap-2">
              <span className="shrink-0 font-medium text-fg">{l.name}</span>
              {l.filePath ? <PathText path={l.filePath} /> : null}
            </div>
            <div className="mt-0.5 flex flex-wrap gap-x-2 text-[11px] text-fg-3">
              <span>{l.project ?? t("common.unknown")}</span>
              <span>{fmtTs(l.from)}</span>
              <span className="font-mono">{l.sessionId.slice(0, 12)}</span>
            </div>
          </div>
          <Badge tone={l.identical ? "warn" : "neutral"} className="shrink-0">
            {t(l.identical ? "agents.loops.identical" : "agents.loops.sameFile", { count: l.calls })}
          </Badge>
          <span className="tabular w-16 shrink-0 text-right font-medium">{fmtMoney(l.cost)}</span>
        </div>
      ))}
    </ListCard>
  );
}

function HeavyFilesCard({ rows }: { rows: HeavyFile[] | undefined }) {
  const { t } = useTranslation();
  const max = Math.max(1, ...(rows?.map((r) => r.tokens) ?? [0]));
  return (
    <ListCard title={t("agents.files.title")} subtitle={t("agents.files.subtitle")} icon={<FileText size={14} className="text-fg-3" />} loading={!rows} empty={!!rows && rows.length === 0} className="xl:col-span-3">
      {rows?.map((f) => (
        <div key={f.path} className="border-t border-line px-1 py-2 text-xs first:border-t-0" data-testid="file-row">
          <div className="flex items-center gap-3">
            <div className="min-w-0 flex-1">
              <PathText path={f.path} />
            </div>
            <span className="tabular shrink-0 text-[11px] text-fg-3">{t("agents.files.reads", { count: f.reads })}</span>
            <span className="tabular w-14 shrink-0 text-right text-[11px] text-fg-2">{fmtTokens(f.tokens)}</span>
            <span className="tabular w-16 shrink-0 text-right font-medium">{fmtMoney(f.cost)}</span>
          </div>
          <div className="mt-1 flex items-center gap-2">
            <Meter fraction={f.tokens / max} color="var(--s1)" className="h-1 flex-1" />
            <span className="shrink-0 text-[10px] text-fg-3">
              {t("agents.files.sessions", { count: f.sessions })} · {fmtTs(f.last)}
            </span>
          </div>
        </div>
      ))}
    </ListCard>
  );
}

function ErrorsCard({ stats, loading }: { stats: ErrorStats | undefined; loading: boolean }) {
  const { t } = useTranslation();
  const days = useMemo(() => stats?.days ?? [], [stats]);
  const labels = useMemo(() => days.map((d) => fmtDay(d.day)), [days]);
  const series = useMemo(
    () => ERROR_KINDS.map((k, i) => ({ key: k, label: t(`agents.errors.kind.${k}`), color: slotVar(i), values: days.map((d) => d[k]) })),
    [days, t],
  );
  const option = useCallback(() => stackedColumns(labels, series, (n) => fmtCompact(n), { total: t("agents.errors.total") }), [labels, series, t]);
  const anyErrors = days.some((d) => d.errors > 0);
  return (
    <ChartCard
      name="api-errors"
      className="xl:col-span-3"
      title={t("agents.errors.title")}
      subtitle={t("agents.errors.subtitle", { pct: fmtPercent(stats?.share ?? 0, 1) })}
      loading={loading}
      height={220}
      option={option}
      legend={<Legend items={series.map((s) => ({ key: s.key, label: s.label, color: s.color }))} />}
      empty={<span className="text-xs text-fg-3">{t("agents.errors.empty")}</span>}
      table={
        anyErrors
          ? {
              columns: [t("agents.errors.day"), t("agents.errors.requests"), ...series.map((s) => s.label)],
              rows: days.map((d, i) => [labels[i], d.requests, ...ERROR_KINDS.map((k) => d[k])]),
            }
          : null
      }
    />
  );
}

function ErrorToolsCard({ stats }: { stats: ErrorStats | undefined }) {
  const { t } = useTranslation();
  const max = Math.max(1e-9, ...(stats?.tools.map((x) => x.share) ?? [0]));
  return (
    <ListCard title={t("agents.errors.byTool")} subtitle={t("agents.errors.byToolSub")} icon={<AlertTriangle size={14} className="text-fg-3" />} loading={!stats} empty={!!stats && stats.tools.length === 0} className="xl:col-span-2">
      {stats?.tools.map((x) => (
        <div key={x.source} className="py-2 text-xs" data-testid="error-tool">
          <div className="flex items-center gap-2">
            <Dot color={toolColor(x.source)} />
            <span className="font-medium text-fg">{toolName(x.source)}</span>
            <span className="min-w-0 flex-1 truncate text-[11px] text-fg-3">{t("agents.errors.counts", { e: fmtCompact(x.errors), r: fmtCompact(x.requests) })}</span>
            <span className="tabular shrink-0 font-medium">{fmtPercent(x.share, 1)}</span>
          </div>
          <Meter fraction={x.share / max} color={toolColor(x.source)} className="mt-1 h-1" />
          <div className="mt-1 flex flex-wrap gap-x-2.5 text-[10.5px] text-fg-3">
            {x.byKind.map(([k, n]) => (
              <span key={k}>
                {t(`agents.errors.kind.${ERROR_KEY[k] ?? "apiError"}`)} {fmtCompact(n)}
              </span>
            ))}
          </div>
        </div>
      ))}
    </ListCard>
  );
}

function SpeedCard({ rows }: { rows: ModelSpeed[] | undefined }) {
  const { t } = useTranslation();
  const max = Math.max(1e-9, ...(rows?.map((r) => r.tokensPerSec ?? 0) ?? [0]));
  return (
    <ListCard title={t("agents.speed.title")} subtitle={t("agents.speed.subtitle")} icon={<Timer size={14} className="text-fg-3" />} loading={!rows} empty={!!rows && rows.length === 0}>
      <div className="grid grid-cols-[minmax(0,1fr)_4.5rem_4.5rem_8rem] items-center gap-x-3 px-1 pb-1 text-[10.5px] text-fg-3">
        <span>{t("agents.speed.model")}</span>
        <span className="text-right">{t("agents.speed.first")}</span>
        <span className="text-right">{t("agents.speed.total")}</span>
        <span className="text-right">{t("agents.speed.tps")}</span>
      </div>
      {rows?.map((r) => (
        <div key={`${r.source}:${r.model}`} className="grid grid-cols-[minmax(0,1fr)_4.5rem_4.5rem_8rem] items-center gap-x-3 border-t border-line px-1 py-2 text-xs" data-testid="speed-row">
          <span className="flex min-w-0 items-center gap-2">
            <Dot color={toolColor(r.source)} />
            <span className="truncate text-fg">{shortModel(r.model)}</span>
            <span className="shrink-0 text-[10.5px] text-fg-3">{t("agents.speed.requests", { n: fmtCompact(r.requests) })}</span>
          </span>
          <span className="tabular text-right text-fg-2">{t("agents.speed.secs", { v: secs(r.medianFirstMs) })}</span>
          <span className="tabular text-right text-fg-2">{t("agents.speed.secs", { v: secs(r.medianTotalMs) })}</span>
          <span className="flex items-center justify-end gap-2">
            <Meter fraction={(r.tokensPerSec ?? 0) / max} color={toolColor(r.source)} className="h-1 w-12" />
            <span className="tabular w-14 text-right font-medium">{r.tokensPerSec == null ? "—" : t("agents.speed.tpsValue", { v: Math.round(r.tokensPerSec) })}</span>
          </span>
        </div>
      ))}
    </ListCard>
  );
}

function LineCostCard({ rows }: { rows: LineCost[] | undefined }) {
  const { t } = useTranslation();
  const shown = rows?.filter((r) => r.perLine != null);
  const best = shown?.reduce<number | null>((m, r) => (m == null || r.perLine! < m ? r.perLine : m), null);
  return (
    <ListCard title={t("agents.lines.title")} subtitle={t("agents.lines.subtitle")} icon={<Gauge size={14} className="text-fg-3" />} loading={!rows} empty={!!shown && shown.length === 0} className="xl:col-span-2">
      {shown?.map((r) => (
        <div key={`${r.source}:${r.model}`} className="flex items-center gap-2 border-t border-line px-1 py-2 text-xs first:border-t-0" data-testid="line-cost-row">
          <Dot color={toolColor(r.source)} />
          <div className="min-w-0 flex-1">
            <div className="truncate text-fg">{shortModel(r.model)}</div>
            <div className="text-[10.5px] text-fg-3">
              {toolName(r.source)} · {t("agents.lines.lines", { n: fmtCompact(r.lines) })} · {fmtMoney(r.cost)}
            </div>
          </div>
          {r.perLine === best && <Badge tone="good">{t("agents.lines.cheapest")}</Badge>}
          <span className="tabular shrink-0 whitespace-nowrap text-right font-medium">{t("agents.lines.perLine", { v: fmtMoney(r.perLine! * 1000) })}</span>
        </div>
      ))}
    </ListCard>
  );
}

export default function Agents() {
  const { t } = useTranslation();
  const actions = useDash<ActionSpend[]>("agent_actions");
  const loops = useDash<Loop[]>("agent_loops");
  const files = useDash<HeavyFile[]>("heavy_files");
  const errors = useDash<ErrorStats>("api_errors");
  const speed = useDash<ModelSpeed[]>("model_speed");
  const lines = useDash<LineCost[]>("line_cost");
  const calls = actions.data?.reduce((a, r) => a + r.calls, 0) ?? 0;
  const loopCost = loops.data?.reduce((a, l) => a + l.cost, 0) ?? 0;
  const rereadCost = files.data?.reduce((a, f) => a + f.cost, 0) ?? 0;
  // Agent activity comes from Claude Code and Codex logs only.
  const disabled = useDisabledTools();
  const agentsOff = !!disabled && disabled.ids.has("claude_code") && disabled.ids.has("codex");
  return (
    <>
      <PageHeader title={t("agents.title")} subtitle={t("agents.subtitle")} />
      {agentsOff && (
        <Card className="mb-4 px-5 py-3.5">
          <TurnOn where="sources" what={t("agents.toolsOff")} />
        </Card>
      )}
      <Grid className="grid-cols-2 xl:grid-cols-4">
        <StatTile loading={!actions.data} icon={<Wrench size={13} />} label={t("agents.stat.calls")} value={calls} format={(v) => fmtCompact(v)} sub={<span className="text-fg-3">{t("agents.stat.callsSub")}</span>} />
        <StatTile
          loading={!loops.data}
          icon={<Repeat size={13} />}
          label={t("agents.stat.loops")}
          value={loopCost}
          format={(v) => fmtMoney(v)}
          sub={<span className="text-fg-3">{t("agents.stat.loopsSub", { count: loops.data?.length ?? 0 })}</span>}
        />
        <StatTile loading={!files.data} icon={<FileText size={13} />} label={t("agents.stat.rereads")} value={rereadCost} format={(v) => fmtMoney(v)} sub={<span className="text-fg-3">{t("agents.stat.rereadsSub")}</span>} />
        <StatTile
          loading={!errors.data}
          icon={<AlertTriangle size={13} />}
          label={t("agents.stat.errors")}
          value={errors.data?.share ?? 0}
          format={(v) => fmtPercent(v, 1)}
          sub={<span className="text-fg-3">{t("agents.stat.errorsSub")}</span>}
        />
      </Grid>
      <Grid className="mt-4 grid-cols-1 xl:grid-cols-5">
        <ActionsCard rows={actions.data} />
        <LoopsCard rows={loops.data} />
      </Grid>
      <Grid className="mt-4 grid-cols-1 xl:grid-cols-5">
        <HeavyFilesCard rows={files.data} />
        <LineCostCard rows={lines.data} />
      </Grid>
      <Grid className="mt-4 grid-cols-1 xl:grid-cols-5">
        <ErrorsCard stats={errors.data} loading={!errors.data} />
        <ErrorToolsCard stats={errors.data} />
      </Grid>
      <Grid className="mt-4 grid-cols-1 xl:grid-cols-2">
        <SpeedCard rows={speed.data} />
        <SpeedDaysCard />
      </Grid>
    </>
  );
}

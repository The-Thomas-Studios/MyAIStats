// Code and projects (0.4): work types, code survival, cost by folder and by language.

import { useCallback, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { useQueryClient } from "@tanstack/react-query";
import { ChartCard } from "@/components/charts/ChartCard";
import { chrome, tooltipBase } from "@/components/charts/theme";
import type { Option } from "@/components/charts/echarts";
import { Card, CardHeader, Grid } from "@/components/ui/card";
import { Select, Skeleton } from "@/components/ui/misc";
import { useAction, useCall, useDash } from "@/hooks/api";
import { cssColor } from "@/lib/colors";
import { fmtCompact, fmtMoney, fmtPercent } from "@/lib/format";
import { toolName } from "@/lib/tools";
import type { Survival } from "@/bindings/Survival";
import type { SurvivalPoint } from "@/bindings/SurvivalPoint";
import type { Folders } from "@/bindings/Folders";
import type { FolderNode } from "@/bindings/FolderNode";
import type { Languages } from "@/bindings/Languages";
import type { SessionWork } from "@/bindings/SessionWork";

/** Work types in display order, each with a fixed colour (never by rank). */
export const KINDS = ["feature", "bug", "refactor", "tests", "docs", "other"] as const;
export const KIND_COLOR: Record<string, string> = {
  feature: "var(--s1)",
  bug: "var(--s2)",
  refactor: "var(--s3)",
  tests: "var(--s4)",
  docs: "var(--s5)",
  other: "var(--s-other)",
};

/** "These tools do not write this", never zeros. */
function Silent({ tools, what }: { tools: string[]; what: string }) {
  const { t } = useTranslation();
  if (tools.length === 0) return null;
  return (
    <p className="px-5 pb-3 text-[11px] text-fg-3" data-testid="code-silent">
      {t("eff.silent", { tools: tools.map(toolName).join(", "), what })}
    </p>
  );
}

// ------------------------------------------------------------------------------ work type

/** Work type of one session, with a manual override (drawer). */
export function SessionWorkType({ source, sessionId }: { source: string; sessionId: string }) {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const q = useCall<SessionWork>("session_work", { source, sessionId });
  const set = useAction<{ source: string; sessionId: string; kind: string }>("session_work_set", ["work_kinds"]);
  const w = q.data;
  if (!w) return null;
  return (
    <div className="flex flex-wrap items-center gap-2 text-xs" data-testid="session-work">
      <span className="text-fg-3">{t("work.label")}</span>
      <Select
        value={w.manual ? w.kind : ""}
        onChange={(e) =>
          set.mutate(
            { source, sessionId, kind: e.target.value },
            { onSuccess: () => void qc.invalidateQueries({ queryKey: ["session_work", { source, sessionId }] }) },
          )
        }
        aria-label={t("work.label")}
        data-testid="session-work-select"
        className="h-7 text-xs"
      >
        <option value="">{t("work.auto", { kind: t(`work.kind.${w.autoKind}`) })}</option>
        {KINDS.map((k) => (
          <option key={k} value={k}>
            {t(`work.kind.${k}`)}
          </option>
        ))}
      </Select>
      <span className="text-[11px] text-fg-3">{w.manual ? t("work.byHand") : t(`work.signal.${w.signal}`)}</span>
    </div>
  );
}

// -------------------------------------------------------------------------------- survival

function Rate({ p, big = false }: { p: SurvivalPoint | undefined; big?: boolean }) {
  const { t } = useTranslation();
  if (!p || p.rate == null) return <span className="text-fg-3">—</span>;
  return (
    <span className={big ? "text-2xl font-semibold tracking-tight" : "font-medium"} title={t("survival.lines", { alive: fmtCompact(p.alive), added: fmtCompact(p.added) })}>
      {fmtPercent(p.rate)}
    </span>
  );
}

export function SurvivalCard() {
  const { t } = useTranslation();
  const q = useDash<Survival>("survival");
  const s = q.data;
  const [by, setBy] = useState<"projects" | "tools">("projects");
  const rows = s ? (by === "projects" ? s.projects : s.tools) : [];
  const pending = s ? Math.max(...s.total.map((p) => p.pending), 0) : 0;
  const unmerged = s ? Math.max(...s.total.map((p) => p.unmerged), 0) : 0;
  return (
    <Card data-testid="survival">
      <CardHeader
        title={t("survival.title")}
        subtitle={t("survival.subtitle")}
        right={
          <Select value={by} onChange={(e) => setBy(e.target.value as "projects" | "tools")} aria-label={t("survival.by")} className="h-7 text-xs" data-testid="survival-by">
            <option value="projects">{t("survival.byProject")}</option>
            <option value="tools">{t("survival.byTool")}</option>
          </Select>
        }
      />
      <div className="px-5 pb-4 pt-2">
        {!s ? (
          <Skeleton className="h-40" />
        ) : s.linked === 0 ? (
          <p className="py-8 text-center text-xs text-fg-3">{t("survival.none")}</p>
        ) : (
          <>
            <div className="grid grid-cols-3 gap-3">
              {s.total.map((p) => (
                <div key={p.days} className="rounded-xl border border-line bg-surface p-3" data-testid="survival-total">
                  <div className="text-[11px] text-fg-3">{t("survival.after", { count: Number(p.days) })}</div>
                  <div className="mt-1">
                    <Rate p={p} big />
                  </div>
                  <div className="mt-0.5 text-[11px] text-fg-3">
                    {p.rate == null ? (p.pending > 0 ? t("survival.notYet") : t("survival.tooRecent", { count: Number(p.days) })) : t("survival.lines", { alive: fmtCompact(p.alive), added: fmtCompact(p.added) })}
                  </div>
                </div>
              ))}
            </div>
            <table className="tabular mt-4 w-full text-xs">
              <thead>
                <tr className="text-fg-3">
                  <th className="py-1.5 text-left font-medium">{by === "projects" ? t("survival.project") : t("common.tool")}</th>
                  {s.total.map((p) => (
                    <th key={p.days} className="py-1.5 text-right font-medium">
                      {t("survival.days", { count: Number(p.days) })}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {rows.slice(0, 8).map((r) => (
                  <tr key={r.name} className="border-t border-line" data-testid="survival-row">
                    <td className="py-1.5 text-fg">{by === "tools" ? toolName(r.name) : r.name || t("common.unknown")}</td>
                    {r.points.map((p) => (
                      <td key={p.days} className="py-1.5 text-right">
                        <Rate p={p} />
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
            <p className="mt-3 text-[11px] leading-relaxed text-fg-3">
              {t("survival.how")}
              {pending > 0 && ` ${t("survival.pending", { count: pending })}`}
              {unmerged > 0 && ` ${t("survival.unmerged", { count: unmerged })}`}
            </p>
          </>
        )}
      </div>
    </Card>
  );
}

// --------------------------------------------------------------------------------- folders

const PROJECT_COLORS = ["var(--s1)", "var(--s2)", "var(--s3)", "var(--s4)", "var(--s5)", "var(--s6)", "var(--s7)", "var(--s8)"];

type TreeItem = { name: string; value: number; reads: number; edits: number; children?: TreeItem[]; itemStyle?: { color: string } };

export function FoldersCard() {
  const { t } = useTranslation();
  const q = useDash<Folders>("folder_costs");
  const d = q.data;
  const label = useCallback(
    (n: FolderNode, top: boolean) => (n.rest ? t("folders.rest") : n.outside ? t("folders.outside") : n.name || (top ? t("common.unknown") : "")),
    [t],
  );
  const tree = useMemo(() => {
    const walk = (n: FolderNode, top: boolean): TreeItem => ({
      name: label(n, top),
      value: n.cost,
      reads: Number(n.reads),
      edits: Number(n.edits),
      children: n.children.length ? n.children.map((c) => walk(c, false)) : undefined,
    });
    // Colour follows the project; past the eighth, projects share the neutral colour.
    return (d?.projects ?? []).map((p, i) => ({ ...walk(p, true), itemStyle: { color: cssColor(PROJECT_COLORS[i] ?? "var(--s-other)") } }));
  }, [d, label]);
  const rows = useMemo(() => {
    const out: (string | number)[][] = [];
    const walk = (n: FolderNode, path: string, depth: number) => {
      const name = label(n, depth === 0);
      const p = path ? `${path}/${name}` : name;
      if (depth <= 2) out.push([p, n.cost.toFixed(2), Number(n.reads), Number(n.edits)]);
      n.children.forEach((c) => walk(c, p, depth + 1));
    };
    (d?.projects ?? []).forEach((p) => walk(p, "", 0));
    return out;
  }, [d, label]);
  const option = useCallback((): Option => {
    const c = chrome();
    return {
      tooltip: {
        ...tooltipBase(),
        trigger: "item",
        formatter: (p: unknown) => {
          const x = p as { treePathInfo: { name: string }[]; value: number; data: TreeItem };
          const path = x.treePathInfo.slice(1).map((i) => i.name).join(" / ");
          return `<div style="font-weight:600">${path}</div><div>${fmtMoney(x.value)} · ${t("folders.readsEdits", { reads: fmtCompact(x.data.reads), edits: fmtCompact(x.data.edits) })}</div>`;
        },
      },
      series: [
        {
          type: "treemap",
          data: tree,
          roam: false,
          nodeClick: "zoomToNode",
          leafDepth: 2,
          top: 4,
          left: 4,
          right: 4,
          bottom: 30,
          breadcrumb: { show: true, bottom: 4, itemStyle: { color: c.surface2, borderColor: c.line, textStyle: { color: c.text2 } } },
          label: { show: true, color: "#fff", fontSize: 11, overflow: "truncate" },
          upperLabel: { show: true, height: 18, color: "#fff", fontSize: 11 },
          itemStyle: { borderColor: c.surface, borderWidth: 2, gapWidth: 2 },
          levels: [
            { itemStyle: { borderColor: c.surface, borderWidth: 2, gapWidth: 2 } },
            { colorSaturation: [0.35, 0.6], itemStyle: { borderColorSaturation: 0.5, gapWidth: 2, borderWidth: 2 } },
            { colorSaturation: [0.3, 0.55], itemStyle: { borderColorSaturation: 0.4, gapWidth: 1, borderWidth: 1 } },
          ],
        },
      ],
    } as Option;
  }, [tree, t]);
  return (
    <div data-testid="folders">
      <ChartCard
        name="folder-costs"
        title={t("folders.title")}
        subtitle={d ? t("folders.subtitle", { cost: fmtMoney(d.cost) }) : t("folders.title")}
        height={380}
        loading={!d}
        fetching={q.isFetching}
        option={option}
        table={d ? { columns: [t("folders.path"), t("common.cost"), t("folders.reads"), t("folders.edits")], rows } : null}
        empty={<span className="text-xs text-fg-3">{t("folders.empty")}</span>}
        footer={
          <>
            <p className="px-5 pb-2 text-[11px] text-fg-3">{t("folders.how")}</p>
            <Silent tools={d?.silent ?? []} what={t("folders.what")} />
          </>
        }
      />
    </div>
  );
}

// ------------------------------------------------------------------------------- languages

export function LanguagesCard() {
  const { t } = useTranslation();
  const q = useDash<Languages>("languages");
  const d = q.data;
  const lang = (l: string) => (l === "config" || l === "other" ? t(`languages.${l}`) : l);
  const max = Math.max(1e-9, ...(d?.rows.map((r) => r.cost) ?? [0]));
  const maxStack = Math.max(1e-9, ...(d?.stacks.map((s) => s[1]) ?? [0]));
  return (
    <Grid className="grid-cols-1 xl:grid-cols-2">
      <Card data-testid="languages">
        <CardHeader title={t("languages.title")} subtitle={t("languages.subtitle")} />
        <div className="px-5 pb-3 pt-2">
          {!d ? (
            <Skeleton className="h-48" />
          ) : d.rows.length === 0 ? (
            <p className="py-8 text-center text-xs text-fg-3">{t("languages.empty")}</p>
          ) : (
            d.rows.slice(0, 12).map((r) => (
              <div key={r.language} className="flex items-center gap-3 border-t border-line py-1.5 text-xs first:border-t-0" data-testid="language-row">
                <span className="w-32 min-w-0 truncate text-fg">{lang(r.language)}</span>
                <div className="h-1.5 flex-1 overflow-hidden rounded-full bg-surface-2">
                  <div className="h-full rounded-full" style={{ width: `${(r.cost / max) * 100}%`, background: "var(--s1)" }} />
                </div>
                <span className="tabular w-24 text-right text-fg-3">{t("languages.edits", { count: Number(r.edits) })}</span>
                <span className="tabular w-20 text-right font-medium">{fmtMoney(r.cost)}</span>
              </div>
            ))
          )}
        </div>
        <Silent tools={d?.silent ?? []} what={t("folders.what")} />
      </Card>
      <Card data-testid="stacks">
        <CardHeader title={t("stack.title")} subtitle={t("stack.subtitle")} />
        <div className="px-5 pb-4 pt-2">
          {!d ? (
            <Skeleton className="h-48" />
          ) : d.projects.length === 0 ? (
            <p className="py-8 text-center text-xs text-fg-3">{t("stack.empty")}</p>
          ) : (
            <>
              {d.stacks.slice(0, 8).map(([name, cost]) => (
                <div key={name} className="flex items-center gap-3 py-1 text-xs" data-testid="stack-row">
                  <span className="w-32 min-w-0 truncate text-fg">{name}</span>
                  <div className="h-1.5 flex-1 overflow-hidden rounded-full bg-surface-2">
                    <div className="h-full rounded-full" style={{ width: `${(cost / maxStack) * 100}%`, background: "var(--s3)" }} />
                  </div>
                  <span className="tabular w-20 text-right font-medium">{fmtMoney(cost)}</span>
                </div>
              ))}
              <div className="mt-3 space-y-1.5 border-t border-line pt-3">
                {d.projects.slice(0, 8).map((p) => (
                  <div key={p.project} className="flex flex-wrap items-center gap-1.5 text-xs" data-testid="stack-project">
                    <span className="mr-1 font-medium text-fg">{p.project || t("common.unknown")}</span>
                    {p.stack.map((s) => (
                      <span key={s} className="rounded-full border border-line-strong px-2 py-0.5 text-[11px] text-fg-2">
                        {s}
                      </span>
                    ))}
                  </div>
                ))}
              </div>
              <p className="mt-3 text-[11px] text-fg-3">{t("stack.how")}</p>
            </>
          )}
        </div>
      </Card>
    </Grid>
  );
}


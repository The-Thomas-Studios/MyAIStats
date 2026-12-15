import { Check, FolderGit2, Search, X } from "lucide-react";
import { motion } from "motion/react";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { PageHeader } from "@/components/layout/AppShell";
import { Card, Grid } from "@/components/ui/card";
import { Badge, Dot, Empty, Input, Skeleton } from "@/components/ui/misc";
import { Segmented } from "@/components/ui/segmented";
import { Sparkline } from "@/components/Sparkline";
import { useAppInfo, useDash, useFilters } from "@/hooks/api";
import { useFilterStore } from "@/store/filters";
import { cn } from "@/lib/cn";
import { fmtCompact, fmtDay, fmtMoney, fmtTokens } from "@/lib/format";
import { toolColor, toolName } from "@/lib/tools";
import { CodeView } from "@/components/Code";
import type { ProjectRow } from "@/bindings/ProjectRow";

type Sort = "tokens" | "cost" | "sessions" | "recent";
type View = "projects" | "code";

export default function Projects() {
  const { t } = useTranslation();
  // Every project of the range stays listed; the ones in the Projects filter are highlighted.
  const p = useDash<ProjectRow[]>("projects", {}, { ignoreProjects: true });
  const today = useAppInfo().data?.today ?? 0;
  const filters = useFilters();
  const toggle = useFilterStore((s) => s.toggle);
  const clear = useFilterStore((s) => s.clear);
  const selected = useFilterStore((s) => s.projects);
  const range =
    filters?.fromDay != null && filters.toDay != null
      ? filters.fromDay === filters.toDay
        ? fmtDay(filters.fromDay)
        : `${fmtDay(filters.fromDay)} – ${fmtDay(filters.toDay)}`
      : t("projects.allTime");
  const [q, setQ] = useState("");
  const [sort, setSort] = useState<Sort>("tokens");
  const [view, setView] = useState<View>("projects");
  const rows = useMemo(() => {
    const n = q.trim().toLowerCase();
    const list = (p.data ?? []).filter((r) => !n || r.name.toLowerCase().includes(n) || r.paths.some((x) => x.toLowerCase().includes(n)));
    const key: Record<Sort, (r: ProjectRow) => number> = {
      tokens: (r) => r.tokens.total,
      cost: (r) => r.cost,
      sessions: (r) => r.sessions,
      recent: (r) => r.lastDay,
    };
    return [...list].sort((a, b) => key[sort](b) - key[sort](a));
  }, [p.data, q, sort]);
  const max = Math.max(1, ...rows.map((r) => r.tokens.total));

  return (
    <>
      <PageHeader
        title={t("projects.title")}
        subtitle={t("projects.subtitle", { n: p.data?.length ?? 0 })}
        right={
          <Segmented<View>
            value={view}
            onChange={setView}
            ariaLabel={t("projects.tabs.label")}
            options={[
              { value: "projects", label: t("projects.tabs.projects") },
              { value: "code", label: t("projects.tabs.code") },
            ]}
          />
        }
      />
      {view === "code" ? (
        <p className="-mt-2 mb-4 text-xs text-fg-3">{t("projects.codeHint", { range })}</p>
      ) : (
        <div className="-mt-2 mb-4 flex flex-col gap-3">
          <div className="flex flex-wrap items-center gap-3">
            <div className="relative w-56">
              <Search size={13} className="absolute left-2.5 top-1/2 -translate-y-1/2 text-fg-3" />
              <Input value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("projects.search")} className="pl-8" />
            </div>
            <div className="flex items-center gap-2">
              <span className="text-xs text-fg-3">{t("projects.sortLabel")}</span>
              <Segmented<Sort>
                size="sm"
                value={sort}
                onChange={setSort}
                ariaLabel={t("projects.sortLabel")}
                options={(["tokens", "cost", "sessions", "recent"] as Sort[]).map((s) => ({ value: s, label: t(`projects.sort.${s}`) }))}
              />
            </div>
            {selected.length > 0 && (
              <button
                type="button"
                onClick={() => clear("projects")}
                className="ml-auto inline-flex items-center gap-1.5 rounded-full border border-accent/40 bg-accent/10 px-2.5 py-1 text-xs text-accent hover:bg-accent/20"
              >
                {t("projects.filtered", { count: selected.length })}
                <X size={12} />
              </button>
            )}
          </div>
          <p className="text-xs text-fg-3">
            {t("projects.hint", { range, order: t(`projects.order.${sort}`) })} {t("projects.clickHint")}
          </p>
        </div>
      )}
      {view === "code" ? (
        <CodeView />
      ) : !p.data ? (
        <Grid className="grid-cols-1 lg:grid-cols-2 2xl:grid-cols-3">
          {Array.from({ length: 6 }, (_, i) => (
            <Skeleton key={i} className="h-40 rounded-2xl" />
          ))}
        </Grid>
      ) : rows.length === 0 ? (
        <Card>
          <Empty icon={<FolderGit2 size={18} />} title={t("projects.empty")} />
        </Card>
      ) : (
        <Grid className="grid-cols-1 lg:grid-cols-2 2xl:grid-cols-3">
          {rows.slice(0, 60).map((r) => {
            const on = selected.includes(r.name);
            return (
              <Card
                key={r.name || "-"}
                data-testid="project-card"
                aria-pressed={on}
                className={cn("group cursor-pointer p-4", on && "border-accent/60 ring-1 ring-accent/40")}
                onClick={() => toggle("projects", r.name)}
                whileHover={{ y: -2 }}
              >
                <div className="flex items-start justify-between gap-3">
                  <div className="min-w-0">
                    <div className="truncate text-sm font-semibold">{r.name || t("common.unknown")}</div>
                    <div className="mt-0.5 truncate font-mono text-[10.5px] text-fg-3" title={r.paths.join("\n")}>
                      {r.paths[0] ?? ""}
                      {r.paths.length > 1 && ` +${r.paths.length - 1}`}
                    </div>
                  </div>
                  {on && (
                    <Badge tone="accent" className="shrink-0">
                      <Check size={11} className="mr-1 inline" />
                      {t("projects.inFilter")}
                    </Badge>
                  )}
                  {!on && r.topSource && (
                    <span className="inline-flex shrink-0 items-center gap-1.5 rounded-full border border-line px-2 py-0.5 text-[11px] text-fg-2">
                      <Dot color={toolColor(r.topSource)} />
                      {toolName(r.topSource)}
                    </span>
                  )}
                </div>
                <div className="mt-4 flex items-end justify-between gap-4">
                  <div>
                    <div className="text-xl font-semibold tracking-tight">{fmtTokens(r.tokens.total)}</div>
                    <div className="mt-0.5 flex gap-3 text-xs text-fg-3">
                      <span className="tabular">{fmtMoney(r.cost)}</span>
                      <span>
                        {t("overview.sessions", {
                          count: r.sessions,
                          n: fmtCompact(r.sessions),
                        })}
                      </span>
                    </div>
                  </div>
                  <div className="w-32" title={t("projects.trendTitle")}>
                    <Sparkline values={r.trend} height={34} />
                  </div>
                </div>
                <div className="mt-3 h-1 overflow-hidden rounded-full bg-surface-3" title={t("projects.shareTitle")}>
                  <motion.div
                    className="h-full rounded-full bg-accent"
                    initial={{ width: 0 }}
                    animate={{ width: `${(r.tokens.total / max) * 100}%` }}
                    transition={{ type: "spring", stiffness: 80, damping: 20 }}
                  />
                </div>
                <div className="mt-2 text-[11px] text-fg-3">
                  {today - r.lastDay <= 0 ? t("projects.activeToday") : t("projects.lastActive", { date: fmtDay(r.lastDay) })}
                </div>
              </Card>
            );
          })}
        </Grid>
      )}
    </>
  );
}

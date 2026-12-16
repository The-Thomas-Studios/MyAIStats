import { AlertCircle, GitCommitHorizontal, GitPullRequest, GitBranch, Sparkles } from "lucide-react";
import { motion } from "motion/react";
import { useTranslation } from "react-i18next";
import { TurnOn } from "@/components/TurnOn";
import { Card, CardHeader, Grid } from "@/components/ui/card";
import { Badge, Empty, Skeleton } from "@/components/ui/misc";
import { StatTile } from "@/components/StatTile";
import { useCall, useDash, useSettings } from "@/hooks/api";
import { fmtCompact, fmtMoney, fmtPercent, fmtTs } from "@/lib/format";
import type { CodeStats } from "@/bindings/CodeStats";
import type { CommitRow } from "@/bindings/CommitRow";
import type { Feature } from "@/bindings/Feature";
import { FoldersCard, LanguagesCard, SurvivalCard } from "@/components/CodeMore";

function Lines({ added, deleted }: { added: number; deleted: number }) {
  return (
    <span className="tabular text-[11px]">
      <span className="text-good">+{fmtCompact(added)}</span> <span className="text-bad">−{fmtCompact(deleted)}</span>
    </span>
  );
}

function CommitLine({ c, showShare = false }: { c: CommitRow; showShare?: boolean }) {
  const { t } = useTranslation();
  return (
    <div className="flex items-center gap-3 border-t border-line px-1 py-2 text-xs first:border-t-0" data-testid="commit-row">
      <GitCommitHorizontal size={14} className="shrink-0 text-fg-3" />
      <div className="min-w-0 flex-1">
        <div className="truncate text-fg">{c.subject ?? <span className="italic text-fg-3">{t("code.hidden")}</span>}</div>
        <div className="mt-0.5 flex flex-wrap items-center gap-x-2 text-[11px] text-fg-3">
          <span className="font-mono">{c.hash.slice(0, 8)}</span>
          <span>{c.repo}</span>
          <span>{fmtTs(c.ts)}</span>
          {c.pr != null && <span className="text-fg-2">{t("code.pr", { n: c.pr })}</span>}
          {c.pr == null && c.branch && <span>{c.branch}</span>}
          {showShare && c.sessions > 1 && <span>{t("code.share", { pct: fmtPercent(c.share) })}</span>}
          {!showShare && c.sessions > 1 && <span>{t("code.sessions", { count: c.sessions })}</span>}
        </div>
      </div>
      <Badge tone={c.confidence === "high" ? "accent" : "neutral"} className="shrink-0">
        {t(`code.confidence.${c.confidence}`)}
      </Badge>
      <Lines added={c.added} deleted={c.deleted} />
      <span className="tabular w-16 shrink-0 text-right font-medium">{fmtMoney(c.cost)}</span>
    </div>
  );
}

function FeatureRow({ f, max, i }: { f: Feature; max: number; i: number }) {
  const { t } = useTranslation();
  const name = f.pr != null ? t("code.pr", { n: f.pr }) : f.branch ?? "";
  return (
    <motion.div initial={{ opacity: 0, y: 4 }} animate={{ opacity: 1, y: 0 }} transition={{ delay: i * 0.03 }} className="py-1.5" data-testid="feature-row">
      <div className="flex items-center gap-2 text-xs">
        {f.pr != null ? <GitPullRequest size={13} className="shrink-0 text-fg-3" /> : <GitBranch size={13} className="shrink-0 text-fg-3" />}
        <span className="shrink-0 font-medium text-fg">{name}</span>
        <span className="min-w-0 flex-1 truncate text-fg-2">{f.title ?? ""}</span>
        <span className="tabular shrink-0 font-medium">{fmtMoney(f.cost)}</span>
      </div>
      <div className="mt-1 flex items-center gap-2">
        <div className="h-1 flex-1 overflow-hidden rounded-full bg-surface-3">
          <motion.div className="h-full rounded-full bg-[var(--s1)]" initial={{ width: 0 }} animate={{ width: `${(f.cost / max) * 100}%` }} transition={{ duration: 0.5, ease: [0.16, 1, 0.3, 1] }} />
        </div>
        <span className="shrink-0 text-[10px] text-fg-3">
          {f.repo} · {t("code.commits", { count: f.commits })} · {t("code.sessions", { count: f.sessions })} · {fmtCompact(f.lines)} {t("code.linesUnit")}
        </span>
      </div>
    </motion.div>
  );
}

/** The "Code" view of Projects: commits, cost per commit / PR / line, most expensive features. */
/** Projects → Code: git-linked numbers, then what works without git (folders, languages). */
export function CodeView() {
  const settings = useSettings().data;
  return (
    <div className="space-y-4">
      <GitCode />
      {settings?.gitLink && <SurvivalCard />}
      <FoldersCard />
      <LanguagesCard />
    </div>
  );
}

function GitCode() {
  const { t } = useTranslation();
  const settings = useSettings().data;
  const q = useDash<CodeStats>("code_stats");
  const s = q.data;
  const noEmail = s?.repos.filter((r) => !r.hasEmail) ?? [];
  if (settings && !settings.gitLink) {
    return (
      <Card>
        <Empty icon={<GitCommitHorizontal size={18} />} title={t("code.off")} />
        <TurnOn className="-mt-8 justify-center pb-10" where="settings" anchor="git" what={t("settings.git.link")} />
      </Card>
    );
  }
  if (s && s.repos.length === 0) {
    return (
      <Card>
        <Empty icon={<GitCommitHorizontal size={18} />} title={t("code.noRepos")} body={t("code.noReposBody")} />
      </Card>
    );
  }
  const maxF = Math.max(1e-9, ...(s?.features.map((f) => f.cost) ?? [0]));
  return (
    <div className="space-y-4">
      {noEmail.length > 0 && (
        <div className="flex items-start gap-2 rounded-xl border border-warn/30 bg-warn/5 px-3.5 py-2.5 text-xs text-fg-2">
          <AlertCircle size={14} className="mt-0.5 shrink-0 text-warn" />
          {t("code.noEmail", { names: noEmail.map((r) => r.name).join(", ") })}
        </div>
      )}
      <Grid className="grid-cols-2 xl:grid-cols-4">
        <StatTile
          loading={!s}
          label={t("code.linked")}
          value={s?.linkedCost ?? 0}
          format={(v) => fmtMoney(v)}
          sub={
            <span className="text-fg-3">
              {t("code.linkedSub", { pct: fmtPercent(s && s.totalCost > 0 ? s.linkedCost / s.totalCost : 0), n: fmtCompact(s?.linkedSessions ?? 0) })}
            </span>
          }
        />
        <StatTile
          loading={!s}
          label={t("code.costPerCommit")}
          value={s?.costPerCommit ?? 0}
          format={(v) => (s?.costPerCommit == null ? "—" : fmtMoney(v))}
          sub={<span className="text-fg-3">{t("code.commits", { count: Number(s?.commits ?? 0) })}</span>}
        />
        <StatTile
          loading={!s}
          label={t("code.costPerPr")}
          value={s?.costPerPr ?? 0}
          format={(v) => (s?.costPerPr == null ? "—" : fmtMoney(v))}
          sub={<span className="text-fg-3">{t("code.prs", { count: Number(s?.prs ?? 0) })}</span>}
        />
        <StatTile
          loading={!s}
          label={t("code.costPerLine")}
          value={s?.costPerLine ?? 0}
          format={(v) => (s?.costPerLine == null ? "—" : fmtMoney(v))}
          sub={<span className="text-fg-3">{t("code.linesChanged", { n: fmtCompact(s?.lines ?? 0) })}</span>}
        />
      </Grid>
      <Grid className="grid-cols-1 xl:grid-cols-5">
        <Card className="xl:col-span-2">
          <CardHeader title={t("code.features")} subtitle={t("code.featuresSub")} right={<Sparkles size={14} className="text-fg-3" />} />
          <div className="p-5 pt-3">
            {!s ? (
              <Skeleton className="h-64" />
            ) : s.features.length === 0 ? (
              <p className="py-8 text-center text-xs text-fg-3">{t("code.none")}</p>
            ) : (
              s.features.map((f, i) => <FeatureRow key={`${f.repo}:${f.pr ?? f.branch}`} f={f} max={maxF} i={i} />)
            )}
          </div>
        </Card>
        <Card className="xl:col-span-3">
          <CardHeader title={t("code.recent")} subtitle={t("code.excluded")} />
          <div className="max-h-[520px] overflow-y-auto px-4 pb-3 pt-2">
            {!s ? (
              <Skeleton className="h-64" />
            ) : s.recent.length === 0 ? (
              <p className="py-8 text-center text-xs text-fg-3">{t("code.none")}</p>
            ) : (
              s.recent.map((c) => <CommitLine key={`${c.repo}:${c.hash}`} c={c} />)
            )}
          </div>
        </Card>
      </Grid>
    </div>
  );
}

/** Commits of one session (drawer tab). */
export function SessionCode({ source, sessionId }: { source: string; sessionId: string }) {
  const { t } = useTranslation();
  const q = useCall<CommitRow[]>("session_commits", { source, sessionId });
  if (!q.data) return <Skeleton className="h-32" />;
  if (q.data.length === 0) return <Empty icon={<GitCommitHorizontal size={18} />} title={t("code.sessionNone")} body={t("code.sessionNoneBody")} />;
  const total = q.data.reduce((a, c) => a + c.cost, 0);
  const lines = q.data.reduce((a, c) => a + c.added + c.deleted, 0);
  return (
    <div>
      <div className="mb-2 flex items-center justify-between text-xs text-fg-2">
        <span>{t("code.commits", { count: q.data.length })}</span>
        <span className="tabular">
          {lines > 0 && <span className="text-fg-3">{t("code.perLine", { v: fmtMoney(total / lines) })} · </span>}
          {fmtMoney(total)}
        </span>
      </div>
      {q.data.map((c) => (
        <CommitLine key={`${c.repo}:${c.hash}`} c={c} showShare />
      ))}
    </div>
  );
}

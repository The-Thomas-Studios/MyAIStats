import { Gauge, Layers, Lightbulb, PiggyBank, Rocket, Scissors, Sparkles, Timer } from "lucide-react";
import { motion } from "motion/react";
import type { TFunction } from "i18next";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { PageHeader } from "@/components/layout/AppShell";
import { Card, CardHeader, Grid } from "@/components/ui/card";
import { Badge, Dot, Empty, Meter, Skeleton } from "@/components/ui/misc";
import { Button } from "@/components/ui/button";
import { StatTile } from "@/components/StatTile";
import { useDash } from "@/hooks/api";
import { fmtCompact, fmtMoney, fmtPercent, fmtTokens, shortModel } from "@/lib/format";
import { seriesColor } from "@/lib/colors";
import { toolName } from "@/lib/tools";
import type { Savings as SavingsT } from "@/bindings/Savings";
import type { Recommendation } from "@/bindings/Recommendation";
import type { RecKind } from "@/bindings/RecKind";

const REC_ICON: Record<RecKind, typeof Gauge> = {
  low_cache_hit: Layers,
  rare1h_cache: Timer,
  fast_mode: Rocket,
  compact: Scissors,
  cheaper_model: Sparkles,
};

export function recText(t: TFunction, r: Recommendation): { title: string; body: string } {
  const args = {
    model: r.model ? shortModel(r.model) : "",
    target: r.target ? shortModel(r.target) : "",
    tool: toolName(r.source),
    pct: fmtPercent(r.value),
    n: r.kind === "compact" ? fmtCompact(r.value) : r.value.toFixed(1),
    count: Math.round(r.value),
  };
  return { title: t(`savings.rec.${r.kind}.title`, args), body: t(`savings.rec.${r.kind}.body`, args) };
}

export default function Savings() {
  const { t } = useTranslation();
  const q = useDash<SavingsT>("savings");
  const s = q.data;
  const monthly = (v: number) => t("savings.perMonth", { v: fmtMoney(v) });
  const top = s?.recommendations[0];
  return (
    <>
      <PageHeader title={t("savings.title")} subtitle={t("savings.subtitle")} />
      <Grid className="grid-cols-2 xl:grid-cols-4">
        <StatTile
          loading={!s}
          icon={<PiggyBank size={13} />}
          label={t("savings.cacheSaved")}
          value={s?.cacheSaved ?? 0}
          format={(v) => fmtMoney(v)}
          sub={<span className="text-fg-3">{t("savings.cacheSavedSub")}</span>}
        />
        <StatTile
          loading={!s}
          icon={<Gauge size={13} />}
          label={t("savings.hitRate")}
          value={s?.cacheHitRate ?? 0}
          format={(v) => (s?.cacheHitRate == null ? "—" : fmtPercent(v))}
          sub={<span className="text-fg-3">{t("savings.hitRateSub")}</span>}
        />
        <StatTile
          loading={!s}
          icon={<Sparkles size={13} />}
          label={t("savings.cheaper")}
          value={s?.cheaperSaved ?? 0}
          format={(v) => fmtMoney(v)}
          sub={
            <span className="text-fg-3">
              {t("savings.cheaperSub", { n: fmtCompact(s?.simpleRequests ?? 0), total: fmtCompact(s?.requests ?? 0) })}
            </span>
          }
        />
        <StatTile
          loading={!s}
          icon={<Lightbulb size={13} />}
          label={t("savings.topIdea")}
          value={top?.monthly ?? 0}
          format={(v) => (top ? monthly(v) : "—")}
          sub={<span className="truncate text-fg-3">{top ? recText(t, top).title : t("savings.noRecs")}</span>}
        />
      </Grid>

      <Grid className="mt-4 grid-cols-1 xl:grid-cols-5">
        <Card className="xl:col-span-3">
          <CardHeader title={t("savings.recs")} subtitle={t("savings.recsSub")} right={<Badge>{t("savings.estimate")}</Badge>} />
          <div className="space-y-2 p-5 pt-4">
            {!s ? (
              <Skeleton className="h-56" />
            ) : s.recommendations.length === 0 ? (
              <Empty icon={<PiggyBank size={18} />} title={t("savings.noRecs")} />
            ) : (
              s.recommendations.map((r, i) => {
                const Icon = REC_ICON[r.kind];
                const txt = recText(t, r);
                return (
                  <motion.div
                    key={`${r.kind}:${r.source}:${r.model ?? ""}`}
                    initial={{ opacity: 0, y: 6 }}
                    animate={{ opacity: 1, y: 0 }}
                    transition={{ delay: i * 0.04 }}
                    className="flex items-start gap-3 rounded-xl border border-line/60 bg-surface-2/40 p-3.5"
                    data-testid="recommendation"
                  >
                    <span className="mt-0.5 grid h-7 w-7 shrink-0 place-items-center rounded-lg border border-line bg-surface text-accent">
                      <Icon size={14} />
                    </span>
                    <div className="min-w-0 flex-1">
                      <div className="text-[13px] font-medium text-fg">{txt.title}</div>
                      <p className="mt-0.5 text-xs leading-relaxed text-fg-2">{txt.body}</p>
                    </div>
                    <div className="shrink-0 text-right">
                      <div className="tabular text-sm font-semibold">{fmtMoney(r.monthly)}</div>
                      <div className="text-[10px] text-fg-3">{t("savings.month")}</div>
                    </div>
                  </motion.div>
                );
              })
            )}
          </div>
        </Card>
        <Card className="xl:col-span-2">
          <CardHeader title={t("savings.byModel")} subtitle={t("savings.byModelSub")} />
          <div className="space-y-3 p-5 pt-4">
            {!s ? (
              <Skeleton className="h-56" />
            ) : s.cacheRows.length === 0 ? (
              <p className="py-8 text-center text-xs text-fg-3">{t("common.noData")}</p>
            ) : (
              s.cacheRows.slice(0, 8).map((r) => (
                <div key={`${r.source}:${r.model}`}>
                  <div className="flex items-center gap-2 text-xs">
                    <Dot color={seriesColor("model", r.model)} />
                    <span className="min-w-0 flex-1 truncate text-fg">{shortModel(r.model)}</span>
                    <span className="text-fg-3">{toolName(r.source)}</span>
                    <span className="tabular w-12 text-right text-fg-2">{fmtPercent(r.hitRate)}</span>
                    <span className="tabular w-20 text-right font-medium">{r.priced ? fmtMoney(r.saved) : <span className="text-fg-3">{t("savings.unpriced")}</span>}</span>
                  </div>
                  <Meter fraction={r.hitRate} className="mt-1.5" />
                </div>
              ))
            )}
          </div>
        </Card>
      </Grid>

      <Card className="mt-4">
        <CardHeader
          title={t("savings.simple")}
          subtitle={s ? t("savings.simpleSub", { out: fmtCompact(s.simpleMaxOutput), prompt: fmtCompact(s.simpleMaxPrompt) }) : undefined}
          right={<Badge>{t("savings.estimate")}</Badge>}
        />
        <div className="overflow-x-auto p-5 pt-3">
          {!s ? (
            <Skeleton className="h-32" />
          ) : s.cheaper.length === 0 ? (
            <p className="py-6 text-center text-xs text-fg-3">{t("savings.noCheaper")}</p>
          ) : (
            <table className="tabular w-full text-xs">
              <thead>
                <tr className="text-fg-3">
                  {["model", "target", "requests", "actual", "estimate", "saved"].map((c, i) => (
                    <th key={c} className={`py-2 font-medium ${i < 2 ? "text-left" : "text-right"}`}>
                      {t(`savings.cols.${c}`)}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {s.cheaper.map((r) => (
                  <tr key={`${r.source}:${r.model}`} className="border-t border-line">
                    <td className="py-1.5 text-fg">
                      <span className="inline-flex items-center gap-2">
                        <Dot color={seriesColor("model", r.model)} />
                        {shortModel(r.model)} <span className="text-fg-3">· {toolName(r.source)}</span>
                      </span>
                    </td>
                    <td className="py-1.5 text-fg-2">{shortModel(r.target)}</td>
                    <td className="py-1.5 text-right text-fg-2">{fmtCompact(r.requests)}</td>
                    <td className="py-1.5 text-right">{fmtMoney(r.actual)}</td>
                    <td className="py-1.5 text-right text-fg-2">{fmtMoney(r.estimate)}</td>
                    <td className="py-1.5 text-right font-medium">{fmtMoney(r.actual - r.estimate)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      </Card>
    </>
  );
}

/** Overview card: what caching saved in the range and the top idea per month. */
export function SavingsCard() {
  const { t } = useTranslation();
  const nav = useNavigate();
  const q = useDash<SavingsT>("savings");
  const s = q.data;
  const top = s?.recommendations[0];
  return (
    <Card data-testid="savings-card">
      <CardHeader
        title={t("savings.card.title")}
        subtitle={t("savings.card.sub")}
        right={
          <Button variant="ghost" size="sm" onClick={() => nav("/savings")}>
            {t("common.more")}
          </Button>
        }
      />
      <div className="space-y-3 p-5 pt-4">
        {!s ? (
          <Skeleton className="h-40" />
        ) : (
          <>
            <div className="grid grid-cols-2 gap-2.5">
              <div className="rounded-xl border border-line/60 bg-surface-2/40 p-3">
                <div className="text-[11px] text-fg-3">{t("savings.cacheSaved")}</div>
                <div className="mt-1 text-lg font-semibold tracking-tight">{fmtMoney(s.cacheSaved)}</div>
              </div>
              <div className="rounded-xl border border-line/60 bg-surface-2/40 p-3">
                <div className="text-[11px] text-fg-3">{t("savings.hitRate")}</div>
                <div className="mt-1 text-lg font-semibold tracking-tight">{s.cacheHitRate == null ? "—" : fmtPercent(s.cacheHitRate)}</div>
              </div>
            </div>
            {top ? (
              <div className="rounded-xl border border-line/60 bg-surface-2/40 p-3">
                <div className="flex items-center gap-1.5 text-[11px] text-fg-3">
                  <Lightbulb size={12} className="text-accent" />
                  {t("savings.topIdea")}
                </div>
                <div className="mt-1 text-[13px] font-medium leading-snug">{recText(t, top).title}</div>
                <div className="tabular mt-0.5 text-xs text-fg-2">
                  ≈ {t("savings.perMonth", { v: fmtMoney(top.monthly) })} · <span className="text-fg-3">{t("savings.estimate")}</span>
                </div>
              </div>
            ) : (
              <p className="text-xs text-fg-3">{t("savings.noRecs")}</p>
            )}
            <div className="text-[11px] text-fg-3">{t("savings.tokensCached", { n: fmtTokens(s.cacheRows.reduce((a, r) => a + r.cacheRead, 0)) })}</div>
          </>
        )}
      </div>
    </Card>
  );
}

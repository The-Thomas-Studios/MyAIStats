import { Lock, Trophy } from "lucide-react";
import { motion } from "motion/react";
import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { PageHeader } from "@/components/layout/AppShell";
import { Card } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/misc";
import { ACH_ICON, useAchievements } from "@/components/Achievements";
import { fmtCompact, fmtDate, fmtMoney, fmtPercent, fmtTokens } from "@/lib/format";
import { cn } from "@/lib/cn";
import type { Achievement } from "@/bindings/Achievement";
import type { AchievementGroup } from "@/bindings/AchievementGroup";

const GROUPS: AchievementGroup[] = ["milestones", "spend", "habits", "variety", "skill"];

/** Format a value the way the badge counts it. */
function fmtValue(id: string, v: number): string {
  if (id.startsWith("tokens_")) return fmtTokens(v);
  if (id.startsWith("cost_") || id === "big_day") return fmtMoney(v);
  if (id === "cache_master") return fmtPercent(v);
  if (id === "subscription_crusher") return `${v.toFixed(1)}×`;
  if (id === "marathon") return fmtPercent(v);
  return fmtCompact(Math.floor(v));
}

function Badge({ a, i }: { a: Achievement; i: number }) {
  const { t } = useTranslation();
  const Icon = ACH_ICON[a.id] ?? Trophy;
  const done = a.unlockedAt != null;
  const showCount = !done && a.target > 1 && a.id !== "marathon";
  return (
    <motion.div
      initial={{ opacity: 0, y: 10, scale: 0.98 }}
      animate={{ opacity: 1, y: 0, scale: 1 }}
      transition={{ delay: Math.min(i, 24) * 0.025, duration: 0.35, ease: [0.16, 1, 0.3, 1] }}
      whileHover={{ y: -2 }}
      className={cn(
        "relative overflow-hidden rounded-2xl border p-4",
        done ? "border-accent/30 bg-surface" : "border-line bg-surface/60",
      )}
      data-testid="achievement"
      data-unlocked={done ? "1" : "0"}
    >
      {done && <div className="pointer-events-none absolute -right-10 -top-10 h-28 w-28 rounded-full bg-accent/15 blur-2xl" />}
      <div className="relative flex items-start gap-3">
        <div
          className={cn(
            "grid h-11 w-11 shrink-0 place-items-center rounded-xl",
            done ? "bg-gradient-to-br from-accent to-[var(--s4)] text-accent-ink shadow-[0_6px_20px_-8px_var(--accent)]" : "bg-surface-3 text-fg-3",
          )}
        >
          {done ? <Icon size={20} /> : <Lock size={16} />}
        </div>
        <div className="min-w-0 flex-1">
          <div className={cn("text-[13px] font-semibold", done ? "text-fg" : "text-fg-2")}>{t(`achievements.items.${a.id}.title`)}</div>
          <div className="mt-0.5 text-xs leading-relaxed text-fg-3">{t(`achievements.items.${a.id}.body`, { target: fmtValue(a.id, a.target) })}</div>
        </div>
      </div>
      <div className="relative mt-3.5">
        {done ? (
          <div className="text-[11px] text-fg-2">{t("achievements.unlocked", { date: fmtDate(a.unlockedAt!) })}</div>
        ) : (
          <>
            <div className="h-1 overflow-hidden rounded-full bg-surface-3">
              <motion.div
                className="h-full rounded-full bg-accent/70"
                initial={{ width: 0 }}
                animate={{ width: `${a.progress * 100}%` }}
                transition={{ duration: 0.7, ease: [0.16, 1, 0.3, 1] }}
              />
            </div>
            <div className="mt-1.5 flex justify-between text-[11px] text-fg-3">
              <span>{showCount ? `${fmtValue(a.id, a.value)} / ${fmtValue(a.id, a.target)}` : t("achievements.locked")}</span>
              <span className="tabular">{fmtPercent(a.progress)}</span>
            </div>
          </>
        )}
      </div>
    </motion.div>
  );
}

export default function Achievements() {
  const { t } = useTranslation();
  const q = useAchievements();
  const all = useMemo(() => q.data ?? [], [q.data]);
  const done = all.filter((a) => a.unlockedAt != null).length;
  const latest = useMemo(
    () => [...all].filter((a) => a.unlockedAt != null).sort((a, b) => b.unlockedAt! - a.unlockedAt!)[0],
    [all],
  );
  let n = 0;
  return (
    <>
      <PageHeader title={t("achievements.title")} subtitle={t("achievements.subtitle")} />
      {!q.data ? (
        <Skeleton className="h-96 rounded-2xl" />
      ) : (
        <div className="space-y-6">
          <Card className="relative overflow-hidden p-6" data-testid="achievements-summary">
            <div className="pointer-events-none absolute inset-0 bg-[radial-gradient(500px_circle_at_15%_0%,var(--glow-1),transparent_60%)]" />
            <div className="relative flex flex-wrap items-center gap-8">
              <div>
                <div className="text-xs text-fg-3">{t("achievements.progress")}</div>
                <div className="mt-1 text-4xl font-semibold tracking-tight">
                  {done}
                  <span className="text-fg-3"> / {all.length}</span>
                </div>
              </div>
              <div className="min-w-[220px] flex-1">
                <div className="h-2 overflow-hidden rounded-full bg-surface-3">
                  <motion.div
                    className="h-full rounded-full bg-gradient-to-r from-accent to-[var(--s4)]"
                    initial={{ width: 0 }}
                    animate={{ width: `${(done / Math.max(1, all.length)) * 100}%` }}
                    transition={{ duration: 0.9, ease: [0.16, 1, 0.3, 1] }}
                  />
                </div>
                {latest && (
                  <div className="mt-2 text-xs text-fg-2">
                    {t("achievements.latest", { name: t(`achievements.items.${latest.id}.title`), date: fmtDate(latest.unlockedAt!) })}
                  </div>
                )}
              </div>
            </div>
          </Card>
          {GROUPS.map((g) => {
            const items = all.filter((a) => a.group === g);
            if (items.length === 0) return null;
            return (
              <section key={g}>
                <div className="mb-3 flex items-baseline gap-2">
                  <h2 className="text-[13px] font-semibold">{t(`achievements.groups.${g}`)}</h2>
                  <span className="text-xs text-fg-3">
                    {items.filter((a) => a.unlockedAt != null).length} / {items.length}
                  </span>
                </div>
                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-3 2xl:grid-cols-4">
                  {items.map((a) => (
                    <Badge key={a.id} a={a} i={n++} />
                  ))}
                </div>
              </section>
            );
          })}
        </div>
      )}
    </>
  );
}

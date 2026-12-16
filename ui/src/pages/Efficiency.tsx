import { useState, type ReactNode } from "react";
import {
  Check,
  Copy,
  FileStack,
  HeartPulse,
  Layers,
  PackageX,
  ShieldQuestion,
  Shrink,
  TrendingDown,
} from "lucide-react";
import { motion } from "motion/react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { PageHeader } from "@/components/layout/AppShell";
import { Card, CardHeader, Grid } from "@/components/ui/card";
import { Badge, Dot, Meter, Skeleton } from "@/components/ui/misc";
import { Button } from "@/components/ui/button";
import { StatTile } from "@/components/StatTile";
import { useDash } from "@/hooks/api";
import { call } from "@/lib/api";
import {
  fmtCompact,
  fmtDuration,
  fmtMoney,
  fmtPercent,
  fmtTokens,
  fmtTs,
} from "@/lib/format";
import { slotVar } from "@/lib/colors";
import { toolColor, toolName } from "@/lib/tools";
import { cn } from "@/lib/cn";
import { useUiStore } from "@/store/ui";
import type { Efficiency as Report } from "@/bindings/Efficiency";
import type { SessionHealth } from "@/bindings/SessionHealth";
import type { SessionDetail } from "@/bindings/SessionDetail";

export const GRADES = ["A", "B", "C", "D", "F"] as const;
/** Same bands as the core: 90+ A, 80+ B, 70+ C, 60+ D, else F. */
export const gradeOf = (score: number) =>
  score >= 90
    ? "A"
    : score >= 80
      ? "B"
      : score >= 70
        ? "C"
        : score >= 60
          ? "D"
          : "F";
export const gradeColor = (g: string) =>
  ({
    A: "var(--good)",
    B: "var(--accent)",
    C: "var(--warn)",
    D: "var(--serious)",
    F: "var(--bad)",
  })[g] ?? "var(--fg-3)";

/** A path or name with the file name in front and its folder dimmed. */
function PathText({ path }: { path: string }) {
  const i = path.lastIndexOf("/");
  const dir = i > 0 ? path.slice(0, i + 1) : "";
  return (
    <span className="flex min-w-0 items-baseline gap-1.5" title={path}>
      <span className="shrink-0 font-mono text-[12px] text-fg">
        {path.slice(i + 1)}
      </span>
      {dir && (
        <span className="truncate font-mono text-[10.5px] text-fg-3">
          {dir}
        </span>
      )}
    </span>
  );
}

function Section({
  title,
  subtitle,
  icon,
  loading,
  empty,
  children,
  className,
  testId,
  note,
}: {
  title: string;
  subtitle: string;
  icon: ReactNode;
  loading: boolean;
  empty: boolean;
  children: ReactNode;
  className?: string;
  testId?: string;
  note?: ReactNode;
}) {
  const { t } = useTranslation();
  return (
    <Card className={className} data-testid={testId}>
      <CardHeader title={title} subtitle={subtitle} right={icon} />
      <div className="max-h-[460px] overflow-y-auto px-4 pb-3 pt-2">
        {loading ? (
          <Skeleton className="h-40" />
        ) : empty ? (
          <p className="py-8 text-center text-xs text-fg-3">{t("eff.none")}</p>
        ) : (
          children
        )}
        {note}
      </div>
    </Card>
  );
}

/** The tools in the period that do not write a kind of data: said plainly, never as zeros. */
function Silent({ tools, what }: { tools: string[]; what: string }) {
  const { t } = useTranslation();
  if (tools.length === 0) return null;
  return (
    <p
      className="mt-2 border-t border-line pt-2 text-[11px] text-fg-3"
      data-testid="eff-silent"
    >
      {t("eff.silent", { tools: tools.map(toolName).join(", "), what })}
    </p>
  );
}

/** Opens a session in the Sessions drawer. */
function useOpenSession() {
  const setOpen = useUiStore((s) => s.setOpenSession);
  const navigate = useNavigate();
  return async (source: string, sessionId: string) => {
    const d = await call<SessionDetail | null>("session_detail", {
      source,
      sessionId,
    });
    if (d) {
      setOpen(d.session);
      navigate("/sessions");
    }
  };
}

function SessionLine({
  source,
  sessionId,
  project,
  ts,
  right,
  children,
}: {
  source: string;
  sessionId: string;
  project?: string | null;
  ts?: number;
  right: ReactNode;
  children?: ReactNode;
}) {
  const { t } = useTranslation();
  const open = useOpenSession();
  return (
    <button
      type="button"
      onClick={() => void open(source, sessionId)}
      className="flex w-full items-center gap-3 border-t border-line px-1 py-2 text-left text-xs first:border-t-0 hover:bg-surface-2/60"
      data-testid="eff-session"
    >
      <Dot color={toolColor(source)} />
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-x-2 text-fg">
          <span className="font-medium">{project ?? t("common.unknown")}</span>
          {ts != null && (
            <span className="text-[11px] text-fg-3">{fmtTs(ts)}</span>
          )}
          <span className="font-mono text-[10.5px] text-fg-3">
            {sessionId.slice(0, 10)}
          </span>
        </div>
        {children}
      </div>
      {right}
    </button>
  );
}

export function Penalties({ h }: { h: SessionHealth }) {
  const { t } = useTranslation();
  if (h.penalties.length === 0)
    return (
      <span className="text-[11px] text-fg-3">{t("eff.health.clean")}</span>
    );
  return (
    <div className="mt-0.5 flex flex-wrap gap-x-2.5 gap-y-0.5 text-[11px] text-fg-3">
      {h.penalties.map((p) => (
        <span key={p.kind}>
          {t(`eff.penalty.${p.kind}`, { count: Number(p.count) })}{" "}
          <span className="text-bad">−{p.points}</span>
        </span>
      ))}
    </div>
  );
}

export function GradeBadge({
  grade,
  score,
}: {
  grade: string;
  score?: number;
}) {
  return (
    <span
      className="inline-flex shrink-0 items-center gap-1 rounded-md px-1.5 py-0.5 text-[11px] font-semibold"
      style={{
        color: gradeColor(grade),
        background: `color-mix(in oklab, ${gradeColor(grade)} 14%, transparent)`,
      }}
      data-testid="grade"
    >
      {grade}
      {score != null && <span className="font-normal opacity-80">{score}</span>}
    </span>
  );
}

function HealthCard({ r }: { r: Report | undefined }) {
  const { t } = useTranslation();
  const h = r?.health;
  const total = h?.grades.reduce((a, n) => a + Number(n), 0) ?? 0;
  return (
    <Section
      title={t("eff.health.title")}
      subtitle={t("eff.health.subtitle")}
      icon={<HeartPulse size={14} className="text-fg-3" />}
      loading={!r}
      empty={total === 0}
      className="xl:col-span-3"
      testId="eff-health"
    >
      <div
        className="mb-3 flex h-3 overflow-hidden rounded-full bg-surface-2"
        role="img"
        aria-label={t("eff.health.mix")}
      >
        {h?.grades.map((n, i) =>
          Number(n) > 0 ? (
            <div
              key={GRADES[i]}
              style={{
                width: `${(Number(n) / total) * 100}%`,
                background: gradeColor(GRADES[i]),
              }}
              className="border-r-2 border-surface last:border-r-0"
            />
          ) : null,
        )}
      </div>
      <div className="mb-3 flex flex-wrap gap-3 text-[11px] text-fg-3">
        {h?.grades.map((n, i) => (
          <span key={GRADES[i]} className="flex items-center gap-1">
            <Dot color={gradeColor(GRADES[i])} /> {GRADES[i]} ·{" "}
            {fmtCompact(Number(n))}
          </span>
        ))}
      </div>
      <div className="mb-1 text-[11px] font-medium text-fg-2">
        {t("eff.health.worst")}
      </div>
      {h?.worst.map((s) => (
        <SessionLine
          key={`${s.source}:${s.sessionId}`}
          source={s.source}
          sessionId={s.sessionId}
          project={s.project}
          ts={Number(s.startTs)}
          right={
            <span className="tabular w-14 shrink-0 text-right font-medium">
              {fmtMoney(s.cost)}
            </span>
          }
        >
          <div className="flex items-center gap-2">
            <GradeBadge grade={s.grade} score={Number(s.score)} />
            <Penalties h={s} />
          </div>
        </SessionLine>
      ))}
    </Section>
  );
}

function LossesCard({ r }: { r: Report | undefined }) {
  const { t } = useTranslation();
  const l = r?.losses;
  const rows = l
    ? [
        {
          key: "failed",
          n: Number(l.failedCalls),
          cost: l.failedCost,
          color: slotVar(0),
        },
        {
          key: "refused",
          n: Number(l.refusedCalls),
          cost: l.refusedCost,
          color: slotVar(1),
        },
        {
          key: "interrupted",
          n: Number(l.interrupted),
          cost: l.interruptedCost,
          color: slotVar(2),
        },
      ]
    : [];
  const max = Math.max(1e-9, ...rows.map((x) => x.cost));
  return (
    <Section
      title={t("eff.losses.title")}
      subtitle={t("eff.losses.subtitle")}
      icon={<TrendingDown size={14} className="text-fg-3" />}
      loading={!r}
      empty={
        !!l && l.cost === 0 && Number(l.apiErrors) + Number(l.rateLimits) === 0
      }
      className="xl:col-span-2"
      testId="eff-losses"
      note={<Silent tools={r?.silent ?? []} what={t("eff.what.calls")} />}
    >
      {rows.map((x) => (
        <div key={x.key} className="py-1.5">
          <div className="flex items-center gap-2 text-xs">
            <Dot color={x.color} />
            <span className="flex-1 text-fg">
              {t(`eff.losses.${x.key}`, { count: x.n })}
            </span>
            <span className="tabular w-16 text-right font-medium">
              {fmtMoney(x.cost)}
            </span>
          </div>
          <Meter fraction={x.cost / max} color={x.color} className="mt-1 h-1" />
        </div>
      ))}
      {l && (
        <p className="mt-2 text-[11px] text-fg-3">
          {t("eff.losses.api", {
            errors: fmtCompact(Number(l.apiErrors)),
            limits: fmtCompact(Number(l.rateLimits)),
          })}
        </p>
      )}
      {l && l.sessions.length > 0 && (
        <div className="mb-1 mt-3 text-[11px] font-medium text-fg-2">
          {t("eff.losses.worst")}
        </div>
      )}
      {l?.sessions.map((s) => (
        <SessionLine
          key={`${s.source}:${s.sessionId}`}
          source={s.source}
          sessionId={s.sessionId}
          project={s.project}
          right={
            <span className="tabular shrink-0 text-right">
              <span className="font-medium">{fmtMoney(s.lost)}</span>
              <span className="block text-[10px] text-fg-3">
                {fmtPercent(s.cost > 0 ? s.lost / s.cost : 0)}
              </span>
            </span>
          }
        />
      ))}
    </Section>
  );
}

function ContextCard({ r }: { r: Report | undefined }) {
  const { t } = useTranslation();
  const c = r?.context;
  const max = Math.max(1, ...(c?.parts.map((p) => p.cost) ?? [0]));
  const label = (cat: string, name: string) =>
    cat === "instructions" || cat === "mcp"
      ? name
      : t(`eff.context.cat.${cat}`);
  return (
    <Section
      title={t("eff.context.title")}
      subtitle={t("eff.context.subtitle")}
      icon={<Layers size={14} className="text-fg-3" />}
      loading={!r}
      empty={!!c && c.startTokens === 0 && c.parts.length === 0}
      className="xl:col-span-3"
      testId="eff-context"
      note={<Silent tools={r?.silent ?? []} what={t("eff.what.context")} />}
    >
      <div className="mb-3 grid grid-cols-3 gap-2 text-xs">
        <div className="rounded-xl border border-line p-2.5">
          <div className="text-[11px] text-fg-3">{t("eff.context.start")}</div>
          <div className="mt-0.5 font-semibold">
            {fmtTokens(Number(c?.startTokens ?? 0))}
          </div>
          {c && c.categories.length > 0 && (
            <div className="text-[10.5px] text-fg-3">
              {t("eff.context.known", {
                tokens: fmtTokens(
                  c.categories.reduce((a, x) => a + Number(x.tokens), 0),
                ),
              })}
            </div>
          )}
        </div>
        <div className="rounded-xl border border-line p-2.5">
          <div className="text-[11px] text-fg-3">{t("eff.context.cost")}</div>
          <div className="mt-0.5 font-semibold">{fmtMoney(c?.cost ?? 0)}</div>
        </div>
        <div className="rounded-xl border border-line p-2.5">
          <div className="text-[11px] text-fg-3">{t("eff.context.month")}</div>
          <div className="mt-0.5 font-semibold">{fmtMoney(c?.month ?? 0)}</div>
        </div>
      </div>
      {c?.tips.slice(0, 4).map((tip) => (
        <div
          key={`${tip.kind}:${tip.name}`}
          className="mb-1.5 rounded-lg border border-line bg-surface-2/50 px-3 py-2 text-[11.5px] text-fg-2"
          data-testid="eff-tip"
        >
          {t(`eff.tip.${tip.kind}`, {
            name: tip.name.split("/").slice(-2).join("/"),
            tokens: fmtTokens(Number(tip.tokens)),
            month: fmtMoney(tip.month),
          })}
        </div>
      ))}
      <div className="mb-1 mt-3 text-[11px] font-medium text-fg-2">
        {t("eff.context.parts")}
      </div>
      {c?.parts.slice(0, 12).map((p) => (
        <div key={`${p.category}:${p.name}`} className="py-1.5 text-xs">
          <div className="flex items-center gap-2">
            <Badge className="shrink-0">
              {t(`eff.context.cat.${p.category}`)}
            </Badge>
            <div className="min-w-0 flex-1">
              {p.category === "instructions" ? (
                <PathText path={p.name} />
              ) : (
                <span className="text-fg">{label(p.category, p.name)}</span>
              )}
            </div>
            <span className="tabular shrink-0 text-[11px] text-fg-3">
              {fmtTokens(Number(p.tokens))}
            </span>
            <span className="tabular w-16 shrink-0 text-right font-medium">
              {fmtMoney(p.cost)}
            </span>
          </div>
          <Meter
            fraction={p.cost / max}
            color="var(--s1)"
            className="mt-1 h-1"
          />
        </div>
      ))}
      {c && c.projects.length > 0 && (
        <>
          <div className="mb-1 mt-3 text-[11px] font-medium text-fg-2">
            {t("eff.context.projects")}
          </div>
          {c.projects.map((p) => (
            <div
              key={p.project}
              className="flex items-center gap-2 border-t border-line py-1.5 text-xs first:border-t-0"
            >
              <span className="min-w-0 flex-1 truncate text-fg">
                {p.project || t("common.unknown")}
              </span>
              <span
                className="tabular text-[11px] text-fg-3"
                title={t("eff.context.projectCols")}
              >
                {fmtTokens(Number(p.fixedTokens))} /{" "}
                {fmtTokens(Number(p.startTokens))}
              </span>
              <span className="tabular w-16 text-right font-medium">
                {fmtMoney(p.cost)}
              </span>
            </div>
          ))}
        </>
      )}
    </Section>
  );
}

function CompactionsCard({ r }: { r: Report | undefined }) {
  const { t } = useTranslation();
  const c = r?.compactions;
  const n = c ? Number(c.auto) + Number(c.manual) + Number(c.unknown) : 0;
  return (
    <Section
      title={t("eff.compact.title")}
      subtitle={t("eff.compact.subtitle")}
      icon={<Shrink size={14} className="text-fg-3" />}
      loading={!r}
      empty={!!c && Number(c.sessions) === 0}
      className="xl:col-span-2"
      testId="eff-compact"
      note={<Silent tools={r?.silent ?? []} what={t("eff.what.compactions")} />}
    >
      {c && (
        <>
          <div className="grid grid-cols-2 gap-2 text-xs">
            <div className="rounded-xl border border-line p-2.5">
              <div className="text-[11px] text-fg-3">
                {t("eff.compact.count")}
              </div>
              <div className="mt-0.5 font-semibold">{fmtCompact(n)}</div>
              <div className="text-[10.5px] text-fg-3">
                {t("eff.compact.split", {
                  auto: Number(c.auto),
                  manual: Number(c.manual),
                  unknown: Number(c.unknown),
                })}
              </div>
            </div>
            <div className="rounded-xl border border-line p-2.5">
              <div className="text-[11px] text-fg-3">
                {t("eff.compact.reach")}
              </div>
              <div className="mt-0.5 font-semibold">
                {fmtPercent(
                  Number(c.sessions) > 0
                    ? Number(c.compactedSessions) / Number(c.sessions)
                    : 0,
                  1,
                )}
              </div>
              <div className="text-[10.5px] text-fg-3">
                {t("eff.compact.reachSub", {
                  n: fmtCompact(Number(c.compactedSessions)),
                  total: fmtCompact(Number(c.sessions)),
                })}
              </div>
            </div>
          </div>
          <p className="mt-2 text-[11px] text-fg-3">
            {t("eff.compact.cost", {
              tokens: fmtTokens(Number(c.tokens)),
              cost: fmtMoney(c.cost),
            })}
          </p>
          {c.projects.length > 0 && (
            <div className="mb-1 mt-3 text-[11px] font-medium text-fg-2">
              {t("eff.compact.projects")}
            </div>
          )}
          {c.projects.map((p) => (
            <div
              key={p.project}
              className="flex items-center gap-2 border-t border-line py-1.5 text-xs first:border-t-0"
            >
              <span className="min-w-0 flex-1 truncate text-fg">
                {p.project || t("common.unknown")}
              </span>
              <span className="tabular text-[11px] text-fg-3">
                {t("eff.compact.perSession", {
                  n: fmtPercent(
                    Number(p.sessions) > 0
                      ? Number(p.compactedSessions) / Number(p.sessions)
                      : 0,
                  ),
                })}
              </span>
              <span className="tabular w-10 text-right font-medium">
                {Number(p.compactions)}
              </span>
            </div>
          ))}
        </>
      )}
    </Section>
  );
}

function PermissionsCard({ r }: { r: Report | undefined }) {
  const { t } = useTranslation();
  const p = r?.permissions;
  const [copied, setCopied] = useState(false);
  const snippet = p
    ? JSON.stringify({ permissions: { allow: p.allow, deny: p.deny } }, null, 2)
    : "";
  const copy = () =>
    void navigator.clipboard?.writeText(snippet).then(() => {
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    });
  const noPerms = (r?.coverage ?? [])
    .filter((c) => !c.permissions)
    .map((c) => c.source);
  return (
    <Section
      title={t("eff.perm.title")}
      subtitle={t("eff.perm.subtitle")}
      icon={<ShieldQuestion size={14} className="text-fg-3" />}
      loading={!r}
      empty={!!p && Number(p.asked) + Number(p.blocked) === 0}
      className="xl:col-span-2"
      testId="eff-perm"
      note={
        <Silent
          tools={(r?.silent ?? []).concat(noPerms)}
          what={t("eff.what.permissions")}
        />
      }
    >
      {p && (
        <>
          <div className="grid grid-cols-3 gap-2 text-xs">
            {[
              [t("eff.perm.asked"), fmtCompact(Number(p.asked))],
              [
                t("eff.perm.denied"),
                fmtPercent(
                  Number(p.asked) > 0 ? Number(p.denied) / Number(p.asked) : 0,
                ),
              ],
              [t("eff.perm.wait"), fmtDuration(Number(p.waitMs))],
            ].map(([k, v]) => (
              <div key={k} className="rounded-xl border border-line p-2.5">
                <div className="text-[11px] text-fg-3">{k}</div>
                <div className="mt-0.5 font-semibold">{v}</div>
              </div>
            ))}
          </div>
          <div className="mb-1 mt-3 text-[11px] font-medium text-fg-2">
            {t("eff.perm.byTool")}
          </div>
          {p.tools.map((x) => (
            <div
              key={x.tool}
              className="flex items-center gap-2 border-t border-line py-1.5 text-xs first:border-t-0"
            >
              <span className="min-w-0 flex-1 truncate font-mono text-[11.5px] text-fg">
                {x.tool}
              </span>
              <span className="text-[11px] text-good">
                {t("eff.perm.allowedN", { n: Number(x.allowed) })}
              </span>
              <span className="text-[11px] text-bad">
                {t("eff.perm.deniedN", {
                  n: Number(x.denied) + Number(x.blocked),
                })}
              </span>
              <span className="tabular w-14 text-right text-[11px] text-fg-3">
                {fmtDuration(Number(x.waitMs))}
              </span>
            </div>
          ))}
          {(p.allow.length > 0 || p.deny.length > 0) && (
            <div
              className="mt-3 rounded-lg border border-line bg-surface-2/50 p-3"
              data-testid="eff-rules"
            >
              <div className="mb-1.5 flex items-center justify-between gap-2">
                <span className="text-[11.5px] text-fg-2">
                  {t("eff.perm.rules")}
                </span>
                <Button size="sm" onClick={copy} data-testid="eff-copy-rules">
                  {copied ? <Check size={12} /> : <Copy size={12} />}{" "}
                  {copied ? t("eff.perm.copied") : t("eff.perm.copy")}
                </Button>
              </div>
              <pre className="overflow-x-auto font-mono text-[11px] leading-relaxed text-fg">
                {snippet}
              </pre>
              <p className="mt-1.5 text-[10.5px] text-fg-3">
                {t("eff.perm.where")}
              </p>
            </div>
          )}
          {Number(p.shellAsked) > 0 && (
            <p className="mt-2 text-[11px] text-fg-3">
              {t("eff.perm.shell", { n: fmtCompact(Number(p.shellAsked)) })}
            </p>
          )}
        </>
      )}
    </Section>
  );
}

function UnusedCard({ r }: { r: Report | undefined }) {
  const { t } = useTranslation();
  const u = r?.unused;
  return (
    <Section
      title={t("eff.unused.title")}
      subtitle={t("eff.unused.subtitle", {
        n: Number(u?.idle ?? 0),
        cost: fmtMoney(u?.idleCost ?? 0),
      })}
      icon={<PackageX size={14} className="text-fg-3" />}
      loading={!r}
      empty={!!u && u.items.length === 0}
      className="xl:col-span-3"
      testId="eff-unused"
    >
      {u?.items.map((i) => {
        const idle =
          Number(i.loaded) >= 5 && Number(i.uses) <= Number(i.loaded) / 20;
        return (
          <div
            key={`${i.kind}:${i.name}`}
            className="flex items-center gap-2 border-t border-line py-1.5 text-xs first:border-t-0"
            data-testid="eff-unused-row"
          >
            <Badge className="shrink-0">{t(`eff.unused.kind.${i.kind}`)}</Badge>
            <span
              className={cn(
                "min-w-0 flex-1 truncate font-mono text-[11.5px]",
                idle ? "text-fg" : "text-fg-2",
              )}
            >
              {i.name}
            </span>
            {idle && <Badge tone="warn">{t("eff.unused.idle")}</Badge>}
            <span className="tabular text-[11px] text-fg-3">
              {Number(i.loaded) > 0
                ? t("eff.unused.uses", {
                    uses: fmtCompact(Number(i.uses)),
                    loaded: fmtCompact(Number(i.loaded)),
                  })
                : t("eff.unused.usesOnly", {
                    uses: fmtCompact(Number(i.uses)),
                  })}
            </span>
            <span className="tabular w-14 text-right text-[11px] text-fg-3">
              {Number(i.tokens) > 0 ? fmtTokens(Number(i.tokens)) : "—"}
            </span>
            <span className="tabular w-16 text-right font-medium">
              {i.cost > 0 ? fmtMoney(i.cost) : "—"}
            </span>
          </div>
        );
      })}
    </Section>
  );
}

export default function Efficiency() {
  const { t } = useTranslation();
  const q = useDash<Report>("efficiency");
  const r = q.data;
  const grade = r?.health.average != null ? gradeOf(r.health.average) : null;
  return (
    <>
      <PageHeader title={t("eff.title")} subtitle={t("eff.subtitle")} />
      <Grid className="grid-cols-2 xl:grid-cols-4">
        <StatTile
          loading={!r}
          icon={<HeartPulse size={13} />}
          label={t("eff.stat.health")}
          value={r?.health.average ?? 0}
          format={(v) =>
            r?.health.average != null ? `${grade} · ${Math.round(v)}` : "—"
          }
          sub={<span className="text-fg-3">{t("eff.stat.healthSub")}</span>}
        />
        <StatTile
          loading={!r}
          icon={<TrendingDown size={13} />}
          label={t("eff.stat.losses")}
          value={r?.losses.cost ?? 0}
          format={(v) => fmtMoney(v)}
          sub={
            <span className="text-fg-3">
              {t("eff.stat.lossesSub", {
                share: fmtPercent(r?.losses.share ?? 0, 1),
              })}
            </span>
          }
        />
        <StatTile
          loading={!r}
          icon={<FileStack size={13} />}
          label={t("eff.stat.context")}
          value={r?.context.month ?? 0}
          format={(v) => fmtMoney(v)}
          sub={<span className="text-fg-3">{t("eff.stat.contextSub")}</span>}
        />
        <StatTile
          loading={!r}
          icon={<Shrink size={13} />}
          label={t("eff.stat.compactions")}
          value={
            r
              ? Number(r.compactions.auto) +
                Number(r.compactions.manual) +
                Number(r.compactions.unknown)
              : 0
          }
          format={(v) => fmtCompact(v)}
          sub={
            <span className="text-fg-3">
              {t("eff.stat.compactionsSub", {
                cost: fmtMoney(r?.compactions.cost ?? 0),
              })}
            </span>
          }
        />
      </Grid>
      <motion.div initial={false}>
        <Grid className="mt-4 grid-cols-1 xl:grid-cols-5">
          <HealthCard r={r} />
          <LossesCard r={r} />
        </Grid>
        <Grid className="mt-4 grid-cols-1 xl:grid-cols-5">
          <ContextCard r={r} />
          <CompactionsCard r={r} />
        </Grid>
        <Grid className="mt-4 grid-cols-1 xl:grid-cols-5">
          <UnusedCard r={r} />
          <PermissionsCard r={r} />
        </Grid>
      </motion.div>
    </>
  );
}

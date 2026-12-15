import { ArrowRight, Filter } from "lucide-react";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { Drawer } from "@/components/ui/overlay";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/misc";
import { RankList } from "@/components/RankList";
import { Sparkline } from "@/components/Sparkline";
import { TokenMix } from "@/components/TokenMix";
import { SessionDetailPanel } from "@/pages/Sessions";
import { useCall, useFilters } from "@/hooks/api";
import { useFilterStore } from "@/store/filters";
import { seriesColor } from "@/lib/colors";
import { fmtCompact, fmtDay, fmtMoney, fmtTokens, shortModel } from "@/lib/format";
import { toolName } from "@/lib/tools";
import type { BreakdownRow } from "@/bindings/BreakdownRow";
import type { Dimension } from "@/bindings/Dimension";
import type { Filters } from "@/bindings/Filters";
import type { SessionRow } from "@/bindings/SessionRow";
import type { TokenSeries } from "@/bindings/TokenSeries";
import type { Totals } from "@/bindings/Totals";

/** What a detail drawer shows: a period, one tool, one model, or one session. */
export type Focus =
  | { kind: "period"; title: string; from: number; to: number }
  | { kind: "source"; key: string }
  | { kind: "model"; key: string }
  | { kind: "session"; row: SessionRow };

const label = (dim: Dimension, key: string, unknown: string) =>
  !key ? unknown : dim === "source" ? toolName(key) : dim === "model" ? shortModel(key) : key;

export function DetailDrawer({ focus, onClose }: { focus: Focus | null; onClose: () => void }) {
  const { t } = useTranslation();
  const title = !focus
    ? ""
    : focus.kind === "period"
      ? focus.title
      : focus.kind === "source"
        ? toolName(focus.key)
        : focus.kind === "model"
          ? shortModel(focus.key)
          : `${toolName(focus.row.source)} · ${focus.row.project ?? t("common.unknown")}`;
  return (
    <Drawer open={!!focus} onOpenChange={(o) => !o && onClose()} title={title}>
      {focus?.kind === "session" ? <SessionDetailPanel row={focus.row} /> : focus ? <Summary focus={focus} onClose={onClose} /> : null}
    </Drawer>
  );
}

function Summary({ focus, onClose }: { focus: Exclude<Focus, { kind: "session" }>; onClose: () => void }) {
  const { t } = useTranslation();
  const nav = useNavigate();
  const base = useFilters();
  const toggle = useFilterStore((s) => s.toggle);
  const setCustom = useFilterStore((s) => s.setCustom);
  const f: Filters | null = !base
    ? null
    : focus.kind === "period"
      ? { ...base, fromDay: focus.from, toDay: focus.to }
      : focus.kind === "source"
        ? { ...base, sources: [focus.key] }
        : { ...base, models: [focus.key] };
  const on = f !== null;
  const totals = useCall<Totals>("totals", { filters: f }, on);
  const series = useCall<TokenSeries>("token_series", { filters: f, granularity: "day" }, on);
  const dims: Dimension[] = focus.kind === "period" ? ["source", "model", "project"] : focus.kind === "source" ? ["model", "project"] : ["source", "project"];
  const tot = totals.data;
  const days = series.data?.tokens.map((x) => x.total) ?? [];
  const range = f?.fromDay != null && f.toDay != null ? (f.fromDay === f.toDay ? fmtDay(f.fromDay) : `${fmtDay(f.fromDay)} – ${fmtDay(f.toDay)}`) : t("projects.allTime");

  return (
    <div className="space-y-6">
      <p className="text-xs text-fg-3">{range}</p>
      {!tot ? (
        <Skeleton className="h-20" />
      ) : (
        <div className="grid grid-cols-3 gap-3">
          <Stat label={t("common.tokens")} value={fmtTokens(tot.tokens.total)} />
          <Stat label={t("detail.cost")} value={fmtMoney(tot.cost)} />
          <Stat label={t("detail.requests")} value={fmtCompact(tot.events)} />
        </div>
      )}
      {days.length > 1 && (
        <Section title={t("detail.perDay")}>
          <Sparkline values={days} height={56} />
        </Section>
      )}
      {tot && tot.tokens.total > 0 && (
        <Section title={t("detail.mix")}>
          <TokenMix tot={tot} />
        </Section>
      )}
      {dims.map((d) => (
        <Ranking key={d} dim={d} filters={f} />
      ))}
      <div className="flex flex-wrap gap-2 border-t border-line pt-4">
        {focus.kind === "period" ? (
          <Button
            variant="primary"
            onClick={() => {
              setCustom(focus.from, focus.to);
              onClose();
            }}
          >
            <Filter size={13} />
            {t("detail.showPeriod")}
          </Button>
        ) : (
          <>
            <Button
              variant="primary"
              onClick={() => {
                toggle(focus.kind === "source" ? "sources" : "models", focus.key);
                onClose();
              }}
            >
              <Filter size={13} />
              {t("detail.filterBy")}
            </Button>
            <Button onClick={() => nav("/tools")}>
              {t("detail.openTools")}
              <ArrowRight size={13} />
            </Button>
          </>
        )}
      </div>
    </div>
  );
}

function Ranking({ dim, filters }: { dim: Dimension; filters: Filters | null }) {
  const { t } = useTranslation();
  const rows = useCall<BreakdownRow[]>("breakdown", { filters, dimension: dim }, filters !== null).data;
  if (rows && rows.length === 0) return null;
  return (
    <Section title={t(`detail.by.${dim}`)}>
      {!rows ? (
        <Skeleton className="h-24" />
      ) : (
        <RankList
          items={rows.slice(0, 6).map((r) => ({
            key: r.key,
            label: label(dim, r.key, t("common.unknown")),
            color: dim === "project" ? "var(--accent)" : seriesColor(dim, r.key),
            value: r.tokens.total,
            display: fmtTokens(r.tokens.total),
            sub: `${fmtMoney(r.cost)} · ${t("overview.sessions", { count: r.sessions, n: fmtCompact(r.sessions) })}`,
          }))}
        />
      )}
    </Section>
  );
}

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section>
      <h3 className="mb-2.5 text-[11px] font-medium uppercase tracking-wider text-fg-3">{title}</h3>
      {children}
    </section>
  );
}

function Stat({ label, value }: { label: string; value: string }) {
  return (
    <div className="rounded-xl border border-line bg-surface p-3">
      <div className="truncate text-[11px] text-fg-3">{label}</div>
      <div className="mt-1 text-base font-semibold tracking-tight">{value}</div>
    </div>
  );
}

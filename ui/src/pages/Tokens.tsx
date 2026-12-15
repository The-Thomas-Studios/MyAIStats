import { AlertTriangle, Sparkles } from "lucide-react";
import { useCallback, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { PageHeader } from "@/components/layout/AppShell";
import { Card, CardHeader, Grid } from "@/components/ui/card";
import { Segmented } from "@/components/ui/segmented";
import { Button } from "@/components/ui/button";
import { Badge, Skeleton } from "@/components/ui/misc";
import { StatTile } from "@/components/StatTile";
import { ChartCard, DataTable, Legend } from "@/components/charts/ChartCard";
import { stackedColumns } from "@/components/charts/builders";
import { useCall, useDash, useFacets, useSaveSettings, useSettings } from "@/hooks/api";
import { BUCKET_COLORS } from "@/lib/colors";
import { fmtCompact, fmtDay, fmtMoney, fmtPercent, fmtTokens, shortModel } from "@/lib/format";
import { bucketLabel } from "@/lib/series";
import type { Granularity } from "@/bindings/Granularity";
import type { CostMode } from "@/bindings/CostMode";
import type { TokenSeries } from "@/bindings/TokenSeries";
import type { Totals } from "@/bindings/Totals";
import type { WhatIf } from "@/bindings/WhatIf";
import type { UnpricedModel } from "@/bindings/UnpricedModel";
import type { CatalogModel } from "@/bindings/CatalogModel";
import { ModelPicker } from "@/components/ModelPicker";

const BUCKETS = ["input", "output", "reasoning", "cacheRead", "cacheWrite"] as const;

export default function Tokens() {
  const { t } = useTranslation();
  const nav = useNavigate();
  const [g, setG] = useState<Granularity>("day");
  const settings = useSettings().data;
  const save = useSaveSettings();
  const mode = settings?.costMode ?? "api";
  const totals = useDash<Totals>("totals");
  const ts = useDash<TokenSeries>("token_series", { granularity: g });
  const unpriced = useCall<UnpricedModel[]>("unpriced");
  const tot = totals.data;

  const bucketSeries = useMemo(
    () =>
      BUCKETS.map((b) => ({
        key: b,
        label: t(`tokens.buckets.${b}`),
        color: BUCKET_COLORS[b],
        values: ts.data?.tokens.map((x) => x[b]) ?? [],
      })).filter((s) => s.values.some((v) => v > 0)),
    [ts.data, t],
  );
  const labels = useMemo(() => ts.data?.buckets.map((b) => bucketLabel(b, g)) ?? [], [ts.data, g]);
  const tokenOption = useCallback(() => stackedColumns(labels, bucketSeries, fmtTokens, { total: t("common.total") }), [labels, bucketSeries, t]);
  const costOption = useCallback(
    () => stackedColumns(labels, [{ key: "cost", label: t("common.cost"), color: "var(--s7)", values: ts.data?.cost ?? [] }], (n) => fmtMoney(n)),
    [labels, ts.data, t],
  );

  const prompt = tot ? tot.tokens.input + tot.tokens.cacheRead + tot.tokens.cacheWrite : 0;
  const cacheHit = prompt > 0 && tot ? tot.tokens.cacheRead / prompt : 0;

  return (
    <>
      <PageHeader
        title={t("tokens.title")}
        subtitle={t("tokens.subtitle")}
        right={
          <Segmented<CostMode>
            ariaLabel={t("tokens.costMode")}
            value={mode}
            onChange={(m) => settings && save.mutate({ ...settings, costMode: m })}
            options={(["api", "reported", "best"] as CostMode[]).map((m) => ({ value: m, label: t(`tokens.modes.${m}`) }))}
          />
        }
      />
      <Grid className="grid-cols-2 xl:grid-cols-4">
        <StatTile loading={!tot} label={t("tokens.stat.tokens")} value={tot?.tokens.total ?? 0} format={fmtTokens} sub={<span>{t("tokens.stat.events", { n: fmtCompact(tot?.events ?? 0) })}</span>} />
        <StatTile loading={!tot} label={t(`tokens.stat.cost.${mode}`)} value={tot?.cost ?? 0} format={(n) => fmtMoney(n)} sub={<span className="text-fg-3">{t(`tokens.modeHint.${mode}`)}</span>} />
        <StatTile
          loading={!tot}
          label={t("tokens.stat.cacheHit")}
          value={cacheHit}
          format={(n) => fmtPercent(n, 1)}
          sub={<span className="text-fg-3">{t("tokens.stat.cacheHitHint")}</span>}
        />
        <StatTile
          loading={!tot}
          label={t("tokens.stat.perEvent")}
          value={tot && tot.events > 0 ? tot.tokens.total / tot.events : 0}
          format={fmtTokens}
          sub={
            tot && tot.unpricedEvents > 0 ? (
              <Badge tone="warn">
                <AlertTriangle size={11} />
                {t("tokens.unpricedEvents", { n: fmtCompact(tot.unpricedEvents) })}
              </Badge>
            ) : (
              <span className="text-fg-3">{t("tokens.stat.perEventHint")}</span>
            )
          }
        />
      </Grid>

      <Grid className="mt-4 grid-cols-1">
        <ChartCard
          name="tokens"
          title={t("tokens.chart.tokens")}
          subtitle={t("tokens.chart.tokensHint")}
          height={300}
          loading={!ts.data}
          fetching={ts.isFetching}
          option={tokenOption}
          legend={<Legend items={bucketSeries} />}
          right={
            <Segmented<Granularity>
              size="sm"
              value={g}
              onChange={setG}
              options={(["day", "week", "month"] as Granularity[]).map((x) => ({ value: x, label: t(`common.granularity.${x}`) }))}
            />
          }
          table={
            ts.data
              ? {
                  columns: [t("common.date"), ...bucketSeries.map((s) => s.label), t("common.total"), t("common.cost")],
                  rows: ts.data.buckets.map((b, i) => [fmtDay(b), ...bucketSeries.map((s) => s.values[i]), ts.data!.tokens[i].total, ts.data!.cost[i].toFixed(4)]),
                }
              : null
          }
        />
        <ChartCard
          name="cost"
          title={t("tokens.chart.cost")}
          subtitle={t(`tokens.modeHint.${mode}`)}
          height={220}
          loading={!ts.data}
          fetching={ts.isFetching}
          option={costOption}
          table={ts.data ? { columns: [t("common.date"), t("common.cost")], rows: ts.data.buckets.map((b, i) => [fmtDay(b), ts.data!.cost[i].toFixed(4)]) } : null}
        />
      </Grid>

      <Grid className="mt-4 grid-cols-1 xl:grid-cols-5">
        <Card className="xl:col-span-2">
          <CardHeader title={t("tokens.mix.title")} subtitle={t("tokens.mix.subtitle")} />
          <div className="p-5 pt-4">{tot ? <Mix tot={tot} /> : <Skeleton className="h-32" />}</div>
        </Card>
        <WhatIfCard className="xl:col-span-3" />
      </Grid>

      {unpriced.data && unpriced.data.length > 0 && (
        <Grid className="mt-4">
          <Card>
            <CardHeader
              title={t("tokens.unpriced.title")}
              subtitle={t("tokens.unpriced.subtitle")}
              right={
                <Button size="sm" onClick={() => nav("/settings#prices")}>
                  {t("tokens.unpriced.action")}
                </Button>
              }
            />
            <div className="p-5 pt-3">
              <DataTable
                table={{
                  columns: [t("common.model"), t("common.events"), t("common.tokens")],
                  rows: unpriced.data.slice(0, 12).map((u) => [u.model, fmtCompact(u.events), fmtTokens(u.tokens)]),
                }}
              />
            </div>
          </Card>
        </Grid>
      )}
    </>
  );
}

function Mix({ tot }: { tot: Totals }) {
  const { t } = useTranslation();
  const total = Math.max(tot.tokens.total, 1);
  return (
    <div>
      <div className="flex h-3 w-full gap-[2px] overflow-hidden rounded-full">
        {BUCKETS.map((b) =>
          tot.tokens[b] > 0 ? (
            <div key={b} className="h-full first:rounded-l-full last:rounded-r-full" style={{ width: `${(tot.tokens[b] / total) * 100}%`, background: BUCKET_COLORS[b] }} />
          ) : null,
        )}
      </div>
      <div className="mt-4 space-y-2">
        {BUCKETS.map((b) => (
          <div key={b} className="flex items-center gap-2 text-xs">
            <span className="h-2 w-2 rounded-[3px]" style={{ background: BUCKET_COLORS[b] }} />
            <span className="flex-1 text-fg-2">{t(`tokens.buckets.${b}`)}</span>
            <span className="tabular text-fg-3">{fmtPercent(tot.tokens[b] / total, 1)}</span>
            <span className="tabular w-16 text-right font-medium">{fmtTokens(tot.tokens[b])}</span>
          </div>
        ))}
      </div>
    </div>
  );
}

type WhatIfMode = "all" | "swap";

function WhatIfCard({ className }: { className?: string }) {
  const { t } = useTranslation();
  const facets = useFacets().data;
  const catalog = useCall<CatalogModel[]>("what_if_models").data;
  const yours = useMemo(() => facets?.models.map((m) => m.id) ?? [], [facets]);
  const [mode, setMode] = useState<WhatIfMode>("all");
  const [target, setTarget] = useState("claude-sonnet-4-5");
  const [picked, setPicked] = useState<string | null>(null);
  const from = picked ?? yours[0] ?? "";
  const swap = mode === "swap" && !!from;
  const wi = useDash<WhatIf>("what_if", swap ? { target, fromModel: from } : { target });
  const w = wi.data;
  const diff = w ? w.whatIf - w.actual : 0;
  const rows = w ? (swap ? w.rows.filter((r) => r.model === from) : w.rows) : [];
  return (
    <Card className={className}>
      <CardHeader
        title={t("tokens.whatIf.title")}
        subtitle={t(mode === "swap" ? "tokens.whatIf.subtitleSwap" : "tokens.whatIf.subtitle")}
        right={<Sparkles size={14} className="text-accent" />}
      />
      <div className="p-5 pt-4">
        <Segmented<WhatIfMode>
          size="sm"
          value={mode}
          onChange={(m) => {
            setMode(m);
            // Replacing a model with itself shows nothing: start from a different target.
            if (m === "swap" && target === from) setTarget(yours.find((id) => id !== from) ?? target);
          }}
          ariaLabel={t("tokens.whatIf.modeLabel")}
          options={[
            { value: "all", label: t("tokens.whatIf.mode.all") },
            { value: "swap", label: t("tokens.whatIf.mode.swap") },
          ]}
        />
        <div className="mt-3 grid gap-2">
          {mode === "swap" && (
            <label className="grid grid-cols-[5rem_1fr] items-center gap-2 text-xs text-fg-3">
              {t("tokens.whatIf.from")}
              <ModelPicker value={from} onChange={setPicked} yours={yours} catalog={catalog} allowTyped={false} testId="whatif-from" />
            </label>
          )}
          <label className="grid grid-cols-[5rem_1fr] items-center gap-2 text-xs text-fg-3">
            {t(mode === "swap" ? "tokens.whatIf.to" : "tokens.whatIf.as")}
            <ModelPicker value={target} onChange={setTarget} yours={yours} catalog={catalog} testId="whatif-target" />
          </label>
        </div>
        {!w ? (
          <Skeleton className="mt-4 h-24" />
        ) : !w.priced ? (
          <p className="mt-4 text-xs text-warn">{t("tokens.whatIf.unknown", { model: w.target })}</p>
        ) : (
          <>
            <div className="mt-4 grid grid-cols-3 gap-3">
              <Mini label={t("tokens.whatIf.actual")} value={fmtMoney(w.actual)} />
              <Mini label={t("tokens.whatIf.onModel", { model: shortModel(w.target) })} value={fmtMoney(w.whatIf)} />
              <Mini
                label={t("tokens.whatIf.difference")}
                value={`${diff >= 0 ? "+" : "−"}${fmtMoney(Math.abs(diff))}`}
                sub={w.actual > 0 ? fmtPercent(Math.abs(diff) / w.actual) : undefined}
              />
            </div>
            {rows.length > 0 && (
              <div className="mt-4 max-h-48 overflow-auto">
                <DataTable
                  table={{
                    columns: [t("common.model"), t("common.tokens"), t("tokens.whatIf.actual"), shortModel(w.target)],
                    rows: rows.slice(0, 20).map((r) => [shortModel(r.model), fmtTokens(r.tokens.total), fmtMoney(r.actual), fmtMoney(r.whatIf)]),
                  }}
                />
              </div>
            )}
            <p className="mt-3 text-[11px] leading-relaxed text-fg-3">{t("tokens.whatIf.note")}</p>
          </>
        )}
      </div>
    </Card>
  );
}

function Mini({ label, value, sub }: { label: string; value: string; sub?: string }) {
  return (
    <div className="rounded-xl border border-line bg-bg-elev p-3">
      <div className="truncate text-[11px] text-fg-3">{label}</div>
      <div className="mt-1 text-base font-semibold tracking-tight">{value}</div>
      {sub && <div className="text-[11px] text-fg-3">{sub}</div>}
    </div>
  );
}

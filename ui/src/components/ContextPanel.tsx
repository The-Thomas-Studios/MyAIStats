// Context-window use of one session (F10): prompt size per request against the model's window.

import { AlertTriangle, CheckCircle2 } from "lucide-react";
import { useCallback } from "react";
import { useTranslation } from "react-i18next";
import { Card, CardHeader } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/misc";
import { EChart } from "@/components/charts/EChart";
import { chrome, tipHtml, tooltipBase, valueAxis, axisLabel } from "@/components/charts/theme";
import type { Option } from "@/components/charts/echarts";
import { useCall, useSettings } from "@/hooks/api";
import { cssColor } from "@/lib/colors";
import { fmtMoney, fmtPercent, fmtTokens, fmtTs } from "@/lib/format";
import type { ContextReport } from "@/bindings/ContextReport";

export function ContextPanel({ source, sessionId }: { source: string; sessionId: string }) {
  const { t } = useTranslation();
  const q = useCall<ContextReport>("session_context", { source, sessionId });
  const threshold = useSettings().data?.contextWarnPct ?? 60;
  const r = q.data;
  const usePct = r?.window != null;
  const option = useCallback((): Option => {
    const c = chrome();
    const pts = r?.points ?? [];
    return {
      grid: { left: 8, right: 12, top: 14, bottom: 4, containLabel: true },
      tooltip: {
        ...tooltipBase(),
        trigger: "axis",
        formatter: (ps: { dataIndex: number }[]) => {
          const p = pts[ps[0]?.dataIndex ?? 0];
          if (!p) return "";
          return tipHtml(fmtTs(p.ts), [
            { color: c.accent, label: t("context.prompt"), value: fmtTokens(p.prompt) },
            ...(p.pct != null ? [{ color: "transparent", label: t("context.window"), value: fmtPercent(p.pct / 100) }] : []),
            { color: "transparent", label: t("common.cost"), value: fmtMoney(p.cost) },
          ]);
        },
      },
      xAxis: { type: "time", axisLabel: { ...axisLabel(), hideOverlap: true }, axisLine: { lineStyle: { color: c.axis } }, splitLine: { show: false } },
      yAxis: usePct ? { ...valueAxis((n) => fmtPercent(n / 100)), max: 100 } : valueAxis(fmtTokens),
      series: [
        {
          type: "line",
          showSymbol: false,
          lineStyle: { width: 2, color: c.accent },
          areaStyle: { color: c.accent, opacity: 0.12 },
          data: pts.map((p) => [p.ts, usePct ? (p.pct ?? 0) : p.prompt]),
          markLine: usePct
            ? {
                symbol: "none",
                silent: true,
                lineStyle: { color: cssColor("var(--serious)"), type: "dashed", width: 1 },
                label: { color: c.text3, fontSize: 10, position: "insideEndTop", formatter: fmtPercent(threshold / 100) },
                data: [{ yAxis: threshold }],
              }
            : undefined,
        },
      ],
    };
  }, [r, usePct, threshold, t]);

  if (!r) return <Skeleton className="h-28" />;
  if (r.points.length < 2) return null;
  const advice = t(`context.advice.${r.advice}`);
  return (
    <Card initial={false} className="p-1">
      <CardHeader
        title={t("context.title")}
        subtitle={r.window != null ? t("context.windowOf", { n: fmtTokens(r.window) }) : t("context.unknownWindow")}
        className="px-3 pt-2"
      />
      <div className="px-3 pb-1">
        {r.flagged ? (
          <div role="status" className="flex items-start gap-2 rounded-lg border border-serious/40 bg-serious/10 px-3 py-2 text-xs">
            <AlertTriangle size={13} className="mt-0.5 shrink-0 text-serious" aria-hidden />
            <span>
              {r.reason === "cost_growth"
                ? t("context.growth", { g: (r.growth ?? 3).toFixed(1) })
                : t("context.peak", { pct: fmtPercent((r.peakPct ?? 0) / 100) })}{" "}
              {advice}
            </span>
          </div>
        ) : (
          <div className="flex items-center gap-2 text-xs text-fg-3">
            <CheckCircle2 size={13} className="text-good" aria-hidden />
            {r.peakPct != null ? t("context.ok", { pct: fmtPercent(r.peakPct / 100) }) : t("context.okNoWindow")}
          </div>
        )}
      </div>
      <EChart option={option} height={150} />
    </Card>
  );
}


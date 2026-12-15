import { FileDown, FileText, FolderOpen, RefreshCw } from "lucide-react";
import { motion } from "motion/react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Link } from "react-router-dom";
import { PageHeader } from "@/components/layout/AppShell";
import { Card } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/misc";
import { useCall, useSettings } from "@/hooks/api";
import { call, saveFile } from "@/lib/api";
import { cn } from "@/lib/cn";
import { fmtDay, fmtMoney, fmtTokens, weekdayName } from "@/lib/format";
import type { ReportSummary } from "@/bindings/ReportSummary";
import type { WeekReport } from "@/bindings/WeekReport";

interface Rendered {
  markdown: string;
  html: string;
  mdName: string;
  htmlName: string;
}

function Change({ cur, prev }: { cur: number; prev: number }) {
  if (prev <= 0) return null;
  const pct = Math.round(((cur - prev) / prev) * 100);
  return (
    <span className={cn("tabular text-[11px]", pct > 0 ? "text-warn" : pct < 0 ? "text-good" : "text-fg-3")}>
      {pct > 0 ? "+" : pct < 0 ? "−" : ""}
      {Math.abs(pct)}%
    </span>
  );
}

export default function Reports() {
  const { t, i18n } = useTranslation();
  const s = useSettings().data;
  const list = useCall<ReportSummary[]>("reports");
  const [week, setWeek] = useState<string | null>(null);
  const [msg, setMsg] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const reports = list.data ?? [];
  const current = (week && reports.some((r) => r.week === week) ? week : reports[0]?.week) ?? null;
  // Rendered in the UI language, like the files written on schedule.
  const rendered = useCall<Rendered>("report_render", { week: current, lang: i18n.language }, current != null);

  const buildNow = () => {
    setBusy(true);
    call<WeekReport>("report_build", {})
      .then((r) => {
        setWeek(r.week);
        setMsg(null);
        void list.refetch();
        void rendered.refetch();
      })
      .catch((e) => setMsg(String(e)))
      .finally(() => setBusy(false));
  };

  const save = async (kind: "md" | "html") => {
    const r = rendered.data;
    if (!r) return;
    const ok =
      kind === "md"
        ? await saveFile(r.mdName, new Blob([r.markdown], { type: "text/markdown" }))
        : await saveFile(r.htmlName, new Blob([r.html], { type: "text/html" }));
    if (ok) setMsg(t("reports.saved", { name: kind === "md" ? r.mdName : r.htmlName }));
  };

  const writeFolder = () =>
    current &&
    call<{ markdown: string; html: string }>("report_write", { week: current, lang: i18n.language })
      .then((r) => setMsg(t("reports.written", { path: r.html })))
      .catch((e) => setMsg(String(e)));

  return (
    <>
      <PageHeader
        title={t("reports.title")}
        subtitle={t("reports.subtitle")}
        right={
          <Button size="sm" onClick={buildNow} disabled={busy} data-testid="report-build">
            <RefreshCw size={13} />
            {t("reports.buildNow")}
          </Button>
        }
      />
      {s && !s.weeklyReport && (
        <p className="mb-4 rounded-xl border border-line bg-surface/60 px-4 py-3 text-xs text-fg-3">
          {t("reports.off")}{" "}
          <Link to="/settings#reports" className="text-accent hover:underline">
            {t("reports.openSettings")}
          </Link>
        </p>
      )}
      {list.isLoading ? (
        <Skeleton className="h-96 rounded-2xl" />
      ) : reports.length === 0 ? (
        <Card className="grid place-items-center px-6 py-16 text-center" data-testid="reports-empty">
          <FileText size={28} className="text-fg-3" />
          <div className="mt-3 text-sm text-fg">{t("reports.empty")}</div>
          <div className="mt-1 max-w-md text-xs leading-relaxed text-fg-3">
            {t("reports.emptyHint", { day: weekdayName(s?.reportDay ?? 6, i18n.language), hour: String(s?.reportHour ?? 20).padStart(2, "0") })}
          </div>
        </Card>
      ) : (
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-[260px_1fr]">
          <Card className="p-2" data-testid="report-list">
            {reports.map((r, i) => (
              <motion.button
                key={r.week}
                initial={{ opacity: 0, x: -6 }}
                animate={{ opacity: 1, x: 0 }}
                transition={{ delay: Math.min(i, 12) * 0.03 }}
                onClick={() => setWeek(r.week)}
                data-testid="report-item"
                data-week={r.week}
                className={cn(
                  "flex w-full flex-col gap-0.5 rounded-xl px-3 py-2.5 text-left transition-colors",
                  r.week === current ? "bg-surface-3" : "hover:bg-surface-2",
                )}
              >
                <div className="flex items-center justify-between">
                  <span className="text-[13px] font-medium text-fg">{r.week}</span>
                  <Change cur={r.tokens} prev={r.prevTokens} />
                </div>
                <div className="text-[11px] text-fg-3">
                  {fmtDay(r.fromDay)} – {fmtDay(r.toDay)}
                </div>
                <div className="tabular text-[11px] text-fg-2">
                  {fmtTokens(r.tokens)} · {fmtMoney(r.cost)}
                </div>
              </motion.button>
            ))}
          </Card>
          <Card className="overflow-hidden">
            <div className="flex flex-wrap items-center gap-2 border-b border-line px-4 py-2.5">
              <span className="mr-auto text-[13px] font-medium" data-testid="report-week">
                {current}
              </span>
              <Button size="sm" variant="ghost" onClick={() => void save("md")} disabled={!rendered.data} data-testid="report-save-md">
                <FileDown size={13} />
                {t("reports.saveMd")}
              </Button>
              <Button size="sm" variant="ghost" onClick={() => void save("html")} disabled={!rendered.data} data-testid="report-save-html">
                <FileDown size={13} />
                {t("reports.saveHtml")}
              </Button>
              {s?.reportFolder && (
                <Button size="sm" variant="ghost" onClick={writeFolder} data-testid="report-write">
                  <FolderOpen size={13} />
                  {t("reports.writeFolder")}
                </Button>
              )}
            </div>
            {msg && (
              <div className="border-b border-line px-4 py-2 text-xs text-fg-2" data-testid="report-msg">
                {msg}
              </div>
            )}
            {rendered.data ? (
              <iframe
                title={current ?? ""}
                srcDoc={rendered.data.html.replace("<html ", `<html class="${document.documentElement.dataset.theme ?? "dark"}" `)}
                sandbox=""
                className="h-[calc(100vh-220px)] min-h-[520px] w-full bg-bg"
                data-testid="report-frame"
              />
            ) : (
              <Skeleton className="m-4 h-96" />
            )}
          </Card>
        </div>
      )}
    </>
  );
}

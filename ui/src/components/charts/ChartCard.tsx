import { AnimatePresence, motion } from "motion/react";
import { Download, Image as ImageIcon, Table2, BarChart3 } from "lucide-react";
import { useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Card, CardHeader } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import { saveFile } from "@/lib/api";
import { toCsv } from "@/lib/csv";
import { EChart, type EChartHandle } from "./EChart";
import type { Option } from "./echarts";

export interface TableData {
  columns: string[];
  rows: (string | number)[][];
}

/**
 * A chart in a card with the standard actions: PNG, CSV and a table view (every value in the
 * chart is reachable without hovering).
 */
export function ChartCard({
  title,
  subtitle,
  option,
  table,
  height = 260,
  loading,
  fetching,
  right,
  legend,
  name,
  className,
  onClick,
  empty,
  footer,
}: {
  title: string;
  subtitle?: string;
  option: () => Option;
  table: TableData | null;
  height?: number;
  loading?: boolean;
  fetching?: boolean;
  right?: ReactNode;
  legend?: ReactNode;
  name: string;
  className?: string;
  onClick?: (p: unknown) => void;
  empty?: ReactNode;
  /** Rendered under the chart, inside the card. */
  footer?: ReactNode;
}) {
  const { t } = useTranslation();
  const [asTable, setAsTable] = useState(false);
  const ref = useRef<EChartHandle>(null);
  const isEmpty = !loading && (!table || table.rows.length === 0);

  const png = async () => {
    const url = ref.current?.png();
    if (!url) return;
    const blob = await (await fetch(url)).blob();
    await saveFile(`${name}.png`, blob);
  };
  const csv = async () => {
    if (!table) return;
    await saveFile(`${name}.csv`, new Blob([toCsv(table.columns, table.rows)], { type: "text/csv" }));
  };

  return (
    <Card className={className}>
      <CardHeader
        title={title}
        subtitle={subtitle}
        right={
          <>
            {right}
            <div className="ml-1 flex items-center opacity-60 transition-opacity hover:opacity-100">
              <Button variant="ghost" size="iconSm" title={asTable ? t("chart.showChart") : t("chart.showTable")} aria-label={asTable ? t("chart.showChart") : t("chart.showTable")} onClick={() => setAsTable((v) => !v)} disabled={isEmpty}>
                {asTable ? <BarChart3 size={14} /> : <Table2 size={14} />}
              </Button>
              <Button variant="ghost" size="iconSm" title={t("chart.png")} aria-label={t("chart.png")} onClick={png} disabled={isEmpty || asTable}>
                <ImageIcon size={14} />
              </Button>
              <Button variant="ghost" size="iconSm" title={t("chart.csv")} aria-label={t("chart.csv")} onClick={csv} disabled={isEmpty}>
                <Download size={14} />
              </Button>
            </div>
          </>
        }
      />
      {legend && <div className="px-5 pt-2">{legend}</div>}
      <div className={`px-3 pb-3 pt-2 transition-opacity duration-300 ${fetching ? "opacity-60" : ""}`}>
        {loading ? (
          <div style={{ height }} className="shimmer mx-2 rounded-lg" />
        ) : isEmpty ? (
          <div style={{ height }} className="grid place-items-center">
            {empty ?? <span className="text-xs text-fg-3">{t("common.noData")}</span>}
          </div>
        ) : (
          <AnimatePresence mode="wait" initial={false}>
            {asTable && table ? (
              <motion.div key="t" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} style={{ maxHeight: height }} className="overflow-auto px-2">
                <DataTable table={table} />
              </motion.div>
            ) : (
              <motion.div key="c" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }}>
                <EChart ref={ref} option={option} height={height} onClick={onClick} />
              </motion.div>
            )}
          </AnimatePresence>
        )}
      </div>
      {footer}
    </Card>
  );
}

export function DataTable({ table }: { table: TableData }) {
  return (
    <table className="tabular w-full text-xs">
      <thead className="sticky top-0 bg-surface">
        <tr>
          {table.columns.map((c, i) => (
            <th key={c} className={`py-2 font-medium text-fg-3 ${i ? "text-right" : "text-left"}`}>
              {c}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {table.rows.map((r, ri) => (
          <tr key={ri} className="border-t border-line">
            {r.map((v, i) => (
              <td key={i} className={`py-1.5 ${i ? "text-right text-fg" : "text-left text-fg-2"}`}>
                {v}
              </td>
            ))}
          </tr>
        ))}
      </tbody>
    </table>
  );
}

/** Small legend row: swatch (rect for bars/areas, line for lines) + name. */
export function Legend({ items, kind = "rect" }: { items: { key: string; label: string; color: string }[]; kind?: "rect" | "line" }) {
  return (
    <div className="flex flex-wrap items-center gap-x-3.5 gap-y-1">
      {items.map((i) => (
        <span key={i.key} className="inline-flex items-center gap-1.5 text-[11px] text-fg-2">
          <span className={kind === "line" ? "h-0.5 w-3 rounded" : "h-2 w-2 rounded-[3px]"} style={{ background: i.color }} />
          {i.label}
        </span>
      ))}
    </div>
  );
}

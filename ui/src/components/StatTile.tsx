import { ArrowDownRight, ArrowUpRight } from "lucide-react";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Card } from "@/components/ui/card";
import { AnimatedNumber, Skeleton } from "@/components/ui/misc";
import { Sparkline } from "./Sparkline";
import { fmtPercent } from "@/lib/format";
import { cn } from "@/lib/cn";

export function Delta({ now, prev, label }: { now: number; prev: number; label: string }) {
  const { t } = useTranslation();
  if (prev <= 0) return <span className="text-[11px] text-fg-3">{now > 0 ? t("stat.new") : "—"}</span>;
  const d = (now - prev) / prev;
  const up = d >= 0;
  const Icon = up ? ArrowUpRight : ArrowDownRight;
  return (
    <span className="inline-flex items-center gap-1 text-[11px] text-fg-2" title={label}>
      <Icon size={12} className={up ? "text-fg" : "text-fg-3"} />
      <span className="tabular">{fmtPercent(Math.abs(d))}</span>
      <span className="text-fg-3">{label}</span>
    </span>
  );
}

export function StatTile({
  label,
  value,
  format,
  sub,
  delta,
  spark,
  sparkColor,
  loading,
  icon,
  className,
  onClick,
}: {
  label: string;
  value: number;
  format: (n: number) => string;
  sub?: ReactNode;
  delta?: ReactNode;
  spark?: number[];
  sparkColor?: string;
  loading?: boolean;
  icon?: ReactNode;
  className?: string;
  /** Makes the tile a button (opens more detail). */
  onClick?: () => void;
}) {
  return (
    <Card
      className={cn("overflow-hidden p-4", onClick && "cursor-pointer transition-colors hover:border-line-strong", className)}
      onClick={onClick}
      role={onClick ? "button" : undefined}
      tabIndex={onClick ? 0 : undefined}
      onKeyDown={onClick ? (e) => (e.key === "Enter" || e.key === " ") && (e.preventDefault(), onClick()) : undefined}
      whileHover={onClick ? { y: -2 } : undefined}
    >
      <div className="flex items-center gap-1.5 text-xs text-fg-3">
        {icon}
        {label}
      </div>
      {loading ? (
        <Skeleton className="mt-2.5 h-7 w-28" />
      ) : (
        <div className="mt-1.5 text-[26px] font-semibold leading-tight tracking-tight">
          <AnimatedNumber value={value} format={format} />
        </div>
      )}
      <div className="mt-1 flex min-h-[18px] flex-wrap items-center gap-x-3 gap-y-1 text-xs text-fg-2">
        {!loading && sub}
        {!loading && delta}
      </div>
      {spark && !loading && (
        <div className="-mx-4 -mb-4 mt-2">
          <Sparkline values={spark} color={sparkColor} height={36} />
        </div>
      )}
    </Card>
  );
}

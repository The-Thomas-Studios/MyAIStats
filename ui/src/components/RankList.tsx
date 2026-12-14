import { motion } from "motion/react";
import { Dot } from "@/components/ui/misc";

export interface RankItem {
  key: string;
  label: string;
  color: string;
  value: number;
  display: string;
  sub?: string;
}

/** Ranked horizontal bars in HTML: label, bar, value. Bars grow in with a stagger. */
export function RankList({ items, max: maxIn, onSelect }: { items: RankItem[]; max?: number; onSelect?: (key: string) => void }) {
  const max = maxIn ?? Math.max(...items.map((i) => i.value), 1e-9);
  return (
    <div className="space-y-2.5">
      {items.map((i, idx) => (
        <button
          key={i.key}
          onClick={() => onSelect?.(i.key)}
          disabled={!onSelect}
          className="group block w-full text-left disabled:cursor-default"
        >
          <div className="mb-1 flex items-center gap-2 text-xs">
            <Dot color={i.color} />
            <span className="min-w-0 flex-1 truncate text-fg group-enabled:group-hover:underline">{i.label}</span>
            {i.sub && <span className="tabular text-fg-3">{i.sub}</span>}
            <span className="tabular w-16 text-right font-medium text-fg">{i.display}</span>
          </div>
          <div className="h-1.5 overflow-hidden rounded-full bg-surface-3">
            <motion.div
              className="h-full rounded-full"
              style={{ background: i.color }}
              initial={{ width: 0 }}
              animate={{ width: `${(i.value / max) * 100}%` }}
              transition={{ type: "spring", stiffness: 90, damping: 20, delay: idx * 0.04 }}
            />
          </div>
        </button>
      ))}
    </div>
  );
}

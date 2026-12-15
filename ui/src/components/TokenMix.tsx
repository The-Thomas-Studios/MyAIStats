import { useTranslation } from "react-i18next";
import { BUCKET_COLORS } from "@/lib/colors";
import { fmtPercent, fmtTokens } from "@/lib/format";
import type { TokenSums } from "@/bindings/TokenSums";

const BUCKETS = ["input", "output", "reasoning", "cacheRead", "cacheWrite"] as const;

/** Share of each token bucket: a segmented bar and a labelled list. */
export function TokenMix({ tot }: { tot: { tokens: TokenSums } }) {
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

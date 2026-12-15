import { useQuery } from "@tanstack/react-query";
import {
  Award,
  Banknote,
  BookOpen,
  CalendarCheck,
  CalendarHeart,
  CalendarRange,
  Coins,
  Compass,
  Crown,
  Database,
  Flame,
  Gem,
  Layers,
  Moon,
  Mountain,
  PartyPopper,
  Rocket,
  Shapes,
  Sparkles,
  Sunrise,
  Timer,
  Trophy,
  Undo2,
  Zap,
  type LucideIcon,
} from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { call } from "@/lib/api";
import type { Achievement } from "@/bindings/Achievement";

export const ACH_ICON: Record<string, LucideIcon> = {
  first_session: Sparkles,
  sessions_100: Layers,
  sessions_1000: Mountain,
  tokens_1m: Zap,
  tokens_10m: Rocket,
  tokens_100m: Gem,
  tokens_1b: Crown,
  cost_100: Coins,
  cost_1k: Banknote,
  cost_10k: Trophy,
  big_day: PartyPopper,
  subscription_crusher: Award,
  streak_7: Flame,
  streak_30: CalendarCheck,
  streak_100: CalendarRange,
  night_coder: Moon,
  early_bird: Sunrise,
  weekend_warrior: CalendarHeart,
  comeback: Undo2,
  polyglot: Shapes,
  model_collector: BookOpen,
  explorer: Compass,
  marathon: Timer,
  cache_master: Database,
};

export function useAchievements() {
  return useQuery({ queryKey: ["achievements"], queryFn: () => call<Achievement[]>("achievements"), refetchInterval: 60_000 });
}

const SEEN_KEY = "myaistats.achievements.seen";

/** A toast for each achievement unlocked while the app is open (history is never toasted). */
export function AchievementToasts() {
  const { t } = useTranslation();
  const q = useAchievements();
  const [queue, setQueue] = useState<string[]>([]);
  const ready = useRef(false);
  useEffect(() => {
    if (!q.data) return;
    const unlocked = q.data.filter((a) => a.unlockedAt != null).map((a) => a.id);
    const raw = localStorage.getItem(SEEN_KEY);
    const seen = new Set<string>(raw ? (JSON.parse(raw) as string[]) : []);
    // The first time ever, everything already earned counts as seen.
    if (raw !== null || ready.current) {
      const fresh = unlocked.filter((id) => !seen.has(id));
      if (fresh.length) setQueue((qu) => [...qu, ...fresh]);
    }
    ready.current = true;
    localStorage.setItem(SEEN_KEY, JSON.stringify([...new Set([...seen, ...unlocked])]));
  }, [q.data]);
  const current = queue[0];
  useEffect(() => {
    if (!current) return;
    const h = setTimeout(() => setQueue((qu) => qu.slice(1)), 6000);
    return () => clearTimeout(h);
  }, [current]);
  const Icon = current ? (ACH_ICON[current] ?? Trophy) : Trophy;
  return (
    <div className="pointer-events-none fixed bottom-6 right-6 z-50" aria-live="polite">
      <AnimatePresence>
        {current && (
          <motion.button
            key={current}
            initial={{ opacity: 0, y: 24, scale: 0.96 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: 12, scale: 0.98 }}
            transition={{ type: "spring", stiffness: 380, damping: 30 }}
            onClick={() => setQueue((qu) => qu.slice(1))}
            className="pointer-events-auto flex items-center gap-3 rounded-2xl border border-accent/40 bg-surface-2 py-3 pl-3 pr-5 text-left shadow-2xl"
            data-testid="achievement-toast"
          >
            <span className="grid h-10 w-10 place-items-center rounded-xl bg-gradient-to-br from-accent to-[var(--s4)] text-accent-ink">
              <Icon size={18} />
            </span>
            <span>
              <span className="block text-[11px] text-fg-3">{t("achievements.toast")}</span>
              <span className="block text-sm font-semibold text-fg">{t(`achievements.items.${current}.title`)}</span>
            </span>
          </motion.button>
        )}
      </AnimatePresence>
    </div>
  );
}

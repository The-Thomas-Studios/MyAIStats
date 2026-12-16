import { AnimatePresence, motion } from "motion/react";
import { useCallback, useEffect, useLayoutEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { useUiStore } from "@/store/ui";

/** The tour: each step points at an element marked with `data-tour`. */
export const TOUR_STEPS = ["nav-0", "period", "filters", "compare", "search", "nav-limits", "nav-1", "nav-sources", "nav-settings", "rescan"] as const;

type Rect = { top: number; left: number; width: number; height: number };

const PAD = 6;
const CARD_W = 320;

function measure(key: string): Rect | null {
  const el = document.querySelector<HTMLElement>(`[data-tour="${key}"]`);
  if (!el) return null;
  const r = el.getBoundingClientRect();
  if (r.width === 0 && r.height === 0) return null;
  return { top: r.top - PAD, left: r.left - PAD, width: r.width + PAD * 2, height: r.height + PAD * 2 };
}

/** Where the explanation goes: to the right of sidebar items, below everything else. */
function cardPosition(r: Rect | null): { top: number; left: number } {
  const vw = window.innerWidth;
  const vh = window.innerHeight;
  if (!r) return { top: vh / 2 - 90, left: vw / 2 - CARD_W / 2 };
  const right = r.left + r.width + 12;
  if (r.left < 240 && right + CARD_W < vw) {
    return { top: Math.min(Math.max(12, r.top), vh - 220), left: right };
  }
  const below = r.top + r.height + 12;
  const left = Math.min(Math.max(12, r.left), vw - CARD_W - 12);
  return below + 200 < vh ? { top: below, left } : { top: Math.max(12, r.top - 212), left };
}

/** A guided tour over the real interface: a highlight around one element and a short note. */
export function Tour() {
  const { t } = useTranslation();
  const on = useUiStore((s) => s.tour);
  const setTour = useUiStore((s) => s.setTour);
  const navigate = useNavigate();
  const [i, setI] = useState(0);
  const [rect, setRect] = useState<Rect | null>(null);
  const key = TOUR_STEPS[i];

  useEffect(() => {
    if (on) {
      setI(0);
      navigate("/");
    }
  }, [on, navigate]);

  const update = useCallback(() => setRect(measure(key)), [key]);
  useLayoutEffect(() => {
    if (!on) return;
    update();
    // The page may still be animating in.
    const timer = window.setTimeout(update, 350);
    window.addEventListener("resize", update);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("resize", update);
    };
  }, [on, update]);

  useEffect(() => {
    if (!on) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setTour(false);
      else if (e.key === "ArrowRight") setI((n) => Math.min(n + 1, TOUR_STEPS.length - 1));
      else if (e.key === "ArrowLeft") setI((n) => Math.max(n - 1, 0));
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [on, setTour]);

  if (!on) return null;
  const last = i === TOUR_STEPS.length - 1;
  const pos = cardPosition(rect);
  return (
    <div className="fixed inset-0 z-[60]" data-testid="tour">
      {/* Clicks outside the card do nothing, so the tour is not left by accident. */}
      <div className="absolute inset-0" />
      <motion.div
        className="pointer-events-none absolute rounded-xl border-2 border-accent"
        style={{ boxShadow: "0 0 0 9999px rgba(0,0,0,0.72)" }}
        initial={false}
        animate={rect ?? { top: window.innerHeight / 2, left: window.innerWidth / 2, width: 0, height: 0 }}
        transition={{ type: "spring", stiffness: 260, damping: 30 }}
      />
      <AnimatePresence mode="wait">
        <motion.div
          key={key}
          role="dialog"
          aria-label={t(`tour.${key}.title`)}
          initial={{ opacity: 0, y: 6 }}
          animate={{ opacity: 1, y: 0 }}
          exit={{ opacity: 0, y: -4 }}
          transition={{ duration: 0.18 }}
          className="absolute rounded-2xl border border-line-strong bg-surface p-4 shadow-card"
          style={{ top: pos.top, left: pos.left, width: CARD_W }}
        >
          <div className="text-[11px] text-fg-3">{t("tour.step", { n: i + 1, total: TOUR_STEPS.length })}</div>
          <div className="mt-1 text-sm font-semibold text-fg">{t(`tour.${key}.title`)}</div>
          <p className="mt-1.5 text-xs leading-relaxed text-fg-2">{t(`tour.${key}.body`)}</p>
          <div className="mt-3.5 flex items-center gap-2">
            <button type="button" onClick={() => setTour(false)} className="text-xs text-fg-3 hover:text-fg">
              {t("tour.skip")}
            </button>
            <div className="ml-auto flex gap-2">
              {i > 0 && (
                <Button size="sm" onClick={() => setI(i - 1)}>
                  {t("tour.back")}
                </Button>
              )}
              <Button size="sm" variant="primary" onClick={() => (last ? setTour(false) : setI(i + 1))}>
                {last ? t("tour.done") : t("tour.next")}
              </Button>
            </div>
          </div>
        </motion.div>
      </AnimatePresence>
    </div>
  );
}

import { AnimatePresence, MotionConfig, motion } from "motion/react";
import { useEffect, useState, type ReactNode } from "react";
import { useLocation, useOutlet } from "react-router-dom";
import { useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { Sidebar } from "./Sidebar";
import { FilterBar } from "./FilterBar";
import { ALL_NAV } from "./nav";
import { Welcome } from "./Welcome";
import { Tour } from "./Tour";
import { AchievementToasts } from "@/components/Achievements";
import { CompareStrip } from "@/components/Compare";
import { CommandPalette } from "@/components/CommandPalette";
import { useIncognito } from "@/hooks/incognito";
import { onEvent } from "@/lib/api";
import { useUiStore } from "@/store/ui";
import { useFacets, useSettings } from "@/hooks/api";
import { applyLanguage } from "@/i18n";
import { applyTheme } from "@/hooks/theme";
import { setCurrency } from "@/lib/format";
import { seedColors } from "@/lib/colors";
import type { Progress } from "@/bindings/Progress";
import { cn } from "@/lib/cn";

/** Applies settings to the document and wires backend events to the query cache. */
function useBackendSync() {
  const qc = useQueryClient();
  const settings = useSettings().data;
  const facets = useFacets().data;
  const setScan = useUiStore((s) => s.setScan);

  useEffect(() => {
    if (!settings) return;
    applyTheme(settings.theme, settings.accent);
    applyLanguage(settings.language);
    setCurrency(settings.currency, settings.currencyRate);
    document.documentElement.dataset.reduceMotion = String(settings.reduceMotion);
    if (settings.theme === "system") {
      const mq = window.matchMedia("(prefers-color-scheme: light)");
      const f = () => applyTheme("system", settings.accent);
      mq.addEventListener("change", f);
      return () => mq.removeEventListener("change", f);
    }
  }, [settings]);

  useEffect(() => {
    if (!facets) return;
    seedColors("model", facets.models.map((m) => m.id));
    seedColors("project", facets.projects.map((m) => m.id));
    seedColors("machine", facets.machines.map((m) => m.id));
  }, [facets]);

  useEffect(() => {
    const offs = [
      onEvent<Progress>("scan-progress", (p) => setScan(p, true)),
      onEvent("scan-done", () => {
        setScan(null, false);
        void qc.invalidateQueries();
      }),
      onEvent("data-changed", () => void qc.invalidateQueries()),
      onEvent("update-available", () => void qc.invalidateQueries({ queryKey: ["update_status"] })),
      onEvent("limits-changed", () => {
        for (const k of ["limits", "forecast", "tray"]) void qc.invalidateQueries({ queryKey: [k] });
      }),
    ];
    return () => offs.forEach((o) => o());
  }, [qc, setScan]);

  return settings;
}

export function PageHeader({ title, subtitle, right }: { title: string; subtitle?: string; right?: ReactNode }) {
  return (
    <div className="mb-5 flex flex-wrap items-end justify-between gap-3">
      <div>
        <motion.h1
          initial={{ opacity: 0, y: 6 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ duration: 0.35, ease: [0.16, 1, 0.3, 1] }}
          className="text-[22px] font-semibold tracking-tight"
        >
          {title}
        </motion.h1>
        {subtitle && <p className="mt-1 text-[13px] text-fg-3">{subtitle}</p>}
      </div>
      {right && <div className="flex items-center gap-2">{right}</div>}
    </div>
  );
}

/** Ctrl/Cmd+K opens the command palette; Ctrl+Shift+H toggles incognito. */
function useHotkeys() {
  const setPalette = useUiStore((s) => s.setPalette);
  const palette = useUiStore((s) => s.palette);
  const [, toggleIncognito] = useIncognito();
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const mod = e.ctrlKey || e.metaKey;
      if (mod && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPalette(!palette);
      } else if (e.ctrlKey && e.shiftKey && !e.altKey && e.key.toLowerCase() === "h") {
        e.preventDefault();
        toggleIncognito();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [palette, setPalette, toggleIncognito]);
}

export function AppShell() {
  const settings = useBackendSync();
  useHotkeys();
  const loc = useLocation();
  const { t } = useTranslation();
  const item = ALL_NAV.find((n) => (n.path === "/" ? loc.pathname === "/" : loc.pathname.startsWith(n.path)));
  const [scrolled, setScrolled] = useState(false);
  useEffect(() => {
    document.title = item ? `${t(`nav.${item.key}`)} · MyAIStats` : "MyAIStats";
  }, [item, t]);
  return (
    <MotionConfig reducedMotion={settings?.reduceMotion ? "always" : "user"}>
      <div className="flex h-full">
        <Sidebar />
        <main className="aurora relative min-w-0 flex-1 overflow-hidden">
          <div className="relative z-10 h-full overflow-y-auto" id="scroll-root" onScroll={(e) => setScrolled(e.currentTarget.scrollTop > 4)}>
            <div className="mx-auto max-w-[1360px] px-7 pb-16 pt-6">
              {item?.filters && (
                <div
                  data-scrolled={scrolled}
                  className={cn(
                    "sticky top-0 z-20 -mx-7 mb-5 border-b px-7 pb-3 pt-1 transition-[background-color,border-color] duration-200",
                    // Transparent at the top, so the background light is not cut off along its edge;
                    // a backdrop only once content scrolls underneath.
                    scrolled ? "border-line bg-bg/80 backdrop-blur-xl" : "border-transparent bg-transparent",
                  )}
                >
                  <FilterBar />
                </div>
              )}
              {item?.filters && <CompareStrip />}
              <AnimatePresence mode="wait">
                <motion.div
                  key={loc.pathname}
                  initial={{ opacity: 0, y: 8, filter: "blur(4px)" }}
                  animate={{ opacity: 1, y: 0, filter: "blur(0px)" }}
                  exit={{ opacity: 0, y: -4, transition: { duration: 0.12, ease: "easeIn" } }}
                  transition={{ duration: 0.28, ease: [0.16, 1, 0.3, 1] }}
                >
                  <FrozenOutlet />
                </motion.div>
              </AnimatePresence>
            </div>
          </div>
        </main>
      </div>
      <AchievementToasts />
      <CommandPalette />
      {settings && !settings.onboarded && <Welcome settings={settings} />}
      <Tour />
    </MotionConfig>
  );
}

/** The outlet as it was when this route mounted, so a page keeps its own content while it exits. */
function FrozenOutlet() {
  const outlet = useOutlet();
  const [frozen] = useState(outlet);
  return frozen;
}

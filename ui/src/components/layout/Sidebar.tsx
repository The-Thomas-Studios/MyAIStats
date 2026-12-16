import { motion } from "motion/react";
import { UpdateBanner } from "@/components/Update";
import { NavLink, useLocation } from "react-router-dom";
import { EyeOff, RefreshCw, Search } from "lucide-react";
import { useIncognito } from "@/hooks/incognito";
import { useTranslation } from "react-i18next";
import { NAV } from "./nav";
import { cn } from "@/lib/cn";
import { useUiStore } from "@/store/ui";
import { useAppInfo, useAction } from "@/hooks/api";
import { fmtCompact } from "@/lib/format";

export function Logo() {
  return (
    <div className="relative grid h-7 w-7 place-items-center rounded-lg bg-gradient-to-br from-accent via-accent-strong to-[var(--s1)] shadow-[0_0_24px_-4px_var(--accent-strong)]">
      <svg viewBox="0 0 24 24" className="h-4 w-4 text-white" fill="none" stroke="currentColor" strokeWidth="2.4" strokeLinecap="round">
        <path d="M5 17V11M10 17V7M15 17v-4M20 17V9" />
      </svg>
    </div>
  );
}

export function Sidebar() {
  const { t } = useTranslation();
  const loc = useLocation();
  const { scanning, scan } = useUiStore();
  const info = useAppInfo();
  const rescan = useAction("scan", []);
  const busy = scanning || info.data?.scanning;
  const [incognito, toggleIncognito] = useIncognito();
  const setPalette = useUiStore((s) => s.setPalette);
  return (
    <aside className="relative z-10 flex h-full w-[216px] shrink-0 flex-col border-r border-line bg-bg-elev/60 backdrop-blur-xl">
      <div className="flex items-center gap-2.5 px-4 pb-4 pt-5" data-tauri-drag-region>
        <Logo />
        <div className="leading-tight">
          <div className="text-[13px] font-semibold tracking-tight">MyAIStats</div>
          <div className="text-[10.5px] text-fg-3">{t("app.tagline")}</div>
        </div>
      </div>
      <div className="space-y-1.5 px-2.5 pb-3">
        <button
          onClick={() => setPalette(true)}
          data-testid="palette-open"
          data-tour="search"
          className="flex h-8 w-full items-center gap-2 rounded-lg border border-line bg-surface/60 px-2.5 text-[12px] text-fg-3 transition-colors hover:border-line-strong hover:text-fg-2"
        >
          <Search size={13} />
          <span className="flex-1 text-left">{t("palette.search")}</span>
          <kbd className="font-mono text-[10px]">Ctrl K</kbd>
        </button>
        {incognito && (
          <motion.button
            initial={{ opacity: 0, y: -4 }}
            animate={{ opacity: 1, y: 0 }}
            onClick={toggleIncognito}
            title={t("incognito.turnOff")}
            data-testid="incognito-badge"
            className="flex h-8 w-full items-center gap-2 rounded-lg border border-accent/40 bg-accent/10 px-2.5 text-[12px] font-medium text-accent"
          >
            <EyeOff size={13} />
            <span className="flex-1 text-left">{t("incognito.badge")}</span>
            <kbd className="font-mono text-[10px] opacity-70">Ctrl⇧H</kbd>
          </motion.button>
        )}
      </div>
      <nav className="flex-1 space-y-4 overflow-y-auto px-2.5">
        {NAV.map((group, gi) => (
          <div key={gi} className="space-y-0.5" data-tour={`nav-${gi}`}>
            {group.map((item) => {
              const active = item.path === "/" ? loc.pathname === "/" : loc.pathname.startsWith(item.path);
              const Icon = item.icon;
              return (
                <NavLink
                  key={item.path}
                  to={item.path}
                  data-tour={`nav-${item.key}`}
                  className={cn(
                    "group relative flex h-8 items-center gap-2.5 rounded-lg px-2.5 text-[13px] transition-colors",
                    active ? "text-fg" : "text-fg-2 hover:text-fg",
                  )}
                >
                  {active && (
                    <motion.span
                      layoutId="nav-active"
                      className="absolute inset-0 rounded-lg border border-line-strong bg-surface-2"
                      transition={{ type: "spring", stiffness: 500, damping: 40 }}
                    />
                  )}
                  <Icon size={15} strokeWidth={1.8} className={cn("relative transition-transform duration-200 group-hover:scale-110", active && "text-accent")} />
                  <span className="relative">{t(`nav.${item.key}`)}</span>
                </NavLink>
              );
            })}
          </div>
        ))}
      </nav>
      <div className="border-t border-line p-3">
        <UpdateBanner />
        <button
          data-tour="rescan"
          onClick={() => rescan.mutate({})}
          disabled={!!busy}
          className="flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-xs text-fg-2 transition-colors hover:bg-surface-2 hover:text-fg disabled:hover:bg-transparent"
        >
          <RefreshCw size={13} className={busy ? "animate-spin" : ""} />
          <span className="flex-1 truncate">
            {busy
              ? scan && scan.files_total > 0
                ? t("scan.progress", { done: fmtCompact(Number(scan.files_done)), total: fmtCompact(Number(scan.files_total)) })
                : t("scan.running")
              : t("scan.rescan")}
          </span>
        </button>
        {info.data && (
          <div className="mt-1 px-2 text-[10.5px] text-fg-3">
            {t("scan.events", { count: info.data.events, n: fmtCompact(info.data.events) })}
            {info.data.demo && <span className="ml-1.5 rounded bg-accent/15 px-1 py-px text-accent">{t("app.demo")}</span>}
            {info.data.portable && (
              <span className="ml-1.5 rounded bg-warn/15 px-1 py-px text-warn" data-testid="portable-badge">
                {t("portable.badge")}
              </span>
            )}
          </div>
        )}
      </div>
    </aside>
  );
}

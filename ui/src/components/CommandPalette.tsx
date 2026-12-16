import { AnimatePresence, motion } from "motion/react";
import { Dialog as RD } from "radix-ui";
import { useQuery } from "@tanstack/react-query";
import { CornerDownLeft, Search } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import i18n, { LANGUAGES, LANGUAGE_NAMES } from "@/i18n";
import { ALL_NAV } from "@/components/layout/nav";
import { tagLabel, useTags } from "@/components/Tags";
import { useAction, useFacets, useFilters, useSaveSettings, useSettings } from "@/hooks/api";
import { useIncognito } from "@/hooks/incognito";
import { THEMES } from "@/hooks/theme";
import { call, isTauri, pickSavePath, saveFile } from "@/lib/api";
import { cn } from "@/lib/cn";
import { fmtDate, fmtMoney } from "@/lib/format";
import { pushRecent, rank, type PaletteItem, type PaletteKind } from "@/lib/palette";
import { toolName } from "@/lib/tools";
import { useFilterStore } from "@/store/filters";
import { useUiStore } from "@/store/ui";
import type { ExportResult } from "@/bindings/ExportResult";
import type { SessionRow } from "@/bindings/SessionRow";
import type { SessionDetail } from "@/bindings/SessionDetail";
import type { SearchHits } from "@/bindings/SearchHits";

const RECENT_KEY = "myaistats.palette.recent";

function loadRecent(): string[] {
  try {
    const v = JSON.parse(localStorage.getItem(RECENT_KEY) ?? "[]");
    return Array.isArray(v) ? v.filter((x) => typeof x === "string") : [];
  } catch {
    return [];
  }
}

/** Settings sections the palette can jump to: anchor id → label key. */
const SETTINGS: [string, string][] = [
  ["appearance", "settings.appearance"],
  ["appearance", "settings.theme"],
  ["appearance", "settings.language"],
  ["time", "settings.timeMoney"],
  ["notifications", "settings.notifications"],
  ["network", "settings.network"],
  ["statusline", "settings.statusline"],
  ["mcp", "settings.mcp"],
  ["git", "settings.git.title"],
  ["savings", "settings.savings.title"],
  ["reports", "settings.reports.title"],
  ["card", "card.title"],
  ["city", "settings.city.title"],
  ["tags", "tags.title"],
  ["data", "data.title"],
  ["prices", "settings.prices.title"],
  ["about", "settings.about"],
];

/** Ctrl+K / Cmd+K: jump to any screen, session, project, model, tool, tag or setting, or run an action. */
export function CommandPalette() {
  const open = useUiStore((s) => s.palette);
  const setOpen = useUiStore((s) => s.setPalette);
  return (
    <RD.Root open={open} onOpenChange={setOpen}>
      <AnimatePresence>{open && <PaletteBody onClose={() => setOpen(false)} />}</AnimatePresence>
    </RD.Root>
  );
}

function PaletteBody({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation();
  const en = useMemo(() => i18n.getFixedT("en"), []);
  const navigate = useNavigate();
  const facets = useFacets().data;
  const tags = useTags().data;
  const settings = useSettings().data;
  const save = useSaveSettings();
  const [incognito, toggleIncognito] = useIncognito();
  const rescan = useAction("scan", []);
  const filters = useFilters();
  const store = useFilterStore();
  const setOpenSession = useUiStore((s) => s.setOpenSession);
  const setTour = useUiStore((s) => s.setTour);
  const [query, setQuery] = useState("");
  const [debounced, setDebounced] = useState("");
  const [active, setActive] = useState(0);
  const [recent, setRecent] = useState(loadRecent);
  const listRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const h = setTimeout(() => setDebounced(query.trim()), 150);
    return () => clearTimeout(h);
  }, [query]);

  // Sessions come from the backend's full-text search over all time.
  const sessions = useQuery({
    queryKey: ["palette_sessions", debounced],
    queryFn: () =>
      call<{ rows: SessionRow[] }>("sessions", {
        filters: { sources: [], models: [], projects: [], machines: [], tags: [] },
        query: { sort: "start", ascending: false, offset: 0, limit: 8, search: debounced },
      }),
    enabled: debounced.length >= 2,
    staleTime: 10_000,
  });
  // Notes, projects (by name or path) and tags from the backend's global search.
  const found = useQuery({
    queryKey: ["palette_search", debounced],
    queryFn: () => call<SearchHits>("search", { text: debounced }),
    enabled: debounced.length >= 2,
    staleTime: 10_000,
  });

  const items = useMemo<PaletteItem[]>(() => {
    const out: PaletteItem[] = [];
    const go = (path: string) => () => navigate(path);
    for (const n of ALL_NAV) {
      out.push({ id: `screen:${n.path}`, kind: "screen", label: t(`nav.${n.key}`), en: en(`nav.${n.key}`), run: go(n.path) });
    }
    const only = (key: "sources" | "models" | "projects", value: string, path: string) => () => {
      store.clear(key);
      store.toggle(key, value);
      navigate(path);
    };
    for (const p of facets?.projects ?? []) {
      out.push({ id: `project:${p.id}`, kind: "project", label: p.id, run: only("projects", p.id, "/projects") });
    }
    for (const m of facets?.models ?? []) {
      out.push({ id: `model:${m.id}`, kind: "model", label: m.id, run: only("models", m.id, "/tokens") });
    }
    for (const s of facets?.sources ?? []) {
      out.push({ id: `tool:${s.id}`, kind: "tool", label: toolName(s.id), keywords: [s.id], run: only("sources", s.id, "/tools") });
    }
    for (const tag of tags ?? []) {
      const id = tag.tag.id;
      if (id == null) continue;
      out.push({
        id: `tag:${id}`,
        kind: "tag",
        label: tagLabel(t, tag.tag),
        en: tag.tag.builtin ? en(`tags.builtin.${tag.tag.name}`) : undefined,
        keywords: [tag.tag.name],
        hint: t("palette.sessions", { count: tag.sessions }),
        run: () => {
          store.clear("tags");
          store.toggleTag(id);
          navigate("/sessions");
        },
      });
    }
    SETTINGS.forEach(([anchor, key]) => {
      out.push({ id: `setting:${key}`, kind: "setting", label: t(key), en: en(key), run: go(`/settings#${anchor}`) });
    });
    // Actions.
    if (settings) {
      for (const th of THEMES) {
        const name = th === "system" ? "settings.system" : `settings.themes.${th}`;
        out.push({
          id: `action:theme-${th}`,
          kind: "action",
          label: `${t("settings.theme")}: ${t(name)}`,
          en: `Theme: ${en(name)}`,
          hint: settings.theme === th ? t("palette.current") : undefined,
          run: () => save.mutate({ ...settings, theme: th }),
        });
      }
      for (const l of ["system", ...LANGUAGES]) {
        const name = l === "system" ? t("settings.system") : LANGUAGE_NAMES[l as (typeof LANGUAGES)[number]];
        out.push({
          id: `action:lang-${l}`,
          kind: "action",
          label: `${t("settings.language")}: ${name}`,
          en: `Language: ${l === "system" ? "System" : name}`,
          keywords: [l],
          hint: settings.language === l ? t("palette.current") : undefined,
          run: () => save.mutate({ ...settings, language: l }),
        });
      }
    }
    out.push({
      id: "action:incognito",
      kind: "action",
      label: incognito ? t("incognito.turnOff") : t("incognito.turnOn"),
      en: incognito ? en("incognito.turnOff") : en("incognito.turnOn"),
      keywords: ["incognito", "privacy", "hide"],
      hint: "Ctrl+Shift+H",
      run: toggleIncognito,
    });
    out.push({ id: "action:rescan", kind: "action", label: t("scan.rescan"), en: en("scan.rescan"), run: () => rescan.mutate({}) });
    out.push({ id: "action:tour", kind: "action", label: t("tour.start"), en: en("tour.start"), keywords: ["tour", "help", "tutorial"], run: () => setTour(true) });
    out.push({
      id: "action:export",
      kind: "action",
      label: t("palette.export"),
      en: en("palette.export"),
      keywords: ["csv"],
      run: async () => {
        const args = { dataset: "sessions", format: "csv", filters };
        if (isTauri) {
          const path = await pickSavePath("myaistats-sessions.csv");
          if (path) await call<ExportResult>("data_export", { ...args, path });
        } else {
          const r = await call<ExportResult>("data_export", args);
          await saveFile("myaistats-sessions.csv", new Blob([r.content ?? ""], { type: "text/csv" }));
        }
      },
    });
    out.push({
      id: "action:compare-year",
      kind: "action",
      label: t("palette.compareYear"),
      en: en("palette.compareYear"),
      run: () => {
        store.setCompare("year");
        if (!ALL_NAV.find((n) => n.path !== "/" && location.hash.startsWith(`#${n.path}`))?.filters) navigate("/");
      },
    });
    return out;
  }, [t, en, navigate, facets, tags, settings, save, incognito, toggleIncognito, rescan, filters, store, setTour]);

  const sessionItems = useMemo<PaletteItem[]>(
    () =>
      (sessions.data?.rows ?? []).map((r) => ({
        id: `session:${r.source}:${r.sessionId}`,
        kind: "session" as PaletteKind,
        label: `${toolName(r.source)} · ${r.project ?? t("common.unknown")}`,
        hint: `${fmtDate(r.startTs)} · ${fmtMoney(r.cost)}`,
        keywords: [r.project ?? "", r.projectPath ?? "", r.model ?? "", r.sessionId],
        run: () => {
          setOpenSession(r);
          navigate("/sessions");
        },
      })),
    [sessions.data, t, navigate, setOpenSession],
  );

  const foundItems = useMemo<PaletteItem[]>(() => {
    const h = found.data;
    if (!h) return [];
    const projects = h.projects.map<PaletteItem>((p) => ({
      id: `project:${p.project}`,
      kind: "project",
      label: p.project,
      keywords: [p.path ?? ""],
      hint: `${t("palette.sessions", { count: Number(p.sessions) })} · ${fmtMoney(p.cost)}`,
      run: () => {
        store.clear("projects");
        store.toggle("projects", p.project);
        navigate("/projects");
      },
    }));
    const notes = h.notes.map<PaletteItem>((n) => ({
      id: `note:${n.source}:${n.sessionId}`,
      kind: "note",
      label: n.note,
      keywords: [n.project ?? ""],
      hint: [toolName(n.source), n.project ?? t("common.unknown"), n.startTs != null ? fmtDate(n.startTs) : null].filter(Boolean).join(" · "),
      run: async () => {
        const d = await call<SessionDetail | null>("session_detail", { source: n.source, sessionId: n.sessionId });
        if (d) setOpenSession(d.session);
        navigate("/sessions");
      },
    }));
    return [...notes, ...projects];
  }, [found.data, t, store, navigate, setOpenSession]);

  const results = useMemo(() => {
    // A project found by the backend replaces the plain one (it has a hint and its path).
    const replaced = new Set(foundItems.map((f) => f.id));
    const base = items.filter((i) => !replaced.has(i.id));
    const ranked = rank(query, [...base, ...foundItems, ...sessionItems], recent, 40);
    // The backend may match sessions on fields the fuzzy matcher does not see (tags, notes).
    const seen = new Set(ranked.map((r) => r.id));
    return [...ranked, ...[...foundItems, ...sessionItems].filter((s) => !seen.has(s.id))];
  }, [query, items, foundItems, sessionItems, recent]);

  useEffect(() => setActive(0), [query]);
  useEffect(() => {
    listRef.current?.querySelector(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  const choose = (item: PaletteItem | undefined) => {
    if (!item) return;
    const next = pushRecent(recent, item.id);
    setRecent(next);
    localStorage.setItem(RECENT_KEY, JSON.stringify(next));
    onClose();
    // Let the dialog close before navigating, so focus returns to the page.
    setTimeout(() => void item.run(), 0);
  };

  const onKey = (e: React.KeyboardEvent) => {
    if (e.key === "ArrowDown") {
      e.preventDefault();
      setActive((a) => Math.min(results.length - 1, a + 1));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setActive((a) => Math.max(0, a - 1));
    } else if (e.key === "Home" && e.ctrlKey) {
      setActive(0);
    } else if (e.key === "Enter") {
      e.preventDefault();
      choose(results[active]);
    }
  };

  return (
    <RD.Portal forceMount>
      <RD.Overlay asChild forceMount>
        <motion.div className="fixed inset-0 z-50 bg-black/50 backdrop-blur-[2px]" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} />
      </RD.Overlay>
      <RD.Content asChild forceMount onKeyDown={onKey} aria-describedby={undefined}>
        <motion.div
          data-testid="palette"
          className="fixed left-1/2 top-[14vh] z-50 w-[min(620px,92vw)] overflow-hidden rounded-2xl border border-line-strong bg-surface shadow-2xl outline-none"
          initial={{ opacity: 0, scale: 0.97, y: -8 }}
          animate={{ opacity: 1, scale: 1, y: 0 }}
          exit={{ opacity: 0, scale: 0.98, y: -4 }}
          transition={{ type: "spring", stiffness: 420, damping: 34 }}
          style={{ x: "-50%" }}
        >
          <RD.Title className="sr-only">{t("palette.title")}</RD.Title>
          <div className="flex items-center gap-2.5 border-b border-line px-4">
            <Search size={15} className="shrink-0 text-fg-3" />
            <input
              autoFocus
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder={t("palette.placeholder")}
              aria-label={t("palette.title")}
              role="combobox"
              aria-expanded="true"
              aria-controls="palette-list"
              aria-activedescendant={results[active] ? `palette-${active}` : undefined}
              data-testid="palette-input"
              className="h-12 flex-1 bg-transparent text-[14px] text-fg outline-none placeholder:text-fg-3 focus-visible:outline-none"
            />
            <kbd className="rounded border border-line-strong px-1.5 py-0.5 font-mono text-[10px] text-fg-3">Esc</kbd>
          </div>
          <div ref={listRef} id="palette-list" role="listbox" className="max-h-[52vh] overflow-y-auto p-1.5">
            {results.length === 0 && (
              <p className="px-3 py-6 text-center text-[13px] text-fg-3" data-testid="palette-empty">
                {sessions.isFetching || found.isFetching ? t("palette.searching") : t("palette.empty")}
              </p>
            )}
            {!query.trim() && results.length > 0 && recent.length > 0 && (
              <div className="px-2.5 pb-1 pt-1.5 text-[10.5px] font-medium uppercase tracking-wide text-fg-3">{t("palette.recent")}</div>
            )}
            {results.map((item, i) => (
              <div
                key={item.id}
                id={`palette-${i}`}
                role="option"
                aria-selected={i === active}
                data-index={i}
                data-kind={item.kind}
                data-testid="palette-item"
                onMouseMove={() => setActive(i)}
                onClick={() => choose(item)}
                className={cn(
                  "flex cursor-pointer items-center gap-3 rounded-lg px-2.5 py-2 text-[13px]",
                  i === active ? "bg-surface-3 text-fg" : "text-fg-2",
                )}
              >
                <span className="w-16 shrink-0 text-[10.5px] uppercase tracking-wide text-fg-3">{t(`palette.kinds.${item.kind}`)}</span>
                <span className="min-w-0 flex-1 truncate">{item.label}</span>
                {item.hint && <span className="shrink-0 text-[11px] text-fg-3">{item.hint}</span>}
                {i === active && <CornerDownLeft size={12} className="shrink-0 text-fg-3" />}
              </div>
            ))}
          </div>
          <div className="flex items-center gap-3 border-t border-line px-4 py-2 text-[10.5px] text-fg-3">
            <span>↑↓ {t("palette.navigate")}</span>
            <span>↵ {t("palette.open")}</span>
            <span className="ml-auto">Ctrl+K</span>
          </div>
        </motion.div>
      </RD.Content>
    </RD.Portal>
  );
}

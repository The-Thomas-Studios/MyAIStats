import { create } from "zustand";
import { persist } from "zustand/middleware";
import type { Filters } from "@/bindings/Filters";
import type { CompareMode } from "@/bindings/CompareMode";
import { presetRange, type Preset } from "@/lib/days";

type ListKey = "sources" | "models" | "projects" | "machines";

interface FilterState {
  preset: Preset;
  /** Custom range (local day numbers). */
  from?: number;
  to?: number;
  sources: string[];
  models: string[];
  projects: string[];
  machines: string[];
  /** Tag ids (sessions with any of them). */
  tags: number[];
  /** Account ids (sessions of any of them). */
  accounts: number[];
  /** Compare mode on screens with a date range; `off` hides it. */
  compare: CompareMode | "off";
  /** Baseline for the custom compare mode. */
  compareFrom?: number;
  compareTo?: number;
  setPreset: (p: Preset) => void;
  setCustom: (from?: number, to?: number) => void;
  toggle: (key: ListKey, value: string) => void;
  toggleTag: (id: number) => void;
  toggleAccount: (id: number) => void;
  clear: (key?: ListKey | "tags" | "accounts") => void;
  setCompare: (mode: CompareMode | "off", from?: number, to?: number) => void;
}

export const useFilterStore = create<FilterState>()(
  persist(
    (set) => ({
      preset: "30d",
      sources: [],
      models: [],
      projects: [],
      machines: [],
      tags: [],
      accounts: [],
      compare: "off",
      setPreset: (preset) => set({ preset }),
      setCustom: (from, to) => set({ preset: "custom", from, to }),
      toggle: (key, value) =>
        set((s) => ({ [key]: s[key].includes(value) ? s[key].filter((v) => v !== value) : [...s[key], value] })),
      toggleTag: (id) => set((s) => ({ tags: s.tags.includes(id) ? s.tags.filter((v) => v !== id) : [...s.tags, id] })),
      toggleAccount: (id) =>
        set((s) => {
          const cur = s.accounts ?? [];
          return { accounts: cur.includes(id) ? cur.filter((v) => v !== id) : [...cur, id] };
        }),
      clear: (key) =>
        set(key ? { [key]: [] } : { sources: [], models: [], projects: [], machines: [], tags: [], accounts: [] }),
      setCompare: (compare, compareFrom, compareTo) => set({ compare, compareFrom, compareTo }),
    }),
    { name: "myaistats.filters" },
  ),
);

/** Backend filters for `today`. */
export function toFilters(s: FilterState, today: number): Filters {
  const r = s.preset === "custom" ? { from: s.from, to: s.to } : presetRange(s.preset, today);
  return {
    fromDay: r.from,
    toDay: r.to,
    sources: s.sources,
    models: s.models,
    projects: s.projects,
    machines: s.machines,
    tags: s.tags ?? [],
    accounts: s.accounts ?? [],
  };
}

export function activeFilterCount(s: FilterState): number {
  return s.sources.length + s.models.length + s.projects.length + s.machines.length + (s.tags?.length ?? 0) + (s.accounts?.length ?? 0);
}

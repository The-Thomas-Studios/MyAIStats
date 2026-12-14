import { create } from "zustand";
import { persist } from "zustand/middleware";
import type { Filters } from "@/bindings/Filters";
import { presetRange, type Preset } from "@/lib/days";

interface FilterState {
  preset: Preset;
  /** Custom range (local day numbers). */
  from?: number;
  to?: number;
  sources: string[];
  models: string[];
  projects: string[];
  machines: string[];
  setPreset: (p: Preset) => void;
  setCustom: (from?: number, to?: number) => void;
  toggle: (key: "sources" | "models" | "projects" | "machines", value: string) => void;
  clear: (key?: "sources" | "models" | "projects" | "machines") => void;
}

export const useFilterStore = create<FilterState>()(
  persist(
    (set) => ({
      preset: "30d",
      sources: [],
      models: [],
      projects: [],
      machines: [],
      setPreset: (preset) => set({ preset }),
      setCustom: (from, to) => set({ preset: "custom", from, to }),
      toggle: (key, value) =>
        set((s) => ({ [key]: s[key].includes(value) ? s[key].filter((v) => v !== value) : [...s[key], value] })),
      clear: (key) =>
        set(key ? { [key]: [] } : { sources: [], models: [], projects: [], machines: [] }),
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
  };
}

export function activeFilterCount(s: FilterState): number {
  return s.sources.length + s.models.length + s.projects.length + s.machines.length;
}

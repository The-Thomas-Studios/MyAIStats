import { keepPreviousData, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useMemo } from "react";
import { call } from "@/lib/api";
import { useFilterStore, toFilters } from "@/store/filters";
import type { AppInfo } from "@/bindings/AppInfo";
import type { AppSettings } from "@/bindings/AppSettings";
import type { Facets } from "@/bindings/Facets";
import type { Filters } from "@/bindings/Filters";

export function useAppInfo() {
  return useQuery({ queryKey: ["app_info"], queryFn: () => call<AppInfo>("app_info"), refetchInterval: 60_000 });
}

export function useSettings() {
  return useQuery({ queryKey: ["settings"], queryFn: () => call<AppSettings>("settings_get"), staleTime: Infinity });
}

export function useSaveSettings() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (settings: AppSettings) => call<AppSettings>("settings_set", { settings }),
    // Optimistic, so two quick changes in a row build on each other instead of the older state.
    onMutate: (settings) => qc.setQueryData(["settings"], settings),
    onSuccess: (s, prev) => {
      qc.setQueryData(["settings"], s);
      // Time zone, week start or cost mode change every dashboard number.
      void qc.invalidateQueries({ predicate: (q) => q.queryKey[0] !== "settings" });
      void prev;
    },
  });
}

export function useFacets() {
  return useQuery({ queryKey: ["facets"], queryFn: () => call<Facets>("facets"), staleTime: 30_000 });
}

/** Current filters, resolved against the backend's "today". */
export function useFilters(): Filters | null {
  const s = useFilterStore();
  const info = useAppInfo();
  const today = info.data?.today;
  return useMemo(
    () => (today === undefined ? null : toFilters(s, today)),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [today, s.preset, s.from, s.to, s.sources, s.models, s.projects, s.machines, s.tags, s.accounts],
  );
}

/** A dashboard query scoped by the global filters (plus extra args). */
export function useDash<T>(cmd: string, extra: Record<string, unknown> = {}, opts: { ignoreDates?: boolean; ignoreProjects?: boolean } = {}) {
  const filters = useFilters();
  let f = filters && opts.ignoreDates ? { ...filters, fromDay: undefined, toDay: undefined } : filters;
  if (f && opts.ignoreProjects) f = { ...f, projects: [] };
  return useQuery({
    queryKey: [cmd, f, extra],
    queryFn: () => call<T>(cmd, { filters: f, ...extra }),
    enabled: f !== null,
    placeholderData: keepPreviousData,
  });
}

export function useCall<T>(cmd: string, args: Record<string, unknown> = {}, enabled = true) {
  return useQuery({ queryKey: [cmd, args], queryFn: () => call<T>(cmd, args), enabled });
}

export function useAction<A extends Record<string, unknown>, R = unknown>(cmd: string, invalidate: string[] | "all" = "all") {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (args: A) => call<R>(cmd, args),
    onSuccess: () => {
      if (invalidate === "all") void qc.invalidateQueries();
      else for (const k of invalidate) void qc.invalidateQueries({ queryKey: [k] });
    },
  });
}

import { useCallback } from "react";
import { useSaveSettings, useSettings } from "@/hooks/api";
import { useFilterStore } from "@/store/filters";

/** Incognito (F18) state and toggle. Turning it on or off clears project and machine filters, whose
 *  values would otherwise show (or no longer match) real names. */
export function useIncognito(): [boolean, () => void] {
  const s = useSettings().data;
  const save = useSaveSettings();
  const clear = useFilterStore((f) => f.clear);
  const on = !!s?.incognito;
  const toggle = useCallback(() => {
    if (!s) return;
    clear("projects");
    clear("machines");
    save.mutate({ ...s, incognito: !s.incognito });
  }, [s, save, clear]);
  return [on, toggle];
}

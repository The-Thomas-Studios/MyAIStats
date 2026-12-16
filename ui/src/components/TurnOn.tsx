import { Power } from "lucide-react";
import { Link } from "react-router-dom";
import { useTranslation } from "react-i18next";
import { useCall } from "@/hooks/api";
import { cn } from "@/lib/cn";
import type { SourceInfo } from "@/bindings/SourceInfo";

/**
 * "Turn on … in Settings to continue": shown where a feature the user chose not to collect would
 * have shown something. `where` is Settings (with an anchor) or the Sources page.
 */
export function TurnOn({ what, where, anchor, className }: { what: string; where: "settings" | "sources"; anchor?: string; className?: string }) {
  const { t } = useTranslation();
  const to = where === "sources" ? "/sources" : `/settings${anchor ? `#${anchor}` : ""}`;
  return (
    <div className={cn("flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-fg-2", className)} data-testid="turn-on">
      <Power size={13} className="shrink-0 text-fg-3" />
      <span>{t(`turnOn.${where}`, { what })}</span>
      <Link to={to} className="font-medium text-accent hover:underline">
        {t(`turnOn.open.${where}`)}
      </Link>
    </div>
  );
}

/** Tools turned off in Sources (import-only and custom ones are never "off"). */
export function useDisabledTools(): { all: boolean; names: string[]; ids: Set<string> } | null {
  const sources = useCall<SourceInfo[]>("sources").data;
  if (!sources) return null;
  const scanned = sources.filter((s) => !s.importOnly && !s.id.startsWith("custom:"));
  const off = scanned.filter((s) => !s.enabled);
  return { all: scanned.length > 0 && off.length === scanned.length, names: off.map((s) => s.name), ids: new Set(off.map((s) => s.id)) };
}

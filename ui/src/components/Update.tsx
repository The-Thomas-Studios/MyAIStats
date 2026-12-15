import { ArrowUpCircle, RefreshCw } from "lucide-react";
import { motion } from "motion/react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { useAction, useCall } from "@/hooks/api";
import { call, isTauri } from "@/lib/api";
import { fmtRelative } from "@/lib/format";
import type { UpdateStatus } from "@/bindings/UpdateStatus";

export const useUpdateStatus = () => useCall<UpdateStatus>("update_status");

/** Open the release page: the system browser in the app, a new tab in a plain browser. */
async function openRelease(url: string | null) {
  if (isTauri) await call("update_open");
  else window.open(url ?? "https://github.com/the-thomas-studios/myaistats/releases/latest", "_blank", "noopener");
}

/** Sidebar notice when the (opt-in) update check found a newer release. */
export function UpdateBanner() {
  const { t } = useTranslation();
  const u = useUpdateStatus().data;
  if (!u?.enabled || !u.newer || !u.latest) return null;
  return (
    <motion.button
      type="button"
      initial={{ opacity: 0, y: 4 }}
      animate={{ opacity: 1, y: 0 }}
      onClick={() => void openRelease(u.url)}
      data-testid="update-banner"
      className="mb-2 flex w-full items-center gap-2 rounded-lg border border-accent/30 bg-accent/10 px-2.5 py-2 text-left text-xs text-fg transition-colors hover:bg-accent/15"
    >
      <ArrowUpCircle size={14} className="shrink-0 text-accent" />
      <span className="min-w-0 flex-1">
        <span className="block truncate font-medium">{t("update.available", { version: u.latest })}</span>
        <span className="block truncate text-[10.5px] text-fg-3">{t("update.download")}</span>
      </span>
    </motion.button>
  );
}

/** Settings → About: what the last check found, with "Check now" and a download link. */
export function UpdateSettingsRow() {
  const { t } = useTranslation();
  const q = useUpdateStatus();
  const check = useAction<Record<string, never>, UpdateStatus>("update_check_now", ["update_status"]);
  const u = q.data;
  if (!u) return null;
  let text: string;
  if (!u.enabled) text = t("update.off");
  else if (u.error) text = t("update.failed");
  else if (u.newer && u.latest) text = t("update.available", { version: u.latest });
  else if (u.latest) text = t("update.upToDate");
  else text = t("update.never");
  return (
    <div className="flex flex-wrap items-center justify-end gap-2" data-testid="update-row">
      <span className={u.newer && u.enabled ? "text-xs font-medium text-accent" : "text-xs text-fg-2"}>
        {text}
        {u.enabled && u.checkedAt != null && <span className="ml-1.5 text-fg-3">· {t("update.checked", { when: fmtRelative(u.checkedAt) })}</span>}
      </span>
      {u.enabled && u.newer && (
        <Button size="sm" variant="primary" onClick={() => void openRelease(u.url)}>
          <ArrowUpCircle size={13} />
          {t("update.get")}
        </Button>
      )}
      <Button size="sm" disabled={!u.enabled || check.isPending} onClick={() => check.mutate({})} data-testid="update-check">
        <RefreshCw size={13} className={check.isPending ? "animate-spin" : undefined} />
        {t("update.checkNow")}
      </Button>
    </div>
  );
}

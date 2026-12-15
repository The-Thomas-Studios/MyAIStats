// Status-line helper: install / uninstall with a diff preview (main prompt phase 8, F10 warning).

import { Download, Undo2 } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Badge, Field, Skeleton } from "@/components/ui/misc";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/overlay";
import { useAction, useAppInfo, useCall } from "@/hooks/api";
import { PortableNote } from "@/components/PortableNote";
import { call } from "@/lib/api";
import { fmtRelative } from "@/lib/format";
import { cn } from "@/lib/cn";
import type { HelperStatus } from "@/bindings/HelperStatus";
import type { InstallPlan } from "@/bindings/InstallPlan";
import type { UninstallOutcome } from "@/bindings/UninstallOutcome";

type StatusResp = { available: boolean; helpers: HelperStatus[] };

/** Install / uninstall buttons per settings file; `only` limits them to one tool. */
export function StatuslineHelpers({ only }: { only?: string } = {}) {
  const { t } = useTranslation();
  const q = useCall<StatusResp>("statusline_status");
  const now = useAppInfo().data?.now ?? Date.now();
  const [plan, setPlan] = useState<InstallPlan | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const install = useAction<{ plan: InstallPlan }>("statusline_install", ["statusline_status"]);
  const uninstall = useAction<{ tool: string; path: string }, UninstallOutcome>("statusline_uninstall", ["statusline_status"]);

  if (!q.data) return <Skeleton className="my-3 h-16" />;
  if (!q.data.available) return <p className="py-3 text-xs text-fg-3">{t("statusline.unavailable")}</p>;

  const preview = async (h: HelperStatus) => {
    setError(null);
    setDone(null);
    try {
      setPlan(await call<InstallPlan>("statusline_plan", { tool: h.tool, path: h.path }));
    } catch (e) {
      setError(String(e));
    }
  };

  return (
    <>
      <PortableNote />
      {q.data.helpers.filter((h) => !only || h.tool === only).map((h) => (
        <Field
          key={`${h.tool}:${h.path}`}
          label={t(`statusline.tools.${h.tool}`)}
          hint={[
            h.path,
            h.installed && h.previousCommand ? t("statusline.chained", { cmd: h.previousCommand }) : null,
            h.installed && h.lastSnapshot ? t("statusline.lastSnapshot", { when: fmtRelative(h.lastSnapshot, now) }) : null,
          ]
            .filter(Boolean)
            .join(" · ")}
        >
          <div className="flex items-center gap-2">
            {h.installed && <Badge tone="good">{t("statusline.installed")}</Badge>}
            {h.installed ? (
              <Button
                size="sm"
                variant="ghost"
                onClick={() =>
                  uninstall.mutate(
                    { tool: h.tool, path: h.path },
                    { onSuccess: (o) => setDone(t(`statusline.outcome.${o}`)), onError: (e) => setError(String(e)) },
                  )
                }
              >
                <Undo2 size={13} />
                {t("statusline.uninstall")}
              </Button>
            ) : (
              <Button size="sm" onClick={() => void preview(h)}>
                <Download size={13} />
                {t("statusline.install")}
              </Button>
            )}
          </div>
        </Field>
      ))}
      {(error || done) && <p className={cn("py-2 text-xs", error ? "text-bad" : "text-good")}>{error ?? done}</p>}
      {plan && (
        <Dialog
          open
          onOpenChange={(o) => !o && setPlan(null)}
          title={t("statusline.previewTitle")}
          description={t("statusline.previewIntro", { path: plan.path })}
          footer={
            <>
              <Button variant="ghost" onClick={() => setPlan(null)}>
                {t("common.cancel")}
              </Button>
              <Button
                variant="primary"
                disabled={plan.alreadyInstalled || install.isPending}
                onClick={() =>
                  install.mutate(
                    { plan },
                    {
                      onSuccess: () => {
                        setPlan(null);
                        setDone(t("statusline.done"));
                      },
                      onError: (e) => setError(String(e)),
                    },
                  )
                }
              >
                {t("statusline.confirm")}
              </Button>
            </>
          }
        >
          {plan.previousCommand && <p className="mb-2 text-xs text-fg-2">{t("statusline.willChain", { cmd: plan.previousCommand })}</p>}
          <pre className="max-h-72 overflow-auto rounded-lg border border-line bg-bg p-3 font-mono text-[11px] leading-relaxed">
            {plan.diff.map((l, i) => (
              <div key={i} className={cn(l.startsWith("+ ") && "bg-good/10 text-good", l.startsWith("- ") && "bg-bad/10 text-bad", l.startsWith("  ") && "text-fg-3")}>
                {l}
              </div>
            ))}
          </pre>
          <p className="mt-2 text-[11px] text-fg-3">{t("statusline.backupNote")}</p>
        </Dialog>
      )}
    </>
  );
}

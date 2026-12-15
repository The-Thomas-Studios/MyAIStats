// "Add to Claude Code" (F7): the `claude mcp add` command to copy, and an optional Install
// button with the same preview / backup / uninstall-restores flow as the status-line helper.

import { Check, Copy, Download, Undo2 } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Badge, Field, Skeleton } from "@/components/ui/misc";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/overlay";
import { useAction, useCall } from "@/hooks/api";
import { PortableNote } from "@/components/PortableNote";
import { call } from "@/lib/api";
import { cn } from "@/lib/cn";
import type { McpInstallPlan } from "@/bindings/McpInstallPlan";
import type { McpStatus } from "@/bindings/McpStatus";
import type { UninstallOutcome } from "@/bindings/UninstallOutcome";

type StatusResp = { available: boolean; command: string; targets: McpStatus[] };

export function McpSettings() {
  const { t } = useTranslation();
  const q = useCall<StatusResp>("mcp_status");
  const [plan, setPlan] = useState<McpInstallPlan | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const install = useAction<{ mcpPlan: McpInstallPlan }>("mcp_install", ["mcp_status"]);
  const uninstall = useAction<{ path: string }, UninstallOutcome>("mcp_uninstall", ["mcp_status"]);

  if (!q.data) return <Skeleton className="my-3 h-16" />;
  const { available, command, targets } = q.data;

  const copy = () =>
    void navigator.clipboard?.writeText(command).then(() => {
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    });

  const preview = async (m: McpStatus) => {
    setError(null);
    setDone(null);
    try {
      setPlan(await call<McpInstallPlan>("mcp_plan", { path: m.path }));
    } catch (e) {
      setError(String(e));
    }
  };

  return (
    <>
      <PortableNote />
      <div className="py-2">
        <div className="mb-1 text-xs text-fg-2">{t("mcp.command")}</div>
        <div className="flex items-start gap-2">
          <code data-testid="mcp-command" className="min-w-0 flex-1 break-all rounded-lg border border-line bg-bg px-3 py-2 font-mono text-[11px] leading-relaxed text-fg">
            {command}
          </code>
          <Button size="iconSm" variant="ghost" onClick={copy} aria-label={t("mcp.copy")} data-testid="mcp-copy">
            {copied ? <Check size={13} className="text-good" /> : <Copy size={13} />}
          </Button>
        </div>
        <p className="mt-1 text-[11px] leading-relaxed text-fg-3">{available ? t("mcp.commandHint") : t("mcp.unavailable")}</p>
      </div>
      {available &&
        targets.map((m) => (
          <Field key={m.path} label={t("mcp.target")} hint={m.installed && !m.hasBackup ? `${m.path} · ${t("mcp.addedElsewhere")}` : m.path}>
            <div className="flex items-center gap-2" data-testid="mcp-target">
              {m.installed && <Badge tone="good">{t("mcp.installed")}</Badge>}
              {m.installed && m.hasBackup ? (
                <Button
                  size="sm"
                  variant="ghost"
                  data-testid="mcp-uninstall"
                  onClick={() =>
                    uninstall.mutate(
                      { path: m.path },
                      { onSuccess: (o) => setDone(t(`mcp.outcome.${o}`)), onError: (e) => setError(String(e)) },
                    )
                  }
                >
                  <Undo2 size={13} />
                  {t("mcp.uninstall")}
                </Button>
              ) : !m.installed ? (
                <Button size="sm" data-testid="mcp-install" onClick={() => void preview(m)}>
                  <Download size={13} />
                  {t("mcp.install")}
                </Button>
              ) : null}
            </div>
          </Field>
        ))}
      {(error || done) && (
        <p data-testid="mcp-msg" className={cn("py-2 text-xs", error ? "text-bad" : "text-good")}>
          {error ?? done}
        </p>
      )}
      {plan && (
        <Dialog
          open
          onOpenChange={(o) => !o && setPlan(null)}
          title={t("mcp.previewTitle")}
          description={t("mcp.previewIntro", { path: plan.path })}
          footer={
            <>
              <Button variant="ghost" onClick={() => setPlan(null)}>
                {t("common.cancel")}
              </Button>
              <Button
                variant="primary"
                data-testid="mcp-confirm"
                disabled={plan.alreadyInstalled || install.isPending}
                onClick={() =>
                  install.mutate(
                    { mcpPlan: plan },
                    {
                      onSuccess: () => {
                        setPlan(null);
                        setDone(t("mcp.done"));
                      },
                      onError: (e) => setError(String(e)),
                    },
                  )
                }
              >
                {t("mcp.confirm")}
              </Button>
            </>
          }
        >
          {plan.replacesOther && <p className="mb-2 text-xs text-warn">{t("mcp.replacesOther")}</p>}
          <pre data-testid="mcp-diff" className="max-h-72 overflow-auto rounded-lg border border-line bg-bg p-3 font-mono text-[11px] leading-relaxed">
            {plan.diff.map((l, i) => (
              <div key={i} className={cn(l.startsWith("+ ") && "bg-good/10 text-good", l.startsWith("- ") && "bg-bad/10 text-bad", l.startsWith("  ") && "text-fg-3")}>
                {l}
              </div>
            ))}
          </pre>
          <p className="mt-2 text-[11px] leading-relaxed text-fg-3">{t("mcp.backupNote")}</p>
        </Dialog>
      )}
    </>
  );
}

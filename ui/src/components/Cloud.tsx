import { Cloud as CloudIcon } from "lucide-react";
import { TurnOn } from "@/components/TurnOn";
import { useTranslation } from "react-i18next";
import { Card, CardHeader } from "@/components/ui/card";
import { Dot } from "@/components/ui/misc";
import { useCall } from "@/hooks/api";
import { fmtInt, fmtMoney, fmtRelative } from "@/lib/format";
import { toolColor } from "@/lib/tools";

interface RequestStatus {
  enabled: boolean;
  okAt: number | null;
  error: string | null;
  errorKind: string | null;
}

export interface CloudStatus {
  /** `listed`: cloud sessions in Anthropic's last answer, with or without usage. */
  claude: RequestStatus & { sessions: number; cost: number; listed: number | null };
  codex: RequestStatus & { total: number; last7: number; last30: number; failed: number };
}

export const useCloudStatus = () => useCall<CloudStatus>("cloud_status");

/** "checked 5 min ago", the reason of the last error, or nothing yet. */
function StatusLine({ s, tool }: { s: RequestStatus; tool: string }) {
  const { t } = useTranslation();
  if (!s.enabled) {
    return <TurnOn where="settings" anchor="network" what={t(tool === "claude" ? "settings.optin.claudeCloudSessions.label" : "settings.optin.codexCloudTasks.label")} />;
  }
  if (s.errorKind) {
    const known = ["signed_out", "expired", "forbidden", "rate_limited"].includes(s.errorKind) ? s.errorKind : "other";
    // The Claude app can renew a Claude login too, not only a terminal.
    const kind = tool === "claude" && ["expired", "forbidden"].includes(known) ? `${known}Claude` : known;
    return (
      <p className="text-xs text-warn" data-testid={`cloud-error-${tool}`}>
        {t(`cloud.error.${kind}`, { tool: t(`cloud.tool.${tool}`), fix: t(`cloud.fix.${tool}`), error: s.error ?? s.errorKind })}
      </p>
    );
  }
  return <p className="text-xs text-fg-3">{s.okAt != null ? t("cloud.checked", { when: fmtRelative(s.okAt) }) : t("cloud.waiting")}</p>;
}

function Num({ value, label }: { value: string; label: string }) {
  return (
    <div className="min-w-0">
      <div className="text-lg font-semibold tabular-nums text-fg">{value}</div>
      <div className="truncate text-[11px] text-fg-3">{label}</div>
    </div>
  );
}

/** Tools page: Claude Code cloud sessions (counted in every total) and Codex cloud tasks. */
export function CloudCard() {
  const { t } = useTranslation();
  const c = useCloudStatus().data;
  if (!c) return null;
  return (
    <Card data-testid="cloud-card">
      <CardHeader title={t("cloud.title")} subtitle={t("cloud.subtitle")} right={<CloudIcon size={15} className="text-fg-3" />} />
      <div className="grid grid-cols-1 gap-4 p-5 pt-4 md:grid-cols-2">
        <div className="space-y-2.5 rounded-xl border border-line p-4" data-testid="cloud-claude">
          <div className="flex items-center gap-2 text-sm font-medium text-fg">
            <Dot color={toolColor("claude_code")} />
            {t("cloud.claude.title")}
          </div>
          {c.claude.enabled || c.claude.sessions > 0 ? (
            <div className="grid grid-cols-2 gap-3">
              <Num value={fmtInt(c.claude.sessions)} label={t("cloud.claude.sessions")} />
              <Num value={fmtMoney(c.claude.cost)} label={t("cloud.claude.cost")} />
            </div>
          ) : null}
          <p className="text-[11px] leading-relaxed text-fg-3">{t("cloud.claude.hint")}</p>
          {!c.claude.errorKind && c.claude.enabled && c.claude.sessions === 0 && c.claude.listed != null && (
            <p className="text-xs text-fg-2" data-testid="cloud-claude-none">
              {c.claude.listed === 0 ? t("cloud.none") : t("cloud.noUsage", { count: c.claude.listed })}
            </p>
          )}
          <StatusLine s={c.claude} tool="claude" />
        </div>
        <div className="space-y-2.5 rounded-xl border border-line p-4" data-testid="cloud-codex">
          <div className="flex items-center gap-2 text-sm font-medium text-fg">
            <Dot color={toolColor("codex")} />
            {t("cloud.codex.title")}
          </div>
          {c.codex.enabled || c.codex.total > 0 ? (
            <div className="grid grid-cols-3 gap-3">
              <Num value={fmtInt(c.codex.last7)} label={t("cloud.codex.last7")} />
              <Num value={fmtInt(c.codex.last30)} label={t("cloud.codex.last30")} />
              <Num value={fmtInt(c.codex.total)} label={t("cloud.codex.total")} />
            </div>
          ) : null}
          <p className="text-[11px] leading-relaxed text-fg-3">
            {c.codex.failed > 0 ? t("cloud.codex.failed", { count: c.codex.failed }) + " " : ""}
            {t("cloud.codex.hint")}
          </p>
          <StatusLine s={c.codex} tool="codex" />
        </div>
      </div>
    </Card>
  );
}

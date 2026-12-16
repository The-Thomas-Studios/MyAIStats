import { motion } from "motion/react";
import { Check, ChevronDown, UserRound } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import type { TFunction } from "i18next";
import { Popover } from "@/components/ui/overlay";
import { Button } from "@/components/ui/button";
import { Card, CardHeader } from "@/components/ui/card";
import { Dot, Input, Skeleton } from "@/components/ui/misc";
import { useAction, useCall } from "@/hooks/api";
import { useFilterStore } from "@/store/filters";
import { fmtCompact, fmtDate, fmtMoney } from "@/lib/format";
import { seriesColor } from "@/lib/colors";
import { toolName } from "@/lib/tools";
import { cn } from "@/lib/cn";
import type { Account } from "@/bindings/Account";

export function useAccounts() {
  return useCall<Account[]>("accounts");
}

/** Name, email or organisation; else "Claude Code account 2". */
export function accountLabel(t: TFunction, a: Account, all: Account[] = []): string {
  if (a.label) return a.label;
  const same = all.filter((x) => x.source === a.source);
  const n = same.findIndex((x) => x.id === a.id) + 1;
  return t("accounts.unnamed", { tool: toolName(a.source), n: Math.max(n, 1) });
}

/** The account filter in the top bar, shown once there are two accounts. */
export function AccountFilter() {
  const { t } = useTranslation();
  const list = useAccounts().data ?? [];
  const selected = useFilterStore((s) => s.accounts ?? []);
  const toggle = useFilterStore((s) => s.toggleAccount);
  const clear = useFilterStore((s) => s.clear);
  if (list.length < 2) return null;
  return (
    <Popover
      className="w-72"
      trigger={
        <button
          data-testid="account-filter"
          className={cn(
            "inline-flex h-8 items-center gap-1.5 rounded-lg border px-2.5 text-xs transition-colors",
            selected.length ? "border-accent/40 bg-accent/10 text-fg" : "border-line bg-bg-elev text-fg-2 hover:text-fg",
          )}
        >
          <UserRound size={12} />
          {t("accounts.filter")}
          {selected.length > 0 && (
            <motion.span initial={{ scale: 0.5 }} animate={{ scale: 1 }} className="rounded-full bg-accent px-1.5 text-[10px] font-semibold text-accent-ink">
              {selected.length}
            </motion.span>
          )}
          <ChevronDown size={13} className="text-fg-3" />
        </button>
      }
    >
      <div className="max-h-80 overflow-y-auto py-1">
        {list.map((a) => {
          const on = selected.includes(a.id);
          return (
            <button
              key={a.id}
              onClick={() => toggle(a.id)}
              data-testid="account-option"
              className="flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-left text-xs hover:bg-surface-3"
            >
              <span className={cn("grid h-4 w-4 place-items-center rounded border", on ? "border-accent bg-accent text-accent-ink" : "border-line-strong")}>
                {on && <Check size={11} strokeWidth={3} />}
              </span>
              <Dot color={seriesColor("source", a.source)} />
              <span className="min-w-0 flex-1">
                <span className="block truncate text-fg">{accountLabel(t, a, list)}</span>
                <span className="block truncate text-[10.5px] text-fg-3">{toolName(a.source)}</span>
              </span>
              <span className="tabular text-fg-3">{fmtCompact(Number(a.sessions))}</span>
            </button>
          );
        })}
      </div>
      {selected.length > 0 && (
        <div className="border-t border-line p-1">
          <Button variant="ghost" size="sm" className="w-full" onClick={() => clear("accounts")}>
            {t("filters.clear")}
          </Button>
        </div>
      )}
    </Popover>
  );
}

function RenameInput({ a, all }: { a: Account; all: Account[] }) {
  const { t } = useTranslation();
  const rename = useAction<{ id: number; name: string }>("account_rename", ["accounts", "limits", "limits_accounts", "session_account"]);
  const [v, setV] = useState(a.name ?? "");
  useEffect(() => setV(a.name ?? ""), [a.name]);
  const save = () => {
    if (v.trim() !== (a.name ?? "")) rename.mutate({ id: Number(a.id), name: v.trim() });
  };
  return (
    <Input
      value={v}
      maxLength={60}
      placeholder={a.email ?? a.org ?? accountLabel(t, a, all)}
      aria-label={t("accounts.rename")}
      onChange={(e) => setV(e.target.value)}
      onBlur={save}
      onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
      className="h-7 w-44 text-xs"
      data-testid="account-name"
    />
  );
}

/** Settings → Accounts: every login seen, with a name of one's own. */
export function AccountsSettings() {
  const { t } = useTranslation();
  const q = useAccounts();
  const list = q.data;
  return (
    <Card id="accounts" data-testid="accounts">
      <CardHeader title={<span className="inline-flex items-center gap-1.5"><UserRound size={14} className="text-fg-3" />{t("accounts.title")}</span>} subtitle={t("accounts.subtitle")} />
      <div className="px-5 pb-5 pt-2">
        {!list ? (
          <Skeleton className="h-24" />
        ) : list.length === 0 ? (
          <p className="py-6 text-center text-xs text-fg-3">{t("accounts.none")}</p>
        ) : (
          <div className="overflow-x-auto">
            <table className="tabular w-full text-xs">
              <thead>
                <tr className="text-fg-3">
                  <th className="py-2 pr-3 text-left font-medium">{t("accounts.account")}</th>
                  <th className="py-2 pr-3 text-left font-medium">{t("accounts.name")}</th>
                  <th className="py-2 pr-3 text-right font-medium">{t("common.sessions")}</th>
                  <th className="py-2 pr-3 text-right font-medium">{t("common.cost")}</th>
                  <th className="py-2 text-right font-medium">{t("accounts.lastUsed")}</th>
                </tr>
              </thead>
              <tbody>
                {list.map((a) => (
                  <tr key={a.id} className="border-t border-line align-top" data-testid="account-row">
                    <td className="py-2 pr-3">
                      <div className="flex items-center gap-2">
                        <Dot color={seriesColor("source", a.source)} />
                        <span className="font-medium text-fg">{toolName(a.source)}</span>
                        {a.current && <span className="rounded-full bg-good/15 px-1.5 text-[10px] text-good">{t("accounts.current")}</span>}
                        {a.plan && <span className="rounded-full bg-surface-3 px-1.5 text-[10px] text-fg-2">{a.plan === "api" ? t("accounts.apiKey") : a.plan}</span>}
                      </div>
                      <div className="mt-0.5 pl-4 text-[11px] text-fg-3">
                        {[a.email, a.org].filter(Boolean).join(" · ") || t("accounts.noEmail")}
                      </div>
                      {a.folders.length > 0 && <div className="pl-4 font-mono text-[10.5px] text-fg-3">{a.folders.join(", ")}</div>}
                    </td>
                    <td className="py-2 pr-3">
                      <RenameInput a={a} all={list} />
                    </td>
                    <td className="py-2 pr-3 text-right text-fg-2">{fmtCompact(Number(a.sessions))}</td>
                    <td className="py-2 pr-3 text-right">{fmtMoney(a.cost)}</td>
                    <td className="py-2 text-right text-fg-2">{a.lastTs != null ? fmtDate(Number(a.lastTs)) : "—"}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
        <p className="mt-3 text-[11px] leading-relaxed text-fg-3">{t("accounts.how")}</p>
      </div>
    </Card>
  );
}

/** The account of one session, in the session drawer. */
export function SessionAccount({ source, sessionId }: { source: string; sessionId: string }) {
  const { t } = useTranslation();
  const list = useAccounts().data ?? [];
  const q = useCall<number | null>("session_account", { source, sessionId });
  if (list.length < 2 || q.data == null) return null;
  const a = list.find((x) => Number(x.id) === Number(q.data));
  if (!a) return null;
  return (
    <div className="flex items-center gap-2 text-xs" data-testid="session-account">
      <UserRound size={12} className="text-fg-3" />
      <span className="text-fg-3">{t("accounts.label")}</span>
      <span className="font-medium text-fg">{accountLabel(t, a, list)}</span>
    </div>
  );
}

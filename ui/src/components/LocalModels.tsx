import { Cpu } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Card, CardHeader } from "@/components/ui/card";
import { Dot, Input } from "@/components/ui/misc";
import { TurnOn } from "@/components/TurnOn";
import { useCall, useDash, useSaveSettings, useSettings } from "@/hooks/api";
import { fmtDuration, fmtInt, fmtMoney, fmtRelative, fmtTokens } from "@/lib/format";
import { intlLocale } from "@/i18n";
import { toolColor, toolName } from "@/lib/tools";
import type { AppSettings } from "@/bindings/AppSettings";
import type { LocalModels } from "@/bindings/LocalModels";
import type { ProxyStatus } from "@/bindings/ProxyStatus";

export type LocalSource = "ollama" | "lmstudio";
/** Settings switch of each proxy. */
export const LOCAL_SWITCH = { ollama: "localOllama", lmstudio: "localLmstudio" } as const;

export const useLocalStatus = () => useCall<ProxyStatus[]>("local_status");

/** `nscale/qwen/qwen2.5-coder-7b-instruct` → model `qwen2.5-coder-7b-instruct`, host `nscale`. */
export function splitKey(key: string): { model: string; host: string | null } {
  const parts = key.split("/");
  const model = parts[parts.length - 1];
  return { model, host: parts.length > 1 ? parts[0] : null };
}

/** Tools page: requests to Ollama and LM Studio recorded by the local proxy, with what the same
 * tokens would cost on a similar cloud model. */
export function LocalModelsCard() {
  const { t } = useTranslation();
  const q = useDash<LocalModels>("local_models");
  const status = useLocalStatus().data;
  const d = q.data;
  if (!d) return null;
  const enabled = status?.filter((s) => s.enabled) ?? [];
  return (
    <Card data-testid="local-models">
      <CardHeader title={t("local.title")} subtitle={t("local.subtitle")} right={<Cpu size={15} className="text-fg-3" />} />
      <div className="space-y-3 p-5 pt-4">
        {d.models.length > 0 ? (
          <>
            <div className="grid grid-cols-2 gap-4 md:grid-cols-4">
              <Num value={fmtInt(d.requests)} label={t("local.requests")} />
              <Num value={fmtTokens(d.tokens)} label={t("local.tokens")} />
              <Num value={fmtDuration(d.busyMs)} label={t("local.busy")} />
              <Num value={fmtMoney(d.cloudCost)} label={t("local.cloudCost")} testid="local-cloud-cost" />
            </div>
            <div className="overflow-x-auto">
              <table className="w-full min-w-[640px] text-[12.5px]">
                <thead>
                  <tr className="border-b border-line text-left text-[11px] text-fg-3">
                    <th className="py-2 pr-3 font-medium">{t("local.model")}</th>
                    <th className="py-2 pr-3 text-right font-medium">{t("local.requests")}</th>
                    <th className="py-2 pr-3 text-right font-medium">{t("local.tokens")}</th>
                    <th className="py-2 pr-3 text-right font-medium">{t("local.speed")}</th>
                    <th className="py-2 pr-3 text-right font-medium">{t("local.firstByte")}</th>
                    <th className="py-2 pr-3 font-medium">{t("local.equivalent")}</th>
                    <th className="py-2 text-right font-medium">{t("local.cloudCost")}</th>
                  </tr>
                </thead>
                <tbody>
                  {d.models.map((m) => {
                    const eq = splitKey(m.equivalent);
                    return (
                      <tr key={`${m.source}:${m.model}`} className="border-b border-line/60 last:border-0" data-testid="local-model-row">
                        <td className="max-w-[260px] py-2 pr-3">
                          <div className="flex items-center gap-2">
                            <Dot color={toolColor(m.source)} />
                            <span className="truncate font-medium text-fg" title={m.model}>
                              {m.model}
                            </span>
                          </div>
                          <div className="pl-4 text-[11px] text-fg-3">
                            {toolName(m.source)}
                            {m.estimated > 0 && (
                              <span title={t("local.estimatedHint")}> · {t("local.estimated", { count: Number(m.estimated) })}</span>
                            )}
                          </div>
                        </td>
                        <td className="py-2 pr-3 text-right tabular-nums">{fmtInt(m.requests)}</td>
                        <td className="py-2 pr-3 text-right tabular-nums">{fmtTokens(m.tokens)}</td>
                        <td className="py-2 pr-3 text-right tabular-nums">{m.tokensPerSec != null ? t("local.tps", { value: m.tokensPerSec.toLocaleString(intlLocale(), { maximumFractionDigits: 1 }) }) : "—"}</td>
                        <td className="py-2 pr-3 text-right tabular-nums">{m.firstMs != null ? t("agents.speed.secs", { v: (m.firstMs / 1000).toLocaleString(intlLocale(), { maximumFractionDigits: 1 }) }) : "—"}</td>
                        <td className="py-2 pr-3" title={m.equivalent}>
                          <div className="truncate text-fg-2">{eq.model}</div>
                          {eq.host && <div className="text-[11px] text-fg-3">{eq.host}</div>}
                        </td>
                        <td className="py-2 text-right tabular-nums text-fg">{fmtMoney(m.cloudCost)}</td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
            <p className="text-[11px] leading-relaxed text-fg-3">{t("local.pricingNote")}</p>
          </>
        ) : enabled.length > 0 ? (
          <div className="space-y-1.5 text-xs text-fg-2" data-testid="local-empty">
            {enabled.map((s) => (
              <p key={s.source}>{t("local.empty", { tool: toolName(s.source), url: s.listen })}</p>
            ))}
          </div>
        ) : (
          <div className="space-y-2" data-testid="local-off">
            <p className="text-xs leading-relaxed text-fg-2">{t("local.noLogs")}</p>
            <TurnOn where="settings" anchor="network" what={t("local.proxy")} />
          </div>
        )}
      </div>
    </Card>
  );
}

function Num({ value, label, testid }: { value: string; label: string; testid?: string }) {
  return (
    <div className="min-w-0" data-testid={testid}>
      <div className="text-lg font-semibold tabular-nums text-fg">{value}</div>
      <div className="truncate text-[11px] text-fg-3">{label}</div>
    </div>
  );
}

const PORT_KEY = { ollama: "localOllamaPort", lmstudio: "localLmstudioPort" } as const;
const UPSTREAM_KEY = { ollama: "localOllamaUpstream", lmstudio: "localLmstudioUpstream" } as const;

/** Settings → Network, under a turned-on proxy switch: port, model server and status. */
export function LocalProxyDetails({ source }: { source: LocalSource }) {
  const { t } = useTranslation();
  const s = useSettings().data;
  const save = useSaveSettings();
  const status = useLocalStatus();
  const st = status.data?.find((x) => x.source === source);
  const [port, setPort] = useState("");
  const [upstream, setUpstream] = useState("");
  const savedPort = s?.[PORT_KEY[source]];
  const savedUp = s?.[UPSTREAM_KEY[source]];
  useEffect(() => setPort(String(savedPort ?? "")), [savedPort]);
  useEffect(() => setUpstream(savedUp ?? ""), [savedUp]);
  if (!s || !s[LOCAL_SWITCH[source]]) return null;
  const set = (patch: Partial<AppSettings>) => save.mutate({ ...s, ...patch }, { onSuccess: () => void status.refetch() });
  return (
    <div className="mb-2 space-y-2 rounded-xl border border-line px-3 py-2.5 text-xs" data-testid={`local-proxy-${source}`}>
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-fg-3">{t("local.port")}</span>
        <Input
          aria-label={t("local.port")}
          className="w-24"
          type="number"
          min={1024}
          max={65535}
          value={port}
          onChange={(e) => setPort(e.target.value)}
          onBlur={() => {
            const n = Number(port);
            if (Number.isInteger(n) && n >= 1024 && n <= 65535 && n !== savedPort) set({ [PORT_KEY[source]]: n });
          }}
        />
        <span className="text-fg-3">{t("local.upstream")}</span>
        <Input
          aria-label={t("local.upstream")}
          className="w-56"
          value={upstream}
          onChange={(e) => setUpstream(e.target.value)}
          onBlur={() => {
            const v = upstream.trim();
            if (/^https?:\/\/\S+$/.test(v) && v !== savedUp) set({ [UPSTREAM_KEY[source]]: v });
          }}
        />
      </div>
      {st?.error ? (
        <p className="text-warn" data-testid="local-proxy-error">
          {t("local.error", { error: st.error })}
        </p>
      ) : (
        <p className="text-fg-2">
          {t(st?.running ? "local.running" : "local.starting", { url: st?.listen ?? "" })}
          {st && st.requests > 0 && ` ${t("local.recorded", { count: Number(st.requests), when: st.lastAt ? fmtRelative(st.lastAt) : "" })}`}
          {st && st.failed > 0 && ` ${t("local.failed", { count: Number(st.failed) })}`}
        </p>
      )}
      <p className="leading-relaxed text-fg-3">{t(`local.how.${source}`, { url: st?.listen ?? `http://127.0.0.1:${savedPort}`, host: `127.0.0.1:${savedPort}` })}</p>
    </div>
  );
}

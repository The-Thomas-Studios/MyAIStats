import { RefreshCw, Smartphone, Unplug } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { Input, Select } from "@/components/ui/misc";
import { useAction, useCall, useSaveSettings, useSettings } from "@/hooks/api";
import { fmtRelative } from "@/lib/format";
import type { PhoneLink } from "@/bindings/PhoneLink";
import type { PhoneStatus } from "@/bindings/PhoneStatus";

const LIFETIMES = [5, 10, 30, 60];

/** Seconds left until `at`, ticking. */
function useLeft(at: number | undefined) {
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    if (!at) return;
    const id = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(id);
  }, [at]);
  return at ? Math.max(0, Math.round((at - now) / 1000)) : 0;
}

/** Settings → Network, under the phone view switch: QR code with a one-time link, link lifetime,
 * port, paired devices and "disconnect all". */
export function PhoneDetails() {
  const { t } = useTranslation();
  const s = useSettings().data;
  const save = useSaveSettings();
  const status = useCall<PhoneStatus>("phone_status", {}, !!s?.phoneView);
  const link = useAction<Record<string, never>, PhoneLink>("phone_link", ["phone_status"]);
  const disconnect = useAction<Record<string, never>>("phone_disconnect_all", ["phone_status"]);
  const [port, setPort] = useState("");
  const left = useLeft(link.data?.expiresAt);
  const st = status.data;
  const savedPort = s?.phonePort;
  useEffect(() => setPort(String(savedPort ?? "")), [savedPort]);
  if (!s?.phoneView) return null;
  const set = (patch: Record<string, unknown>) => save.mutate({ ...s, ...patch }, { onSuccess: () => void status.refetch() });
  const mm = `${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")}`;
  return (
    <div className="mb-2 space-y-3 rounded-xl border border-line px-3 py-3 text-xs" data-testid="phone-view">
      {st?.error && (
        <p className="text-warn" data-testid="phone-error">
          {t("phone.error", { error: st.error })}
        </p>
      )}
      {st && !st.address && !st.error && <p className="text-warn">{t("phone.noAddress")}</p>}
      <div className="flex flex-wrap items-start gap-4">
        <div className="flex h-36 w-36 shrink-0 items-center justify-center overflow-hidden rounded-xl border border-line bg-bg-elev">
          {link.data && left > 0 ? (
            <div className="h-full w-full bg-white p-1" data-testid="phone-qr" dangerouslySetInnerHTML={{ __html: link.data.svg }} />
          ) : (
            <Smartphone size={28} className="text-fg-3" />
          )}
        </div>
        <div className="min-w-0 flex-1 space-y-2">
          {link.data && left > 0 ? (
            <>
              <p className="text-fg-2">{t("phone.scan")}</p>
              <p className="tabular-nums text-fg-3" data-testid="phone-left">
                {t("phone.left", { time: mm })}
              </p>
              <p className="break-all font-mono text-[10.5px] text-fg-3">{link.data.url.replace(/t=.*/, "t=…")}</p>
            </>
          ) : (
            <p className="text-fg-2">{link.data ? t("phone.expired") : t("phone.intro")}</p>
          )}
          <Button size="sm" disabled={!st?.address || !!st?.error || link.isPending} onClick={() => link.mutate({})} data-testid="phone-new-link">
            <RefreshCw size={13} className={link.isPending ? "animate-spin" : undefined} />
            {t(link.data ? "phone.newLink" : "phone.showQr")}
          </Button>
          {link.isError && <p className="text-warn">{String(link.error)}</p>}
        </div>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-fg-3">{t("phone.lifetime")}</span>
        <Select aria-label={t("phone.lifetime")} value={s.phoneLinkMinutes} onChange={(e) => set({ phoneLinkMinutes: Number(e.target.value) })}>
          {LIFETIMES.map((m) => (
            <option key={m} value={m}>
              {t("phone.minutes", { count: m })}
            </option>
          ))}
        </Select>
        <span className="text-fg-3">{t("phone.port")}</span>
        <Input
          aria-label={t("phone.port")}
          className="w-24"
          type="number"
          min={1024}
          max={65535}
          value={port}
          onChange={(e) => setPort(e.target.value)}
          onBlur={() => {
            const n = Number(port);
            if (Number.isInteger(n) && n >= 1024 && n <= 65535 && n !== savedPort) set({ phonePort: n });
          }}
        />
      </div>
      <div className="space-y-1.5" data-testid="phone-devices">
        <div className="font-medium text-fg-2">{t("phone.devices")}</div>
        {st && st.devices.length > 0 ? (
          st.devices.map((d) => (
            <div key={`${d.kind}-${d.pairedAt}`} className="text-fg-2" data-testid="phone-device">
              {t("phone.device", { kind: d.kind, paired: fmtRelative(d.pairedAt), seen: fmtRelative(d.lastSeen) })}
            </div>
          ))
        ) : (
          <div className="text-fg-3">{t("phone.noDevices")}</div>
        )}
        <Button size="sm" variant="ghost" disabled={disconnect.isPending} onClick={() => disconnect.mutate({})} data-testid="phone-disconnect">
          <Unplug size={13} />
          {t("phone.disconnectAll")}
        </Button>
      </div>
      <p className="leading-relaxed text-fg-3">{t("phone.note")}</p>
    </div>
  );
}

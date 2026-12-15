// WebAssembly source plugins (F4): add from a .wasm file, approve folders, enable after a
// third-party-code warning, see errors. No store and no downloads.

import { AlertTriangle, FolderPlus, Puzzle, Trash2, X } from "lucide-react";
import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Card, CardHeader } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import { Badge, Input, Switch } from "@/components/ui/misc";
import { Dialog } from "@/components/ui/overlay";
import { useAction, useCall } from "@/hooks/api";
import { call, isTauri, pickFile, pickFolder } from "@/lib/api";
import { fmtCompact, fmtTokens } from "@/lib/format";
import { cn } from "@/lib/cn";
import type { PluginView } from "@/bindings/PluginView";

const toBase64 = async (f: File) => {
  const bytes = new Uint8Array(await f.arrayBuffer());
  let bin = "";
  for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(bin);
};

export function PluginsCard() {
  const { t } = useTranslation();
  const q = useCall<PluginView[]>("plugins");
  const fileInput = useRef<HTMLInputElement>(null);
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirm, setConfirm] = useState<PluginView | null>(null);
  const invalidate = ["plugins", "sources"];
  const setEnabled = useAction<{ plugin: string; enabled: boolean }>("plugin_set_enabled", invalidate);
  const remove = useAction<{ plugin: string }>("plugin_remove", "all");

  const fail = (e: unknown) => setMsg({ ok: false, text: e instanceof Error ? e.message : String(e) });

  const add = async (args: Record<string, unknown>) => {
    setBusy(true);
    setMsg(null);
    try {
      const r = await call<{ id: string; name: string; version: string }>("plugin_add", args);
      setMsg({ ok: true, text: t("plugins.added", { name: r.name, version: r.version }) });
      void q.refetch();
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };

  const choose = async () => {
    if (isTauri) {
      const p = await pickFile(["wasm"]);
      if (p) await add({ path: p });
    } else fileInput.current?.click();
  };

  const onFile = async (f: File | undefined) => {
    if (fileInput.current) fileInput.current.value = "";
    if (f) await add({ wasmBase64: await toBase64(f) });
  };

  const plugins = q.data ?? [];

  return (
    <Card className="mt-4">
      <CardHeader
        title={t("plugins.title")}
        subtitle={t("plugins.subtitle")}
        right={
          <Button size="sm" onClick={() => void choose()} disabled={busy} data-testid="plugin-add">
            <Puzzle size={13} />
            {t("plugins.add")}
          </Button>
        }
      />
      <input ref={fileInput} type="file" accept=".wasm,application/wasm" className="hidden" data-testid="plugin-file" onChange={(e) => void onFile(e.target.files?.[0])} />
      <div className="px-5 pb-5">
        {plugins.length === 0 ? (
          <p className="text-xs leading-relaxed text-fg-3" data-testid="plugins-empty">
            {t("plugins.empty")}
          </p>
        ) : (
          <div className="divide-y divide-line">
            {plugins.map((p) => (
              <PluginRow
                key={p.id}
                p={p}
                onToggle={(on) =>
                  on ? setConfirm(p) : setEnabled.mutate({ plugin: p.id, enabled: false }, { onError: fail })
                }
                onRemove={() => remove.mutate({ plugin: p.id }, { onError: fail })}
                onError={fail}
              />
            ))}
          </div>
        )}
        {msg && (
          <p data-testid="plugin-msg" className={cn("pt-3 text-xs", msg.ok ? "text-good" : "text-bad")}>
            {msg.text}
          </p>
        )}
        <p className="pt-3 text-[11px] leading-relaxed text-fg-3">{t("plugins.sandbox")}</p>
      </div>
      {confirm && (
        <Dialog
          open
          onOpenChange={(o) => !o && setConfirm(null)}
          title={t("plugins.confirmTitle", { name: confirm.name })}
          description={t("plugins.confirmIntro")}
          footer={
            <>
              <Button variant="ghost" onClick={() => setConfirm(null)}>
                {t("common.cancel")}
              </Button>
              <Button
                variant="primary"
                data-testid="plugin-confirm"
                onClick={() =>
                  setEnabled.mutate(
                    { plugin: confirm.id, enabled: true },
                    { onSuccess: () => setConfirm(null), onError: (e) => (setConfirm(null), fail(e)) },
                  )
                }
              >
                {t("plugins.enable")}
              </Button>
            </>
          }
        >
          <div className="flex gap-2 rounded-lg border border-warn/30 bg-warn/10 p-3 text-xs leading-relaxed text-fg-2">
            <AlertTriangle size={14} className="mt-0.5 shrink-0 text-warn" />
            <span>{t("plugins.warning")}</span>
          </div>
          <p className="mt-3 text-xs text-fg-3">
            {t("plugins.reads", { globs: confirm.globs.join(", ") })} · <span className="font-mono">{confirm.sha256.slice(0, 16)}</span>
          </p>
        </Dialog>
      )}
    </Card>
  );
}

function PluginRow({ p, onToggle, onRemove, onError }: { p: PluginView; onToggle: (on: boolean) => void; onRemove: () => void; onError: (e: unknown) => void }) {
  const { t } = useTranslation();
  const [path, setPath] = useState("");
  const addFolder = useAction<{ plugin: string; path: string }>("plugin_add_folder", ["plugins"]);
  const removeFolder = useAction<{ plugin: string; path: string }>("plugin_remove_folder", ["plugins"]);

  const add = async () => {
    const folder = isTauri ? await pickFolder() : path.trim();
    if (folder) addFolder.mutate({ plugin: p.id, path: folder }, { onSuccess: () => setPath(""), onError });
  };

  return (
    <div className="py-3" data-testid="plugin-row" data-id={p.id}>
      <div className="flex items-center gap-3">
        <Puzzle size={16} className="shrink-0 text-fg-3" />
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2 text-sm text-fg">
            <span className="truncate">{p.name}</span>
            <span className="text-xs text-fg-3">{p.version}</span>
            <Badge tone="warn">{t("plugins.thirdParty")}</Badge>
          </div>
          <div className="mt-0.5 truncate text-xs text-fg-3">
            {p.source} · {p.globs.join(", ")} · {t("plugins.stats", { files: fmtCompact(p.files), events: fmtCompact(p.events), tokens: fmtTokens(p.tokens) })}
          </div>
        </div>
        <span data-testid="plugin-toggle" data-on={p.enabled}>
          <Switch checked={p.enabled} onChange={onToggle} label={t("plugins.enabled")} />
        </span>
        <Button size="iconSm" variant="ghost" onClick={onRemove} aria-label={t("plugins.remove")} data-testid="plugin-remove">
          <Trash2 size={13} />
        </Button>
      </div>
      {p.error && (
        <p className="mt-2 flex gap-1.5 text-xs text-bad" data-testid="plugin-error">
          <AlertTriangle size={13} className="mt-0.5 shrink-0" />
          {t("plugins.disabledBecause", { error: p.error })}
        </p>
      )}
      <div className="mt-2 space-y-1 pl-7">
        {p.folders.length === 0 && <p className="text-xs text-fg-3">{t("plugins.noFolders")}</p>}
        {p.folders.map((f) => (
          <div key={f} className="flex items-center gap-2 text-xs text-fg-2" data-testid="plugin-folder">
            <span className="truncate font-mono text-[11px]">{f}</span>
            <Button size="iconSm" variant="ghost" aria-label={t("plugins.removeFolder")} onClick={() => removeFolder.mutate({ plugin: p.id, path: f }, { onError })}>
              <X size={12} />
            </Button>
          </div>
        ))}
        <div className="flex items-center gap-2">
          {!isTauri && (
            <Input value={path} onChange={(e) => setPath(e.target.value)} placeholder={t("plugins.folderPlaceholder")} className="h-7 max-w-sm text-xs" data-testid="plugin-folder-input" />
          )}
          <Button size="sm" variant="ghost" onClick={() => void add()} data-testid="plugin-add-folder">
            <FolderPlus size={13} />
            {t("plugins.addFolder")}
          </Button>
        </div>
      </div>
    </div>
  );
}

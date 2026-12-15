import { Check, Copy, Download, IdCard } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Card, CardHeader } from "@/components/ui/card";
import { Field, Input, Switch } from "@/components/ui/misc";
import { Segmented } from "@/components/ui/segmented";
import { Button } from "@/components/ui/button";
import { useCall, useSaveSettings, useSettings } from "@/hooks/api";
import { call, isTauri, pickSavePath, saveFile } from "@/lib/api";
import type { AppSettings } from "@/bindings/AppSettings";
import type { CardTheme } from "@/bindings/CardTheme";

interface Preview {
  svg: string;
  bytes: number;
  snippet: string;
}

const FILE = "myaistats.svg";

/** README card (F8): preview, options, save and the Markdown snippet. */
export function CardSettings() {
  const { t, i18n } = useTranslation();
  const s = useSettings().data;
  const save = useSaveSettings();
  const [path, setPath] = useState(s?.cardPath ?? "");
  const [msg, setMsg] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  useEffect(() => setPath(s?.cardPath ?? ""), [s?.cardPath]);
  const preview = useCall<Preview>(
    "card_svg",
    { theme: s?.cardTheme, showCost: s?.cardShowCost, lang: i18n.language, path: s?.cardPath },
    s != null,
  );
  if (!s) return null;
  const set = (patch: Partial<AppSettings>) => save.mutate({ ...s, ...patch });

  const writeTo = (p: string) =>
    call<{ path: string; bytes: number }>("card_save", { path: p, lang: i18n.language })
      .then((r) => setMsg(t("card.saved", { path: r.path, size: (r.bytes / 1024).toFixed(1) })))
      .catch((e) => setMsg(String(e)));

  const saveAs = async () => {
    if (!isTauri) {
      if (preview.data && (await saveFile(FILE, new Blob([preview.data.svg], { type: "image/svg+xml" }))))
        setMsg(t("card.downloaded", { name: FILE }));
      return;
    }
    const p = await pickSavePath(path || FILE);
    if (!p) return;
    set({ cardPath: p });
    await writeTo(p);
  };

  const snippet = preview.data?.snippet ?? `![MyAIStats](${FILE})`;
  const copy = () =>
    void navigator.clipboard?.writeText(snippet).then(() => {
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    });

  return (
    <Card id="card">
      <CardHeader
        title={
          <span className="inline-flex items-center gap-1.5">
            <IdCard size={14} className="text-fg-3" />
            {t("card.title")}
          </span>
        }
      />
      <div className="px-5 pb-2 pt-1">
        <p className="pb-3 text-xs leading-relaxed text-fg-3">{t("card.intro")}</p>
        <div className="overflow-hidden rounded-xl border border-line bg-bg-elev p-3">
          {preview.data ? (
            <img
              src={`data:image/svg+xml;charset=utf-8,${encodeURIComponent(preview.data.svg)}`}
              alt={t("card.title")}
              className="mx-auto w-full max-w-[560px]"
              data-testid="card-preview"
            />
          ) : (
            <div className="aspect-[560/252] w-full" />
          )}
        </div>
        {preview.data && (
          <div className="pt-1.5 text-right text-[11px] text-fg-3" data-testid="card-size">
            {t("card.size", { size: (preview.data.bytes / 1024).toFixed(1) })}
          </div>
        )}
      </div>
      <div className="divide-y divide-line px-5 pb-2">
        <Field label={t("card.theme")} hint={t("card.themeHint")}>
          <Segmented<CardTheme>
            value={s.cardTheme}
            onChange={(v) => set({ cardTheme: v })}
            ariaLabel={t("card.theme")}
            options={[
              { value: "auto", label: t("card.auto") },
              { value: "light", label: t("card.light") },
              { value: "dark", label: t("card.dark") },
            ]}
          />
        </Field>
        <Field label={t("card.showCost")}>
          <Switch checked={s.cardShowCost} onChange={(v) => set({ cardShowCost: v })} label={t("card.showCost")} />
        </Field>
        <Field label={t("card.path")} hint={t("card.pathHint")}>
          <div className="flex items-center gap-2">
            {isTauri && (
              <Input
                aria-label={t("card.path")}
                className="w-56 font-mono text-[11px]"
                placeholder={t("card.noPath")}
                value={path}
                onChange={(e) => setPath(e.target.value)}
                onBlur={() => path.trim() !== s.cardPath && set({ cardPath: path.trim() })}
                data-testid="card-path"
              />
            )}
            <Button size="sm" onClick={() => void saveAs()} data-testid="card-save">
              <Download size={13} />
              {t("card.saveTo")}
            </Button>
          </div>
        </Field>
        <Field label={t("card.autoRegen")} hint={t("card.autoHint")}>
          <Switch
            checked={s.cardAuto}
            disabled={!s.cardPath}
            onChange={(v) => set({ cardAuto: v })}
            label={t("card.autoRegen")}
          />
        </Field>
        <div className="py-3">
          <div className="text-[13px] text-fg">{t("card.snippet")}</div>
          <div className="mt-0.5 text-xs leading-relaxed text-fg-3">{t("card.snippetHint")}</div>
          <div className="mt-2 flex items-center gap-2">
            <code className="min-w-0 flex-1 truncate rounded-lg border border-line bg-bg-elev px-2.5 py-1.5 font-mono text-[11px] text-fg-2" data-testid="card-snippet">
              {snippet}
            </code>
            <Button size="iconSm" variant="ghost" onClick={copy} aria-label={t("card.copy")}>
              {copied ? <Check size={13} className="text-good" /> : <Copy size={13} />}
            </Button>
          </div>
        </div>
        {msg && (
          <div className="py-2 text-xs text-fg-2" data-testid="card-msg">
            {msg}
          </div>
        )}
      </div>
    </Card>
  );
}

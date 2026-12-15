import { ArrowLeftRight, Download, FileJson, Trash2 } from "lucide-react";
import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useQueryClient } from "@tanstack/react-query";
import { Card, CardHeader } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import { Badge, Field, Select } from "@/components/ui/misc";
import { Segmented } from "@/components/ui/segmented";
import { useCall, useFilters } from "@/hooks/api";
import { call, isTauri, pickFile, pickSavePath, saveFile } from "@/lib/api";
import { fmtDayLong, fmtMoney, fmtRelative, fmtTokens } from "@/lib/format";
import { TOOL_IDS, toolName } from "@/lib/tools";
import { cn } from "@/lib/cn";
import type { ImportPreview } from "@/bindings/ImportPreview";
import type { ImportBatch } from "@/bindings/ImportBatch";
import type { ExportFormat } from "@/bindings/ExportFormat";
import type { Sums } from "@/bindings/Sums";

/** The file being imported: a path in the app, the content in the browser. */
type Picked = { path?: string; text?: string; name?: string };

const FORMATS: ExportFormat[] = ["ccusage_daily", "ccusage_monthly", "ccusage_session", "tokscale_models", "tokscale_monthly", "tokscale_graph"];

const originName = (o: string | null | undefined) => (o === "tokscale" ? "Tokscale" : "ccusage");

/** Import from and export to ccusage and Tokscale JSON (Sources page). */
export function InteropCard() {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const filters = useFilters();
  const batches = useCall<ImportBatch[]>("interop_batches");
  const fileInput = useRef<HTMLInputElement>(null);
  const [picked, setPicked] = useState<Picked | null>(null);
  const [tool, setTool] = useState("");
  const [preview, setPreview] = useState<ImportPreview | null>(null);
  const [fileName, setFileName] = useState("");
  const [format, setFormat] = useState<ExportFormat>("ccusage_daily");
  const [scope, setScope] = useState<"view" | "all">("view");
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null);

  const fail = (e: unknown) => setMsg({ ok: false, text: t("interop.failed", { error: e instanceof Error ? e.message : String(e) }) });

  const runPreview = async (p: Picked, toolId: string) => {
    setBusy(true);
    setMsg(null);
    try {
      const r = await call<{ name: string; preview: ImportPreview }>("interop_preview", { ...p, tool: toolId });
      setPicked(p);
      setPreview(r.preview);
      setFileName(r.name);
    } catch (e) {
      setPicked(null);
      setPreview(null);
      fail(e);
    } finally {
      setBusy(false);
    }
  };

  const choose = async () => {
    if (isTauri) {
      const path = await pickFile(["json"]);
      if (path) await runPreview({ path }, tool);
    } else {
      fileInput.current?.click();
    }
  };

  const onFile = async (f: File | undefined) => {
    if (!f) return;
    await runPreview({ text: await f.text(), name: f.name }, tool);
    if (fileInput.current) fileInput.current.value = "";
  };

  const changeTool = async (id: string) => {
    setTool(id);
    if (picked) await runPreview(picked, id);
  };

  const doImport = async () => {
    if (!picked) return;
    setBusy(true);
    try {
      const r = await call<ImportPreview>("interop_import", { ...picked, tool });
      setPicked(null);
      setPreview(null);
      await qc.invalidateQueries();
      setMsg({
        ok: true,
        text: r.prices > 0 && r.total.rows === 0 ? t("interop.pricesDone", { count: r.prices }) : t("interop.done", { tokens: fmtTokens(r.added.tokens), cost: fmtMoney(r.added.cost) }),
      });
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };

  const remove = async (id: number) => {
    try {
      await call("interop_delete", { id });
      await qc.invalidateQueries();
    } catch (e) {
      fail(e);
    }
  };

  const doExport = async () => {
    setBusy(true);
    setMsg(null);
    try {
      const args = { exportFormat: format, all: scope === "all", filters };
      const name = format.replace("_", "-") + ".json";
      if (isTauri) {
        const path = await pickSavePath(name);
        if (!path) return;
        await call("interop_export", { ...args, path });
      } else {
        const r = await call<{ text: string }>("interop_export", args);
        await saveFile(name, new Blob([r.text], { type: "application/json" }));
      }
      setMsg({ ok: true, text: t("interop.exported", { format: t(`interop.formats.${format}`) }) });
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };

  const list = batches.data ?? [];

  return (
    <Card id="interop" className="mt-6">
      <CardHeader
        title={
          <span className="inline-flex items-center gap-1.5">
            <ArrowLeftRight size={14} className="text-fg-3" />
            {t("interop.title")}
          </span>
        }
      />
      <div className="divide-y divide-line px-5 pb-2 pt-1">
        <Field label={t("interop.import.title")} hint={t("interop.import.hint")}>
          <div className="flex flex-wrap items-center justify-end gap-2">
            <input ref={fileInput} type="file" accept=".json,application/json" className="hidden" data-testid="interop-file" onChange={(e) => void onFile(e.target.files?.[0])} />
            <Button onClick={() => void choose()} disabled={busy} data-testid="interop-choose">
              <FileJson size={14} />
              {t("interop.import.choose")}
            </Button>
          </div>
        </Field>

        {preview && (
          <div className="space-y-3 py-4" data-testid="interop-preview">
            <div className="flex flex-wrap items-center gap-2 text-xs">
              <Badge tone="accent">{preview.format}</Badge>
              <span className="truncate font-mono text-[11px] text-fg-2">{fileName}</span>
              {preview.fromDay != null && preview.toDay != null && (
                <span className="text-fg-3">
                  {fmtDayLong(preview.fromDay)} – {fmtDayLong(preview.toDay)}
                </span>
              )}
              {preview.tools.length > 0 && <span className="text-fg-3">{preview.tools.map(toolName).join(", ")}</span>}
            </div>
            {preview.needsTool && (
              <div className="flex flex-wrap items-center gap-2 text-xs">
                <span className="text-fg-2">{t("interop.import.tool")}</span>
                <Select aria-label={t("interop.import.tool")} value={tool} onChange={(e) => void changeTool(e.target.value)} data-testid="interop-tool">
                  <option value="">{toolName("claude_code")}</option>
                  {TOOL_IDS.filter((id) => id !== "claude_code").map((id) => (
                    <option key={id} value={id}>
                      {toolName(id)}
                    </option>
                  ))}
                </Select>
                <span className="text-fg-3">{t("interop.import.toolHint")}</span>
              </div>
            )}
            <div className="grid grid-cols-1 gap-x-6 gap-y-1.5 text-xs sm:grid-cols-2">
              <Line label={t("interop.preview.added")} s={preview.added} strong testid="interop-added" />
              {preview.sessionsListed.rows > 0 && <Line label={t("interop.preview.listed")} s={preview.sessionsListed} />}
              <Line label={t("interop.preview.covered")} s={preview.covered} testid="interop-covered" />
              {preview.overlap.rows > 0 && <Line label={t("interop.preview.overlap")} s={preview.overlap} />}
              <Line label={t("interop.preview.duplicate")} s={preview.duplicate} testid="interop-duplicate" />
              {preview.undated.rows > 0 && <Line label={t("interop.preview.undated")} s={preview.undated} />}
            </div>
            <p className="text-[11px] text-fg-3">
              {t("interop.preview.total", { rows: preview.total.rows, tokens: fmtTokens(preview.total.tokens), cost: fmtMoney(preview.total.cost) })}
              {preview.fileTokens != null && preview.fileTokens !== preview.total.tokens && ` · ${t("interop.preview.fileTotal", { tokens: fmtTokens(preview.fileTokens) })}`}
              {preview.prices > 0 && ` · ${t("interop.preview.prices", { count: preview.prices })}`}
            </p>
            <div className="flex justify-end gap-2">
              <Button
                variant="ghost"
                onClick={() => {
                  setPicked(null);
                  setPreview(null);
                }}
              >
                {t("common.cancel")}
              </Button>
              <Button variant="primary" onClick={() => void doImport()} disabled={busy || (preview.total.rows === preview.duplicate.rows && preview.prices === 0)} data-testid="interop-import">
                {t("interop.import.run")}
              </Button>
            </div>
          </div>
        )}

        {list.length > 0 && (
          <div className="space-y-1.5 py-4" data-testid="interop-batches">
            <div className="text-xs text-fg-3">{t("interop.batches")}</div>
            {list.map((b) => (
              <div key={b.id} className="flex items-center gap-2 text-xs" data-testid="interop-batch">
                <Badge>{t("interop.importedFrom", { tool: originName(b.origin) })}</Badge>
                <span className="min-w-0 truncate font-mono text-[11px] text-fg-2">{b.fileName}</span>
                <span className="hidden text-fg-3 md:inline">{b.format}</span>
                <span className="tabular ml-auto text-fg-2">
                  {t("interop.used", { used: fmtTokens(b.used.tokens), total: fmtTokens(b.total.tokens) })}
                </span>
                <span className="hidden w-24 text-right text-[11px] text-fg-3 lg:inline">{fmtRelative(b.importedAt)}</span>
                <button className="text-fg-3 hover:text-bad" aria-label={t("common.delete")} onClick={() => void remove(b.id)}>
                  <Trash2 size={12} />
                </button>
              </div>
            ))}
          </div>
        )}

        <Field label={t("interop.export.title")} hint={t("interop.export.hint")}>
          <div className="flex flex-wrap items-center justify-end gap-2">
            <Select aria-label={t("interop.export.format")} value={format} onChange={(e) => setFormat(e.target.value as ExportFormat)} data-testid="interop-format">
              {FORMATS.map((f) => (
                <option key={f} value={f}>
                  {t(`interop.formats.${f}`)}
                </option>
              ))}
            </Select>
            <Segmented
              size="sm"
              value={scope}
              onChange={setScope}
              ariaLabel={t("data.export.scope")}
              options={[
                { value: "view", label: t("data.export.view") },
                { value: "all", label: t("data.export.all") },
              ]}
            />
            <Button onClick={() => void doExport()} disabled={busy} data-testid="interop-export">
              <Download size={14} />
              {t("interop.export.run")}
            </Button>
          </div>
        </Field>
        {msg && (
          <p className={cn("py-3 text-xs", msg.ok ? "text-good" : "text-bad")} data-testid="interop-msg">
            {msg.text}
          </p>
        )}
      </div>
    </Card>
  );
}

function Line({ label, s, strong, testid }: { label: string; s: Sums; strong?: boolean; testid?: string }) {
  return (
    <div className={cn("flex items-baseline gap-2", strong ? "text-fg" : "text-fg-2")} data-testid={testid} data-rows={s.rows}>
      <span className="min-w-0 flex-1 truncate">{label}</span>
      <span className="tabular">{fmtTokens(s.tokens)}</span>
      <span className="tabular w-20 text-right text-fg-3">{fmtMoney(s.cost)}</span>
    </div>
  );
}

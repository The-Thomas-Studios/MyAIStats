import { Database, DatabaseBackup, Download, FolderOpen, History, Trash2 } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useQueryClient } from "@tanstack/react-query";
import { Card, CardHeader } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import { Field, Input, Select, Switch } from "@/components/ui/misc";
import { Segmented } from "@/components/ui/segmented";
import { Dialog } from "@/components/ui/overlay";
import { useCall, useFilters, useSaveSettings, useSettings } from "@/hooks/api";
import { call, isTauri, pickFile, pickSavePath, saveFile } from "@/lib/api";
import { fmtCompact, fmtRelative } from "@/lib/format";
import type { Dataset } from "@/bindings/Dataset";
import type { DataFormat } from "@/bindings/DataFormat";
import type { ExportResult } from "@/bindings/ExportResult";

interface BackupFile {
  path: string;
  name: string;
  bytes: number;
  modified: number;
}

function fmtBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 ** 2) return `${(n / 1024).toFixed(1)} KB`;
  if (n < 1024 ** 3) return `${(n / 1024 ** 2).toFixed(1)} MB`;
  return `${(n / 1024 ** 3).toFixed(2)} GB`;
}

/** Settings: hide project names in exports, data export, backup/restore, delete everything. */
export function DataSettings() {
  const { t } = useTranslation();
  const qc = useQueryClient();
  const s = useSettings().data;
  const save = useSaveSettings();
  const filters = useFilters();
  const backups = useCall<BackupFile[]>("backup_list");
  const [dataset, setDataset] = useState<Dataset>("sessions");
  const [format, setFormat] = useState<DataFormat>("csv");
  const [scope, setScope] = useState<"view" | "all">("view");
  const [msg, setMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [restore, setRestore] = useState<string | null>(null);
  const [wipe, setWipe] = useState(false);
  const [confirmText, setConfirmText] = useState("");

  const run = async (fn: () => Promise<string | null>) => {
    setBusy(true);
    setMsg(null);
    try {
      const text = await fn();
      if (text) setMsg({ ok: true, text });
    } catch (e) {
      setMsg({ ok: false, text: t("data.failed", { error: e instanceof Error ? e.message : String(e) }) });
    } finally {
      setBusy(false);
    }
  };

  const doExport = () =>
    run(async () => {
      const name = `myaistats-${dataset}.${format}`;
      const args = { dataset, format, all: scope === "all", filters };
      if (isTauri) {
        const path = await pickSavePath(name);
        if (!path) return null;
        const r = await call<ExportResult>("data_export", { ...args, path });
        return t("data.exported", { count: r.rows, n: fmtCompact(r.rows), size: fmtBytes(r.bytes) });
      }
      const r = await call<ExportResult>("data_export", args);
      await saveFile(name, new Blob([r.content ?? ""], { type: format === "csv" ? "text/csv" : "application/json" }));
      return t("data.exported", { count: r.rows, n: fmtCompact(r.rows), size: fmtBytes(r.bytes) });
    });

  const doBackup = () =>
    run(async () => {
      const r = await call<{ path: string; bytes: number }>("backup_create");
      await backups.refetch();
      return t("data.backupDone", { size: fmtBytes(r.bytes) });
    });

  const doRestore = (path: string) =>
    run(async () => {
      await call("backup_restore", { path });
      setRestore(null);
      await qc.invalidateQueries();
      return t("data.restored");
    });

  const doWipe = () =>
    run(async () => {
      await call("wipe_all");
      setWipe(false);
      setConfirmText("");
      await qc.invalidateQueries();
      return t("data.wiped");
    });

  const confirmWord = t("data.wipe.word");

  return (
    <Card id="data">
      <CardHeader title={<span className="inline-flex items-center gap-1.5"><Database size={14} className="text-fg-3" />{t("data.title")}</span>} />
      <div className="divide-y divide-line px-5 pb-2 pt-1">
        <Field label={t("settings.exportHideProjects")} hint={t("settings.exportHideProjectsHint")}>
          <Switch
            checked={s?.exportHideProjects ?? false}
            onChange={(v) => s && save.mutate({ ...s, exportHideProjects: v })}
            label={t("settings.exportHideProjects")}
          />
        </Field>

        <Field label={t("data.export.title")} hint={t("data.export.hint")}>
          <div className="flex flex-wrap items-center justify-end gap-2">
            <Select aria-label={t("data.export.dataset")} value={dataset} onChange={(e) => setDataset(e.target.value as Dataset)} data-testid="export-dataset">
              {(["events", "sessions", "daily", "limit_windows", "resets"] as Dataset[]).map((d) => (
                <option key={d} value={d}>
                  {t(`data.export.datasets.${d}`)}
                </option>
              ))}
            </Select>
            <Segmented
              size="sm"
              value={format}
              onChange={setFormat}
              ariaLabel={t("data.export.format")}
              options={[
                { value: "csv", label: "CSV" },
                { value: "json", label: "JSON" },
              ]}
            />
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
            <Button size="sm" onClick={doExport} disabled={busy || !filters} data-testid="export-data">
              <Download size={13} /> {t("data.export.button")}
            </Button>
          </div>
        </Field>

        <Field label={t("data.backup.title")} hint={t("data.backup.hint")}>
          <div className="flex flex-wrap justify-end gap-2">
            <Button size="sm" onClick={doBackup} disabled={busy} data-testid="backup-now">
              <DatabaseBackup size={13} /> {t("data.backup.now")}
            </Button>
            {isTauri && (
              <Button
                size="sm"
                variant="ghost"
                disabled={busy}
                onClick={async () => {
                  const p = await pickFile(["db", "sqlite"]);
                  if (p) setRestore(p);
                }}
              >
                <FolderOpen size={13} /> {t("data.backup.fromFile")}
              </Button>
            )}
          </div>
        </Field>
        {(backups.data?.length ?? 0) > 0 && (
          <div className="py-3" data-testid="backup-list">
            <div className="mb-2 flex items-center gap-1.5 text-xs text-fg-3">
              <History size={12} /> {t("data.backup.list")}
            </div>
            <ul className="space-y-1">
              {backups.data!.slice(0, 6).map((b) => (
                <li key={b.path} className="flex items-center justify-between gap-3 rounded-lg px-2 py-1.5 text-xs hover:bg-surface-2">
                  <span className="min-w-0 truncate font-mono text-[11px] text-fg-2" title={b.path}>
                    {b.name}
                  </span>
                  <span className="flex shrink-0 items-center gap-3 text-fg-3">
                    <span>{fmtBytes(b.bytes)}</span>
                    <span>{fmtRelative(b.modified)}</span>
                    <Button size="sm" variant="ghost" disabled={busy} onClick={() => setRestore(b.path)}>
                      {t("data.backup.restore")}
                    </Button>
                  </span>
                </li>
              ))}
            </ul>
          </div>
        )}

        <Field label={t("data.wipe.title")} hint={t("data.wipe.hint")}>
          <Button size="sm" variant="danger" onClick={() => setWipe(true)} disabled={busy} data-testid="wipe-open">
            <Trash2 size={13} /> {t("data.wipe.button")}
          </Button>
        </Field>
        {msg && (
          <p className={msg.ok ? "py-2 text-xs text-good" : "py-2 text-xs text-bad"} data-testid="data-msg">
            {msg.text}
          </p>
        )}
      </div>

      {restore && (
        <Dialog
          open
          onOpenChange={(o) => !o && setRestore(null)}
          title={t("data.restoreDialog.title")}
          description={t("data.restoreDialog.body")}
          footer={
            <>
              <Button variant="ghost" onClick={() => setRestore(null)}>
                {t("common.cancel")}
              </Button>
              <Button variant="primary" disabled={busy} onClick={() => doRestore(restore)} data-testid="restore-confirm">
                {t("data.backup.restore")}
              </Button>
            </>
          }
        >
          <p className="break-all font-mono text-[11px] text-fg-2">{restore}</p>
        </Dialog>
      )}

      {wipe && (
        <Dialog
          open
          onOpenChange={(o) => {
            if (!o) {
              setWipe(false);
              setConfirmText("");
            }
          }}
          title={t("data.wipe.dialogTitle")}
          description={t("data.wipe.dialogBody")}
          footer={
            <>
              <Button variant="ghost" onClick={() => setWipe(false)}>
                {t("common.cancel")}
              </Button>
              <Button
                variant="danger"
                disabled={busy || confirmText.trim().toLowerCase() !== confirmWord.toLowerCase()}
                onClick={doWipe}
                data-testid="wipe-confirm"
              >
                {t("data.wipe.button")}
              </Button>
            </>
          }
        >
          <ul className="mb-3 space-y-1.5 text-[13px] leading-relaxed text-fg-2">
            {(t("data.wipe.points", { returnObjects: true }) as string[]).map((line) => (
              <li key={line} className="flex gap-2">
                <span className="mt-2 h-1 w-1 shrink-0 rounded-full bg-bad" />
                {line}
              </li>
            ))}
          </ul>
          <label className="block text-xs text-fg-3">
            {t("data.wipe.type", { word: confirmWord })}
            <Input className="mt-1.5" value={confirmText} onChange={(e) => setConfirmText(e.target.value)} aria-label={t("data.wipe.type", { word: confirmWord })} data-testid="wipe-input" />
          </label>
        </Dialog>
      )}
    </Card>
  );
}

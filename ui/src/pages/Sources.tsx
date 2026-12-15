import { AlertTriangle, CheckCircle2, ChevronRight, CircleDashed, FileUp, FolderPlus, RefreshCw, Trash2, X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { PageHeader } from "@/components/layout/AppShell";
import { InteropCard } from "@/components/Interop";
import { PluginsCard } from "@/components/Plugins";
import { Card, Grid } from "@/components/ui/card";
import { Badge, Dot, Input, Select, Skeleton, Switch } from "@/components/ui/misc";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/overlay";
import { useAction, useCall } from "@/hooks/api";
import { isTauri, pickFile, pickFolder, call } from "@/lib/api";
import { fmtCompact, fmtRelative, fmtTokens } from "@/lib/format";
import { toolColor } from "@/lib/tools";
import { useUiStore } from "@/store/ui";
import { cn } from "@/lib/cn";
import type { SourceInfo } from "@/bindings/SourceInfo";
import type { Preview } from "@/bindings/Preview";
import type { Mapping } from "@/bindings/Mapping";
import type { ImportReport } from "@/bindings/ImportReport";

type Status = "active" | "found" | "missing" | "off" | "error";

function status(s: SourceInfo): Status {
  if (!s.enabled) return "off";
  if (s.errors.length > 0 && s.events === 0) return "error";
  if (s.events > 0) return "active";
  if (s.roots.some((r) => r.exists)) return "found";
  return "missing";
}

export default function Sources() {
  const { t } = useTranslation();
  const src = useCall<SourceInfo[]>("sources");
  const scan = useAction("scan");
  const scanning = useUiStore((s) => s.scanning);
  const [importing, setImporting] = useState(false);
  const list = src.data ?? [];
  const order: Status[] = ["active", "error", "found", "missing", "off"];
  const sorted = [...list].sort((a, b) => order.indexOf(status(a)) - order.indexOf(status(b)) || b.tokens - a.tokens);
  const active = list.filter((s) => status(s) === "active").length;

  return (
    <>
      <PageHeader
        title={t("sources.title")}
        subtitle={src.data ? t("sources.subtitle", { active, total: list.length }) : undefined}
        right={
          <>
            <Button onClick={() => setImporting(true)}>
              <FileUp size={14} />
              {t("sources.import.button")}
            </Button>
            <Button variant="primary" onClick={() => scan.mutate({})} disabled={scanning || scan.isPending}>
              <RefreshCw size={14} className={scanning || scan.isPending ? "animate-spin" : ""} />
              {t("scan.rescan")}
            </Button>
          </>
        }
      />
      <Grid className="grid-cols-1">
        {!src.data
          ? Array.from({ length: 6 }, (_, i) => <Skeleton key={i} className="h-14 rounded-2xl" />)
          : sorted.map((s) => <SourceRow key={s.id} s={s} />)}
      </Grid>
      <InteropCard />
      <PluginsCard />
      <p className="mt-6 max-w-3xl text-xs leading-relaxed text-fg-3">{t("sources.readOnly")}</p>
      {importing && <ImportDialog onClose={() => setImporting(false)} />}
    </>
  );
}

function SourceRow({ s }: { s: SourceInfo }) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [adding, setAdding] = useState(false);
  const toggle = useAction<{ source: string; enabled: boolean }>("source_set_enabled", ["sources"]);
  const removePath = useAction<{ source: string; path: string }>("source_remove_path", ["sources"]);
  const forget = useAction<{ source: string }>("source_forget");
  const st = status(s);
  const icon = {
    active: <CheckCircle2 size={15} className="text-good" />,
    found: <CircleDashed size={15} className="text-fg-2" />,
    missing: <CircleDashed size={15} className="text-fg-3" />,
    off: <X size={15} className="text-fg-3" />,
    error: <AlertTriangle size={15} className="text-serious" />,
  }[st];
  const hint = t(`sources.hints.${s.id}`, { defaultValue: "" });
  return (
    <Card className={cn("overflow-hidden", st === "off" && "opacity-60")}>
      <div className="flex items-center gap-3 px-4 py-3">
        <button onClick={() => setOpen((o) => !o)} className="flex min-w-0 flex-1 items-center gap-3 text-left" aria-expanded={open}>
          <motion.span animate={{ rotate: open ? 90 : 0 }} className="text-fg-3">
            <ChevronRight size={14} />
          </motion.span>
          <Dot color={toolColor(s.id)} className="h-2.5 w-2.5" />
          <span className="truncate text-[13px] font-medium">{s.name}</span>
          {s.beta && <Badge tone="accent">{t("sources.beta")}</Badge>}
          {s.importOnly && <Badge>{t("sources.importOnly")}</Badge>}
          {s.subscriptionBilled && <Badge>{t("sources.subscription")}</Badge>}
        </button>
        <span className="hidden items-center gap-1.5 text-xs text-fg-2 md:inline-flex">
          {icon}
          {t(`sources.status.${st}`)}
        </span>
        <span className="tabular hidden w-24 text-right text-xs text-fg-2 lg:block">{s.events > 0 ? fmtTokens(s.tokens) : "—"}</span>
        <span className="hidden w-28 text-right text-[11px] text-fg-3 lg:block">{s.lastEventTs ? fmtRelative(s.lastEventTs) : ""}</span>
        <Switch checked={s.enabled} onChange={(v) => toggle.mutate({ source: s.id, enabled: v })} label={t("sources.enabled")} disabled={s.id.startsWith("custom:")} />
      </div>
      <AnimatePresence initial={false}>
        {open && (
          <motion.div initial={{ height: 0, opacity: 0 }} animate={{ height: "auto", opacity: 1 }} exit={{ height: 0, opacity: 0 }} className="overflow-hidden">
            <div className="space-y-4 border-t border-line px-5 py-4 text-xs">
              {hint && <p className="max-w-3xl leading-relaxed text-fg-2">{hint}</p>}
              <div className="grid grid-cols-2 gap-3 md:grid-cols-4">
                <Stat label={t("sources.files")} value={fmtCompact(s.files)} />
                <Stat label={t("common.events")} value={fmtCompact(s.events)} />
                <Stat label={t("common.tokens")} value={fmtTokens(s.tokens)} />
                <Stat label={t("sources.lastScan")} value={s.lastScan ? t("sources.parsed", { n: s.lastScan.filesParsed, seen: s.lastScan.filesSeen }) : "—"} />
              </div>
              {s.roots.length > 0 && (
                <div>
                  <div className="mb-1.5 text-fg-3">{t("sources.paths")}</div>
                  <div className="space-y-1">
                    {s.roots.map((r) => (
                      <div key={r.path + r.machine} className="flex items-center gap-2 font-mono text-[11px]">
                        <span className={cn("h-1.5 w-1.5 rounded-full", r.exists ? "bg-good" : "bg-fg-3/40")} />
                        <span className={cn("truncate", r.exists ? "text-fg-2" : "text-fg-3")}>{r.path}</span>
                        {r.machine && <Badge>{r.machine}</Badge>}
                        {r.userAdded && (
                          <button className="ml-auto text-fg-3 hover:text-bad" aria-label={t("common.delete")} onClick={() => removePath.mutate({ source: s.id, path: r.path })}>
                            <Trash2 size={12} />
                          </button>
                        )}
                      </div>
                    ))}
                  </div>
                </div>
              )}
              {s.lastScan?.warnings.map((w) => (
                <p key={w} className="text-warn">
                  {w}
                </p>
              ))}
              {s.lastScan?.usedSqliteCopy && <p className="text-fg-3">{t("sources.sqliteCopy")}</p>}
              {s.errors.length > 0 && (
                <div className="rounded-xl border border-serious/30 bg-serious/5 p-3">
                  <div className="mb-1.5 font-medium text-serious">{t("sources.errors", { n: s.errors.length })}</div>
                  {s.errors.slice(0, 5).map((e) => (
                    <div key={e.path} className="truncate font-mono text-[11px] text-fg-2" title={`${e.path}\n${e.message}`}>
                      {e.message} — {e.path}
                    </div>
                  ))}
                </div>
              )}
              <div className="flex flex-wrap gap-2">
                {!s.importOnly && (
                  <Button size="sm" onClick={() => setAdding(true)}>
                    <FolderPlus size={13} />
                    {t("sources.addPath")}
                  </Button>
                )}
                {s.events > 0 && (
                  <Button size="sm" variant="danger" onClick={() => window.confirm(t("sources.forgetConfirm", { name: s.name })) && forget.mutate({ source: s.id })}>
                    <Trash2 size={13} />
                    {t("sources.forget")}
                  </Button>
                )}
              </div>
            </div>
          </motion.div>
        )}
      </AnimatePresence>
      {adding && <AddPathDialog source={s} onClose={() => setAdding(false)} />}
    </Card>
  );
}

function Stat({ label, value }: { label: string; value: string }) {
  return (
    <div className="rounded-lg border border-line bg-bg-elev px-3 py-2">
      <div className="text-[11px] text-fg-3">{label}</div>
      <div className="mt-0.5 truncate font-medium">{value}</div>
    </div>
  );
}

function AddPathDialog({ source, onClose }: { source: SourceInfo; onClose: () => void }) {
  const { t } = useTranslation();
  const [path, setPath] = useState("");
  const [machine, setMachine] = useState("");
  const add = useAction<{ source: string; path: string; machine: string }>("source_add_path", ["sources"]);
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("sources.addPathTitle", { name: source.name })}
      description={t("sources.addPathBody")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button variant="primary" disabled={!path.trim()} onClick={() => add.mutate({ source: source.id, path: path.trim(), machine }, { onSuccess: onClose })}>
            {t("common.add")}
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        <div className="flex gap-2">
          <Input value={path} onChange={(e) => setPath(e.target.value)} placeholder="~/backup/.claude/projects" className="font-mono" />
          {isTauri && (
            <Button onClick={async () => setPath((await pickFolder()) ?? path)}>
              {t("common.browse")}
            </Button>
          )}
        </div>
        <label className="block text-xs text-fg-3">
          {t("sources.machine")}
          <Input className="mt-1" value={machine} onChange={(e) => setMachine(e.target.value)} placeholder={t("sources.machinePlaceholder")} />
        </label>
      </div>
    </Dialog>
  );
}

const FIELDS: (keyof Mapping)[] = ["date", "model", "input", "output", "reasoning", "cache_read", "cache_write", "cost", "session", "project"];

function ImportDialog({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation();
  const [path, setPath] = useState("");
  const [preview, setPreview] = useState<Preview | null>(null);
  const [mapping, setMapping] = useState<Mapping | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [report, setReport] = useState<ImportReport | null>(null);
  const run = useAction<{ path: string; mapping: Mapping }, ImportReport>("import_file");
  const load = async (p: string) => {
    setError(null);
    try {
      const pv = await call<Preview>("import_preview", { path: p });
      setPreview(pv);
      setMapping(pv.suggested);
    } catch (e) {
      setError(String(e));
    }
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("sources.import.title")}
      description={t("sources.import.body")}
      className="w-[min(680px,94vw)]"
      footer={
        report ? (
          <Button variant="primary" onClick={onClose}>
            {t("common.done")}
          </Button>
        ) : (
          <>
            <Button variant="ghost" onClick={onClose}>
              {t("common.cancel")}
            </Button>
            <Button
              variant="primary"
              disabled={!mapping || !mapping.date || !mapping.model || !mapping.tool_name.trim() || run.isPending}
              onClick={() => mapping && run.mutate({ path, mapping }, { onSuccess: (r) => setReport(r), onError: (e) => setError(String(e)) })}
            >
              {t("sources.import.run")}
            </Button>
          </>
        )
      }
    >
      {report ? (
        <p className="text-[13px]">{t("sources.import.done", { inserted: report.inserted, rows: report.rows, skipped: report.skipped })}</p>
      ) : (
        <div className="space-y-4">
          <div className="flex gap-2">
            <Input value={path} onChange={(e) => setPath(e.target.value)} placeholder="/path/to/usage.csv" className="font-mono" />
            {isTauri && (
              <Button
                onClick={async () => {
                  const p = await pickFile(["csv", "json"]);
                  if (p) {
                    setPath(p);
                    void load(p);
                  }
                }}
              >
                {t("common.browse")}
              </Button>
            )}
            <Button onClick={() => load(path)} disabled={!path.trim()}>
              {t("sources.import.preview")}
            </Button>
          </div>
          {error && <p className="text-xs text-bad">{error}</p>}
          {preview && mapping && (
            <>
              <label className="block text-xs text-fg-3">
                {t("sources.import.toolName")}
                <Input className="mt-1" value={mapping.tool_name} onChange={(e) => setMapping({ ...mapping, tool_name: e.target.value })} placeholder="Windsurf" />
              </label>
              <div className="grid grid-cols-2 gap-2.5 md:grid-cols-3">
                {FIELDS.map((f) => (
                  <label key={f} className="text-xs text-fg-3">
                    {t(`sources.import.fields.${f}`)}
                    <Select className="mt-1 w-full" value={(mapping[f] as string | null) ?? ""} onChange={(e) => setMapping({ ...mapping, [f]: e.target.value || null })}>
                      <option value="">—</option>
                      {preview.columns.map((c) => (
                        <option key={c} value={c}>
                          {c}
                        </option>
                      ))}
                    </Select>
                  </label>
                ))}
              </div>
              <label className="flex items-center gap-2 text-xs text-fg-2">
                <input type="checkbox" checked={mapping.input_includes_cache} onChange={(e) => setMapping({ ...mapping, input_includes_cache: e.target.checked })} />
                {t("sources.import.includesCache")}
              </label>
              <div className="max-h-40 overflow-auto rounded-lg border border-line">
                <table className="tabular w-full text-[11px]">
                  <thead className="sticky top-0 bg-surface-2 text-fg-3">
                    <tr>
                      {preview.columns.map((c) => (
                        <th key={c} className="px-2 py-1.5 text-left font-medium">
                          {c}
                        </th>
                      ))}
                    </tr>
                  </thead>
                  <tbody>
                    {preview.rows.slice(0, 8).map((r, i) => (
                      <tr key={i} className="border-t border-line">
                        {r.map((v, j) => (
                          <td key={j} className="max-w-[160px] truncate px-2 py-1 text-fg-2">
                            {v}
                          </td>
                        ))}
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </>
          )}
        </div>
      )}
    </Dialog>
  );
}

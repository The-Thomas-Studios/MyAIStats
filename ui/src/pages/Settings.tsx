import { Building2, FileText, GitCommitHorizontal, Pencil, Plus, RefreshCw, ShieldCheck, Trash2 } from "lucide-react";
import { AccountsSettings } from "@/components/Accounts";
import { LocalProxyDetails } from "@/components/LocalModels";
import { PhoneDetails } from "@/components/PhoneView";
import { UpdateSettingsRow } from "@/components/Update";
import { useUiStore } from "@/store/ui";
import { useEffect, useMemo, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { useLocation } from "react-router-dom";
import { LANGUAGES, LANGUAGE_NAMES } from "@/i18n";
import { PageHeader } from "@/components/layout/AppShell";
import { Card, CardHeader, Grid } from "@/components/ui/card";
import { Field, Input, Select, Skeleton, Switch } from "@/components/ui/misc";
import { Segmented } from "@/components/ui/segmented";
import { Button } from "@/components/ui/button";
import { Dialog } from "@/components/ui/overlay";
import { TagManager } from "@/components/Tags";
import type { SyncReport } from "@/bindings/SyncReport";
import { isTauri, pickFolder } from "@/lib/api";
import { useAction, useAppInfo, useCall, useSaveSettings, useSettings } from "@/hooks/api";
import { fmtCompact, fmtRelative, weekdayName } from "@/lib/format";
import { StatuslineHelpers } from "@/components/StatuslineSettings";
import { McpSettings } from "@/components/McpSettings";
import { DataSettings } from "@/components/DataSettings";
import { CardSettings } from "@/components/CardSettings";
import { AccentPicker, ThemePicker } from "@/components/ThemePicker";
import type { AppSettings } from "@/bindings/AppSettings";
import type { CostMode } from "@/bindings/CostMode";
import type { PriceOverride } from "@/bindings/PriceOverride";
import type { Price } from "@/bindings/Price";
import type { Resolved } from "@/bindings/Resolved";
import type { RefreshOutcome } from "@/bindings/RefreshOutcome";

type OptIn = "claudeOauthLimits" | "claudeCloudSessions" | "antigravityRpc" | "codexCloudTasks" | "updateCheck" | "localOllama" | "localLmstudio" | "phoneView";
const CURRENCIES = ["USD", "EUR", "GBP", "RUB", "JPY", "CNY", "INR", "BRL", "CAD", "AUD", "CHF", "PLN", "TRY", "KZT", "UAH"];

export default function Settings() {
  const { t, i18n } = useTranslation();
  const s = useSettings().data;
  const save = useSaveSettings();
  const info = useAppInfo().data;
  const [consent, setConsent] = useState<OptIn | null>(null);
  const setTour = useUiStore((st) => st.setTour);
  const sync = useAction<Record<string, never>, SyncReport>("git_sync");
  const set = (patch: Partial<AppSettings>) => s && save.mutate({ ...s, ...patch });
  const zones = useMemo(() => {
    try {
      return (Intl as unknown as { supportedValuesOf: (k: string) => string[] }).supportedValuesOf("timeZone");
    } catch {
      return [];
    }
  }, []);

  const ready = s != null;
  const { hash } = useLocation();
  useEffect(() => {
    const anchor = /^#([a-z]+)$/.exec(hash)?.[1];
    if (ready && anchor) setTimeout(() => document.getElementById(anchor)?.scrollIntoView({ behavior: "smooth", block: "start" }), 50);
  }, [ready, hash]);

  if (!s) return <Skeleton className="h-96 rounded-2xl" />;

  return (
    <>
      <PageHeader title={t("settings.title")} subtitle={t("settings.subtitle")} />
      <Grid className="grid-cols-1 xl:grid-cols-2">
        <Section id="appearance" title={t("settings.appearance")}>
          <Field label={t("settings.language")}>
            <Select aria-label={t("settings.language")} value={s.language} onChange={(e) => set({ language: e.target.value })} className="w-44">
              <option value="system">{t("settings.system")}</option>
              {LANGUAGES.map((l) => (
                <option key={l} value={l}>
                  {LANGUAGE_NAMES[l]}
                </option>
              ))}
            </Select>
          </Field>
          <Field label={t("settings.theme")}>
            <ThemePicker value={s.theme} onChange={(v) => set({ theme: v })} />
          </Field>
          <Field label={t("settings.accent")} hint={t("settings.accentHint")}>
            <AccentPicker value={s.accent} onChange={(v) => set({ accent: v })} />
          </Field>
          <Field label={t("incognito.label")} hint={t("incognito.hint")}>
            <Switch checked={s.incognito} onChange={(v) => set({ incognito: v })} label={t("incognito.label")} />
          </Field>
          <Field label={t("settings.reduceMotion")} hint={t("settings.reduceMotionHint")}>
            <Switch checked={s.reduceMotion} onChange={(v) => set({ reduceMotion: v })} label={t("settings.reduceMotion")} />
          </Field>
        </Section>

        <Section id="time" title={t("settings.timeMoney")}>
          <Field label={t("settings.timezone")} hint={t("settings.timezoneHint", { tz: info?.timezone ?? "" })}>
            <Select value={s.timezone} onChange={(e) => set({ timezone: e.target.value })} className="w-52">
              <option value="">{t("settings.system")}</option>
              {zones.map((z) => (
                <option key={z} value={z}>
                  {z}
                </option>
              ))}
            </Select>
          </Field>
          <Field label={t("settings.weekStart")}>
            <Segmented
              value={s.weekStartsMonday ? "mon" : "sun"}
              onChange={(v) => set({ weekStartsMonday: v === "mon" })}
              options={[
                { value: "mon", label: t("settings.monday") },
                { value: "sun", label: t("settings.sunday") },
              ]}
            />
          </Field>
          <Field label={t("settings.currency")} hint={t("settings.currencyHint")}>
            <div className="flex items-center gap-2">
              <Select value={s.currency} onChange={(e) => set({ currency: e.target.value, currencyRate: e.target.value === "USD" ? 1 : s.currencyRate })}>
                {CURRENCIES.map((c) => (
                  <option key={c}>{c}</option>
                ))}
              </Select>
              {s.currency !== "USD" && <RateInput value={s.currencyRate} onChange={(v) => set({ currencyRate: v })} label={t("settings.rate", { c: s.currency })} />}
            </div>
          </Field>
          <Field label={t("settings.costMode")} hint={t(`tokens.modeHint.${s.costMode}`)}>
            <Segmented<CostMode>
              value={s.costMode}
              onChange={(m) => set({ costMode: m })}
              options={(["api", "reported", "best"] as CostMode[]).map((m) => ({ value: m, label: t(`tokens.modes.${m}`) }))}
            />
          </Field>
        </Section>

        <Section id="notifications" title={t("settings.notifications")}>
          <Field label={t("settings.notifyLimits")}>
            <Switch checked={s.notifyLimits} onChange={(v) => set({ notifyLimits: v })} label={t("settings.notifyLimits")} />
          </Field>
          <Field label={t("settings.threshold")}>
            <div className="flex items-center gap-2">
              <input
                type="range"
                min={50}
                max={100}
                step={5}
                value={s.limitThreshold}
                onChange={(e) => set({ limitThreshold: Number(e.target.value) })}
                className="w-32 accent-[var(--accent)]"
                aria-label={t("settings.threshold")}
              />
              <span className="tabular w-10 text-right text-xs">{s.limitThreshold}%</span>
            </div>
          </Field>
          <Field label={t("settings.etaLead")} hint={t("settings.etaLeadHint")}>
            <div className="flex flex-wrap items-center gap-x-4 gap-y-2 text-xs">
              <label className="flex items-center gap-2">
                <span className="text-fg-3">{t("settings.eta5h")}</span>
                <Select value={s.etaLead5hMinutes} onChange={(e) => set({ etaLead5hMinutes: Number(e.target.value) })} data-testid="eta-5h" aria-label={t("settings.eta5h")}>
                  {[0, 15, 30, 60, 120].map((m) => (
                    <option key={m} value={m}>
                      {m === 0 ? t("settings.etaOff") : t("settings.etaMinutes", { count: m })}
                    </option>
                  ))}
                </Select>
              </label>
              <label className="flex items-center gap-2">
                <span className="text-fg-3">{t("settings.etaWeekly")}</span>
                <Select value={s.etaLeadWeeklyHours} onChange={(e) => set({ etaLeadWeeklyHours: Number(e.target.value) })} data-testid="eta-weekly" aria-label={t("settings.etaWeekly")}>
                  {[0, 3, 6, 12, 24, 48].map((h) => (
                    <option key={h} value={h}>
                      {h === 0 ? t("settings.etaOff") : t("settings.etaHours", { count: h })}
                    </option>
                  ))}
                </Select>
              </label>
            </div>
          </Field>
          <Field label={t("settings.notifyBudgets")}>
            <Switch checked={s.notifyBudgets} onChange={(v) => set({ notifyBudgets: v })} label={t("settings.notifyBudgets")} />
          </Field>
          <Field label={t("settings.notifyResets")}>
            <Switch checked={s.notifyResets} onChange={(v) => set({ notifyResets: v })} label={t("settings.notifyResets")} />
          </Field>
          <Field label={t("settings.notifySavedResets")} hint={t("settings.notifySavedResetsHint")}>
            <Switch checked={s.notifySavedResets} onChange={(v) => set({ notifySavedResets: v })} label={t("settings.notifySavedResets")} />
          </Field>
          <Field label={t("settings.resetHint")} hint={t("settings.resetHintHint")}>
            <div className="flex items-center gap-2">
              <input
                type="range"
                min={50}
                max={100}
                step={5}
                value={s.resetHintPct}
                onChange={(e) => set({ resetHintPct: Number(e.target.value) })}
                className="w-32 accent-[var(--accent)]"
                aria-label={t("settings.resetHint")}
                data-testid="reset-hint-pct"
              />
              <span className="tabular w-10 text-right text-xs">{s.resetHintPct}%</span>
            </div>
          </Field>
          <Field label={t("settings.notifyAnomalies")} hint={t("settings.notifyAnomaliesHint")}>
            <Switch checked={s.notifyAnomalies} onChange={(v) => set({ notifyAnomalies: v })} label={t("settings.notifyAnomalies")} />
          </Field>
          <Field label={t("settings.anomalyMin")} hint={t("settings.anomalyMinHint")}>
            <NumInput value={s.anomalyMinUsd} min={0} onChange={(v) => set({ anomalyMinUsd: v })} label={t("settings.anomalyMin")} />
          </Field>
          <Field label={t("settings.notifyContext")} hint={t("settings.notifyContextHint")}>
            <Switch checked={s.notifyContext} onChange={(v) => set({ notifyContext: v })} label={t("settings.notifyContext")} />
          </Field>
          <Field label={t("settings.notifyAchievements")}>
            <Switch checked={s.notifyAchievements} onChange={(v) => set({ notifyAchievements: v })} label={t("settings.notifyAchievements")} />
          </Field>
          <Field label={t("settings.notifySessionEnd")} hint={t("settings.notifySessionEndHint")}>
            <Switch checked={s.notifySessionEnd} onChange={(v) => set({ notifySessionEnd: v })} label={t("settings.notifySessionEnd")} />
          </Field>
          <Field label={t("settings.sessionEndMin")} hint={t("settings.sessionEndMinHint")}>
            <NumInput value={s.sessionEndMinMinutes} min={0} onChange={(v) => set({ sessionEndMinMinutes: Math.round(v) })} label={t("settings.sessionEndMin")} />
          </Field>
          <Field label={t("settings.contextPct")}>
            <div className="flex items-center gap-2">
              <input
                type="range"
                min={30}
                max={95}
                step={5}
                value={s.contextWarnPct}
                onChange={(e) => set({ contextWarnPct: Number(e.target.value) })}
                className="w-32 accent-[var(--accent)]"
                aria-label={t("settings.contextPct")}
              />
              <span className="tabular w-10 text-right text-xs">{s.contextWarnPct}%</span>
            </div>
          </Field>
          <Field label={t("settings.quietHours")} hint={t("settings.quietHoursHint")}>
            <div className="flex items-center gap-2">
              {s.quietHours && (
                <>
                  <HourSelect value={s.quietStart} onChange={(v) => set({ quietStart: v })} label={t("settings.quietFrom")} />
                  <span className="text-xs text-fg-3">–</span>
                  <HourSelect value={s.quietEnd} onChange={(v) => set({ quietEnd: v })} label={t("settings.quietTo")} />
                </>
              )}
              <Switch checked={s.quietHours} onChange={(v) => set({ quietHours: v })} label={t("settings.quietHours")} />
            </div>
          </Field>
          <Field label={t("settings.launchAtLogin")} hint={info?.portable ? t("portable.noAutostart") : undefined}>
            <Switch
              checked={s.launchAtLogin && !info?.portable}
              disabled={!!info?.portable}
              onChange={(v) => set({ launchAtLogin: v })}
              label={t("settings.launchAtLogin")}
            />
          </Field>
          <Field label={t("settings.closeToTray")}>
            <Switch checked={s.closeToTray} onChange={(v) => set({ closeToTray: v })} label={t("settings.closeToTray")} />
          </Field>
        </Section>

        <Section id="network" title={t("settings.network")} icon={<ShieldCheck size={14} className="text-good" />}>
          <p className="pb-2 pt-1 text-xs leading-relaxed text-fg-3">{t("settings.networkIntro")}</p>
          <Field label={t("settings.priceDownload")} hint={t("settings.priceDownloadHint")}>
            <Switch checked={s.priceDownload} onChange={(v) => set({ priceDownload: v })} label={t("settings.priceDownload")} />
          </Field>
          {(["claudeOauthLimits", "claudeCloudSessions", "antigravityRpc", "codexCloudTasks", "updateCheck", "localOllama", "localLmstudio", "phoneView"] as OptIn[]).map((k) => (
            <div key={k}>
              <Field label={t(`settings.optin.${k}.label`)} hint={t(`settings.optin.${k}.hint`)}>
                <Switch checked={s[k]} onChange={(v) => (v ? setConsent(k) : set({ [k]: false }))} label={t(`settings.optin.${k}.label`)} />
              </Field>
              {k === "localOllama" && <LocalProxyDetails source="ollama" />}
              {k === "localLmstudio" && <LocalProxyDetails source="lmstudio" />}
              {k === "phoneView" && <PhoneDetails />}
            </div>
          ))}
        </Section>
      </Grid>

      <Grid className="mt-4 grid-cols-1 xl:grid-cols-2">
        <Section id="statusline" title={t("settings.statusline")}>
          <p className="pb-2 pt-1 text-xs leading-relaxed text-fg-3">{t("statusline.intro")}</p>
          <StatuslineHelpers />
          <Field label={t("statusline.warnings")} hint={t("statusline.warningsHint")}>
            <Switch checked={s.statuslineWarnings} onChange={(v) => set({ statuslineWarnings: v })} label={t("statusline.warnings")} />
          </Field>
          <Field label={t("statusline.warnCost")} hint={t("statusline.warnCostHint")}>
            <NumInput value={s.statuslineWarnUsd} min={0} onChange={(v) => set({ statuslineWarnUsd: v })} label={t("statusline.warnCost")} />
          </Field>
        </Section>
        <Section id="mcp" title={t("settings.mcp")}>
          <p className="pb-2 pt-1 text-xs leading-relaxed text-fg-3">{t("mcp.intro")}</p>
          <McpSettings />
          <Field label={t("mcp.dayWarn")} hint={t("mcp.dayWarnHint")}>
            <NumInput value={s.dayWarnUsd} min={0} onChange={(v) => set({ dayWarnUsd: v })} label={t("mcp.dayWarn")} />
          </Field>
        </Section>
      </Grid>

      <Grid className="mt-4 grid-cols-1 xl:grid-cols-2">
        <Section id="git" title={t("settings.git.title")} icon={<GitCommitHorizontal size={14} className="text-fg-3" />}>
          <p className="pb-2 pt-1 text-xs leading-relaxed text-fg-3">{t("settings.git.intro")}</p>
          <Field label={t("settings.git.link")} hint={t("settings.git.linkHint")}>
            <Switch checked={s.gitLink} onChange={(v) => set({ gitLink: v })} label={t("settings.git.link")} />
          </Field>
          <Field label={t("settings.git.hide")} hint={t("settings.git.hideHint")}>
            <Switch checked={s.gitHideSubjects} disabled={!s.gitLink} onChange={(v) => set({ gitHideSubjects: v })} label={t("settings.git.hide")} />
          </Field>
          <Field label={t("settings.git.sync")} hint={sync.data ? t("settings.git.synced", { repos: sync.data.repos, commits: sync.data.commits, links: sync.data.links }) : t("settings.git.syncHint")}>
            <Button size="sm" disabled={!s.gitLink || sync.isPending} onClick={() => sync.mutate({})}>
              <RefreshCw size={13} className={sync.isPending ? "animate-spin" : undefined} />
              {t("settings.git.syncNow")}
            </Button>
          </Field>
        </Section>
        <Section id="savings" title={t("settings.savings.title")}>
          <p className="pb-2 pt-1 text-xs leading-relaxed text-fg-3">{t("settings.savings.intro")}</p>
          <Field label={t("settings.savings.output")} hint={t("settings.savings.outputHint")}>
            <NumInput value={s.savingsSimpleOutput} min={1} onChange={(v) => set({ savingsSimpleOutput: Math.round(v) })} label={t("settings.savings.output")} />
          </Field>
          <Field label={t("settings.savings.prompt")} hint={t("settings.savings.promptHint")}>
            <NumInput value={s.savingsSimplePrompt} min={1} onChange={(v) => set({ savingsSimplePrompt: Math.round(v) })} label={t("settings.savings.prompt")} />
          </Field>
        </Section>
      </Grid>

      <Grid className="mt-4 grid-cols-1 xl:grid-cols-2">
        <Section id="reports" title={t("settings.reports.title")} icon={<FileText size={14} className="text-fg-3" />}>
          <p className="pb-2 pt-1 text-xs leading-relaxed text-fg-3">{t("settings.reports.intro")}</p>
          <Field label={t("settings.reports.enabled")}>
            <Switch checked={s.weeklyReport} onChange={(v) => set({ weeklyReport: v })} label={t("settings.reports.enabled")} />
          </Field>
          <Field label={t("settings.reports.when")} hint={t("settings.reports.whenHint")}>
            <div className="flex items-center gap-2">
              <Select
                aria-label={t("settings.reports.day")}
                value={s.reportDay}
                onChange={(e) => set({ reportDay: Number(e.target.value) })}
                disabled={!s.weeklyReport}
                data-testid="report-day"
              >
                {Array.from({ length: 7 }, (_, d) => (
                  <option key={d} value={d}>
                    {weekdayName(d, i18n.language)}
                  </option>
                ))}
              </Select>
              <HourSelect value={s.reportHour} onChange={(v) => set({ reportHour: v })} label={t("settings.reports.hour")} />
            </div>
          </Field>
          <Field label={t("settings.reports.folder")} hint={t("settings.reports.folderHint")}>
            <FolderInput value={s.reportFolder} onChange={(v) => set({ reportFolder: v })} label={t("settings.reports.folder")} testid="report-folder" />
          </Field>
        </Section>
        <CardSettings />
        <Section id="city" title={t("settings.city.title")} icon={<Building2 size={14} className="text-fg-3" />}>
          <p className="pb-2 pt-1 text-xs leading-relaxed text-fg-3">{t("settings.city.intro")}</p>
          <Field label={t("settings.city.length")} hint={t("settings.city.lengthHint")}>
            <NumInput value={s.cityLengthMm} min={40} onChange={(v) => set({ cityLengthMm: Math.min(500, v) })} label={t("settings.city.length")} />
          </Field>
          <Field label={t("settings.city.yearText")}>
            <Switch checked={s.cityYearText} onChange={(v) => set({ cityYearText: v })} label={t("settings.city.yearText")} />
          </Field>
        </Section>
      </Grid>

      <Grid className="mt-4">
        <Card id="tags">
          <CardHeader title={t("tags.title")} subtitle={t("tags.subtitle")} />
          <div className="px-5 pb-5 pt-2">
            <TagManager />
          </div>
        </Card>
      </Grid>

      <Grid className="mt-4">
        <AccountsSettings />
      </Grid>

      <Grid className="mt-4">
        <Prices />
      </Grid>

      <Grid className="mt-4">
        <DataSettings />
      </Grid>

      <Grid className="mt-4">
        <Section id="about" title={t("settings.about")}>
          <Field label={t("settings.version")}>
            <span className="text-xs text-fg-2">{info?.version}</span>
          </Field>
          <Field label={t("update.title")} hint={t("update.hint")}>
            <UpdateSettingsRow />
          </Field>
          <Field label={t("tour.again")} hint={t("tour.againHint")}>
            <Button size="sm" onClick={() => setTour(true)} data-testid="tour-again">
              {t("tour.start")}
            </Button>
          </Field>
          <Field label={t("settings.database")} hint={t("settings.databaseHint")}>
            <span className="block max-w-md truncate font-mono text-[11px] text-fg-2" title={info?.dbPath}>
              {info?.dbPath}
            </span>
          </Field>
          <Field label={t("common.events")}>
            <span className="text-xs text-fg-2">{fmtCompact(info?.events ?? 0)}</span>
          </Field>
        </Section>
      </Grid>

      {consent && (
        <Dialog
          open
          onOpenChange={(o) => !o && setConsent(null)}
          title={t(`settings.optin.${consent}.label`)}
          description={t("settings.consent.intro")}
          footer={
            <>
              <Button variant="ghost" onClick={() => setConsent(null)}>
                {t("common.cancel")}
              </Button>
              <Button
                variant="primary"
                onClick={() => {
                  set({ [consent]: true });
                  setConsent(null);
                }}
              >
                {t("settings.consent.agree")}
              </Button>
            </>
          }
        >
          <ul className="space-y-2 text-[13px] leading-relaxed text-fg-2">
            {(t(`settings.optin.${consent}.consent`, { returnObjects: true }) as string[]).map((line) => (
              <li key={line} className="flex gap-2">
                <span className="mt-2 h-1 w-1 shrink-0 rounded-full bg-accent" />
                {line}
              </li>
            ))}
          </ul>
        </Dialog>
      )}
    </>
  );
}

function Section({ title, icon, children, id }: { title: string; icon?: ReactNode; children: ReactNode; id?: string }) {
  return (
    <Card id={id}>
      <CardHeader title={<span className="inline-flex items-center gap-1.5">{icon}{title}</span>} />
      <div className="divide-y divide-line px-5 pb-2 pt-1">{children}</div>
    </Card>
  );
}

/** A folder path: typed, or picked with the native dialog in the app. */
function FolderInput({ value, onChange, label, testid }: { value: string; onChange: (v: string) => void; label: string; testid?: string }) {
  const { t } = useTranslation();
  const [v, setV] = useState(value);
  useEffect(() => setV(value), [value]);
  return (
    <div className="flex items-center gap-2">
      <Input
        aria-label={label}
        className="w-56 font-mono text-[11px]"
        placeholder={t("settings.reports.folderNone")}
        value={v}
        onChange={(e) => setV(e.target.value)}
        onBlur={() => v.trim() !== value && onChange(v.trim())}
        data-testid={testid}
      />
      {isTauri && (
        <Button size="sm" onClick={() => void pickFolder().then((p) => p && onChange(p))}>
          {t("common.browse")}
        </Button>
      )}
    </div>
  );
}

function NumInput({ value, onChange, label, min }: { value: number; onChange: (v: number) => void; label: string; min?: number }) {
  const [v, setV] = useState(String(value));
  useEffect(() => setV(String(value)), [value]);
  return (
    <Input
      aria-label={label}
      className="w-24"
      type="number"
      step="any"
      min={min}
      value={v}
      onChange={(e) => setV(e.target.value)}
      onBlur={() => {
        const n = Number(v);
        if (Number.isFinite(n) && (min === undefined || n >= min) && n !== value) onChange(n);
      }}
    />
  );
}

function HourSelect({ value, onChange, label }: { value: number; onChange: (v: number) => void; label: string }) {
  return (
    <Select aria-label={label} value={value} onChange={(e) => onChange(Number(e.target.value))} className="w-20">
      {Array.from({ length: 24 }, (_, h) => (
        <option key={h} value={h}>
          {String(h).padStart(2, "0")}:00
        </option>
      ))}
    </Select>
  );
}

function RateInput({ value, onChange, label }: { value: number; onChange: (v: number) => void; label: string }) {
  const [v, setV] = useState(String(value));
  return (
    <Input
      aria-label={label}
      title={label}
      className="w-24"
      type="number"
      step="any"
      min={0}
      value={v}
      onChange={(e) => setV(e.target.value)}
      onBlur={() => Number(v) > 0 && onChange(Number(v))}
    />
  );
}

function Prices() {
  const { t } = useTranslation();
  const info = useAppInfo().data;
  const overrides = useCall<PriceOverride[]>("price_overrides");
  const refresh = useAction<{ force: boolean }, RefreshOutcome>("prices_refresh");
  const del = useAction<{ model: string }>("price_override_delete");
  const [edit, setEdit] = useState<{ model: string; price: Price } | null>(null);
  const perM = (v: number | null) => (v == null ? "—" : `$${(v * 1e6).toFixed(v * 1e6 < 1 ? 3 : 2)}`);
  return (
    <Card id="prices">
      <CardHeader
        title={t("settings.prices.title")}
        subtitle={t("settings.prices.status", {
          n: fmtCompact(info?.priceModels ?? 0),
          when: info?.pricesFetchedAt ? fmtRelative(info.pricesFetchedAt) : t("settings.prices.bundled"),
        })}
        right={
          <>
            <Button size="sm" onClick={() => refresh.mutate({ force: true })} disabled={refresh.isPending}>
              <RefreshCw size={13} className={refresh.isPending ? "animate-spin" : ""} />
              {t("settings.prices.refresh")}
            </Button>
            <Button size="sm" onClick={() => setEdit({ model: "", price: { provider: null, input: 0, output: 0, cache_read: null, cache_write: null, cache_write_1h: null, tier: null } })}>
              <Plus size={13} />
              {t("settings.prices.add")}
            </Button>
          </>
        }
      />
      <div className="p-5 pt-3">
        {info?.pricesError && <p className="mb-3 text-xs text-warn">{t("settings.prices.error", { e: info.pricesError })}</p>}
        {refresh.data && <p className="mb-3 text-xs text-fg-2">{t(`settings.prices.outcome.${refresh.data.status}`, { n: refresh.data.models })}</p>}
        {!overrides.data ? (
          <Skeleton className="h-16" />
        ) : overrides.data.length === 0 ? (
          <p className="text-xs text-fg-3">{t("settings.prices.noOverrides")}</p>
        ) : (
          <table className="tabular w-full text-xs">
            <thead className="text-fg-3">
              <tr>
                <th className="py-1.5 text-left font-medium">{t("common.model")}</th>
                <th className="py-1.5 text-right font-medium">{t("settings.prices.input")}</th>
                <th className="py-1.5 text-right font-medium">{t("settings.prices.output")}</th>
                <th className="py-1.5 text-right font-medium">{t("settings.prices.cacheRead")}</th>
                <th className="py-1.5 text-right font-medium">{t("settings.prices.cacheWrite")}</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {overrides.data.map((o) => (
                <tr key={o.model_key} className="border-t border-line">
                  <td className="py-2 font-mono">{o.model_key}</td>
                  <td className="py-2 text-right">{perM(o.price.input)}</td>
                  <td className="py-2 text-right">{perM(o.price.output)}</td>
                  <td className="py-2 text-right">{perM(o.price.cache_read)}</td>
                  <td className="py-2 text-right">{perM(o.price.cache_write)}</td>
                  <td className="py-2 text-right">
                    <Button variant="ghost" size="iconSm" aria-label={t("common.edit")} onClick={() => setEdit({ model: o.model_key, price: o.price })}>
                      <Pencil size={12} />
                    </Button>
                    <Button variant="ghost" size="iconSm" aria-label={t("common.delete")} onClick={() => del.mutate({ model: o.model_key })}>
                      <Trash2 size={12} />
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        <p className="mt-3 text-[11px] text-fg-3">{t("settings.prices.note")}</p>
      </div>
      {edit && <PriceDialog init={edit} onClose={() => setEdit(null)} />}
    </Card>
  );
}

function PriceDialog({ init, onClose }: { init: { model: string; price: Price }; onClose: () => void }) {
  const { t } = useTranslation();
  const [model, setModel] = useState(init.model);
  // Edited per million tokens.
  const toM = (v: number | null) => (v == null ? "" : String(+(v * 1e6).toFixed(6)));
  const [f, setF] = useState({ input: toM(init.price.input), output: toM(init.price.output), cacheRead: toM(init.price.cache_read), cacheWrite: toM(init.price.cache_write) });
  const lookup = useCall<{ resolved: Resolved | null; price: Price | null }>("price_lookup", { model }, model.trim().length > 2);
  const save = useAction<{ model: string; price: Price }>("price_override_set");
  const num = (s: string) => (s.trim() === "" ? null : Number(s) / 1e6);
  const valid = model.trim() && Number(f.input) >= 0 && Number(f.output) >= 0 && f.input !== "" && f.output !== "";
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("settings.prices.editTitle")}
      description={t("settings.prices.editBody")}
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            {t("common.cancel")}
          </Button>
          <Button
            variant="primary"
            disabled={!valid}
            onClick={() =>
              save.mutate(
                {
                  model: model.trim(),
                  price: { ...init.price, input: num(f.input) ?? 0, output: num(f.output) ?? 0, cache_read: num(f.cacheRead), cache_write: num(f.cacheWrite) },
                },
                { onSuccess: onClose },
              )
            }
          >
            {t("common.save")}
          </Button>
        </>
      }
    >
      <div className="space-y-3">
        <label className="block text-xs text-fg-3">
          {t("common.model")}
          <Input className="mt-1 font-mono" value={model} onChange={(e) => setModel(e.target.value)} placeholder="my-org/custom-model" disabled={!!init.model} />
        </label>
        {lookup.data?.resolved && (
          <p className="text-[11px] text-fg-3">{t("settings.prices.current", { key: lookup.data.resolved.key, how: lookup.data.resolved.how })}</p>
        )}
        <div className="grid grid-cols-2 gap-3">
          {(["input", "output", "cacheRead", "cacheWrite"] as const).map((k) => (
            <label key={k} className="text-xs text-fg-3">
              {t(`settings.prices.${k}`)}
              <Input className="mt-1" type="number" step="any" min={0} value={f[k]} onChange={(e) => setF({ ...f, [k]: e.target.value })} />
            </label>
          ))}
        </div>
      </div>
    </Dialog>
  );
}

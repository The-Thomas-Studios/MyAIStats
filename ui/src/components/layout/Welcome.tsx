import { AnimatePresence, motion } from "motion/react";
import { HardDrive, Lock, Radar } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useQueryClient } from "@tanstack/react-query";
import { Dialog } from "@/components/ui/overlay";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/misc";
import { useSaveSettings } from "@/hooks/api";
import { cn } from "@/lib/cn";
import { useUiStore } from "@/store/ui";
import type { AppSettings } from "@/bindings/AppSettings";

/** The settings the first step lets the user choose, grouped by what they reach. */
const GROUPS = [
  { key: "login", items: ["claudeOauthLimits", "claudeCloudSessions", "codexCloudTasks"] },
  { key: "internet", items: ["priceDownload", "updateCheck"] },
  { key: "local", items: ["antigravityRpc", "gitLink", "localOllama", "localLmstudio"] },
  { key: "lan", items: ["phoneView"] },
] as const;
type Choice = (typeof GROUPS)[number]["items"][number];
const CHOICES: Choice[] = GROUPS.flatMap((g) => [...g.items]);
/** Settings whose consent text (what is read, sent and kept) is shown in Settings before they turn on. */
const WITH_CONSENT = new Set<Choice>(["claudeOauthLimits", "claudeCloudSessions", "codexCloudTasks", "antigravityRpc", "updateCheck", "localOllama", "localLmstudio", "phoneView"]);

function label(t: (k: string) => string, k: Choice): { label: string; hint: string } {
  if (k === "priceDownload") return { label: t("settings.priceDownload"), hint: t("settings.priceDownloadHint") };
  if (k === "gitLink") return { label: t("settings.git.link"), hint: t("settings.git.linkHint") };
  return { label: t(`settings.optin.${k}.label`), hint: t(`settings.optin.${k}.hint`) };
}

function Row({ k, checked, initial, onChange }: { k: Choice; checked: boolean; initial: boolean; onChange: (v: boolean) => void }) {
  const { t } = useTranslation();
  const [details, setDetails] = useState(false);
  const { label: title, hint } = label(t, k);
  const consent = WITH_CONSENT.has(k) ? (t(`settings.optin.${k}.consent`, { returnObjects: true }) as string[]) : null;
  // Turning a setting on here is its consent, so what it reads and sends is shown right away.
  const turnedOn = checked && !initial;
  const open = consent && (details || turnedOn);
  return (
    <div className={cn("rounded-xl border border-line px-3 py-2.5 transition-colors", checked ? "bg-bg-elev" : "bg-transparent")} data-testid={`onboarding-${k}`}>
      <div className="flex items-start gap-3">
        <div className="min-w-0 flex-1">
          <div className="text-[13px] font-medium text-fg">{title}</div>
          <div className="mt-0.5 text-[11.5px] leading-relaxed text-fg-3">{hint}</div>
        </div>
        <Switch checked={checked} onChange={onChange} label={title} />
      </div>
      {consent && !turnedOn && (
        <button type="button" onClick={() => setDetails(!details)} className="mt-1 text-[11px] text-accent hover:underline">
          {t(details ? "onboarding.hideDetails" : "onboarding.details")}
        </button>
      )}
      <AnimatePresence initial={false}>
        {open && (
          <motion.ul
            initial={{ height: 0, opacity: 0 }}
            animate={{ height: "auto", opacity: 1 }}
            exit={{ height: 0, opacity: 0 }}
            className="mt-2 list-disc space-y-1 overflow-hidden pl-4 text-[11px] leading-relaxed text-fg-2"
          >
            {consent.map((line) => (
              <li key={line}>{line}</li>
            ))}
          </motion.ul>
        )}
      </AnimatePresence>
    </div>
  );
}

/**
 * First run: step 1 chooses what MyAIStats may do beyond reading local logs (network requests,
 * features that use a login, the git link); step 2 is a guided tour of the interface. Every
 * choice can be changed later in Settings, and a page that needs a feature that is off says so.
 */
export function Welcome({ settings }: { settings: AppSettings }) {
  const { t } = useTranslation();
  const save = useSaveSettings();
  const qc = useQueryClient();
  const setTour = useUiStore((s) => s.setTour);
  const [open, setOpen] = useState(true);
  const [choice, setChoice] = useState<Record<Choice, boolean>>(() => Object.fromEntries(CHOICES.map((k) => [k, settings[k]])) as Record<Choice, boolean>);

  const finish = async (tour: boolean) => {
    save.mutate({ ...settings, ...choice, onboarded: true });
    await qc.invalidateQueries();
    setOpen(false);
    if (tour) setTour(true);
  };

  const points = [
    { icon: Radar, key: "reads" },
    { icon: HardDrive, key: "local" },
    { icon: Lock, key: "text" },
  ];
  return (
    <Dialog
      open={open}
      onOpenChange={(v) => (v ? setOpen(true) : void finish(false))}
      title={t("welcome.title")}
      description={t("onboarding.intro")}
      className="w-[min(640px,94vw)]"
      footer={
        <>
          <span className="mr-auto self-center text-[11px] text-fg-3">{t("onboarding.later")}</span>
          <Button onClick={() => void finish(false)} data-testid="onboarding-skip-tour">
            {t("onboarding.noTour")}
          </Button>
          <Button variant="primary" onClick={() => void finish(true)} data-testid="onboarding-next">
            {t("onboarding.next")}
          </Button>
        </>
      }
    >
      <div className="max-h-[min(60vh,560px)] space-y-4 overflow-y-auto pr-1" data-testid="onboarding">
        <div className="grid grid-cols-3 gap-2">
          {points.map((p, i) => (
            <motion.div
              key={p.key}
              initial={{ opacity: 0, y: 4 }}
              animate={{ opacity: 1, y: 0 }}
              transition={{ delay: 0.05 + i * 0.05 }}
              className="rounded-xl border border-line bg-bg-elev p-2.5"
              title={t(`welcome.${p.key}.body`)}
            >
              <p.icon size={14} className="text-accent" />
              <div className="mt-1.5 text-[12px] font-medium leading-snug">{t(`welcome.${p.key}.title`)}</div>
            </motion.div>
          ))}
        </div>

        <p className="text-[11.5px] leading-relaxed text-fg-3">{t("welcome.network.body")}</p>

        {GROUPS.map((g) => (
          <section key={g.key} className="space-y-1.5">
            <h3 className="text-[13px] font-semibold text-fg">{t(`onboarding.groups.${g.key}.title`)}</h3>
            <p className="text-[11.5px] leading-relaxed text-fg-3">{t(`onboarding.groups.${g.key}.hint`)}</p>
            {g.items.map((k) => (
              <Row key={k} k={k} checked={choice[k]} initial={settings[k]} onChange={(v) => setChoice({ ...choice, [k]: v })} />
            ))}
          </section>
        ))}
      </div>
    </Dialog>
  );
}

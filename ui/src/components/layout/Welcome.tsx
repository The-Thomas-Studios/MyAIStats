import { motion } from "motion/react";
import { HardDrive, Lock, Radar, WifiOff } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Dialog } from "@/components/ui/overlay";
import { Button } from "@/components/ui/button";
import { useSaveSettings } from "@/hooks/api";
import type { AppSettings } from "@/bindings/AppSettings";

/** First-run note: what the app reads, and that nothing leaves the computer. */
export function Welcome({ settings }: { settings: AppSettings }) {
  const { t } = useTranslation();
  const save = useSaveSettings();
  const [open, setOpen] = useState(true);
  const done = () => {
    setOpen(false);
    save.mutate({ ...settings, onboarded: true });
  };
  const points = [
    { icon: Radar, key: "reads" },
    { icon: HardDrive, key: "local" },
    { icon: WifiOff, key: "network" },
    { icon: Lock, key: "text" },
  ];
  return (
    <Dialog
      open={open}
      onOpenChange={(v) => (v ? setOpen(true) : done())}
      title={t("welcome.title")}
      description={t("welcome.body")}
      footer={
        <Button variant="primary" onClick={done}>
          {t("welcome.start")}
        </Button>
      }
    >
      <div className="space-y-2.5">
        {points.map((p, i) => (
          <motion.div
            key={p.key}
            initial={{ opacity: 0, x: -6 }}
            animate={{ opacity: 1, x: 0 }}
            transition={{ delay: 0.1 + i * 0.06 }}
            className="flex gap-3 rounded-xl border border-line bg-bg-elev p-3"
          >
            <p.icon size={16} className="mt-0.5 shrink-0 text-accent" />
            <div>
              <div className="text-[13px] font-medium">{t(`welcome.${p.key}.title`)}</div>
              <div className="mt-0.5 text-xs leading-relaxed text-fg-3">{t(`welcome.${p.key}.body`)}</div>
            </div>
          </motion.div>
        ))}
      </div>
    </Dialog>
  );
}

import { motion } from "motion/react";
import type { LucideIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { PageHeader } from "@/components/layout/AppShell";
import { Card } from "@/components/ui/card";

/** Screens that arrive in a later release. */
export function ComingSoon({ k, icon: Icon }: { k: string; icon: LucideIcon }) {
  const { t } = useTranslation();
  return (
    <>
      <PageHeader title={t(`nav.${k}`)} />
      <Card initial="hidden" animate="show" className="relative overflow-hidden">
        <div className="pointer-events-none absolute inset-0 bg-[radial-gradient(600px_circle_at_50%_0%,var(--glow-1),transparent_60%)]" />
        <div className="relative flex flex-col items-center px-6 py-20 text-center">
          <motion.div
            animate={{ y: [0, -6, 0] }}
            transition={{ duration: 3.2, repeat: Infinity, ease: "easeInOut" }}
            className="grid h-14 w-14 place-items-center rounded-2xl border border-accent/30 bg-accent/10 text-accent"
          >
            <Icon size={24} />
          </motion.div>
          <div className="mt-5 text-lg font-semibold">{t(`soon.${k}.title`)}</div>
          <p className="mt-2 max-w-md text-[13px] leading-relaxed text-fg-2">{t(`soon.${k}.body`)}</p>
          <span className="mt-5 rounded-full border border-line-strong px-3 py-1 text-[11px] text-fg-3">{t("soon.badge")}</span>
        </div>
      </Card>
    </>
  );
}

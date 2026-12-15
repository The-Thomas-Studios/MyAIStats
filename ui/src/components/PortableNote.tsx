import { HardDrive } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useAppInfo } from "@/hooks/api";

/** Portable mode (F24): paths written into other tools point to the removable drive. */
export function PortableNote() {
  const { t } = useTranslation();
  if (!useAppInfo().data?.portable) return null;
  return (
    <p data-testid="portable-note" className="my-2 flex items-start gap-2 rounded-lg border border-warn/40 bg-warn/10 px-3 py-2 text-xs leading-relaxed text-fg-2">
      <HardDrive size={13} className="mt-0.5 shrink-0 text-warn" />
      {t("portable.pathsWarning")}
    </p>
  );
}

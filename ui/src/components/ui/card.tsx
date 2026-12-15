import { motion, type HTMLMotionProps } from "motion/react";
import type { ReactNode } from "react";
import { cn } from "@/lib/cn";

export const rise = {
  hidden: { opacity: 0, y: 10 },
  show: { opacity: 1, y: 0, transition: { type: "spring", stiffness: 260, damping: 28 } },
} as const;

export const stagger = {
  hidden: {},
  show: { transition: { staggerChildren: 0.045, delayChildren: 0.02 } },
} as const;

export function Card({ className, children, ...rest }: HTMLMotionProps<"div">) {
  return (
    <motion.div
      variants={rise}
      className={cn(
        "relative rounded-2xl border border-line bg-surface shadow-card",
        "transition-colors duration-300 hover:border-line-strong",
        className,
      )}
      {...rest}
    >
      {children}
    </motion.div>
  );
}

export function CardHeader({
  title,
  subtitle,
  right,
  className,
}: {
  title: ReactNode;
  subtitle?: ReactNode;
  right?: ReactNode;
  className?: string;
}) {
  return (
    <div className={cn("flex items-start justify-between gap-3 px-5 pt-4", className)}>
      <div className="min-w-0">
        <h3 className="truncate text-[13px] font-medium text-fg">{title}</h3>
        {subtitle && <p className="mt-0.5 line-clamp-2 text-xs text-fg-3">{subtitle}</p>}
      </div>
      {right && <div className="flex shrink-0 items-center gap-1.5">{right}</div>}
    </div>
  );
}

/** Staggered grid container for cards. */
export function Grid({ className, children }: { className?: string; children: ReactNode }) {
  return (
    <motion.div variants={stagger} initial="hidden" animate="show" className={cn("grid gap-4", className)}>
      {children}
    </motion.div>
  );
}

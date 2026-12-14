import { animate, motion, useMotionValue, useReducedMotion } from "motion/react";
import { Switch as RSwitch } from "radix-ui";
import { useEffect, useRef, type InputHTMLAttributes, type ReactNode, type SelectHTMLAttributes } from "react";
import { cn } from "@/lib/cn";

export function Badge({ children, tone = "neutral", className }: { children: ReactNode; tone?: "neutral" | "accent" | "good" | "warn" | "bad"; className?: string }) {
  const tones = {
    neutral: "border-line-strong text-fg-2",
    accent: "border-accent/30 bg-accent/10 text-accent",
    good: "border-good/30 bg-good/10 text-good",
    warn: "border-warn/30 bg-warn/10 text-warn",
    bad: "border-bad/30 bg-bad/10 text-bad",
  };
  return (
    <span className={cn("inline-flex h-5 items-center gap-1 rounded-full border px-2 text-[11px] font-medium", tones[tone], className)}>
      {children}
    </span>
  );
}

export function Skeleton({ className }: { className?: string }) {
  return <div className={cn("shimmer rounded-lg", className)} />;
}

export function Empty({ icon, title, body, action }: { icon?: ReactNode; title: string; body?: string; action?: ReactNode }) {
  return (
    <motion.div
      initial={{ opacity: 0, scale: 0.98 }}
      animate={{ opacity: 1, scale: 1 }}
      className="flex flex-col items-center justify-center gap-2 px-6 py-12 text-center"
    >
      {icon && <div className="mb-1 grid h-11 w-11 place-items-center rounded-xl border border-line bg-surface-2 text-fg-2">{icon}</div>}
      <div className="text-sm font-medium text-fg">{title}</div>
      {body && <p className="max-w-sm text-xs leading-relaxed text-fg-3">{body}</p>}
      {action && <div className="mt-2">{action}</div>}
    </motion.div>
  );
}

export function Switch({ checked, onChange, label, disabled }: { checked: boolean; onChange: (v: boolean) => void; label?: string; disabled?: boolean }) {
  return (
    <RSwitch.Root
      checked={checked}
      onCheckedChange={onChange}
      disabled={disabled}
      aria-label={label}
      className="relative h-5 w-9 shrink-0 rounded-full border border-line-strong bg-surface-3 transition-colors data-[state=checked]:border-transparent data-[state=checked]:bg-accent disabled:opacity-40"
    >
      <RSwitch.Thumb className="block h-4 w-4 translate-x-0.5 rounded-full bg-fg shadow transition-transform duration-200 data-[state=checked]:translate-x-[17px] data-[state=checked]:bg-accent-ink" />
    </RSwitch.Root>
  );
}

export function Input({ className, ...p }: InputHTMLAttributes<HTMLInputElement>) {
  return (
    <input
      className={cn(
        "h-8 w-full rounded-lg border border-line-strong bg-bg-elev px-2.5 text-[13px] text-fg placeholder:text-fg-3 outline-none transition-colors focus:border-accent/60",
        className,
      )}
      {...p}
    />
  );
}

export function Select({ className, children, ...p }: SelectHTMLAttributes<HTMLSelectElement>) {
  return (
    <select
      className={cn(
        "h-8 rounded-lg border border-line-strong bg-bg-elev px-2 text-[13px] text-fg outline-none focus:border-accent/60",
        className,
      )}
      {...p}
    >
      {children}
    </select>
  );
}

/** Counts up to `value` when it changes. */
export function AnimatedNumber({ value, format }: { value: number; format: (n: number) => string }) {
  const reduce = useReducedMotion();
  const ref = useRef<HTMLSpanElement>(null);
  const mv = useMotionValue(value);
  useEffect(() => {
    if (reduce || document.documentElement.dataset.reduceMotion === "true") {
      mv.set(value);
      if (ref.current) ref.current.textContent = format(value);
      return;
    }
    const c = animate(mv, value, {
      duration: 0.9,
      ease: [0.16, 1, 0.3, 1],
      onUpdate: (v) => {
        if (ref.current) ref.current.textContent = format(v);
      },
    });
    return () => c.stop();
  }, [value, format, mv, reduce]);
  return <span ref={ref}>{format(mv.get())}</span>;
}

/** Thin bar with an animated fill; colour by fraction unless given. */
export function Meter({ fraction, color, className }: { fraction: number; color?: string; className?: string }) {
  const f = Math.max(0, Math.min(1, fraction));
  const c = color ?? (fraction >= 1 ? "var(--bad)" : fraction >= 0.8 ? "var(--serious)" : fraction >= 0.6 ? "var(--warn)" : "var(--accent)");
  return (
    <div className={cn("h-1.5 w-full overflow-hidden rounded-full bg-surface-3", className)}>
      <motion.div
        className="h-full rounded-full"
        style={{ background: c }}
        initial={{ width: 0 }}
        animate={{ width: `${f * 100}%` }}
        transition={{ type: "spring", stiffness: 120, damping: 24 }}
      />
    </div>
  );
}

export function Dot({ color, className }: { color: string; className?: string }) {
  return <span className={cn("inline-block h-2 w-2 shrink-0 rounded-full", className)} style={{ background: color }} />;
}

export function Field({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-6 py-3">
      <div className="min-w-0">
        <div className="text-[13px] text-fg">{label}</div>
        {hint && <div className="mt-0.5 text-xs leading-relaxed text-fg-3">{hint}</div>}
      </div>
      <div className="shrink-0">{children}</div>
    </div>
  );
}

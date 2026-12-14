import { forwardRef, useEffect, useImperativeHandle, useRef } from "react";
import { echarts, type Option } from "./echarts";
import { useThemeKey } from "@/hooks/theme";

export interface EChartHandle {
  png: () => string | null;
}

/** Minimal ECharts wrapper: resizes with its box, rebuilds on theme change. */
export const EChart = forwardRef<EChartHandle, { option: () => Option; height: number; className?: string; onClick?: (p: unknown) => void }>(
  function EChart({ option, height, className, onClick }, ref) {
    const el = useRef<HTMLDivElement>(null);
    const chart = useRef<echarts.ECharts | null>(null);
    const theme = useThemeKey();

    useImperativeHandle(ref, () => ({
      png: () => {
        const bg = getComputedStyle(document.documentElement).getPropertyValue("--surface").trim();
        return chart.current?.getDataURL({ type: "png", pixelRatio: 2, backgroundColor: bg }) ?? null;
      },
    }));

    useEffect(() => {
      if (!el.current) return;
      const c = echarts.init(el.current, undefined, { renderer: "canvas" });
      chart.current = c;
      const ro = new ResizeObserver(() => c.resize());
      ro.observe(el.current);
      return () => {
        ro.disconnect();
        c.dispose();
        chart.current = null;
      };
    }, []);

    useEffect(() => {
      const c = chart.current;
      if (!c) return;
      const reduce = document.documentElement.dataset.reduceMotion === "true";
      c.setOption(
        { animationDuration: reduce ? 0 : 700, animationEasing: "cubicOut", animationDurationUpdate: reduce ? 0 : 450, ...option() },
        { notMerge: true },
      );
      // theme is a dependency: colours are read from CSS at build time.
    }, [option, theme]);

    useEffect(() => {
      const c = chart.current;
      if (!c || !onClick) return;
      c.on("click", onClick);
      return () => {
        c.off("click", onClick);
      };
    }, [onClick]);

    return <div ref={el} className={className} style={{ height, width: "100%" }} />;
  },
);

// ECharts option builders that follow the app's mark specs: thin columns (<= 24 px) with a
// 4 px rounded data end and a surface gap between stacked segments, 2 px lines, hairline
// grid, one value axis, and an axis tooltip that lists every series.

import { cssColor } from "@/lib/colors";
import { axisLabel, categoryAxis, chrome, tipHtml, tooltipBase, valueAxis } from "./theme";
import type { Option } from "./echarts";

export interface Series {
  key: string;
  label: string;
  color: string;
  values: number[];
}

const GRID = { left: 8, right: 12, top: 12, bottom: 4, containLabel: true };

export function stackedColumns(labels: string[], series: Series[], fmt: (n: number) => string, opts: { total?: string; splitNumber?: number } = {}): Option {
  const c = chrome();
  const n = series.length;
  return {
    grid: GRID,
    tooltip: {
      ...tooltipBase(),
      trigger: "axis",
      axisPointer: { type: "shadow", shadowStyle: { color: "rgba(127,127,127,0.08)" } },
      formatter: (ps: { dataIndex: number }[]) => {
        const i = ps[0]?.dataIndex ?? 0;
        const rows = series
          .filter((s) => s.values[i] > 0)
          .map((s) => ({ color: cssColor(s.color), label: s.label, value: fmt(s.values[i]) }))
          .reverse();
        const total = series.reduce((a, s) => a + (s.values[i] || 0), 0);
        return tipHtml(labels[i], rows, opts.total && n > 1 ? { color: "transparent", label: opts.total, value: fmt(total) } : undefined);
      },
    },
    xAxis: categoryAxis(labels),
    yAxis: { ...valueAxis(fmt), splitNumber: opts.splitNumber ?? 5 },
    series: series.map((s, si) => ({
      type: "bar",
      name: s.label,
      stack: "t",
      data: s.values,
      barMaxWidth: 24,
      barCategoryGap: "28%",
      itemStyle: {
        color: cssColor(s.color),
        borderColor: c.surface,
        borderWidth: n > 1 ? 1 : 0,
        borderRadius: si === n - 1 ? [4, 4, 0, 0] : 0,
      },
      emphasis: { focus: "none", itemStyle: { opacity: 0.85 } },
    })),
  };
}

export function lines(labels: string[], series: Series[], fmt: (n: number) => string, opts: { area?: boolean; stack?: boolean; percent?: boolean } = {}): Option {
  const c = chrome();
  return {
    grid: GRID,
    tooltip: {
      ...tooltipBase(),
      trigger: "axis",
      axisPointer: { type: "line", lineStyle: { color: c.axis, width: 1 } },
      formatter: (ps: { dataIndex: number }[]) => {
        const i = ps[0]?.dataIndex ?? 0;
        const rows = series
          .filter((s) => s.values[i] > 0)
          .map((s) => ({ color: cssColor(s.color), label: s.label, value: fmt(s.values[i]) }))
          .reverse();
        return tipHtml(labels[i], rows);
      },
    },
    xAxis: { ...categoryAxis(labels), boundaryGap: false },
    yAxis: opts.percent ? { ...valueAxis(fmt), max: 1 } : valueAxis(fmt),
    series: series.map((s) => ({
      type: "line",
      name: s.label,
      stack: opts.stack ? "t" : undefined,
      data: s.values,
      smooth: 0.25,
      symbol: "circle",
      symbolSize: 8,
      showSymbol: false,
      lineStyle: { width: 2, color: cssColor(s.color), cap: "round", join: "round" },
      itemStyle: { color: cssColor(s.color), borderColor: c.surface, borderWidth: 2 },
      areaStyle: opts.area ? { color: cssColor(s.color), opacity: opts.stack ? 0.55 : 0.1 } : undefined,
      emphasis: { focus: "none" },
    })),
  };
}

/** Sequential single-hue ramp (blue), light→dark on light surfaces, dark→bright on dark. */
export function sequentialRamp(): string[] {
  const dark = document.documentElement.dataset.theme !== "light";
  return dark
    ? ["#16263d", "#1b4a85", "#2370cd", "#519ced", "#9dc8f7"]
    : ["#e3eefc", "#b6d5f8", "#6aabf1", "#2370cd", "#0f4a96"];
}

export function heatmap(xs: string[], ys: string[], data: [number, number, number][], fmt: (n: number) => string): Option {
  const c = chrome();
  const max = Math.max(1, ...data.map((d) => d[2]));
  return {
    grid: { left: 8, right: 8, top: 4, bottom: 4, containLabel: true },
    tooltip: {
      ...tooltipBase(),
      formatter: (p: { value: [number, number, number] }) =>
        tipHtml(`${ys[p.value[1]]} · ${xs[p.value[0]]}`, [{ color: sequentialRamp()[3], label: "", value: fmt(p.value[2]) }]),
    },
    xAxis: { type: "category", data: xs, splitArea: { show: false }, axisLabel: { ...axisLabel(), interval: 2 }, axisLine: { show: false }, axisTick: { show: false } },
    yAxis: { type: "category", data: ys, inverse: true, axisLabel: axisLabel(), axisLine: { show: false }, axisTick: { show: false } },
    visualMap: { show: false, min: 0, max, inRange: { color: sequentialRamp() } },
    series: [
      {
        type: "heatmap",
        data: data.map((d) => (d[2] > 0 ? d : [d[0], d[1], "-"])),
        itemStyle: { borderColor: c.surface, borderWidth: 2, borderRadius: 4 },
        emphasis: { itemStyle: { borderColor: c.text, borderWidth: 1 } },
      },
    ],
  };
}

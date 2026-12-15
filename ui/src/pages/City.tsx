import { Box, ImageDown } from "lucide-react";
import { lazy, Suspense, useCallback, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Link } from "react-router-dom";
import { PageHeader } from "@/components/layout/AppShell";
import { Card } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import { Empty, Select, Skeleton } from "@/components/ui/misc";
import { Segmented } from "@/components/ui/segmented";
import { useCall, useSaveSettings, useSettings } from "@/hooks/api";
import { call, saveFile } from "@/lib/api";
import { fmtDayLong, fmtMoney, fmtTokens } from "@/lib/format";
import { toolColor, toolName } from "@/lib/tools";
import type { CityData } from "@/bindings/CityData";
import type { CityMetric } from "@/bindings/CityMetric";
import type { CityScale } from "@/bindings/CityScale";
import type { Hover } from "@/city/Scene";

const Scene = lazy(() => import("@/city/Scene"));

/** Same formula as `city::heights` in Rust. */
export function cityHeights(d: CityData, metric: CityMetric, scale: CityScale): number[] {
  const max = metric === "tokens" ? d.maxTokens : d.maxCost;
  return d.days.map((x) => {
    const v = Math.max(0, metric === "tokens" ? x.tokens : x.cost);
    if (max <= 0) return 0;
    return scale === "linear" ? v / max : Math.log1p(v) / Math.log1p(max);
  });
}

/** Resolve a `var(--x)` colour to a value three.js understands. */
function resolveColor(c: string): string {
  const m = /^var\((--[\w-]+)\)$/.exec(c);
  if (!m) return c;
  return getComputedStyle(document.documentElement).getPropertyValue(m[1]).trim() || "#888888";
}

export default function City() {
  const { t } = useTranslation();
  const s = useSettings().data;
  const save = useSaveSettings();
  const [year, setYear] = useState<number | null>(null);
  const [hover, setHover] = useState<Hover | null>(null);
  const [msg, setMsg] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const capture = useRef<(() => Promise<Blob | null>) | null>(null);
  const fpsEl = useRef<HTMLSpanElement>(null);
  const q = useCall<CityData>("city", year == null ? {} : { year });
  const d = q.data;
  const metric: CityMetric = s?.cityMetric ?? "tokens";
  const scale: CityScale = s?.cityScale ?? "linear";

  const setCapture = useCallback((f: () => Promise<Blob | null>) => (capture.current = f), []);
  const heights = useMemo(() => (d ? cityHeights(d, metric, scale) : []), [d, metric, scale]);
  const colors = useMemo(() => (d ? d.days.map((x) => resolveColor(toolColor(x.tool))) : []), [d]);
  const years = d?.years.length ? d.years : d ? [d.year] : [];
  const day = hover != null && d ? d.days[hover.index] : null;

  const set = (patch: { cityMetric?: CityMetric; cityScale?: CityScale }) => s && save.mutate({ ...s, ...patch });

  const png = async () => {
    const b = await capture.current?.();
    if (b && (await saveFile(`myaistats-city-${d?.year}.png`, b))) setMsg(t("city.pngSaved"));
  };

  const stl = async () => {
    if (!d) return;
    setBusy(true);
    try {
      const r = await call<{ name: string; base64: string; triangles: number; size: [number, number, number] }>("city_stl", {
        year: d.year,
        cityMetric: metric,
        scale,
      });
      const bin = Uint8Array.from(atob(r.base64), (c) => c.charCodeAt(0));
      const ok = await saveFile(r.name, new Blob([bin], { type: "model/stl" }));
      if (ok)
        setMsg(
          t("city.stlSaved", {
            name: r.name,
            size: r.size.map((v) => Math.round(v)).join(" × "),
          }),
        );
    } catch (e) {
      setMsg(String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <PageHeader
        title={t("city.title")}
        subtitle={t("city.subtitle")}
        right={
          <div className="flex flex-wrap items-center gap-2">
            <Select aria-label={t("city.year")} value={d?.year ?? ""} onChange={(e) => setYear(Number(e.target.value))} data-testid="city-year">
              {years.map((y) => (
                <option key={y} value={y}>
                  {y}
                </option>
              ))}
            </Select>
            <Segmented<CityMetric>
              size="sm"
              ariaLabel={t("city.metric")}
              value={metric}
              onChange={(v) => set({ cityMetric: v })}
              options={[
                { value: "tokens", label: t("city.tokens") },
                { value: "cost", label: t("city.cost") },
              ]}
            />
            <Segmented<CityScale>
              size="sm"
              ariaLabel={t("city.scale")}
              value={scale}
              onChange={(v) => set({ cityScale: v })}
              options={[
                { value: "linear", label: t("city.linear") },
                { value: "log", label: t("city.log") },
              ]}
            />
            <Button size="sm" onClick={() => void png()} disabled={!d?.days.length} data-testid="city-png">
              <ImageDown size={13} />
              PNG
            </Button>
            <Button size="sm" onClick={() => void stl()} disabled={!d || busy} data-testid="city-stl">
              <Box size={13} />
              STL
            </Button>
          </div>
        }
      />
      {!d ? (
        <Skeleton className="h-[560px] rounded-2xl" />
      ) : (
        <Card className="relative overflow-hidden p-0">
          <div
            className="relative h-[calc(100vh-230px)] min-h-[460px] w-full bg-[radial-gradient(ellipse_at_50%_20%,#241f3d_0%,#0d0c14_70%)]"
            data-testid="city-canvas"
            data-days={d.days.length}
          >
            {d.days.length === 0 ? (
              <div className="grid h-full place-items-center">
                <Empty title={t("city.empty")} />
              </div>
            ) : (
              <Suspense fallback={<Skeleton className="h-full w-full" />}>
                <Scene
                  data={d}
                  heights={heights}
                  colors={colors}
                  hovered={hover?.index ?? null}
                  onHover={setHover}
                  onFps={(f) => {
                    if (fpsEl.current) {
                      fpsEl.current.textContent = String(f);
                      fpsEl.current.dataset.fps = String(f);
                    }
                  }}
                  captureRef={setCapture}
                />
              </Suspense>
            )}
            {day && hover && (
              <div
                className="pointer-events-none absolute z-10 min-w-44 rounded-xl border border-line-strong bg-bg-elev/95 px-3 py-2 text-xs shadow-xl backdrop-blur"
                style={{ left: Math.min(hover.x + 14, 9999), top: hover.y + 14 }}
                data-testid="city-tooltip"
              >
                <div className="font-medium text-fg">{fmtDayLong(day.day)}</div>
                <div className="mt-1 flex items-center gap-1.5 text-fg-2">
                  <span className="h-2 w-2 rounded-full" style={{ background: toolColor(day.tool) }} />
                  {toolName(day.tool)}
                </div>
                <div className="tabular mt-1 flex justify-between gap-4 text-fg-2">
                  <span>{t("city.tokens")}</span>
                  <span className="text-fg">{day.tokens.toLocaleString()}</span>
                </div>
                <div className="tabular flex justify-between gap-4 text-fg-2">
                  <span>{t("city.cost")}</span>
                  <span className="text-fg">{fmtMoney(day.cost)}</span>
                </div>
              </div>
            )}
            <div className="pointer-events-none absolute left-4 top-3 text-[11px] text-fg-3">
              {t("city.hint")}
              <span className="ml-3 tabular">
                <span ref={fpsEl} data-testid="city-fps" />
                {" fps"}
              </span>
            </div>
          </div>
          <div className="flex flex-wrap items-center gap-x-5 gap-y-2 border-t border-line px-4 py-3 text-xs">
            <span className="tabular text-fg">
              {d.year}: {fmtTokens(d.totalTokens)} · {fmtMoney(d.totalCost)}
            </span>
            {d.tools.slice(0, 8).map(([id]) => (
              <span key={id} className="inline-flex items-center gap-1.5 text-fg-2">
                <span className="h-2.5 w-2.5 rounded-[3px]" style={{ background: toolColor(id) }} />
                {toolName(id)}
              </span>
            ))}
            <span className="ml-auto text-fg-3">
              {msg ?? (
                <>
                  {t("city.stlHint", { mm: Math.round(s?.cityLengthMm ?? 180) })}{" "}
                  <Link to="/settings#city" className="text-accent hover:underline">
                    {t("city.stlSettings")}
                  </Link>
                </>
              )}
            </span>
          </div>
        </Card>
      )}
    </>
  );
}

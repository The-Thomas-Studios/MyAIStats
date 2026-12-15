import { ChevronLeft, ChevronRight, Download, FileArchive, Film, Gift, Image as ImageIcon, Pause, Play, RotateCcw } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { PageHeader } from "@/components/layout/AppShell";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Empty, Field, Select, Skeleton, Switch } from "@/components/ui/misc";
import { Segmented } from "@/components/ui/segmented";
import { useCall, useSaveSettings, useSettings } from "@/hooks/api";
import { saveFile } from "@/lib/api";
import { cn } from "@/lib/cn";
import { fmtDay } from "@/lib/format";
import { isoToDay } from "@/lib/days";
import type { Wrapped as WrappedData } from "@/bindings/Wrapped";
import type { WrappedPeriods } from "@/bindings/WrappedPeriods";
import { buildCards, periodLabel, type Card as WCard } from "@/wrapped/cards";
import { CARD_MS, cardPng, cardsZip, fontsReady, recordGif, recordVideo, videoSupport, type OptsFor } from "@/wrapped/export";
import { drawCard, SETTLE_MS, SQUARE_H, STORY_H, W } from "@/wrapped/render";

type Period = "year" | "month";
type Format = "story" | "square";

function slug(w: WrappedData): string {
  return w.month == null ? `${w.year}` : `${w.year}-${String(w.month).padStart(2, "0")}`;
}

export default function Wrapped() {
  const { t, i18n } = useTranslation();
  const periods = useCall<WrappedPeriods>("wrapped_periods");
  const settings = useSettings();
  const save = useSaveSettings();
  const [period, setPeriod] = useState<Period>("year");
  const [year, setYear] = useState<number | null>(null);
  const [month, setMonth] = useState<string | null>(null);
  const [format, setFormat] = useState<Format>("story");
  const [index, setIndex] = useState(0);
  const [playing, setPlaying] = useState(true);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);

  const years = periods.data?.years ?? [];
  const months = periods.data?.months ?? [];
  const y = year ?? years[0] ?? null;
  const ym = month ?? months[0] ?? null;
  const args = period === "year" ? { year: y } : { year: ym ? +ym.slice(0, 4) : null, month: ym ? +ym.slice(5, 7) : null };
  const data = useCall<WrappedData>("wrapped", args, args.year != null);
  const hide = settings.data?.exportHideProjects ?? false;
  const reduce = settings.data?.reduceMotion ?? false;
  const H = format === "story" ? STORY_H : SQUARE_H;

  const build = useCallback(
    (square: boolean) => (data.data ? buildCards(data.data, t, { square, hideProjects: hide }) : []),
    // i18n.language: rebuild texts on language change.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [data.data, t, hide, i18n.language],
  );
  const cards = useMemo(() => build(format === "square"), [build, format]);
  const optsFor = useCallback(
    (list: WCard[], h: number): OptsFor =>
      (i: number) => ({ H: h, brand: t("wrapped.brand"), footer: data.data ? periodLabel(data.data) : "", index: `${i + 1}/${list.length}` }),
    [t, data.data],
  );

  useEffect(() => setIndex(0), [data.data, format]);
  const i = Math.min(index, Math.max(0, cards.length - 1));

  // Preview loop.
  useEffect(() => {
    const c = canvasRef.current;
    if (!c || !cards.length) return;
    const ctx = c.getContext("2d")!;
    const opts = optsFor(cards, H)(i);
    let raf = 0;
    let stop = false;
    const t0 = performance.now();
    void fontsReady().then(() => {
      if (stop) return;
      const frame = () => {
        const ms = reduce ? SETTLE_MS : performance.now() - t0;
        drawCard(ctx, cards[i], Math.min(ms, SETTLE_MS), opts);
        if (playing && ms >= CARD_MS) {
          if (i < cards.length - 1) setIndex(i + 1);
          else setPlaying(false);
          return;
        }
        if (ms < SETTLE_MS || playing) raf = requestAnimationFrame(frame);
      };
      frame();
    });
    return () => {
      stop = true;
      cancelAnimationFrame(raf);
    };
  }, [cards, i, H, playing, reduce, optsFor]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.target as HTMLElement)?.closest("input,select,textarea")) return;
      if (e.key === "ArrowRight") setIndex((x) => Math.min(x + 1, cards.length - 1));
      if (e.key === "ArrowLeft") setIndex((x) => Math.max(x - 1, 0));
      if (e.key === " ") {
        e.preventDefault();
        setPlaying((p) => !p);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [cards.length]);

  const video = useMemo(() => videoSupport(), []);

  const run = async (what: string, fn: () => Promise<void>) => {
    setBusy(what);
    setError(null);
    try {
      await fn();
    } catch (e) {
      setError(String(e instanceof Error ? e.message : e));
    } finally {
      setBusy(null);
    }
  };
  const base = data.data ? `MyAIStats-Wrapped-${slug(data.data)}` : "MyAIStats-Wrapped";

  const exportPng = () =>
    run("png", async () => {
      const blob = await cardPng(cards[i], optsFor(cards, H)(i));
      await saveFile(`${base}-${String(i + 1).padStart(2, "0")}-${cards[i].id}-${format}.png`, blob);
    });
  const exportZip = () =>
    run("zip", async () => {
      const story = build(false);
      const square = build(true);
      const blob = await cardsZip(
        [
          { folder: "story", cards: story, opts: optsFor(story, STORY_H) },
          { folder: "square", cards: square, opts: optsFor(square, SQUARE_H) },
        ],
        (f) => setBusy(`zip:${Math.round(f * 100)}`),
      );
      await saveFile(`${base}.zip`, blob);
    });
  const exportVideo = () =>
    run("video", async () => {
      setPlaying(false);
      const opts = optsFor(cards, H);
      if (video.path === "gif") {
        const blob = await recordGif(cards, opts, H, (f, stage) => setBusy(stage === "encode" ? "gif:encode" : `gif:${Math.round(f * 100)}`));
        await saveFile(`${base}-${format}.gif`, blob);
      } else {
        const blob = await recordVideo(cards, opts, H, video.mime!, (f) => setBusy(`video:${Math.round(f * 100)}`));
        await saveFile(`${base}-${format}.${video.path}`, blob);
      }
    });

  const busyLabel = (() => {
    if (!busy) return null;
    const [k, v] = busy.split(":");
    if (k === "gif" && v === "encode") return t("wrapped.export.encoding");
    if (v) return t("wrapped.export.progress", { pct: v });
    return t("wrapped.export.working");
  })();

  const noData = periods.data && years.length === 0;

  return (
    <div>
      <PageHeader title={t("wrapped.title")} subtitle={t("wrapped.subtitle")} />
      {noData ? (
        <Card className="p-2">
          <Empty icon={<Gift size={18} />} title={t("wrapped.empty.title")} body={t("wrapped.empty.body")} />
        </Card>
      ) : (
        <div className="grid gap-5 lg:grid-cols-[minmax(0,1fr)_320px]">
          <div className="flex min-w-0 flex-col items-center">
            <div
              className={cn("relative w-full overflow-hidden rounded-[28px] bg-surface-2 shadow-card", format === "story" ? "max-w-[min(420px,calc((100vh-200px)*0.5625))]" : "max-w-[560px]")}
              style={{ aspectRatio: `${W} / ${H}` }}
            >
              {data.isLoading || !cards.length ? (
                <Skeleton className="absolute inset-0" />
              ) : (
                <>
                  <canvas ref={canvasRef} width={W} height={H} className="absolute inset-0 h-full w-full" data-testid="wrapped-canvas" data-card={cards[i]?.id} />
                  <div className="absolute inset-x-3 top-3 flex gap-1">
                    {cards.map((c, k) => (
                      <button
                        key={c.id + k}
                        aria-label={t("wrapped.goTo", { n: k + 1 })}
                        onClick={() => setIndex(k)}
                        className="h-1 flex-1 overflow-hidden rounded-full bg-white/25"
                      >
                        <span
                          className={cn("block h-full rounded-full bg-white", k < i ? "w-full" : k > i ? "w-0" : playing && !reduce ? "wrapped-progress" : "w-full")}
                          style={k === i && playing && !reduce ? { animationDuration: `${CARD_MS}ms` } : undefined}
                          key={`${k}-${i}-${playing}`}
                        />
                      </button>
                    ))}
                  </div>
                  <button aria-label={t("wrapped.prev")} className="absolute inset-y-0 left-0 w-1/3" onClick={() => setIndex(Math.max(0, i - 1))} />
                  <button aria-label={t("wrapped.next")} className="absolute inset-y-0 right-0 w-1/3" onClick={() => setIndex(Math.min(cards.length - 1, i + 1))} />
                </>
              )}
            </div>
            <div className="mt-3 flex items-center gap-1.5">
              <Button size="icon" variant="ghost" aria-label={t("wrapped.prev")} onClick={() => setIndex(Math.max(0, i - 1))} disabled={i === 0}>
                <ChevronLeft size={16} />
              </Button>
              <Button
                size="icon"
                variant="ghost"
                aria-label={playing ? t("wrapped.pause") : t("wrapped.play")}
                data-testid="wrapped-play"
                onClick={() => {
                  if (!playing && i === cards.length - 1) setIndex(0);
                  setPlaying(!playing);
                }}
              >
                {playing ? <Pause size={16} /> : <Play size={16} />}
              </Button>
              <Button size="icon" variant="ghost" aria-label={t("wrapped.restart")} onClick={() => { setIndex(0); setPlaying(true); }}>
                <RotateCcw size={15} />
              </Button>
              <Button size="icon" variant="ghost" aria-label={t("wrapped.next")} data-testid="wrapped-next" onClick={() => setIndex(Math.min(cards.length - 1, i + 1))} disabled={i >= cards.length - 1}>
                <ChevronRight size={16} />
              </Button>
              <span className="ml-2 text-xs tabular text-fg-3" data-testid="wrapped-index">
                {cards.length ? `${i + 1} / ${cards.length}` : ""}
              </span>
            </div>
          </div>

          <div className="flex flex-col gap-4">
            <Card className="space-y-4 p-4">
              <Field label={t("wrapped.period")}>
                <Segmented
                  value={period}
                  onChange={setPeriod}
                  options={[
                    { value: "year", label: t("wrapped.year") },
                    { value: "month", label: t("wrapped.month") },
                  ]}
                />
              </Field>
              {period === "year" ? (
                <Select aria-label={t("wrapped.year")} value={y ?? ""} onChange={(e) => setYear(+e.target.value)} className="w-full" data-testid="wrapped-year">
                  {years.map((v) => (
                    <option key={v} value={v}>
                      {v}
                    </option>
                  ))}
                </Select>
              ) : (
                <Select aria-label={t("wrapped.month")} value={ym ?? ""} onChange={(e) => setMonth(e.target.value)} className="w-full" data-testid="wrapped-month">
                  {months.map((v) => (
                    <option key={v} value={v}>
                      {fmtDay(isoToDay(`${v}-01`) ?? 0, { month: "long", year: "numeric" })}
                    </option>
                  ))}
                </Select>
              )}
              <Field label={t("wrapped.format")}>
                <Segmented
                  value={format}
                  onChange={setFormat}
                  options={[
                    { value: "story", label: t("wrapped.story") },
                    { value: "square", label: t("wrapped.square") },
                  ]}
                />
              </Field>
              <label className="flex items-center justify-between gap-3 text-[13px] text-fg-2">
                <span>{t("wrapped.hideProjects")}</span>
                <Switch
                  checked={hide}
                  label={t("wrapped.hideProjects")}
                  onChange={(v) => settings.data && save.mutate({ ...settings.data, exportHideProjects: v })}
                />
              </label>
            </Card>

            <Card className="space-y-2.5 p-4">
              <div className="text-[13px] font-medium">{t("wrapped.export.title")}</div>
              <Button className="w-full justify-start" onClick={exportPng} disabled={!!busy || !cards.length} data-testid="wrapped-png">
                <ImageIcon size={15} /> {t("wrapped.export.png", { size: format === "story" ? "1080×1920" : "1080×1080" })}
              </Button>
              <Button className="w-full justify-start" onClick={exportZip} disabled={!!busy || !cards.length} data-testid="wrapped-zip">
                <FileArchive size={15} /> {t("wrapped.export.zip")}
              </Button>
              <Button className="w-full justify-start" onClick={exportVideo} disabled={!!busy || !cards.length} data-testid="wrapped-video">
                {video.path === "gif" ? <Download size={15} /> : <Film size={15} />}
                {video.path === "gif" ? t("wrapped.export.gif") : t("wrapped.export.video", { format: video.path.toUpperCase() })}
              </Button>
              <p className="text-[11px] leading-relaxed text-fg-3" data-testid="wrapped-video-path" data-path={video.path}>
                {t(`wrapped.export.path.${video.path}`, { seconds: Math.round((cards.length * CARD_MS) / 1000) })}
              </p>
              {busyLabel && (
                <p className="text-xs text-accent" data-testid="wrapped-busy">
                  {busyLabel}
                </p>
              )}
              {error && <p className="text-xs text-bad">{t("wrapped.export.failed", { error })}</p>}
            </Card>
          </div>
        </div>
      )}
    </div>
  );
}

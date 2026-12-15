// Wrapped exports: PNG per card, a ZIP of all cards, and the animated sequence as a video
// (MediaRecorder on a canvas) or, where the WebView cannot record, an animated GIF assembled
// in Rust from PNG frames.

import JSZip from "jszip";
import { call } from "@/lib/api";
import type { Card } from "./cards";
import { drawCard, SETTLE_MS, W, type DrawOptions } from "./render";

/** How long each card stays on screen in playback and in the video. */
export const CARD_MS = 3600;

export type VideoPath = "mp4" | "webm" | "gif";

const MIME: [VideoPath, string][] = [
  ["mp4", "video/mp4;codecs=avc1"],
  ["mp4", "video/mp4"],
  ["webm", "video/webm;codecs=vp9"],
  ["webm", "video/webm;codecs=vp8"],
  ["webm", "video/webm"],
];

/** Which video path this WebView supports, checked at runtime. */
export function videoSupport(): { path: VideoPath; mime?: string } {
  const canStream = typeof HTMLCanvasElement !== "undefined" && typeof HTMLCanvasElement.prototype.captureStream === "function";
  if (canStream && typeof MediaRecorder !== "undefined" && typeof MediaRecorder.isTypeSupported === "function") {
    for (const [path, mime] of MIME) if (MediaRecorder.isTypeSupported(mime)) return { path, mime };
  }
  return { path: "gif" };
}

export type OptsFor = (i: number) => DrawOptions;

function canvas(w: number, h: number): HTMLCanvasElement {
  const c = document.createElement("canvas");
  c.width = w;
  c.height = h;
  return c;
}

function toBlob(c: HTMLCanvasElement, type = "image/png"): Promise<Blob> {
  return new Promise((res, rej) => c.toBlob((b) => (b ? res(b) : rej(new Error("canvas export failed"))), type));
}

/** Fonts must be ready before drawing text to a canvas that is exported. */
export async function fontsReady() {
  try {
    await document.fonts.load(`800 100px "Inter Variable"`);
    await document.fonts.ready;
  } catch {
    /* system font fallback */
  }
}

export async function cardPng(card: Card, o: DrawOptions): Promise<Blob> {
  await fontsReady();
  const c = canvas(W, o.H);
  drawCard(c.getContext("2d")!, card, SETTLE_MS, o);
  return toBlob(c);
}

/** All cards in both formats: `story/01-intro.png`, `square/01-intro.png`… */
export async function cardsZip(sets: { folder: string; cards: Card[]; opts: OptsFor }[], onProgress?: (f: number) => void): Promise<Blob> {
  await fontsReady();
  const zip = new JSZip();
  const total = sets.reduce((s, x) => s + x.cards.length, 0);
  let done = 0;
  for (const set of sets) {
    for (const [i, card] of set.cards.entries()) {
      const o = set.opts(i);
      const c = canvas(W, o.H);
      drawCard(c.getContext("2d")!, card, SETTLE_MS, o);
      zip.file(`${set.folder}/${String(i + 1).padStart(2, "0")}-${card.id}.png`, await toBlob(c));
      onProgress?.(++done / total);
    }
  }
  return zip.generateAsync({ type: "blob" });
}

/** Record the whole sequence in real time with MediaRecorder. */
export async function recordVideo(cards: Card[], opts: OptsFor, H: number, mime: string, onProgress?: (f: number) => void): Promise<Blob> {
  await fontsReady();
  const c = canvas(W, H);
  const ctx = c.getContext("2d")!;
  drawCard(ctx, cards[0], 0, opts(0));
  const stream = c.captureStream(30);
  const rec = new MediaRecorder(stream, { mimeType: mime, videoBitsPerSecond: 8_000_000 });
  const chunks: Blob[] = [];
  rec.ondataavailable = (e) => {
    if (e.data.size) chunks.push(e.data);
  };
  const stopped = new Promise<void>((res) => (rec.onstop = () => res()));
  const total = cards.length * CARD_MS;
  rec.start(1000);
  const t0 = performance.now();
  await new Promise<void>((res) => {
    // setTimeout keeps drawing when the window is hidden (rAF would pause).
    const tick = () => {
      const t = performance.now() - t0;
      if (t >= total) return res();
      const i = Math.min(cards.length - 1, Math.floor(t / CARD_MS));
      drawCard(ctx, cards[i], t - i * CARD_MS, opts(i));
      onProgress?.(t / total);
      setTimeout(tick, 1000 / 30);
    };
    tick();
  });
  rec.stop();
  await stopped;
  stream.getTracks().forEach((tr) => tr.stop());
  return new Blob(chunks, { type: mime.split(";")[0] });
}

/** GIF fallback: frames rendered at a third of the size, assembled in Rust. */
export const GIF_SCALE = 1 / 3;
const GIF_STEP_MS = 160;

export async function recordGif(cards: Card[], opts: OptsFor, H: number, onProgress?: (f: number, stage: "frames" | "encode") => void): Promise<Blob> {
  await fontsReady();
  const w = Math.round(W * GIF_SCALE);
  const h = Math.round(H * GIF_SCALE);
  const c = canvas(w, h);
  const ctx = c.getContext("2d")!;
  const frames: string[] = [];
  const delays: number[] = [];
  const steps = Math.ceil(SETTLE_MS / GIF_STEP_MS);
  for (const [i, card] of cards.entries()) {
    for (let s = 0; s <= steps; s++) {
      const ms = Math.min(SETTLE_MS, s * GIF_STEP_MS);
      ctx.setTransform(GIF_SCALE, 0, 0, GIF_SCALE, 0, 0);
      drawCard(ctx, card, ms, opts(i));
      frames.push(c.toDataURL("image/png"));
      const last = s === steps;
      delays.push(Math.round((last ? CARD_MS - SETTLE_MS : GIF_STEP_MS) / 10));
    }
    onProgress?.((i + 1) / cards.length, "frames");
    // Let the UI breathe between cards.
    await new Promise((r) => setTimeout(r, 0));
  }
  onProgress?.(1, "encode");
  const { gif } = await call<{ gif: string }>("gif_encode", { frames, delays });
  const bin = atob(gif);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
  return new Blob([bytes], { type: "image/gif" });
}

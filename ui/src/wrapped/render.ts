// Draws one Wrapped card on a 2D canvas. Layout is done in a 1080-wide coordinate space and
// scaled down when the content is taller than the card (square format).

import type { Block, Card } from "./cards";

export const W = 1080;
export const STORY_H = 1920;
export const SQUARE_H = 1080;
/** Everything has finished moving after this many ms; later frames are identical. */
export const SETTLE_MS = 2400;

const FONT = `"Inter Variable", Inter, system-ui, -apple-system, "Segoe UI", Roboto, sans-serif`;
const MARGIN = 96;
const INNER = W - MARGIN * 2;

const clamp01 = (x: number) => (x < 0 ? 0 : x > 1 ? 1 : x);
const easeOut = (x: number) => 1 - Math.pow(1 - clamp01(x), 3);
const easeOutExpo = (x: number) => (x >= 1 ? 1 : 1 - Math.pow(2, -10 * clamp01(x)));

function font(weight: number, size: number) {
  return `${weight} ${size}px ${FONT}`;
}

/** Largest font size ≤ `size` at which `text` fits in `width`. */
function fitSize(ctx: CanvasRenderingContext2D, text: string, weight: number, size: number, width: number): number {
  ctx.font = font(weight, size);
  const w = ctx.measureText(text).width;
  return w <= width ? size : Math.max(24, Math.floor((size * width) / w));
}

function wrap(ctx: CanvasRenderingContext2D, text: string, width: number): string[] {
  const words = text.split(/\s+/);
  const lines: string[] = [];
  let line = "";
  for (const w of words) {
    const next = line ? `${line} ${w}` : w;
    if (ctx.measureText(next).width > width && line) {
      lines.push(line);
      line = w;
    } else line = next;
  }
  if (line) lines.push(line);
  return lines;
}

interface Placed {
  b: Block;
  h: number;
  /** Pre-computed data for drawing (lines, sizes, chip rows). */
  lines?: string[];
  size?: number;
  rows?: { text: string; w: number }[][];
}

function measure(ctx: CanvasRenderingContext2D, b: Block, final: Map<Block, string>): Placed {
  switch (b.k) {
    case "kicker":
      return { b, h: 64 };
    case "hero": {
      const size = fitSize(ctx, final.get(b) ?? b.fmt(b.value), 850, b.size ?? 240, INNER);
      return { b, h: size * 1.02, size };
    }
    case "title": {
      const size = fitSize(ctx, b.text, 800, b.size ?? 110, INNER);
      return { b, h: size * 1.18, size };
    }
    case "text": {
      const size = b.size ?? 44;
      ctx.font = font(500, size);
      const lines = wrap(ctx, b.text, INNER);
      return { b, h: lines.length * size * 1.32 + 8, lines, size };
    }
    case "bars":
      return { b, h: b.items.length * 112 };
    case "hours":
      return { b, h: 330 };
    case "series":
      return { b, h: 280 };
    case "stats":
      return { b, h: Math.ceil(b.items.length / 2) * 196 };
    case "chips": {
      ctx.font = font(650, 36);
      const rows: { text: string; w: number }[][] = [[]];
      let x = 0;
      for (const text of b.items) {
        const w = ctx.measureText(text).width + 56;
        if (x + w > INNER && rows[rows.length - 1].length) {
          rows.push([]);
          x = 0;
        }
        rows[rows.length - 1].push({ text, w });
        x += w + 16;
      }
      return { b, h: rows.length * 92, rows };
    }
    case "gap":
      return { b, h: b.h };
  }
}

function roundRect(ctx: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, r: number) {
  const rr = Math.min(r, h / 2, w / 2);
  ctx.beginPath();
  ctx.moveTo(x + rr, y);
  ctx.arcTo(x + w, y, x + w, y + h, rr);
  ctx.arcTo(x + w, y + h, x, y + h, rr);
  ctx.arcTo(x, y + h, x, y, rr);
  ctx.arcTo(x, y, x + w, y, rr);
  ctx.closePath();
}

function background(ctx: CanvasRenderingContext2D, card: Card, H: number, ms: number) {
  const [deep, mid, glow] = card.theme;
  const g = ctx.createLinearGradient(0, 0, W * 0.4, H);
  g.addColorStop(0, mid);
  g.addColorStop(0.55, deep);
  g.addColorStop(1, deep);
  ctx.fillStyle = g;
  ctx.fillRect(0, 0, W, H);
  const drift = easeOut(ms / SETTLE_MS);
  const blob = (cx: number, cy: number, r: number, color: string, alpha: number) => {
    const rg = ctx.createRadialGradient(cx, cy, 0, cx, cy, r);
    rg.addColorStop(0, hexA(color, alpha));
    rg.addColorStop(1, hexA(color, 0));
    ctx.fillStyle = rg;
    ctx.fillRect(0, 0, W, H);
  };
  blob(W * (0.95 - 0.08 * drift), H * (0.08 + 0.04 * drift), W * 0.75, glow, 0.55);
  blob(W * (0.05 + 0.06 * drift), H * (0.95 - 0.05 * drift), W * 0.8, mid, 0.5);
  // Fine diagonal lines for texture.
  ctx.save();
  ctx.globalAlpha = 0.05;
  ctx.strokeStyle = "#fff";
  ctx.lineWidth = 2;
  for (let x = -H; x < W; x += 48) {
    ctx.beginPath();
    ctx.moveTo(x, H);
    ctx.lineTo(x + H, 0);
    ctx.stroke();
  }
  ctx.restore();
}

function hexA(hex: string, a: number): string {
  const n = parseInt(hex.slice(1), 16);
  return `rgba(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255}, ${a})`;
}

function chrome(ctx: CanvasRenderingContext2D, H: number, brand: string, footer: string, index: string) {
  ctx.save();
  ctx.fillStyle = "rgba(255,255,255,0.92)";
  roundRect(ctx, MARGIN, 72, 44, 44, 12);
  ctx.fill();
  ctx.fillStyle = "rgba(0,0,0,0.75)";
  ctx.font = font(900, 26);
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.fillText("M", MARGIN + 22, 95);
  ctx.textAlign = "left";
  ctx.fillStyle = "rgba(255,255,255,0.92)";
  ctx.font = font(700, 30);
  ctx.fillText(brand, MARGIN + 62, 95);
  ctx.fillStyle = "rgba(255,255,255,0.6)";
  ctx.font = font(550, 28);
  ctx.textBaseline = "alphabetic";
  ctx.fillText(footer, MARGIN, H - 64);
  ctx.textAlign = "right";
  ctx.fillText(index, W - MARGIN, H - 64);
  ctx.restore();
}

function drawBlock(ctx: CanvasRenderingContext2D, p: Placed, y: number, ms: number, start: number) {
  const b = p.b;
  ctx.fillStyle = "#fff";
  ctx.textAlign = "left";
  ctx.textBaseline = "alphabetic";
  switch (b.k) {
    case "kicker":
      ctx.font = font(750, 32);
      ctx.fillStyle = "rgba(255,255,255,0.78)";
      ctx.fillText(b.text.toUpperCase(), MARGIN, y + 40);
      return;
    case "hero": {
      const k = easeOutExpo((ms - start) / 1300);
      ctx.font = font(850, p.size!);
      ctx.fillText(b.fmt(k >= 1 ? b.value : b.value * k), MARGIN, y + p.size! * 0.86);
      return;
    }
    case "title":
      ctx.font = font(800, p.size!);
      ctx.fillText(b.text, MARGIN, y + p.size! * 0.9);
      return;
    case "text":
      ctx.font = font(500, p.size!);
      ctx.fillStyle = `rgba(255,255,255,${b.alpha ?? 0.95})`;
      p.lines!.forEach((l, i) => ctx.fillText(l, MARGIN, y + p.size! * (1 + i * 1.32)));
      return;
    case "bars": {
      const grow = (i: number) => easeOut((ms - start - 120 - i * 110) / 700);
      b.items.forEach((it, i) => {
        const top = y + i * 112;
        ctx.font = font(650, 36);
        ctx.fillStyle = "#fff";
        let x = MARGIN;
        if (it.color) {
          ctx.fillStyle = it.color;
          ctx.beginPath();
          ctx.arc(MARGIN + 12, top + 26, 12, 0, Math.PI * 2);
          ctx.fill();
          ctx.strokeStyle = "rgba(255,255,255,0.85)";
          ctx.lineWidth = 3;
          ctx.stroke();
          x += 38;
        }
        ctx.fillStyle = "#fff";
        const label = it.label.length > 34 ? it.label.slice(0, 33) + "…" : it.label;
        ctx.fillText(label, x, top + 38);
        ctx.textAlign = "right";
        ctx.fillStyle = "rgba(255,255,255,0.8)";
        ctx.fillText(it.value, W - MARGIN, top + 38);
        ctx.textAlign = "left";
        ctx.fillStyle = "rgba(255,255,255,0.16)";
        roundRect(ctx, MARGIN, top + 58, INNER, 20, 10);
        ctx.fill();
        const max = Math.max(...b.items.map((q) => q.share), 1e-9);
        ctx.fillStyle = i === 0 ? "#fff" : "rgba(255,255,255,0.72)";
        roundRect(ctx, MARGIN, top + 58, Math.max(20, INNER * (it.share / max) * grow(i)), 20, 10);
        ctx.fill();
      });
      return;
    }
    case "hours": {
      const max = Math.max(...b.values, 1);
      const gap = 8;
      const bw = (INNER - gap * 23) / 24;
      const chartH = 260;
      b.values.forEach((v, h) => {
        const g = easeOut((ms - start - 80 - h * 30) / 600);
        const bh = Math.max(6, (v / max) * chartH * g);
        const hot = h >= b.highlight[0] && h <= b.highlight[1];
        ctx.fillStyle = hot ? "#fff" : "rgba(255,255,255,0.3)";
        roundRect(ctx, MARGIN + h * (bw + gap), y + chartH - bh, bw, bh, 4);
        ctx.fill();
      });
      ctx.font = font(550, 28);
      ctx.fillStyle = "rgba(255,255,255,0.7)";
      b.labels.forEach((l, i) => ctx.fillText(l, MARGIN + i * 6 * (bw + gap), y + chartH + 46));
      return;
    }
    case "series": {
      const max = Math.max(...b.values, 1);
      const n = b.values.length;
      const gap = n > 20 ? 5 : 12;
      const bw = (INNER - gap * (n - 1)) / n;
      const chartH = 210;
      b.values.forEach((v, i) => {
        const g = easeOut((ms - start - 80 - i * (600 / n)) / 600);
        const bh = Math.max(4, (v / max) * chartH * g);
        ctx.fillStyle = v === max ? "#fff" : "rgba(255,255,255,0.45)";
        roundRect(ctx, MARGIN + i * (bw + gap), y + chartH - bh, bw, bh, Math.min(6, bw / 2));
        ctx.fill();
      });
      ctx.font = font(550, 28);
      ctx.fillStyle = "rgba(255,255,255,0.7)";
      ctx.fillText(b.labels[0], MARGIN, y + chartH + 46);
      ctx.textAlign = "right";
      ctx.fillText(b.labels[1], W - MARGIN, y + chartH + 46);
      ctx.textAlign = "left";
      return;
    }
    case "stats": {
      const cw = (INNER - 24) / 2;
      b.items.forEach((it, i) => {
        const cx = MARGIN + (i % 2) * (cw + 24);
        const cy = y + Math.floor(i / 2) * 196;
        ctx.fillStyle = "rgba(255,255,255,0.12)";
        roundRect(ctx, cx, cy, cw, 172, 28);
        ctx.fill();
        ctx.fillStyle = "rgba(255,255,255,0.72)";
        ctx.font = font(600, 30);
        ctx.fillText(it.label, cx + 32, cy + 56);
        ctx.fillStyle = "#fff";
        const size = fitSize(ctx, it.value, 800, 64, cw - 64);
        ctx.font = font(800, size);
        ctx.fillText(it.value, cx + 32, cy + 134);
      });
      return;
    }
    case "chips": {
      ctx.font = font(650, 36);
      p.rows!.forEach((row, r) => {
        let x = MARGIN;
        row.forEach((c) => {
          ctx.fillStyle = "rgba(255,255,255,0.16)";
          roundRect(ctx, x, y + r * 92, c.w, 72, 36);
          ctx.fill();
          ctx.fillStyle = "#fff";
          ctx.fillText(c.text, x + 28, y + r * 92 + 48);
          x += c.w + 16;
        });
      });
      return;
    }
    case "gap":
      return;
  }
}

export interface DrawOptions {
  /** Height of the card: STORY_H or SQUARE_H. */
  H: number;
  brand: string;
  footer: string;
  index: string;
}

/** Draw `card` at `ms` milliseconds into its animation (≥ SETTLE_MS = final frame). */
export function drawCard(ctx: CanvasRenderingContext2D, card: Card, ms: number, o: DrawOptions) {
  const { H } = o;
  ctx.save();
  ctx.clearRect(0, 0, W, H);
  background(ctx, card, H, ms);
  chrome(ctx, H, o.brand, o.footer, o.index);
  // Final hero strings decide the layout so the number does not reflow while counting up.
  const finals = new Map<Block, string>();
  for (const b of card.blocks) if (b.k === "hero") finals.set(b, b.fmt(b.value));
  const placed = card.blocks.map((b) => measure(ctx, b, finals));
  const total = placed.reduce((s, p) => s + p.h, 0);
  const top = 170;
  const avail = H - top - 150;
  const scale = Math.min(1, avail / total);
  const y0 = top + (avail - total * scale) / 2;
  ctx.translate((W * (1 - scale)) / 2, y0);
  ctx.scale(scale, scale);
  let y = 0;
  let shown = 0;
  placed.forEach((p) => {
    if (p.b.k !== "gap") {
      const start = 120 + shown * 90;
      const local = easeOut((ms - start) / 550);
      ctx.save();
      ctx.globalAlpha = local;
      ctx.translate(0, (1 - local) * 46);
      drawBlock(ctx, p, y, ms, start);
      ctx.restore();
      shown++;
    }
    y += p.h;
  });
  ctx.restore();
}

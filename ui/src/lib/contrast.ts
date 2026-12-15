// Colour maths for themes: WCAG contrast, OKLab, colour-vision-deficiency simulation and fitting a
// custom accent so it stays readable.

export type Rgb = [number, number, number];

export function parseHex(hex: string | null | undefined): Rgb | null {
  if (typeof hex !== "string") return null;
  const m = /^#?([0-9a-f]{6})$/i.exec(hex.trim());
  if (!m) return null;
  const n = parseInt(m[1], 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

export function toHex([r, g, b]: Rgb): string {
  return "#" + [r, g, b].map((v) => Math.round(Math.min(255, Math.max(0, v))).toString(16).padStart(2, "0")).join("");
}

const toLinear = (c: number) => {
  const v = c / 255;
  return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
};
const fromLinear = (v: number) => 255 * (v <= 0.0031308 ? 12.92 * v : 1.055 * v ** (1 / 2.4) - 0.055);

/** WCAG relative luminance. */
export function luminance(rgb: Rgb): number {
  const [r, g, b] = rgb.map(toLinear);
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** WCAG contrast ratio (1–21). */
export function contrast(a: string, b: string): number {
  const x = parseHex(a);
  const y = parseHex(b);
  if (!x || !y) return 0;
  const [hi, lo] = [luminance(x), luminance(y)].sort((p, q) => q - p);
  return (hi + 0.05) / (lo + 0.05);
}

type Lab = [number, number, number];

function linearToOklab([r, g, b]: [number, number, number]): Lab {
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return [
    0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
  ];
}

function oklabToLinear([L, a, b]: Lab): [number, number, number] {
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  return [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ];
}

export function oklab(hex: string): Lab {
  const rgb = parseHex(hex) ?? [0, 0, 0];
  return linearToOklab(rgb.map(toLinear) as [number, number, number]);
}

/** Colour-vision-deficiency matrices (Machado, Oliveira & Fernandes 2009, severity 1.0), on linear RGB. */
const CVD: Record<"protan" | "deutan" | "tritan", number[][]> = {
  protan: [
    [0.152286, 1.052583, -0.204868],
    [0.114503, 0.786281, 0.099216],
    [-0.003882, -0.048116, 1.051998],
  ],
  deutan: [
    [0.367322, 0.860646, -0.227968],
    [0.280085, 0.672501, 0.047413],
    [-0.01182, 0.04294, 0.968881],
  ],
  tritan: [
    [1.255528, -0.076749, -0.178779],
    [-0.078411, 0.930809, 0.147602],
    [0.004733, 0.691367, 0.3039],
  ],
};
export type Vision = "normal" | keyof typeof CVD;

/** The colour as seen with `vision`, in OKLab. */
export function seenAs(hex: string, vision: Vision): Lab {
  const lin = (parseHex(hex) ?? [0, 0, 0]).map(toLinear) as [number, number, number];
  if (vision === "normal") return linearToOklab(lin);
  const m = CVD[vision];
  const sim = m.map((row) => Math.min(1, Math.max(0, row[0] * lin[0] + row[1] * lin[1] + row[2] * lin[2]))) as [number, number, number];
  return linearToOklab(sim);
}

/** OKLab distance ×100 (≈ just noticeable at 2, clearly distinct from about 8). */
export function deltaE(a: Lab, b: Lab): number {
  return 100 * Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
}

/** Black or white, whichever reads better on `bg`. */
export function inkFor(bg: string): string {
  return contrast("#000000", bg) >= contrast("#ffffff", bg) ? "#0b0b10" : "#ffffff";
}

/**
 * Move a custom accent's lightness (keeping its hue) until it reaches `min` contrast against every
 * background in `against`. Returns the colour unchanged when it already passes.
 */
export function fitAccent(hex: string, against: string[], min = 4.5): string {
  const ok = (h: string) => against.every((b) => contrast(h, b) >= min);
  if (!parseHex(hex)) return hex;
  if (ok(hex)) return toHex(parseHex(hex)!);
  const [L, a, b] = oklab(hex);
  const dark = against.reduce((s, x) => s + luminance(parseHex(x) ?? [0, 0, 0]), 0) / against.length < 0.18;
  for (let i = 1; i <= 100; i++) {
    const nl = dark ? L + i * 0.01 : L - i * 0.01;
    if (nl < 0 || nl > 1) break;
    // Fade the chroma a little as lightness moves away, so the colour stays inside sRGB.
    const k = Math.max(0, 1 - i * 0.008);
    const rgb = oklabToLinear([nl, a * k, b * k]).map(fromLinear) as Rgb;
    const h = toHex(rgb);
    if (ok(h)) return h;
  }
  return dark ? "#ffffff" : "#000000";
}

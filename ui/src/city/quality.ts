// Rendering quality for the 3D city, picked from what the device reports.

export type Quality = "low" | "medium" | "high";
export type QualitySetting = Quality | "auto";

export interface QualityProfile {
  /** Device pixel ratio range for the canvas. */
  dpr: [number, number];
  antialias: boolean;
  cars: number;
  streetLights: boolean;
  trees: boolean;
  stars: number;
}

export const PROFILES: Record<Quality, QualityProfile> = {
  low: { dpr: [0.75, 1], antialias: false, cars: 0, streetLights: false, trees: false, stars: 0 },
  medium: { dpr: [1, 1.5], antialias: true, cars: 40, streetLights: true, trees: true, stars: 300 },
  high: { dpr: [1, 2], antialias: true, cars: 110, streetLights: true, trees: true, stars: 700 },
};

export interface DeviceInfo {
  /** WebGL renderer string ("" when unknown); null when WebGL is not available. */
  renderer: string | null;
  cores: number;
  /** GB, as `navigator.deviceMemory` reports it (8 when unknown). */
  memory: number;
  /** Touch screen as the main pointer (phones, tablets). */
  coarse: boolean;
}

/** Quality for a device: software rendering and weak machines get `low`, integrated or mobile
 *  graphics `medium`, everything else `high`. */
export function qualityFor(d: DeviceInfo): Quality {
  if (d.renderer === null) return "low";
  if (/swiftshader|llvmpipe|softpipe|software|basic render/i.test(d.renderer)) return "low";
  if (d.cores <= 2 || d.memory <= 2) return "low";
  if (d.coarse || d.cores <= 4 || d.memory <= 4) return "medium";
  if (/intel|mali|adreno|powervr|videocore/i.test(d.renderer)) return "medium";
  return "high";
}

export function deviceInfo(): DeviceInfo {
  let renderer: string | null = null;
  try {
    const canvas = document.createElement("canvas");
    const gl = (canvas.getContext("webgl2") ?? canvas.getContext("webgl")) as WebGLRenderingContext | null;
    if (gl) {
      const ext = gl.getExtension("WEBGL_debug_renderer_info");
      renderer = String(ext ? gl.getParameter(ext.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER)) || "";
      gl.getExtension("WEBGL_lose_context")?.loseContext();
    }
  } catch {
    renderer = null;
  }
  const nav = navigator as Navigator & { deviceMemory?: number };
  return {
    renderer,
    cores: nav.hardwareConcurrency || 4,
    memory: nav.deviceMemory ?? 8,
    coarse: typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches,
  };
}

let detected: Quality | null = null;
/** Detected once per app run. */
export function detectQuality(): Quality {
  detected ??= qualityFor(deviceInfo());
  return detected;
}

/** One step down (used when the frame rate stays low). */
export function lower(q: Quality): Quality {
  return q === "high" ? "medium" : "low";
}

export function prefersReducedMotion(): boolean {
  return typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
}

import { OrbitControls } from "@react-three/drei";
import { Canvas, useFrame, useThree, type ThreeEvent } from "@react-three/fiber";
import { useEffect, useLayoutEffect, useMemo, useRef } from "react";
import * as THREE from "three";
import type { CityData } from "@/bindings/CityData";
import { cityLayout, FOOT, rand, type CityLayout } from "./layout";
import { PROFILES, type Quality } from "./quality";

/** Height of the tallest building, in lots. */
export const MAX_H = 9;
const MIN_H = 0.12;
/** Pavement height: buildings, parks and lamps stand on it. */
const KERB = 0.08;
const GROW_MS = 1100;
const STAGGER_MS = 9;
const FOG = "#120f1f";

export interface Hover {
  index: number;
  x: number;
  y: number;
}

interface Props {
  data: CityData;
  /** Target height (0–1) per day, same order as `data.days`. */
  heights: number[];
  colors: string[];
  /** Share of lit windows per day (0–1), same order as `data.days`. */
  glow: number[];
  hovered: number | null;
  onHover: (h: Hover | null) => void;
  quality: Quality;
  reducedMotion: boolean;
  /** Local day number of today: later days are empty lots, earlier days without use are parks. */
  today: number;
  /** Short month names, January first. */
  monthNames: string[];
  /** Receives the frame rate once a second. */
  onFps?: (fps: number) => void;
  /** Called once when the frame rate stays low, so the page can lower the quality. */
  onSlow?: () => void;
  /** Receives a function that renders the current view and returns it as a PNG blob. */
  captureRef?: (capture: () => Promise<Blob | null>) => void;
}

const ease = (t: number) => 1 - Math.pow(1 - Math.min(1, Math.max(0, t)), 3);

// ------------------------------------------------------------------------------ buildings

/** Standard material with lit windows on the facades and the tool's colour on the roof. */
function buildingMaterial() {
  const uniforms = { uHover: { value: -1 } };
  const m = new THREE.MeshStandardMaterial({ roughness: 0.62, metalness: 0.18 });
  m.onBeforeCompile = (sh) => {
    sh.uniforms.uHover = uniforms.uHover;
    sh.vertexShader = sh.vertexShader
      .replace(
        "#include <common>",
        `#include <common>
attribute float aGlow;
varying vec3 vLocal;
varying vec3 vNrm;
varying float vId;
varying float vGlow;
varying float vH;`,
      )
      .replace(
        "#include <begin_vertex>",
        `#include <begin_vertex>
vec3 sc = vec3(length(instanceMatrix[0].xyz), length(instanceMatrix[1].xyz), length(instanceMatrix[2].xyz));
vLocal = position * sc;
vNrm = normal;
vId = float(gl_InstanceID);
vGlow = aGlow;
vH = sc.y;`,
      );
    sh.fragmentShader = sh.fragmentShader
      .replace(
        "#include <common>",
        `#include <common>
uniform float uHover;
varying vec3 vLocal;
varying vec3 vNrm;
varying float vId;
varying float vGlow;
varying float vH;
float cityHash(vec3 p) {
  p = fract(p * 0.3183099 + 0.1);
  p *= 17.0;
  return fract(p.x * p.y * p.z * (p.x + p.y + p.z));
}`,
      )
      .replace(
        "#include <color_fragment>",
        `#include <color_fragment>
vec3 tint = diffuseColor.rgb;
float side = 1.0 - step(0.5, abs(vNrm.y));
float roof = step(0.5, vNrm.y);
diffuseColor.rgb = mix(vec3(0.05, 0.05, 0.08), tint, 0.16 + 0.14 * roof);`,
      )
      .replace(
        "#include <emissivemap_fragment>",
        `#include <emissivemap_fragment>
// Interpolated varyings carry tiny errors that the hash below amplifies into per-pixel noise
// (speckled, half-lit windows, worst on D3D/ANGLE): hash only exact integers.
float id = floor(vId + 0.5);
vec3 nrm = floor(vNrm + 0.5);
float u = abs(nrm.x) > 0.5 ? vLocal.z : vLocal.x;
vec2 g = vec2((u + ${(FOOT / 2).toFixed(3)}) * 5.6, vLocal.y * 2.8);
vec2 f = fract(g);
vec2 cell = floor(g);
float win = step(0.22, f.x) * step(f.x, 0.78) * step(0.3, f.y) * step(f.y, 0.76);
float facing = nrm.x * 3.0 + nrm.z * 7.0;
float r = cityHash(vec3(cell, mod(id, 97.0) * 1.37 + floor(id / 97.0) * 0.61 + facing));
float lit = step(1.0 - (0.1 + 0.55 * vGlow), r);
float inside = step(0.36, vLocal.y) * step(vLocal.y, vH - 0.22);
vec3 warm = mix(vec3(1.0, 0.8, 0.52), vec3(0.66, 0.8, 1.0), step(0.78, fract(r * 13.7)));
vec3 lamp = mix(warm, tint, 0.28) * (0.75 + 0.7 * fract(r * 7.3));
totalEmissiveRadiance += side * win * inside * (lit * lamp + (1.0 - lit) * vec3(0.015, 0.025, 0.05));
totalEmissiveRadiance += roof * tint * 0.16;
totalEmissiveRadiance += side * smoothstep(vH - 0.14, vH, vLocal.y) * step(0.3, vH) * tint * 0.85;
float hov = 1.0 - step(0.5, abs(id - uHover));
totalEmissiveRadiance += hov * (tint * 0.7 + vec3(0.18));`,
      );
  };
  m.customProgramCacheKey = () => "myaistats-city-buildings-2";
  return { material: m, uniforms };
}

function Buildings({
  data,
  layout,
  heights,
  colors,
  glow,
  hovered,
  onHover,
  reducedMotion,
}: Pick<Props, "data" | "heights" | "colors" | "glow" | "hovered" | "onHover" | "reducedMotion"> & { layout: CityLayout }) {
  const mesh = useRef<THREE.InstancedMesh>(null);
  const antennas = useRef<THREE.InstancedMesh>(null);
  const beacons = useRef<THREE.InstancedMesh>(null);
  const n = data.days.length;
  const from = useRef<Float32Array>(new Float32Array(0));
  const cur = useRef<Float32Array>(new Float32Array(0));
  const start = useRef(0);
  const animating = useRef(true);
  const tmp = useMemo(() => new THREE.Object3D(), []);
  const color = useMemo(() => new THREE.Color(), []);
  const invalidate = useThree((s) => s.invalidate);
  const { material, uniforms } = useMemo(buildingMaterial, []);
  useEffect(() => () => material.dispose(), [material]);

  // A box standing on the pavement: origin at the bottom centre.
  const geometry = useMemo(() => {
    const g = new THREE.BoxGeometry(FOOT, 1, FOOT);
    g.translate(0, 0.5, 0);
    g.setAttribute("aGlow", new THREE.InstancedBufferAttribute(new Float32Array(Math.max(n, 1)), 1));
    return g;
  }, [n]);
  useEffect(() => () => geometry.dispose(), [geometry]);

  // The tallest buildings carry an antenna with a red beacon.
  const tallest = useMemo(() => {
    const order = heights.map((h, i) => [h, i] as const).sort((a, b) => b[0] - a[0]);
    return order.slice(0, Math.max(3, Math.round(n * 0.03))).filter(([h]) => h > 0.45).map(([, i]) => i);
  }, [heights, n]);

  useLayoutEffect(() => {
    const prev = cur.current;
    from.current = new Float32Array(n);
    for (let i = 0; i < n; i++) from.current[i] = prev.length === n ? prev[i] : 0;
    cur.current = new Float32Array(from.current);
    start.current = performance.now();
    animating.current = true;
    invalidate();
  }, [heights, n, invalidate]);

  useLayoutEffect(() => {
    const m = mesh.current;
    if (!m) return;
    for (let i = 0; i < n; i++) m.setColorAt(i, color.set(colors[i] ?? "#888"));
    if (m.instanceColor) m.instanceColor.needsUpdate = true;
    const a = geometry.getAttribute("aGlow") as THREE.InstancedBufferAttribute;
    for (let i = 0; i < n; i++) a.setX(i, glow[i] ?? 0);
    a.needsUpdate = true;
    invalidate();
  }, [colors, glow, n, color, geometry, invalidate]);

  useEffect(() => {
    uniforms.uHover.value = hovered ?? -1;
    invalidate();
  }, [hovered, uniforms, invalidate]);

  const placeAntennas = () => {
    const a = antennas.current;
    const b = beacons.current;
    if (!a || !b) return;
    tallest.forEach((i, k) => {
      const p = layout.buildings[i];
      const top = KERB + cur.current[i];
      tmp.position.set(p.x, top + 0.45, p.z);
      tmp.scale.set(1, 1, 1);
      tmp.updateMatrix();
      a.setMatrixAt(k, tmp.matrix);
      tmp.position.set(p.x, top + 0.92, p.z);
      tmp.updateMatrix();
      b.setMatrixAt(k, tmp.matrix);
    });
    a.count = b.count = tallest.length;
    a.instanceMatrix.needsUpdate = b.instanceMatrix.needsUpdate = true;
  };

  useFrame(({ clock }) => {
    const b = beacons.current;
    if (b && !reducedMotion) {
      const mat = b.material as THREE.MeshBasicMaterial;
      mat.opacity = 0.35 + 0.65 * (0.5 + 0.5 * Math.sin(clock.elapsedTime * 2.6));
    }
    const m = mesh.current;
    if (!m || !animating.current) return;
    const t = reducedMotion ? Infinity : performance.now() - start.current;
    let done = true;
    for (let i = 0; i < n; i++) {
      const p = layout.buildings[i];
      const k = ease((t - data.days[i].week * STAGGER_MS) / GROW_MS);
      if (k < 1) done = false;
      const target = heights[i] > 0 ? Math.max(MIN_H, heights[i] * MAX_H) : 0;
      const h = from.current[i] + (target - from.current[i]) * k;
      cur.current[i] = h;
      tmp.position.set(p.x, KERB, p.z);
      tmp.scale.set(1, Math.max(h, 0.0001), 1);
      tmp.updateMatrix();
      m.setMatrixAt(i, tmp.matrix);
    }
    m.instanceMatrix.needsUpdate = true;
    m.computeBoundingSphere();
    placeAntennas();
    if (done) animating.current = false;
    else invalidate();
  });

  const move = (e: ThreeEvent<PointerEvent>) => {
    e.stopPropagation();
    if (e.instanceId == null) return;
    onHover({ index: e.instanceId, x: e.nativeEvent.offsetX, y: e.nativeEvent.offsetY });
  };

  return (
    <>
      <instancedMesh key={n} ref={mesh} args={[geometry, material, Math.max(n, 1)]} onPointerMove={move} onPointerOut={() => onHover(null)} />
      <instancedMesh ref={antennas} args={[undefined, undefined, Math.max(tallest.length, 1)]} raycast={() => null}>
        <cylinderGeometry args={[0.025, 0.04, 0.9, 5]} />
        <meshStandardMaterial color="#2a2838" />
      </instancedMesh>
      <instancedMesh ref={beacons} args={[undefined, undefined, Math.max(tallest.length, 1)]} raycast={() => null}>
        <sphereGeometry args={[0.07, 8, 6]} />
        <meshBasicMaterial color="#ff4d5e" transparent toneMapped={false} />
      </instancedMesh>
    </>
  );
}

// ------------------------------------------------------------------------------ streets

/** Ground, pavement per district, roads with lane markings and month names. */
function Streets({ layout, monthNames }: { layout: CityLayout; monthNames: string[] }) {
  // Wide enough that its edge disappears in the fog.
  const pad = 160;
  const dashes = useMemo(() => {
    const out: { x: number; z: number; alongX: boolean }[] = [];
    for (const r of layout.roads) {
      const alongX = r.z0 === r.z1;
      const len = alongX ? r.x1 - r.x0 : r.z1 - r.z0;
      for (let s = 0.6; s < len; s += 1.2) out.push({ x: alongX ? r.x0 + s : r.x0, z: alongX ? r.z0 : r.z0 + s, alongX });
    }
    return out;
  }, [layout]);
  const dashMesh = useRef<THREE.InstancedMesh>(null);
  useLayoutEffect(() => {
    const m = dashMesh.current;
    if (!m) return;
    const o = new THREE.Object3D();
    dashes.forEach((d, i) => {
      o.position.set(d.x, 0.012, d.z);
      o.rotation.set(-Math.PI / 2, 0, d.alongX ? 0 : Math.PI / 2);
      o.updateMatrix();
      m.setMatrixAt(i, o.matrix);
    });
    m.instanceMatrix.needsUpdate = true;
  }, [dashes]);
  const labels = useMemo(() => monthNames.map((name) => textTexture(name)), [monthNames]);
  useEffect(() => () => labels.forEach((l) => l.dispose()), [labels]);

  return (
    <group>
      <mesh rotation-x={-Math.PI / 2} position={[layout.center[0], 0, layout.center[1]]} raycast={() => null}>
        <planeGeometry args={[layout.width + pad * 2, layout.depth + pad * 2]} />
        <meshStandardMaterial color="#0b0b12" roughness={1} />
      </mesh>
      {layout.roads.map((r, i) => {
        const alongX = r.z0 === r.z1;
        const len = alongX ? r.x1 - r.x0 : r.z1 - r.z0;
        return (
          <mesh key={i} rotation-x={-Math.PI / 2} position={[(r.x0 + r.x1) / 2, 0.006, (r.z0 + r.z1) / 2]} raycast={() => null}>
            <planeGeometry args={alongX ? [len, r.width] : [r.width, len]} />
            <meshStandardMaterial color="#1c1b29" roughness={0.9} />
          </mesh>
        );
      })}
      <instancedMesh ref={dashMesh} args={[undefined, undefined, Math.max(dashes.length, 1)]} raycast={() => null}>
        <planeGeometry args={[0.5, 0.05]} />
        <meshBasicMaterial color="#8a7a4a" toneMapped={false} />
      </instancedMesh>
      {layout.districts.map((d) => (
        <group key={d.month}>
          <mesh position={[(d.x0 + d.x1) / 2, KERB / 2, (d.z0 + d.z1) / 2]} raycast={() => null}>
            <boxGeometry args={[d.x1 - d.x0 + 0.3, KERB, d.z1 - d.z0 + 0.3]} />
            <meshStandardMaterial color="#1b1a26" roughness={0.85} />
          </mesh>
          <mesh rotation-x={-Math.PI / 2} position={[d.x0 + 1.6, 0.02, d.z1 + 0.75]} raycast={() => null}>
            <planeGeometry args={[3, 0.75]} />
            <meshBasicMaterial map={labels[d.month]} transparent depthWrite={false} toneMapped={false} />
          </mesh>
        </group>
      ))}
    </group>
  );
}

/** A month name drawn on a canvas (no font downloads). */
function textTexture(text: string) {
  const c = document.createElement("canvas");
  c.width = 512;
  c.height = 128;
  const g = c.getContext("2d")!;
  g.fillStyle = "rgba(170, 160, 210, 0.75)";
  g.font = "600 76px system-ui, -apple-system, Segoe UI, sans-serif";
  g.textBaseline = "middle";
  g.fillText(text.toUpperCase(), 8, 68);
  const t = new THREE.CanvasTexture(c);
  t.colorSpace = THREE.SRGBColorSpace;
  t.anisotropy = 4;
  return t;
}

/** Soft round glow for the pools of light under street lamps. */
function glowTexture() {
  const c = document.createElement("canvas");
  c.width = c.height = 64;
  const g = c.getContext("2d")!;
  const r = g.createRadialGradient(32, 32, 0, 32, 32, 32);
  r.addColorStop(0, "rgba(255, 214, 160, 0.9)");
  r.addColorStop(1, "rgba(255, 214, 160, 0)");
  g.fillStyle = r;
  g.fillRect(0, 0, 64, 64);
  return new THREE.CanvasTexture(c);
}

// ------------------------------------------------------------------------------ details

function Parks({ layout, trees }: { layout: CityLayout; trees: boolean }) {
  const parks = useMemo(() => layout.lots.filter((l) => l.kind === "park"), [layout]);
  const lawn = useRef<THREE.InstancedMesh>(null);
  const crowns = useRef<THREE.InstancedMesh>(null);
  const treeSpots = useMemo(
    () =>
      trees
        ? parks.flatMap((p) => {
            const count = 1 + Math.floor(rand(p.day) * 2.5);
            return Array.from({ length: count }, (_, k) => ({
              x: p.x + (rand(p.day * 7 + k) - 0.5) * FOOT * 0.75,
              z: p.z + (rand(p.day * 13 + k) - 0.5) * FOOT * 0.75,
              s: 0.7 + rand(p.day * 3 + k) * 0.6,
            }));
          })
        : [],
    [parks, trees],
  );
  useLayoutEffect(() => {
    const o = new THREE.Object3D();
    const l = lawn.current;
    if (l) {
      parks.forEach((p, i) => {
        o.position.set(p.x, KERB + 0.01, p.z);
        o.scale.set(1, 1, 1);
        o.updateMatrix();
        l.setMatrixAt(i, o.matrix);
      });
      l.instanceMatrix.needsUpdate = true;
    }
    const c = crowns.current;
    if (c) {
      treeSpots.forEach((t, i) => {
        o.position.set(t.x, KERB + 0.26 * t.s, t.z);
        o.scale.setScalar(t.s);
        o.updateMatrix();
        c.setMatrixAt(i, o.matrix);
      });
      c.instanceMatrix.needsUpdate = true;
    }
  }, [parks, treeSpots]);
  return (
    <>
      <instancedMesh ref={lawn} args={[undefined, undefined, Math.max(parks.length, 1)]} raycast={() => null}>
        <boxGeometry args={[FOOT + 0.1, 0.02, FOOT + 0.1]} />
        <meshStandardMaterial color="#123222" roughness={1} />
      </instancedMesh>
      {treeSpots.length > 0 && (
        <instancedMesh ref={crowns} args={[undefined, undefined, treeSpots.length]} raycast={() => null}>
          <coneGeometry args={[0.16, 0.52, 6]} />
          <meshStandardMaterial color="#1f5c3c" roughness={0.9} />
        </instancedMesh>
      )}
    </>
  );
}

function StreetLights({ layout }: { layout: CityLayout }) {
  const spots = useMemo(() => {
    const out: { x: number; z: number }[] = [];
    for (const r of layout.roads) {
      const alongX = r.z0 === r.z1;
      const len = alongX ? r.x1 - r.x0 : r.z1 - r.z0;
      const off = r.width / 2 + 0.12;
      for (let s = 1.5; s < len - 1; s += 3.2)
        for (const side of [-1, 1])
          out.push(alongX ? { x: r.x0 + s + (side > 0 ? 1.6 : 0), z: r.z0 + side * off } : { x: r.x0 + side * off, z: r.z0 + s + (side > 0 ? 1.6 : 0) });
    }
    return out;
  }, [layout]);
  const poles = useRef<THREE.InstancedMesh>(null);
  const lamps = useRef<THREE.InstancedMesh>(null);
  const pools = useRef<THREE.InstancedMesh>(null);
  const tex = useMemo(glowTexture, []);
  useEffect(() => () => tex.dispose(), [tex]);
  useLayoutEffect(() => {
    const o = new THREE.Object3D();
    spots.forEach((p, i) => {
      o.rotation.set(0, 0, 0);
      o.position.set(p.x, 0.35, p.z);
      o.updateMatrix();
      poles.current?.setMatrixAt(i, o.matrix);
      o.position.set(p.x, 0.72, p.z);
      o.updateMatrix();
      lamps.current?.setMatrixAt(i, o.matrix);
      o.position.set(p.x, 0.015, p.z);
      o.rotation.set(-Math.PI / 2, 0, 0);
      o.updateMatrix();
      pools.current?.setMatrixAt(i, o.matrix);
    });
    for (const m of [poles.current, lamps.current, pools.current]) if (m) m.instanceMatrix.needsUpdate = true;
  }, [spots]);
  const n = Math.max(spots.length, 1);
  return (
    <>
      <instancedMesh ref={poles} args={[undefined, undefined, n]} raycast={() => null}>
        <cylinderGeometry args={[0.018, 0.025, 0.7, 5]} />
        <meshStandardMaterial color="#26243a" />
      </instancedMesh>
      <instancedMesh ref={lamps} args={[undefined, undefined, n]} raycast={() => null}>
        <sphereGeometry args={[0.055, 8, 6]} />
        <meshBasicMaterial color="#ffd9a3" toneMapped={false} />
      </instancedMesh>
      <instancedMesh ref={pools} args={[undefined, undefined, n]} raycast={() => null}>
        <planeGeometry args={[1.5, 1.5]} />
        <meshBasicMaterial map={tex} transparent opacity={0.32} depthWrite={false} blending={THREE.AdditiveBlending} toneMapped={false} />
      </instancedMesh>
    </>
  );
}

/** Head- and tail-lights moving along the avenues. */
function Traffic({ layout, count }: { layout: CityLayout; count: number }) {
  const cars = useMemo(
    () =>
      Array.from({ length: count }, (_, i) => {
        const road = layout.roads[Math.floor(rand(i * 5.1) * layout.roads.length)];
        const dir = rand(i * 3.3) < 0.5 ? 1 : -1;
        return { road, dir, lane: dir * road.width * 0.22, speed: 1.6 + rand(i * 7.7) * 2.2, phase: rand(i * 1.9) };
      }),
    [layout, count],
  );
  const body = useRef<THREE.InstancedMesh>(null);
  const o = useMemo(() => new THREE.Object3D(), []);
  const head = useMemo(() => new THREE.Color("#fff1cf"), []);
  const tail = useMemo(() => new THREE.Color("#ff3b4f"), []);
  useLayoutEffect(() => {
    const m = body.current;
    if (!m) return;
    // Cars coming towards the default camera show headlights, the others tail-lights.
    cars.forEach((c, i) => m.setColorAt(i, (c.road.z0 === c.road.z1 ? c.dir < 0 : c.dir > 0) ? head : tail));
    if (m.instanceColor) m.instanceColor.needsUpdate = true;
  }, [cars, head, tail]);
  useFrame(({ clock }) => {
    const m = body.current;
    if (!m) return;
    const t = clock.elapsedTime;
    cars.forEach((c, i) => {
      const r = c.road;
      const alongX = r.z0 === r.z1;
      const len = alongX ? r.x1 - r.x0 : r.z1 - r.z0;
      let s = ((c.phase * len + t * c.speed) % len) / len;
      if (c.dir < 0) s = 1 - s;
      o.position.set(alongX ? r.x0 + s * len : r.x0 + c.lane, 0.07, alongX ? r.z0 + c.lane : r.z0 + s * len);
      o.rotation.set(0, alongX ? 0 : Math.PI / 2, 0);
      o.updateMatrix();
      m.setMatrixAt(i, o.matrix);
    });
    m.instanceMatrix.needsUpdate = true;
  });
  return (
    <instancedMesh ref={body} args={[undefined, undefined, Math.max(count, 1)]} raycast={() => null}>
      <boxGeometry args={[0.34, 0.07, 0.14]} />
      <meshBasicMaterial toneMapped={false} />
    </instancedMesh>
  );
}

/** Night sky: fog colour at the horizon, darker above, so the ground meets it without a seam. */
function Sky() {
  const material = useMemo(
    () =>
      new THREE.ShaderMaterial({
        side: THREE.BackSide,
        depthWrite: false,
        fog: false,
        uniforms: { uHorizon: { value: new THREE.Color(FOG) }, uTop: { value: new THREE.Color("#04030a") }, uGlow: { value: new THREE.Color("#3a2a55") } },
        vertexShader: `varying vec3 vDir; void main() { vDir = normalize(position); gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }`,
        fragmentShader: `uniform vec3 uHorizon; uniform vec3 uTop; uniform vec3 uGlow; varying vec3 vDir;
void main() {
  float y = max(vDir.y, 0.0);
  vec3 c = mix(uHorizon, uTop, smoothstep(0.0, 0.55, y));
  // Below and at the horizon the sky is exactly the fog colour, so the fogged ground meets it.
  c += uGlow * 0.35 * smoothstep(0.0, 0.04, y) * exp(-y * 9.0);
  gl_FragColor = vec4(c, 1.0);
  #include <colorspace_fragment>
}`,
      }),
    [],
  );
  useEffect(() => () => material.dispose(), [material]);
  const camera = useThree((s) => s.camera);
  const sky = useRef<THREE.Mesh>(null);
  // The dome follows the camera, so it is always at the horizon.
  useFrame(() => sky.current?.position.copy(camera.position));
  return (
    <mesh ref={sky} material={material} raycast={() => null} renderOrder={-1} frustumCulled={false}>
      <sphereGeometry args={[400, 48, 24]} />
    </mesh>
  );
}

function Stars({ count }: { count: number }) {
  const geometry = useMemo(() => {
    const p = new Float32Array(count * 3);
    for (let i = 0; i < count; i++) {
      const a = rand(i * 2.1) * Math.PI * 2;
      const e = 0.18 + rand(i * 4.7) * 1.2;
      p[i * 3] = Math.cos(a) * Math.cos(e) * 350;
      p[i * 3 + 1] = Math.sin(e) * 350;
      p[i * 3 + 2] = Math.sin(a) * Math.cos(e) * 350;
    }
    const g = new THREE.BufferGeometry();
    g.setAttribute("position", new THREE.BufferAttribute(p, 3));
    return g;
  }, [count]);
  useEffect(() => () => geometry.dispose(), [geometry]);
  return (
    <points geometry={geometry} raycast={() => null}>
      <pointsMaterial color="#cfc8ff" size={1.4} sizeAttenuation={false} transparent opacity={0.7} fog={false} />
    </points>
  );
}

// ------------------------------------------------------------------------------ frame

function Fps({ onFps, onSlow, watch }: { onFps?: (fps: number) => void; onSlow?: () => void; watch: boolean }) {
  const frames = useRef(0);
  const since = useRef(performance.now());
  const slow = useRef(0);
  const told = useRef(false);
  useFrame(() => {
    frames.current++;
    const now = performance.now();
    if (now - since.current >= 1000) {
      const fps = Math.round((frames.current * 1000) / (now - since.current));
      onFps?.(fps);
      // Only a continuously animated scene says anything about the device.
      if (watch && !told.current) {
        slow.current = fps < 28 ? slow.current + 1 : 0;
        if (slow.current >= 4) {
          told.current = true;
          onSlow?.();
        }
      }
      frames.current = 0;
      since.current = now;
    }
  });
  return null;
}

/** Distance at which the whole city fits the view from the default direction. */
function fitDistance(layout: CityLayout, fov: number, aspect: number) {
  const r = Math.hypot(layout.width / 2, layout.depth / 2, MAX_H / 3);
  const v = THREE.MathUtils.degToRad(fov) / 2;
  const h = Math.atan(Math.tan(v) * aspect);
  return (r / Math.sin(Math.min(v, h))) * 0.7;
}

// From the south-west, above the rooftops.
const VIEW = new THREE.Vector3(-0.4, 0.5, 1).normalize();

function Rig({ layout }: { layout: CityLayout }) {
  const camera = useThree((s) => s.camera) as THREE.PerspectiveCamera;
  const aspect = useThree((s) => s.size.width / Math.max(1, s.size.height));
  const placed = useRef<CityLayout | null>(null);
  useEffect(() => {
    // Only on a new city, so a resize does not undo the user's orbit.
    if (placed.current === layout) return;
    placed.current = layout;
    const [cx, cz] = layout.center;
    const d = fitDistance(layout, camera.fov, aspect);
    camera.position.set(cx + VIEW.x * d, VIEW.y * d, cz + VIEW.z * d);
    camera.lookAt(cx, 1.2, cz);
  }, [camera, layout, aspect]);
  return null;
}

/** PNG of the current view: render a frame now and read it before the buffer is cleared. */
function Capture({ captureRef }: { captureRef?: Props["captureRef"] }) {
  const { gl, scene, camera } = useThree();
  useEffect(() => {
    captureRef?.(
      () =>
        new Promise((resolve) => {
          gl.render(scene, camera);
          gl.domElement.toBlob(resolve, "image/png");
        }),
    );
  }, [captureRef, gl, scene, camera]);
  return null;
}

export default function CityScene(props: Props) {
  const { data, onFps, onSlow, captureRef, quality, reducedMotion, today, monthNames } = props;
  const profile = PROFILES[quality];
  const layout = useMemo(() => cityLayout(data, today), [data, today]);
  const cars = reducedMotion ? 0 : profile.cars;
  const [cx, cz] = layout.center;
  return (
    <Canvas
      key={profile.antialias ? "aa" : "plain"}
      camera={{ fov: 40, near: 0.1, far: 900 }}
      dpr={profile.dpr}
      gl={{ antialias: profile.antialias, powerPreference: quality === "low" ? "low-power" : "high-performance" }}
      // Only moving cars need every frame; otherwise draw when something changes.
      frameloop={cars > 0 ? "always" : "demand"}
      onPointerMissed={() => props.onHover(null)}
    >
      <fogExp2 attach="fog" args={[FOG, 0.21 / Math.hypot(layout.width / 2, layout.depth / 2)]} />
      <Sky />
      <Rig layout={layout} />
      <Capture captureRef={captureRef} />
      <Fps key={quality} onFps={onFps} onSlow={onSlow} watch={cars > 0} />
      <hemisphereLight args={["#7a78c0", "#0b0a12", 0.55]} />
      <ambientLight intensity={0.12} />
      <directionalLight position={[cx - 40, 60, cz - 30]} intensity={0.75} color="#a9b8ff" />
      <directionalLight position={[cx + 30, 18, cz + 40]} intensity={0.25} color="#ffb98a" />
      <Streets layout={layout} monthNames={monthNames} />
      <Parks layout={layout} trees={profile.trees} />
      {profile.streetLights && <StreetLights layout={layout} />}
      {cars > 0 && <Traffic layout={layout} count={cars} />}
      {profile.stars > 0 && <Stars count={profile.stars} />}
      <Buildings {...props} layout={layout} />
      <OrbitControls
        target={[cx, 1.2, cz]}
        enableDamping
        dampingFactor={0.08}
        minDistance={6}
        maxDistance={layout.width * 3}
        maxPolarAngle={Math.PI / 2.25}
      />
    </Canvas>
  );
}

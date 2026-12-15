import { OrbitControls } from "@react-three/drei";
import { Canvas, useFrame, useThree, type ThreeEvent } from "@react-three/fiber";
import { useEffect, useLayoutEffect, useMemo, useRef } from "react";
import * as THREE from "three";
import type { CityData } from "@/bindings/CityData";

/** Layout in grid units (one unit = one day cell), matching the Rust STL layout. */
export const CELL = 0.82;
export const MAX_H = 12;
const PLATE = 0.5;
const MIN_H = 0.12;
const GROW_MS = 900;
const STAGGER_MS = 14;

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
  hovered: number | null;
  onHover: (h: Hover | null) => void;
  /** Receives the frame rate once a second. */
  onFps?: (fps: number) => void;
  /** Receives a function that renders the current view and returns it as a PNG blob. */
  captureRef?: (capture: () => Promise<Blob | null>) => void;
}

const ease = (t: number) => 1 - Math.pow(1 - Math.min(1, Math.max(0, t)), 3);

function Buildings({ data, heights, colors, hovered, onHover }: Omit<Props, "onFps" | "canvasRef">) {
  const mesh = useRef<THREE.InstancedMesh>(null);
  const n = data.days.length;
  const from = useRef<Float32Array>(new Float32Array(0));
  const cur = useRef<Float32Array>(new Float32Array(0));
  const start = useRef(0);
  const animating = useRef(true);
  const tmp = useMemo(() => new THREE.Object3D(), []);
  const color = useMemo(() => new THREE.Color(), []);

  // A unit box standing on the plate: origin at the bottom centre.
  const geometry = useMemo(() => {
    const g = new THREE.BoxGeometry(CELL, 1, CELL);
    g.translate(0, 0.5, 0);
    return g;
  }, []);

  // New targets: animate from the current heights (from zero on the first render).
  useLayoutEffect(() => {
    const prev = cur.current;
    from.current = new Float32Array(n);
    for (let i = 0; i < n; i++) from.current[i] = prev.length === n ? prev[i] : 0;
    cur.current = new Float32Array(from.current);
    start.current = performance.now();
    animating.current = true;
  }, [heights, n]);

  useLayoutEffect(() => {
    const m = mesh.current;
    if (!m) return;
    for (let i = 0; i < n; i++) {
      color.set(colors[i] ?? "#888");
      if (i === hovered) color.offsetHSL(0, 0.05, 0.18);
      m.setColorAt(i, color);
    }
    if (m.instanceColor) m.instanceColor.needsUpdate = true;
  }, [colors, hovered, n, color]);

  useFrame(() => {
    const m = mesh.current;
    if (!m || !animating.current) return;
    const t = performance.now() - start.current;
    let done = true;
    for (let i = 0; i < n; i++) {
      const d = data.days[i];
      const k = ease((t - d.week * STAGGER_MS) / GROW_MS);
      if (k < 1) done = false;
      const target = heights[i] > 0 ? Math.max(MIN_H, heights[i] * MAX_H) : 0;
      const h = from.current[i] + (target - from.current[i]) * k;
      cur.current[i] = h;
      tmp.position.set(d.week + 0.5, PLATE, 6 - d.dow + 0.5);
      tmp.scale.set(1, Math.max(h, 0.0001), 1);
      tmp.updateMatrix();
      m.setMatrixAt(i, tmp.matrix);
    }
    m.instanceMatrix.needsUpdate = true;
    m.computeBoundingSphere();
    if (done) animating.current = false;
  });

  const move = (e: ThreeEvent<PointerEvent>) => {
    e.stopPropagation();
    if (e.instanceId == null) return;
    onHover({ index: e.instanceId, x: e.nativeEvent.offsetX, y: e.nativeEvent.offsetY });
  };

  return (
    <instancedMesh
      key={n}
      ref={mesh}
      args={[geometry, undefined, Math.max(n, 1)]}
      onPointerMove={move}
      onPointerOut={() => onHover(null)}
    >
      <meshStandardMaterial roughness={0.55} metalness={0.1} />
    </instancedMesh>
  );
}

function Fps({ onFps }: { onFps?: (fps: number) => void }) {
  const frames = useRef(0);
  const since = useRef(performance.now());
  useFrame(() => {
    frames.current++;
    const now = performance.now();
    if (now - since.current >= 1000) {
      onFps?.(Math.round((frames.current * 1000) / (now - since.current)));
      frames.current = 0;
      since.current = now;
    }
  });
  return null;
}

function Rig({ weeks }: { weeks: number }) {
  const { camera } = useThree();
  useEffect(() => {
    camera.position.set(weeks / 2 - weeks * 0.3, weeks * 0.5, 3.5 + weeks * 0.95);
    camera.lookAt(weeks / 2, 2, 3.5);
  }, [camera, weeks]);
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
  const { data, onFps, captureRef } = props;
  const w = data.weeks;
  return (
    <Canvas
      camera={{ fov: 38, near: 0.1, far: 1000 }}
      dpr={[1, 2]}
      gl={{ antialias: true }}
      onPointerMissed={() => props.onHover(null)}
    >
      <Rig weeks={w} />
      <Capture captureRef={captureRef} />
      <Fps onFps={onFps} />
      <hemisphereLight args={["#d9d4ff", "#1a1626", 1.1]} />
      <directionalLight position={[w * 0.2, 40, 30]} intensity={1.6} />
      <directionalLight position={[w, 20, -20]} intensity={0.35} color="#a99bff" />
      {/* Base plate */}
      <mesh position={[w / 2, PLATE / 2, 3.5]}>
        <boxGeometry args={[w + 2, PLATE, 9]} />
        <meshStandardMaterial color="#1c1b26" roughness={0.8} />
      </mesh>
      <Buildings {...props} />
      <OrbitControls
        target={[w / 2, 2, 3.5]}
        enableDamping
        dampingFactor={0.08}
        minDistance={12}
        maxDistance={160}
        maxPolarAngle={Math.PI / 2.15}
      />
    </Canvas>
  );
}

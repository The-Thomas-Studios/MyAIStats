// Where everything stands in the 3D city. Pure functions, so they are unit-tested.
//
// The year is a city of 12 districts, one per month, 4 across and 3 deep. Inside a district the
// days stand like a wall-calendar page: columns are weekdays, rows are the weeks of the month.
// A narrow street splits weekdays from the weekend; avenues run between districts.

import { dayToDate } from "@/lib/days";
import type { CityData } from "@/bindings/CityData";

/** Distance between neighbouring lots. */
export const PITCH = 1;
/** Building footprint (the rest of a lot is pavement). */
export const FOOT = 0.7;
/** Width of the avenues between districts. */
export const AVENUE = 2.2;
/** Width of the street between weekdays and the weekend inside a district. */
export const LANE = 0.55;
const COLS = 4;

export type LotKind = "building" | "park" | "empty";

export interface Lot {
  day: number;
  month: number;
  x: number;
  z: number;
  kind: LotKind;
  /** Index into `data.days` for buildings, -1 otherwise. */
  index: number;
}

export interface District {
  month: number;
  /** Bounds of the district's pavement. */
  x0: number;
  x1: number;
  z0: number;
  z1: number;
}

export interface Road {
  /** Centre line from (x0, z0) to (x1, z1); roads run along x or along z. */
  x0: number;
  z0: number;
  x1: number;
  z1: number;
  width: number;
}

export interface CityLayout {
  lots: Lot[];
  districts: District[];
  roads: Road[];
  /** Position of each building, same order as `data.days`. */
  buildings: { x: number; z: number }[];
  width: number;
  depth: number;
  center: [number, number];
}

/** Weekend columns for the week start: Saturday and Sunday. */
export function weekendColumns(weekStartsMonday: boolean): Set<number> {
  return weekStartsMonday ? new Set([5, 6]) : new Set([0, 6]);
}

/** X offset of each weekday column inside a district (a street before/after the weekend). */
function columnOffsets(weekStartsMonday: boolean): number[] {
  const weekend = weekendColumns(weekStartsMonday);
  const out: number[] = [];
  let x = 0;
  for (let c = 0; c < 7; c++) {
    if (c > 0 && weekend.has(c) !== weekend.has(c - 1)) x += LANE;
    out.push(x);
    x += PITCH;
  }
  return out;
}

export function cityLayout(data: CityData, today: number): CityLayout {
  const cols = columnOffsets(data.weekStartsMonday);
  const districtW = cols[6] + PITCH;
  const districtD = 6 * PITCH;
  const byDay = new Map<number, number>();
  data.days.forEach((d, i) => byDay.set(d.day, i));

  const origin = (month: number): [number, number] => [(month % COLS) * (districtW + AVENUE), Math.floor(month / COLS) * (districtD + AVENUE)];
  const districts: District[] = Array.from({ length: 12 }, (_, m) => {
    const [ox, oz] = origin(m);
    return { month: m, x0: ox, x1: ox + districtW, z0: oz, z1: oz + districtD };
  });

  const lots: Lot[] = [];
  const buildings: { x: number; z: number }[] = data.days.map(() => ({ x: 0, z: 0 }));
  let first = data.firstDay;
  while (first <= data.lastDay) {
    const start = dayToDate(first);
    const month = start.getUTCMonth();
    const len = new Date(Date.UTC(start.getUTCFullYear(), month + 1, 0)).getUTCDate();
    // Column of the 1st: days since the grid start (always a week start), modulo 7.
    const firstCol = (((first - data.gridStart) % 7) + 7) % 7;
    const [ox, oz] = origin(month);
    for (let k = 0; k < len && first + k <= data.lastDay; k++) {
      const day = first + k;
      const col = (firstCol + k) % 7;
      const row = Math.floor((firstCol + k) / 7);
      const x = ox + cols[col] + PITCH / 2;
      const z = oz + row * PITCH + PITCH / 2;
      const index = byDay.get(day) ?? -1;
      const kind: LotKind = index >= 0 ? "building" : day <= today ? "park" : "empty";
      lots.push({ day, month, x, z, kind, index });
      if (index >= 0) buildings[index] = { x, z };
    }
    first += len;
  }

  const width = COLS * districtW + (COLS - 1) * AVENUE;
  const rows = 12 / COLS;
  const depth = rows * districtD + (rows - 1) * AVENUE;
  // Avenues between districts plus a ring road around the city.
  const ring = AVENUE / 2;
  const roads: Road[] = [];
  for (let r = 0; r <= rows; r++) {
    const z = r === 0 ? -ring : r === rows ? depth + ring : r * (districtD + AVENUE) - ring;
    roads.push({ x0: -AVENUE, z0: z, x1: width + AVENUE, z1: z, width: AVENUE * 0.8 });
  }
  for (let c = 0; c <= COLS; c++) {
    const x = c === 0 ? -ring : c === COLS ? width + ring : c * (districtW + AVENUE) - ring;
    roads.push({ x0: x, z0: -AVENUE, x1: x, z1: depth + AVENUE, width: AVENUE * 0.8 });
  }
  return { lots, districts, roads, buildings, width, depth, center: [width / 2, depth / 2] };
}

/** Deterministic pseudo-random number in [0, 1) for an integer seed. */
export function rand(seed: number): number {
  const x = Math.sin(seed * 12.9898 + 78.233) * 43758.5453;
  return x - Math.floor(x);
}

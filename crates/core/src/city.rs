//! "City": a year of usage as a 3D skyline (53 weeks × 7 days), and its binary STL mesh for
//! 3D printing.
//!
//! The UI draws the city with three.js from [`CityData`]. The STL is built here so it can be
//! tested: a base plate, one box per active day and an optional raised year on the plate's front
//! strip. Every part is a closed box with outward normals. Parts never share an edge, so every
//! edge of the mesh belongs to exactly two triangles. Buildings and digits sink slightly into the
//! plate, so slicers fuse them into one solid.

use std::collections::HashMap;

use anyhow::Result;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::query::{bucket_start, Granularity};
use crate::settings::AppSettings;
use crate::wrapped;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum CityMetric {
    #[default]
    Tokens,
    Cost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum CityScale {
    #[default]
    Linear,
    Log,
}

/// One day with usage.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CityDay {
    pub day: i64,
    /// Column (0 = the week that contains 1 January) and row (0 = first day of the week).
    pub week: u8,
    pub dow: u8,
    pub tokens: i64,
    /// Cost in the settings' cost mode, USD.
    pub cost: f64,
    /// Tool with the most tokens that day.
    pub tool: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CityData {
    pub year: i32,
    /// 1 January and 31 December.
    pub first_day: i64,
    pub last_day: i64,
    /// First day of column 0.
    pub grid_start: i64,
    pub weeks: u8,
    pub week_starts_monday: bool,
    pub days: Vec<CityDay>,
    pub max_tokens: i64,
    pub max_cost: f64,
    pub total_tokens: i64,
    pub total_cost: f64,
    /// Tools by tokens in the year, most first.
    pub tools: Vec<(String, i64)>,
    /// Years with data, newest first.
    pub years: Vec<i32>,
}

/// The skyline of `year`.
pub fn data(conn: &Connection, s: &AppSettings, year: i32) -> Result<CityData> {
    let (first_day, last_day) = wrapped::bounds(year, None)?;
    let grid_start = bucket_start(first_day, Granularity::Week, s.week_starts_monday);
    let weeks = ((last_day - grid_start) / 7 + 1) as u8;
    let cost_col = s.cost_mode.col();
    let mut st = conn.prepare(&format!(
        "SELECT day, source,
                SUM(input + output + reasoning + cache_read + cache_write_5m + cache_write_1h),
                SUM({cost_col})
         FROM daily_rollup WHERE day BETWEEN ?1 AND ?2 GROUP BY day, source ORDER BY day"
    ))?;
    let mut by_day: Vec<CityDay> = Vec::new();
    let mut top: HashMap<i64, i64> = HashMap::new();
    let mut tools: HashMap<String, i64> = HashMap::new();
    let rows = st.query_map(params![first_day, last_day], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, Option<f64>>(3)?.unwrap_or(0.0),
        ))
    })?;
    for r in rows {
        let (day, source, tokens, cost) = r?;
        *tools.entry(source.clone()).or_default() += tokens;
        if by_day.last().map(|d| d.day) != Some(day) {
            let off = day - grid_start;
            by_day.push(CityDay {
                day,
                week: (off / 7) as u8,
                dow: (off % 7) as u8,
                tokens: 0,
                cost: 0.0,
                tool: source.clone(),
            });
        }
        let d = by_day.last_mut().expect("pushed above");
        d.tokens += tokens;
        d.cost += cost;
        // Dominant tool: most tokens, ties by name.
        let best = top.entry(day).or_insert(-1);
        if tokens > *best || (tokens == *best && source < d.tool) {
            *best = tokens;
            d.tool = source;
        }
    }
    by_day.retain(|d| d.tokens > 0 || d.cost > 0.0);
    let mut tools: Vec<(String, i64)> = tools.into_iter().filter(|t| t.1 > 0).collect();
    tools.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    Ok(CityData {
        year,
        first_day,
        last_day,
        grid_start,
        weeks,
        week_starts_monday: s.week_starts_monday,
        max_tokens: by_day.iter().map(|d| d.tokens).max().unwrap_or(0),
        max_cost: by_day.iter().map(|d| d.cost).fold(0.0, f64::max),
        total_tokens: by_day.iter().map(|d| d.tokens).sum(),
        total_cost: by_day.iter().map(|d| d.cost).sum(),
        days: by_day,
        tools,
        years: wrapped::periods(conn)?.years,
    })
}

/// Height of each day in `0..=1` (same order as `d.days`).
pub fn heights(d: &CityData, metric: CityMetric, scale: CityScale) -> Vec<f64> {
    let value = |x: &CityDay| match metric {
        CityMetric::Tokens => x.tokens as f64,
        CityMetric::Cost => x.cost,
    };
    let max = match metric {
        CityMetric::Tokens => d.max_tokens as f64,
        CityMetric::Cost => d.max_cost,
    };
    d.days
        .iter()
        .map(|x| {
            let v = value(x).max(0.0);
            if max <= 0.0 {
                0.0
            } else {
                match scale {
                    CityScale::Linear => v / max,
                    CityScale::Log => (1.0 + v).ln() / (1.0 + max).ln(),
                }
            }
        })
        .collect()
}

#[derive(Debug, Clone, Copy)]
pub struct StlOptions {
    pub metric: CityMetric,
    pub scale: CityScale,
    /// Plate length along the weeks, mm.
    pub length_mm: f64,
    /// Raised year on the plate's front strip.
    pub year_text: bool,
}

/// Triangles with their vertices in counter-clockwise order seen from outside.
#[derive(Debug, Default, Clone)]
pub struct Mesh {
    pub tris: Vec<[[f32; 3]; 3]>,
}

impl Mesh {
    /// A closed axis-aligned box.
    fn cuboid(&mut self, lo: [f64; 3], hi: [f64; 3]) {
        let p = |x: usize, y: usize, z: usize| -> [f32; 3] {
            [
                if x == 0 { lo[0] } else { hi[0] } as f32,
                if y == 0 { lo[1] } else { hi[1] } as f32,
                if z == 0 { lo[2] } else { hi[2] } as f32,
            ]
        };
        // Each face as a quad in counter-clockwise order seen from outside.
        let quads = [
            [p(0, 0, 0), p(0, 1, 0), p(1, 1, 0), p(1, 0, 0)], // bottom (−z)
            [p(0, 0, 1), p(1, 0, 1), p(1, 1, 1), p(0, 1, 1)], // top (+z)
            [p(0, 0, 0), p(1, 0, 0), p(1, 0, 1), p(0, 0, 1)], // front (−y)
            [p(0, 1, 0), p(0, 1, 1), p(1, 1, 1), p(1, 1, 0)], // back (+y)
            [p(0, 0, 0), p(0, 0, 1), p(0, 1, 1), p(0, 1, 0)], // left (−x)
            [p(1, 0, 0), p(1, 1, 0), p(1, 1, 1), p(1, 0, 1)], // right (+x)
        ];
        for q in quads {
            self.tris.push([q[0], q[1], q[2]]);
            self.tris.push([q[0], q[2], q[3]]);
        }
    }

    /// Axis-aligned bounding box.
    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        for t in &self.tris {
            for v in t {
                for i in 0..3 {
                    lo[i] = lo[i].min(v[i]);
                    hi[i] = hi[i].max(v[i]);
                }
            }
        }
        (lo, hi)
    }
}

/// Seven-segment digit segments (a b c d e f g) that are lit.
const DIGITS: [[bool; 7]; 10] = [
    [true, true, true, true, true, true, false],
    [false, true, true, false, false, false, false],
    [true, true, false, true, true, false, true],
    [true, true, true, true, false, false, true],
    [false, true, true, false, false, true, true],
    [true, false, true, true, false, true, true],
    [true, false, true, true, true, true, true],
    [true, true, true, false, false, false, false],
    [true, true, true, true, true, true, true],
    [true, true, true, true, false, true, true],
];

/// Plate and layout sizes derived from the length (mm).
#[derive(Debug, Clone, Copy)]
pub struct Layout {
    pub pitch: f64,
    pub margin: f64,
    pub strip: f64,
    pub depth: f64,
    pub plate: f64,
    pub max_height: f64,
}

pub fn layout(length_mm: f64, weeks: u8, year_text: bool) -> Layout {
    let pitch = length_mm / (weeks as f64 + 2.0);
    let margin = pitch;
    let strip = if year_text { pitch * 2.6 } else { 0.0 };
    Layout {
        pitch,
        margin,
        strip,
        depth: 2.0 * margin + strip + 7.0 * pitch,
        plate: (length_mm * 0.03).max(2.0),
        max_height: length_mm * 0.22,
    }
}

/// The printable mesh of a city.
pub fn mesh(d: &CityData, o: &StlOptions) -> Mesh {
    let l = layout(o.length_mm, d.weeks, o.year_text);
    let sink = (l.plate * 0.25).min(0.4);
    let top = l.plate;
    let mut m = Mesh::default();
    m.cuboid([0.0, 0.0, 0.0], [o.length_mm, l.depth, top]);

    // Buildings: rows run from the back (first day of the week) to the front.
    let cell = l.pitch * 0.82;
    let inset = (l.pitch - cell) / 2.0;
    let min_h = 0.6;
    let y0 = l.margin + l.strip;
    for (day, h) in d.days.iter().zip(heights(d, o.metric, o.scale)) {
        if h <= 0.0 {
            continue;
        }
        let x = l.margin + day.week as f64 * l.pitch + inset;
        let y = y0 + (6 - day.dow as i64) as f64 * l.pitch + inset;
        let z = top + (h * l.max_height).max(min_h);
        m.cuboid([x, y, top - sink], [x + cell, y + cell, z]);
    }

    if o.year_text {
        let text = d.year.to_string();
        let th = l.strip * 0.62;
        let tw = th * 0.56;
        let t = th * 0.17;
        let gap = tw * 0.4;
        let n = text.chars().count() as f64;
        let width = n * tw + (n - 1.0) * gap;
        let raise = 0.8;
        let mut x = (o.length_mm - width) / 2.0;
        let y = l.margin + (l.strip - th) / 2.0;
        let (z0, z1) = (top - sink, top + raise);
        for ch in text.chars() {
            if let Some(dg) = ch.to_digit(10) {
                // Segments overlap in volume but never share an edge (see the module docs).
                let seg: [([f64; 2], [f64; 2]); 7] = [
                    ([0.0, th - t], [tw, th]),                          // a
                    ([tw - t, th / 2.0 + t / 4.0], [tw, th - t / 2.0]), // b
                    ([tw - t, t / 2.0], [tw, th / 2.0 - t / 4.0]),      // c
                    ([0.0, 0.0], [tw, t]),                              // d
                    ([0.0, t / 2.0], [t, th / 2.0 - t / 4.0]),          // e
                    ([0.0, th / 2.0 + t / 4.0], [t, th - t / 2.0]),     // f
                    ([0.0, (th - t) / 2.0], [tw, (th + t) / 2.0]),      // g
                ];
                for (on, (lo, hi)) in DIGITS[dg as usize].iter().zip(seg) {
                    if *on {
                        m.cuboid([x + lo[0], y + lo[1], z0], [x + hi[0], y + hi[1], z1]);
                    }
                }
            }
            x += tw + gap;
        }
    }
    m
}

/// Binary STL.
pub fn stl(m: &Mesh, name: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(84 + m.tris.len() * 50);
    let mut header = [b' '; 80];
    let label = format!("MyAIStats {name}");
    for (i, b) in label.bytes().take(80).enumerate() {
        header[i] = b;
    }
    out.extend_from_slice(&header);
    out.extend_from_slice(&(m.tris.len() as u32).to_le_bytes());
    for t in &m.tris {
        let n = normal(t);
        for v in std::iter::once(&n).chain(t.iter()) {
            for c in v {
                out.extend_from_slice(&c.to_le_bytes());
            }
        }
        out.extend_from_slice(&0u16.to_le_bytes());
    }
    out
}

/// Unit normal from the winding order.
pub fn normal(t: &[[f32; 3]; 3]) -> [f32; 3] {
    let a = [t[1][0] - t[0][0], t[1][1] - t[0][1], t[1][2] - t[0][2]];
    let b = [t[2][0] - t[0][0], t[2][1] - t[0][1], t[2][2] - t[0][2]];
    let n = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len > 0.0 {
        [n[0] / len, n[1] / len, n[2] / len]
    } else {
        [0.0, 0.0, 0.0]
    }
}

#[cfg(test)]
mod tests;

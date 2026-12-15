use super::*;
use crate::model::{Tokens, UsageEvent};
use crate::testutil;
use crate::tz::day_number;
use chrono::NaiveDate;
use std::collections::HashMap;

const DAY: i64 = 86_400_000;

fn day(y: i32, m: u32, d: u32) -> i64 {
    day_number(NaiveDate::from_ymd_opt(y, m, d).unwrap())
}

/// A synthetic busy year: almost every day active, with varying size and tool.
fn busy_year(year: i32) -> CityData {
    let s = AppSettings::default();
    let (first_day, last_day) = wrapped::bounds(year, None).unwrap();
    let grid_start = bucket_start(first_day, Granularity::Week, s.week_starts_monday);
    let tools = ["codex", "claude_code", "gemini", "cursor"];
    let days: Vec<CityDay> = (first_day..=last_day)
        .filter(|d| d % 9 != 0)
        .map(|d| {
            let off = d - grid_start;
            let tokens = 50_000 + (d * 7919 % 97) * 40_000;
            CityDay {
                day: d,
                week: (off / 7) as u8,
                dow: (off % 7) as u8,
                tokens,
                cost: tokens as f64 / 1e6 * 3.0,
                tool: tools[(d % 4) as usize].into(),
            }
        })
        .collect();
    CityData {
        year,
        first_day,
        last_day,
        grid_start,
        weeks: ((last_day - grid_start) / 7 + 1) as u8,
        week_starts_monday: true,
        max_tokens: days.iter().map(|d| d.tokens).max().unwrap(),
        max_cost: days.iter().map(|d| d.cost).fold(0.0, f64::max),
        total_tokens: days.iter().map(|d| d.tokens).sum(),
        total_cost: days.iter().map(|d| d.cost).sum(),
        days,
        tools: Vec::new(),
        years: vec![year],
    }
}

type V = [u32; 3];

fn key(v: &[f32; 3]) -> V {
    [v[0].to_bits(), v[1].to_bits(), v[2].to_bits()]
}

/// Every edge belongs to exactly two triangles, which use it in opposite directions
/// (closed surface, consistent orientation).
fn assert_manifold(m: &Mesh) {
    let mut directed: HashMap<(V, V), u32> = HashMap::new();
    for t in &m.tris {
        for i in 0..3 {
            let (a, b) = (key(&t[i]), key(&t[(i + 1) % 3]));
            assert_ne!(a, b, "degenerate triangle");
            *directed.entry((a, b)).or_default() += 1;
        }
    }
    for (&(a, b), &n) in &directed {
        assert_eq!(n, 1, "directed edge used {n} times");
        assert_eq!(directed.get(&(b, a)), Some(&1), "edge without its opposite");
    }
    // Undirected: exactly two triangles per edge.
    let mut undirected: HashMap<(V, V), u32> = HashMap::new();
    for &(a, b) in directed.keys() {
        *undirected
            .entry(if a < b { (a, b) } else { (b, a) })
            .or_default() += 1;
    }
    assert!(undirected.values().all(|&n| n == 2));
}

/// Normals point outwards: positive enclosed volume, and each box face normal matches its
/// position relative to the box centre (checked through the signed volume per triangle sum).
fn signed_volume(m: &Mesh) -> f64 {
    m.tris
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|v| v.map(f64::from));
            (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0]))
                / 6.0
        })
        .sum()
}

fn opts() -> StlOptions {
    StlOptions {
        metric: CityMetric::Tokens,
        scale: CityScale::Linear,
        length_mm: 180.0,
        year_text: true,
    }
}

#[test]
fn stl_mesh_is_manifold_with_outward_normals() {
    let d = busy_year(2026);
    for o in [
        opts(),
        StlOptions {
            year_text: false,
            scale: CityScale::Log,
            ..opts()
        },
        StlOptions {
            metric: CityMetric::Cost,
            length_mm: 100.0,
            ..opts()
        },
    ] {
        let m = mesh(&d, &o);
        assert_manifold(&m);
        assert!(signed_volume(&m) > 0.0);
        // Each box's 12 triangles: their normals sum to zero and each points away from the
        // box centre.
        for b in m.tris.chunks(12) {
            let c: [f32; 3] = std::array::from_fn(|i| {
                b.iter().flat_map(|t| t.iter()).map(|v| v[i]).sum::<f32>() / 36.0
            });
            for t in b {
                let n = normal(t);
                let mid: [f32; 3] = std::array::from_fn(|i| (t[0][i] + t[1][i] + t[2][i]) / 3.0);
                let out = (0..3).map(|i| n[i] * (mid[i] - c[i])).sum::<f32>();
                assert!(out > 0.0, "inward normal");
            }
        }
    }
}

#[test]
fn stl_has_the_expected_bounding_box() {
    let d = busy_year(2026);
    let o = opts();
    let m = mesh(&d, &o);
    let l = layout(180.0, d.weeks, true);
    let (lo, hi) = m.bounds();
    assert_eq!(lo, [0.0, 0.0, 0.0]);
    assert!((hi[0] - 180.0).abs() < 1e-3);
    assert!((hi[1] as f64 - l.depth).abs() < 1e-3);
    // The busiest day reaches the full height above the plate.
    assert!(
        (hi[2] as f64 - (l.plate + l.max_height)).abs() < 1e-3,
        "{hi:?}"
    );
    assert!((l.plate - 5.4).abs() < 1e-9);
    assert!((l.max_height - 39.6).abs() < 1e-9);
    // Without the year the plate is shallower.
    assert!(layout(180.0, d.weeks, false).depth < l.depth);
    // Binary STL: header, count, 50 bytes per triangle; the normals are stored.
    let bytes = stl(&m, "city 2026");
    assert_eq!(bytes.len(), 84 + 50 * m.tris.len());
    assert!(bytes.starts_with(b"MyAIStats city 2026"));
    let n = u32::from_le_bytes(bytes[80..84].try_into().unwrap()) as usize;
    assert_eq!(n, m.tris.len());
    let first_normal: Vec<f32> = (0..3)
        .map(|i| f32::from_le_bytes(bytes[84 + 4 * i..88 + 4 * i].try_into().unwrap()))
        .collect();
    assert_eq!(first_normal, vec![0.0, 0.0, -1.0]);
}

#[test]
fn one_box_per_active_day_plus_plate_and_digits() {
    let d = busy_year(2026);
    let plain = mesh(
        &d,
        &StlOptions {
            year_text: false,
            ..opts()
        },
    );
    assert_eq!(plain.tris.len(), 12 * (1 + d.days.len()));
    // "2026": 2 = 5 segments, 0 = 6, 2 = 5, 6 = 6.
    let with_year = mesh(&d, &opts());
    assert_eq!(with_year.tris.len() - plain.tris.len(), 12 * 22);
    // An empty year is just the plate (and the year).
    let mut empty = busy_year(2026);
    empty.days.clear();
    empty.max_tokens = 0;
    let m = mesh(&empty, &opts());
    assert_manifold(&m);
    assert_eq!(m.tris.len(), 12 * 23);
}

#[test]
fn heights_follow_metric_and_scale() {
    let mut d = busy_year(2026);
    d.days.truncate(2);
    d.days[0].tokens = 10;
    d.days[1].tokens = 1000;
    d.max_tokens = 1000;
    let lin = heights(&d, CityMetric::Tokens, CityScale::Linear);
    assert_eq!(lin, vec![0.01, 1.0]);
    let log = heights(&d, CityMetric::Tokens, CityScale::Log);
    assert!((log[0] - 11f64.ln() / 1001f64.ln()).abs() < 1e-12 && log[1] == 1.0);
}

#[test]
fn data_has_grid_positions_and_dominant_tools() {
    let ev = |d: i64, h: i64, input: i64, source: &str| {
        let mut e = UsageEvent::new(
            source,
            format!("{source}-{d}-{h}"),
            "m",
            d * DAY + h * 3_600_000,
        );
        e.session_id = Some(format!("s{d}"));
        e.tokens = Tokens {
            input,
            ..Default::default()
        };
        e.cost_reported = Some(input as f64 / 1000.0);
        e
    };
    // 1 January 2026 is a Thursday: with Monday weeks it sits in column 0, row 3.
    let jan1 = day(2026, 1, 1);
    let db = testutil::db_with(
        &[
            ev(jan1, 9, 100, "codex"),
            ev(jan1, 10, 300, "claude_code"),
            ev(day(2026, 12, 31), 9, 50, "gemini"),
            ev(day(2025, 12, 31), 9, 999, "codex"),
        ],
        "UTC",
    );
    let s = AppSettings {
        cost_mode: crate::query::CostMode::Reported,
        ..Default::default()
    };
    let d = data(&db.conn, &s, 2026).unwrap();
    assert_eq!(d.weeks, 53);
    assert_eq!(d.days.len(), 2);
    let first = &d.days[0];
    assert_eq!((first.week, first.dow, first.tokens), (0, 3, 400));
    assert_eq!(first.tool, "claude_code");
    assert!((first.cost - 0.4).abs() < 1e-9);
    let last = &d.days[1];
    assert_eq!((last.week, last.dow), (52, 3));
    assert_eq!(d.max_tokens, 400);
    assert_eq!(d.total_tokens, 450);
    assert_eq!(d.tools[0], ("claude_code".to_string(), 300));
    assert_eq!(d.years, vec![2026, 2025]);
    // Sunday weeks move 1 January to row 4.
    let sun = AppSettings {
        week_starts_monday: false,
        ..s
    };
    let d = data(&db.conn, &sun, 2026).unwrap();
    assert_eq!((d.days[0].week, d.days[0].dow), (0, 4));
    assert_manifold(&mesh(&d, &opts()));
}

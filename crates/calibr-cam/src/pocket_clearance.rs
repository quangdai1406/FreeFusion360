//! Finds surfaces of a solid that stand inside a pocket, above its floor.

use crate::toolpath::TriangleSurface;

pub(crate) const TOLERANCE_MM: f64 = 0.05;
const SLACK_MM: f64 = 0.02;

/// Returns `true` when any surface lies above `floor_z` and inside `outline` by more than the tolerance.
pub(crate) fn is_obstructed(surface: &TriangleSurface, outline: &[[f64; 2]], floor_z: f64) -> bool {
    let probes = interior_points(outline);
    surface.triangles.iter().any(|triangle| {
        let corners = triangle.map(|index| surface.positions.get(index).copied());
        let [Some(a), Some(b), Some(c)] = corners else {
            return true;
        };
        let part = above([a, b, c], floor_z + TOLERANCE_MM);
        !part.is_empty()
            && (edges(&part).any(|(p, q)| crosses_interior(outline, p, q))
                || probes.iter().any(|&probe| contains(&part, probe)))
    })
}

/// Returns `true` when any surface lies outside `outline` by more than `allowance`.
pub(crate) fn sticks_out(surface: &TriangleSurface, outline: &[[f64; 2]], allowance: f64) -> bool {
    surface.triangles.iter().any(|triangle| {
        let corners = triangle.map(|index| surface.positions.get(index).copied());
        let [Some(a), Some(b), Some(c)] = corners else {
            return true;
        };
        reaches_out([a, b, c].map(|p| [p[0], p[1]]), outline, allowance)
    })
}

/// Halves the triangle until each part is known to stay within `allowance` or to pass it.
fn reaches_out(triangle: [[f64; 2]; 3], outline: &[[f64; 2]], allowance: f64) -> bool {
    let mut parts = vec![triangle];
    while let Some([a, b, c]) = parts.pop() {
        let middle = [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0];
        let apart = |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).hypot(p[1] - q[1]);
        let reach = apart(middle, a).max(apart(middle, b)).max(apart(middle, c));
        let distance = distance_to(outline, middle);
        let outward = if contains(outline, middle) {
            -distance
        } else {
            distance
        };
        if outward > allowance {
            return true;
        }
        if outward + reach <= allowance + SLACK_MM {
            continue;
        }
        let (ab, bc, ca) = (apart(a, b), apart(b, c), apart(c, a));
        let (from, to, other) = if ab >= bc && ab >= ca {
            (a, b, c)
        } else if bc >= ca {
            (b, c, a)
        } else {
            (c, a, b)
        };
        let half = lerp(from, to, 0.5);
        parts.push([from, half, other]);
        parts.push([half, to, other]);
    }
    false
}

fn distance_to(outline: &[[f64; 2]], point: [f64; 2]) -> f64 {
    edges(outline)
        .map(|(a, b)| {
            let e = [b[0] - a[0], b[1] - a[1]];
            let length = e[0] * e[0] + e[1] * e[1];
            let t = if length > 0.0 {
                (((point[0] - a[0]) * e[0] + (point[1] - a[1]) * e[1]) / length).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let near = lerp(a, b, t);
            (point[0] - near[0]).hypot(point[1] - near[1])
        })
        .fold(f64::INFINITY, f64::min)
}

fn above(triangle: [[f64; 3]; 3], z: f64) -> Vec<[f64; 2]> {
    let mut kept = Vec::with_capacity(4);
    for i in 0..3 {
        let (p, q) = (triangle[i], triangle[(i + 1) % 3]);
        if p[2] > z {
            kept.push([p[0], p[1]]);
        }
        if (p[2] > z) != (q[2] > z) {
            let t = (z - p[2]) / (q[2] - p[2]);
            kept.push([p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1])]);
        }
    }
    kept
}

fn edges(polygon: &[[f64; 2]]) -> impl Iterator<Item = ([f64; 2], [f64; 2])> + '_ {
    polygon
        .iter()
        .copied()
        .zip(polygon.iter().copied().cycle().skip(1))
}

fn lerp(p: [f64; 2], q: [f64; 2], t: f64) -> [f64; 2] {
    [p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1])]
}

fn crosses_interior(outline: &[[f64; 2]], p: [f64; 2], q: [f64; 2]) -> bool {
    let d = [q[0] - p[0], q[1] - p[1]];
    let mut cuts = vec![0.0, 1.0];
    for (a, b) in edges(outline) {
        let e = [b[0] - a[0], b[1] - a[1]];
        let denom = d[0] * e[1] - d[1] * e[0];
        if denom.abs() > 1.0e-12 {
            let w = [a[0] - p[0], a[1] - p[1]];
            let t = (w[0] * e[1] - w[1] * e[0]) / denom;
            let s = (w[0] * d[1] - w[1] * d[0]) / denom;
            if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&s) {
                cuts.push(t);
            }
        }
    }
    cuts.sort_by(f64::total_cmp);
    cuts.windows(2).any(|span| {
        [0.02, 0.25, 0.5, 0.75, 0.98]
            .iter()
            .any(|&f| deep_inside(outline, lerp(p, q, span[0] + f * (span[1] - span[0]))))
    })
}

fn contains(polygon: &[[f64; 2]], point: [f64; 2]) -> bool {
    let mut inside = false;
    for (a, b) in edges(polygon) {
        if (a[1] > point[1]) != (b[1] > point[1])
            && point[0] < a[0] + (point[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
        {
            inside = !inside;
        }
    }
    inside
}

fn deep_inside(outline: &[[f64; 2]], point: [f64; 2]) -> bool {
    contains(outline, point) && distance_to(outline, point) > TOLERANCE_MM
}

fn interior_points(outline: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for point in outline {
        low = low.min(point[1]);
        high = high.max(point[1]);
    }
    let mut found = Vec::new();
    for row in 1..16 {
        let y = low + (high - low) * (f64::from(row) - 0.37) / 16.0;
        let mut xs: Vec<f64> = edges(outline)
            .filter(|(a, b)| (a[1] > y) != (b[1] > y))
            .map(|(a, b)| a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]))
            .collect();
        xs.sort_by(f64::total_cmp);
        for &[from, to] in xs.as_chunks::<2>().0 {
            for f in [0.13, 0.5, 0.87] {
                let point = [from + f * (to - from), y];
                if deep_inside(outline, point) {
                    found.push(point);
                }
            }
        }
    }
    found
}

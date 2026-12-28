//! Self-intersection and loop-crossing checks for profiles.

use std::collections::BTreeMap;
use std::f64::consts::TAU;

use crate::error::SketchError;
use crate::geometry::{
    Sketch2d, SketchSegmentKind, dist2, ellipse_to_nurbs, polygon_boundary_segments,
    slot_boundary_segments,
};
use crate::profile::{SNAP_TOL, VertexSpatialGrid, segment_intersections};

const ON_TOL: f64 = 1e-7;
const JOINT_TOL: f64 = 1e-5;

/// Closed inline loop given as polygon vertices or a full circle.
#[derive(Debug, Clone)]
pub enum SimpleLoop {
    /// Implicitly closed polygon.
    Polygon(Vec<[f64; 2]>),
    /// Full circle.
    Circle {
        /// Center point.
        center: [f64; 2],
        /// Radius.
        radius: f64,
    },
}

fn distinct_vertices(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut out: Vec<[f64; 2]> = Vec::with_capacity(points.len());
    for &p in points {
        if out.last().is_none_or(|&q| dist2(p, q) > SNAP_TOL) {
            out.push(p);
        }
    }
    while out.len() > 1 && dist2(out[0], out[out.len() - 1]) <= SNAP_TOL {
        out.pop();
    }
    out
}

fn edges(points: &[[f64; 2]]) -> Vec<SketchSegmentKind> {
    (0..points.len())
        .map(|i| SketchSegmentKind::Line {
            start: points[i],
            end: points[(i + 1) % points.len()],
        })
        .collect()
}

fn point_segment_distance(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let len2 = d[0] * d[0] + d[1] * d[1];
    if len2 <= 0.0 {
        return dist2(p, a);
    }
    let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / len2).clamp(0.0, 1.0);
    dist2(p, [a[0] + t * d[0], a[1] + t * d[1]])
}

/// Reports whether a polygon outline crosses, touches or folds back onto itself.
pub fn polygon_touches_itself(points: &[[f64; 2]]) -> Result<bool, SketchError> {
    let pts = distinct_vertices(points);
    let n = pts.len();
    if n < 3 {
        return Ok(false);
    }
    let segs = edges(&pts);
    for i in 0..n {
        let (a, b, c) = (pts[i], pts[(i + 1) % n], pts[(i + 2) % n]);
        if point_segment_distance(c, a, b) <= SNAP_TOL
            || point_segment_distance(a, b, c) <= SNAP_TOL
        {
            return Ok(true);
        }
        for j in (i + 2)..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            let (d, e) = (pts[j], pts[(j + 1) % n]);
            let near = point_segment_distance(a, d, e) <= SNAP_TOL
                || point_segment_distance(b, d, e) <= SNAP_TOL
                || point_segment_distance(d, a, b) <= SNAP_TOL
                || point_segment_distance(e, a, b) <= SNAP_TOL;
            if near || !segment_intersections(&segs[i], &segs[j])?.is_empty() {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Reports whether an implicitly closed point loop passes from one side of itself to the other.
pub fn polygon_crosses_itself(points: &[[f64; 2]]) -> Result<bool, SketchError> {
    let pts = distinct_vertices(points);
    if pts.len() < 4 {
        return Ok(false);
    }
    let cycle: Vec<(SketchSegmentKind, bool)> =
        edges(&pts).into_iter().map(|s| (s, false)).collect();
    cycle_crosses(&cycle)
}

fn at(seg: &(SketchSegmentKind, bool), s: f64) -> Result<[f64; 2], SketchError> {
    seg.0.eval(if seg.1 { 1.0 - s } else { s })
}

fn rays(
    cycle: &[(SketchSegmentKind, bool)],
    i: usize,
    s: f64,
    p: [f64; 2],
) -> Result<[f64; 2], SketchError> {
    let n = cycle.len();
    let step = 1e-4;
    let (before, after) = if dist2(at(&cycle[i], 0.0)?, p) <= ON_TOL {
        (
            at(&cycle[(i + n - 1) % n], 1.0 - step)?,
            at(&cycle[i], step)?,
        )
    } else if dist2(at(&cycle[i], 1.0)?, p) <= ON_TOL {
        (at(&cycle[i], 1.0 - step)?, at(&cycle[(i + 1) % n], step)?)
    } else {
        let h = step.min(0.5 * s).min(0.5 * (1.0 - s));
        (at(&cycle[i], s - h)?, at(&cycle[i], s + h)?)
    };
    let angle = |q: [f64; 2]| (q[1] - p[1]).atan2(q[0] - p[0]);
    Ok([angle(before), angle(after)])
}

fn separated(a: [f64; 2], b: [f64; 2]) -> bool {
    let coincide = |x: f64, y: f64| {
        let d = (x - y).rem_euclid(TAU);
        d.min(TAU - d) < 1e-9
    };
    if a.iter().any(|&x| b.iter().any(|&y| coincide(x, y))) {
        return false;
    }
    let span = (a[1] - a[0]).rem_euclid(TAU);
    let inside = |x: f64| (x - a[0]).rem_euclid(TAU) < span;
    inside(b[0]) != inside(b[1])
}

fn bounds(seg: &SketchSegmentKind) -> Result<[f64; 4], SketchError> {
    let mut out = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    let mut add = |p: [f64; 2], pad: f64| {
        out = [
            out[0].min(p[0] - pad),
            out[1].min(p[1] - pad),
            out[2].max(p[0] + pad),
            out[3].max(p[1] + pad),
        ];
    };
    match seg {
        SketchSegmentKind::Line { start, end } => {
            add(*start, ON_TOL);
            add(*end, ON_TOL);
        }
        SketchSegmentKind::Arc { center, radius, .. } => add(*center, *radius + ON_TOL),
        _ => add([0.0, 0.0], f64::INFINITY),
    }
    Ok(out)
}

fn cycle_crosses(cycle: &[(SketchSegmentKind, bool)]) -> Result<bool, SketchError> {
    let n = cycle.len();
    let boxes = cycle
        .iter()
        .map(|(s, _)| bounds(s))
        .collect::<Result<Vec<_>, _>>()?;
    for i in 0..n {
        for j in (i + 1)..n {
            let (a, b) = (boxes[i], boxes[j]);
            if a[0] > b[2] || b[0] > a[2] || a[1] > b[3] || b[1] > a[3] {
                continue;
            }
            for (ta, tb, p) in segment_intersections(&cycle[i].0, &cycle[j].0)? {
                let shared = |u: usize, v: usize| -> Result<bool, SketchError> {
                    Ok(v == (u + 1) % n && dist2(at(&cycle[u], 1.0)?, p) <= JOINT_TOL)
                };
                if shared(i, j)? || shared(j, i)? {
                    continue;
                }
                let sa = if cycle[i].1 { 1.0 - ta } else { ta };
                let sb = if cycle[j].1 { 1.0 - tb } else { tb };
                if separated(rays(cycle, i, sa, p)?, rays(cycle, j, sb, p)?) {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

/// Reports whether any closed chain of drawn segments, two per joint, crosses itself.
pub fn sketch_has_crossing_chain(sketch: &Sketch2d) -> Result<bool, SketchError> {
    let mut pieces = Vec::new();
    for seg in sketch.segments.values().filter(|s| !s.is_construction) {
        seg.kind.validate()?;
        match &seg.kind {
            SketchSegmentKind::Ellipse {
                center,
                major_end,
                minor_radius,
            } => pieces.push(SketchSegmentKind::Nurbs(ellipse_to_nurbs(
                *center,
                *major_end,
                *minor_radius,
            )?)),
            SketchSegmentKind::Slot {
                center_a,
                center_b,
                radius,
            } => pieces.extend(slot_boundary_segments(*center_a, *center_b, *radius)?),
            SketchSegmentKind::Polygon {
                center,
                radius,
                sides,
                rotation,
            } => pieces.extend(polygon_boundary_segments(
                *center, *radius, *sides, *rotation,
            )?),
            SketchSegmentKind::Circle { .. } => {}
            other => pieces.push(other.clone()),
        }
    }

    let mut vertices = Vec::new();
    let mut grid = VertexSpatialGrid::new(SNAP_TOL * 4.0);
    let mut ends = Vec::with_capacity(pieces.len());
    let mut joints: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, piece) in pieces.iter().enumerate() {
        let u = grid.intern(&mut vertices, piece.start_point()?);
        let v = grid.intern(&mut vertices, piece.end_point()?);
        ends.push((u, v));
        if u != v {
            joints.entry(u).or_default().push(i);
            joints.entry(v).or_default().push(i);
        }
    }

    let mut seen = vec![false; pieces.len()];
    for start in 0..pieces.len() {
        if seen[start] || ends[start].0 == ends[start].1 {
            continue;
        }
        let mut cycle = Vec::new();
        let mut cur = start;
        let mut vertex = ends[start].0;
        while let Some([_, _]) = joints.get(&vertex).map(Vec::as_slice) {
            if seen[cur] {
                if cur == start && cycle_crosses(&cycle)? {
                    return Ok(true);
                }
                break;
            }
            seen[cur] = true;
            let reversed = ends[cur].0 != vertex;
            cycle.push((pieces[cur].clone(), reversed));
            vertex = if reversed { ends[cur].0 } else { ends[cur].1 };
            let Some([c, d]) = joints.get(&vertex).map(Vec::as_slice) else {
                break;
            };
            cur = if *c == cur { *d } else { *c };
        }
    }
    Ok(false)
}

impl SimpleLoop {
    fn segments(&self) -> Vec<SketchSegmentKind> {
        match self {
            Self::Polygon(points) => edges(&distinct_vertices(points)),
            Self::Circle { center, radius } => vec![SketchSegmentKind::Circle {
                center: *center,
                radius: *radius,
            }],
        }
    }

    fn side(&self, p: [f64; 2]) -> i8 {
        match self {
            Self::Circle { center, radius } => {
                let d = dist2(p, *center) - radius;
                if d.abs() <= ON_TOL {
                    0
                } else if d < 0.0 {
                    1
                } else {
                    -1
                }
            }
            Self::Polygon(points) => {
                let mut inside = false;
                for i in 0..points.len() {
                    let (a, b) = (points[i], points[(i + 1) % points.len()]);
                    if point_segment_distance(p, a, b) <= ON_TOL {
                        return 0;
                    }
                    if (a[1] > p[1]) != (b[1] > p[1])
                        && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
                    {
                        inside = !inside;
                    }
                }
                if inside { 1 } else { -1 }
            }
        }
    }
}

/// Reports whether `inner` has parts both strictly inside and strictly outside `outer`.
pub fn loops_cross(outer: &SimpleLoop, inner: &SimpleLoop) -> Result<bool, SketchError> {
    let outer_segments = outer.segments();
    let (mut inside, mut outside) = (false, false);
    for seg in inner.segments() {
        let mut cuts = vec![0.0, 1.0];
        for other in &outer_segments {
            cuts.extend(
                segment_intersections(&seg, other)?
                    .into_iter()
                    .map(|(t, _, _)| t.clamp(0.0, 1.0)),
            );
        }
        if let (SimpleLoop::Polygon(points), SketchSegmentKind::Line { start, end }) = (outer, &seg)
        {
            let d = [end[0] - start[0], end[1] - start[1]];
            let len2 = d[0] * d[0] + d[1] * d[1];
            for &p in points {
                if len2 > 0.0 && point_segment_distance(p, *start, *end) <= ON_TOL {
                    let t = ((p[0] - start[0]) * d[0] + (p[1] - start[1]) * d[1]) / len2;
                    cuts.push(t.clamp(0.0, 1.0));
                }
            }
        }
        cuts.sort_by(f64::total_cmp);
        for pair in cuts.windows(2) {
            if pair[1] - pair[0] <= 1e-9 {
                continue;
            }
            match outer.side(seg.eval(0.5 * (pair[0] + pair[1]))?) {
                1 => inside = true,
                -1 => outside = true,
                _ => {}
            }
        }
    }
    Ok(inside && outside)
}

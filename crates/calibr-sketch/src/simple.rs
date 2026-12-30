//! Self-intersection and loop-crossing checks for profiles.

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::TAU;

use crate::error::SketchError;
use crate::geometry::{
    Sketch2d, SketchSegmentKind, dist2, ellipse_to_nurbs, polygon_boundary_segments,
    slot_boundary_segments,
};
use crate::ids::SketchSegmentId;
use crate::profile::{
    SNAP_TOL, VertexSpatialGrid, collect_spatial_grid_pairs, faces_without, has_pinched_face,
    point_on_circle_arc_param, segment_aabb, segment_intersections,
};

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

type Entity = (SketchSegmentId, Vec<SketchSegmentKind>);

fn drawn_entities(sketch: &Sketch2d) -> Result<Vec<Entity>, SketchError> {
    let mut entities = Vec::new();
    for (&sid, seg) in sketch.segments.iter().filter(|(_, s)| !s.is_construction) {
        seg.kind.validate()?;
        let pieces = match &seg.kind {
            SketchSegmentKind::Ellipse {
                center,
                major_end,
                minor_radius,
            } => vec![SketchSegmentKind::Nurbs(ellipse_to_nurbs(
                *center,
                *major_end,
                *minor_radius,
            )?)],
            SketchSegmentKind::Slot {
                center_a,
                center_b,
                radius,
            } => slot_boundary_segments(*center_a, *center_b, *radius)?.to_vec(),
            SketchSegmentKind::Polygon {
                center,
                radius,
                sides,
                rotation,
            } => polygon_boundary_segments(*center, *radius, *sides, *rotation)?,
            other => vec![other.clone()],
        };
        entities.push((sid, pieces));
    }
    Ok(entities)
}

/// Reports whether any closed chain of drawn segments, two per joint, crosses itself.
pub fn sketch_has_crossing_chain(sketch: &Sketch2d) -> Result<bool, SketchError> {
    let mut pieces = Vec::new();
    for (_, entity) in drawn_entities(sketch)? {
        pieces.extend(
            entity
                .into_iter()
                .filter(|piece| !matches!(piece, SketchSegmentKind::Circle { .. })),
        );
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

type Shape = Vec<SketchSegmentKind>;

/// A closed outline and the drawn segments that make it.
type Drawn = (Shape, BTreeSet<SketchSegmentId>);

/// Cuts off the parts of open lines and arcs beyond their outermost contact with other geometry.
fn trim_tails(
    mut open: Vec<(SketchSegmentId, SketchSegmentKind)>,
    closed: &[SketchSegmentKind],
) -> Result<Vec<(SketchSegmentId, SketchSegmentKind)>, SketchError> {
    loop {
        let all: Vec<&SketchSegmentKind> = open.iter().map(|(_, s)| s).chain(closed).collect();
        let boxes: Vec<_> = all.iter().map(|s| segment_aabb(s)).collect();
        let mut spans = vec![[f64::INFINITY, f64::NEG_INFINITY]; open.len()];
        for (i, j) in collect_spatial_grid_pairs(&boxes) {
            if i >= open.len() && j >= open.len() {
                continue;
            }
            for (ti, tj, _) in segment_intersections(all[i], all[j])? {
                for (k, t) in [(i, ti), (j, tj)] {
                    if let Some(span) = spans.get_mut(k) {
                        *span = [span[0].min(t), span[1].max(t)];
                    }
                }
            }
        }
        let mut changed = false;
        let mut kept = Vec::with_capacity(open.len());
        for ((sid, seg), [t0, t1]) in open.into_iter().zip(spans) {
            let length = seg.length()?;
            if (t1 - t0) * length <= SNAP_TOL {
                changed = true;
                continue;
            }
            if t0 * length <= SNAP_TOL && (1.0 - t1) * length <= SNAP_TOL {
                kept.push((sid, seg));
                continue;
            }
            let trimmed = match seg {
                SketchSegmentKind::Line { .. } => {
                    changed = true;
                    SketchSegmentKind::Line {
                        start: seg.eval(t0)?,
                        end: seg.eval(t1)?,
                    }
                }
                SketchSegmentKind::Arc {
                    center,
                    radius,
                    start_angle,
                    sweep,
                } => {
                    changed = true;
                    SketchSegmentKind::Arc {
                        center,
                        radius,
                        start_angle: start_angle + t0 * sweep,
                        sweep: (t1 - t0) * sweep,
                    }
                }
                other => other,
            };
            kept.push((sid, trimmed));
        }
        open = kept;
        if !changed {
            return Ok(open);
        }
    }
}

/// Closed outlines as drawn: closed entities, then closed runs and chains of the trimmed rest.
fn closed_shapes(sketch: &Sketch2d) -> Result<Vec<Drawn>, SketchError> {
    let mut shapes = Vec::new();
    let mut open = Vec::new();
    for (sid, entity) in drawn_entities(sketch)? {
        match entity.as_slice() {
            [SketchSegmentKind::Circle { .. }] => shapes.push((entity, BTreeSet::from([sid]))),
            [first, ..] => {
                let closes =
                    dist2(first.start_point()?, entity[entity.len() - 1].end_point()?) <= SNAP_TOL;
                if closes {
                    shapes.push((entity, BTreeSet::from([sid])));
                } else {
                    open.extend(entity.into_iter().map(|piece| (sid, piece)));
                }
            }
            [] => {}
        }
    }

    let closed: Vec<SketchSegmentKind> = shapes.iter().flat_map(|(s, _)| s).cloned().collect();
    let open = trim_tails(open, &closed)?;
    let mut vertices = Vec::new();
    let mut grid = VertexSpatialGrid::new(SNAP_TOL * 4.0);
    let mut ends = Vec::with_capacity(open.len());
    for (_, piece) in &open {
        let u = grid.intern(&mut vertices, piece.start_point()?);
        let v = grid.intern(&mut vertices, piece.end_point()?);
        ends.push((u, v));
    }

    let mut used = vec![false; open.len()];
    for first in 0..open.len() {
        if used[first] || ends[first].0 == ends[first].1 {
            continue;
        }
        for (home, mut at) in [ends[first], (ends[first].1, ends[first].0)] {
            let mut passed = BTreeSet::from([home]);
            let mut next = first + 1;
            while at != home && next < open.len() && !used[next] && passed.insert(at) {
                let (u, v) = ends[next];
                if u == at {
                    at = v;
                } else if v == at {
                    at = u;
                } else {
                    break;
                }
                next += 1;
            }
            if at == home {
                used[first..next].fill(true);
                shapes.push(
                    open[first..next]
                        .iter()
                        .map(|(id, p)| (p.clone(), *id))
                        .unzip(),
                );
                break;
            }
        }
    }

    let mut joints: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, &(u, v)) in ends.iter().enumerate() {
        if !used[i] && u != v {
            joints.entry(u).or_default().push(i);
            joints.entry(v).or_default().push(i);
        }
    }
    for first in 0..open.len() {
        if used[first] || ends[first].0 == ends[first].1 {
            continue;
        }
        let home = ends[first].0;
        let (mut cur, mut vertex) = (first, home);
        let mut chain: Vec<(SketchSegmentKind, SketchSegmentId)> = Vec::new();
        while let Some([_, _]) = joints.get(&vertex).map(Vec::as_slice) {
            used[cur] = true;
            chain.push((open[cur].1.clone(), open[cur].0));
            vertex = if ends[cur].0 == vertex {
                ends[cur].1
            } else {
                ends[cur].0
            };
            if vertex == home {
                if joints.get(&home).is_some_and(|j| j.len() == 2) {
                    shapes.push(chain.into_iter().unzip());
                }
                break;
            }
            let Some([c, d]) = joints.get(&vertex).map(Vec::as_slice) else {
                break;
            };
            cur = if *c == cur { *d } else { *c };
            if used[cur] {
                break;
            }
        }
    }
    Ok(shapes)
}

fn full_circle(shape: &[SketchSegmentKind]) -> Option<([f64; 2], f64)> {
    match shape {
        [SketchSegmentKind::Circle { center, radius }] => Some((*center, *radius)),
        _ => None,
    }
}

fn shapes_meet(a: &[SketchSegmentKind], b: &[SketchSegmentKind]) -> Result<bool, SketchError> {
    if let (Some((ca, ra)), Some((cb, rb))) = (full_circle(a), full_circle(b))
        && dist2(ca, cb) <= SNAP_TOL
        && (ra - rb).abs() <= SNAP_TOL
    {
        return Ok(true);
    }
    for x in a {
        for y in b {
            if !segment_intersections(x, y)?.is_empty() {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn polyline(seg: &SketchSegmentKind, pieces: usize) -> Result<Vec<[f64; 2]>, SketchError> {
    (0..=pieces)
        .map(|k| seg.eval(k as f64 / pieces as f64))
        .collect()
}

/// `1` inside, `-1` outside, `0` on the boundary of a closed shape.
fn shape_side(shape: &[SketchSegmentKind], p: [f64; 2]) -> Result<i8, SketchError> {
    let (sin, cos) = 0.7_f64.sin_cos();
    let turn = |q: [f64; 2]| [cos * q[0] - sin * q[1], sin * q[0] + cos * q[1]];
    let target = turn(p);
    let mut inside = false;
    let mut cross = |a: [f64; 2], b: [f64; 2]| {
        let (a, b) = (turn(a), turn(b));
        if (a[1] > target[1]) != (b[1] > target[1])
            && target[0] < a[0] + (target[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
        {
            inside = !inside;
        }
    };
    let mut in_cap = false;
    for seg in shape {
        match seg {
            SketchSegmentKind::Line { start, end } => {
                if point_segment_distance(p, *start, *end) <= ON_TOL {
                    return Ok(0);
                }
                cross(*start, *end);
            }
            SketchSegmentKind::Circle { center, radius } => {
                let d = dist2(p, *center) - radius;
                if d.abs() <= ON_TOL {
                    return Ok(0);
                }
                in_cap ^= d < 0.0;
            }
            SketchSegmentKind::Arc {
                center,
                radius,
                start_angle,
                sweep,
            } => {
                let d = dist2(p, *center) - radius;
                let arc = Some((*start_angle, *sweep));
                if d.abs() <= ON_TOL
                    && point_on_circle_arc_param(p, *center, *radius, arc).is_some()
                {
                    return Ok(0);
                }
                let (a, b, m) = (seg.eval(0.0)?, seg.eval(1.0)?, seg.eval(0.5)?);
                let turn_of =
                    |q: [f64; 2]| (b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0]);
                in_cap ^= d < 0.0 && turn_of(p) * turn_of(m) > 0.0;
                cross(a, b);
            }
            other => {
                for pair in polyline(other, 256)?.windows(2) {
                    if point_segment_distance(p, pair[0], pair[1]) <= ON_TOL {
                        return Ok(0);
                    }
                    cross(pair[0], pair[1]);
                }
            }
        }
    }
    Ok(if inside != in_cap { 1 } else { -1 })
}

/// Reports whether `inner` has parts inside `outer` and none outside it.
fn lies_within(
    inner: &[SketchSegmentKind],
    outer: &[SketchSegmentKind],
) -> Result<bool, SketchError> {
    let mut within = false;
    for seg in inner {
        let mut cuts = vec![0.0, 0.25, 0.5, 0.75, 1.0];
        for other in outer {
            cuts.extend(
                segment_intersections(seg, other)?
                    .into_iter()
                    .map(|(t, _, _)| t.clamp(0.0, 1.0)),
            );
        }
        cuts.sort_by(f64::total_cmp);
        for pair in cuts.windows(2) {
            if pair[1] - pair[0] <= 1e-9 {
                continue;
            }
            match shape_side(outer, seg.eval(0.5 * (pair[0] + pair[1]))?)? {
                1 => within = true,
                -1 => return Ok(false),
                _ => {}
            }
        }
    }
    Ok(within)
}

fn shape_box(shape: &[SketchSegmentKind]) -> Result<[f64; 4], SketchError> {
    let mut out = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for seg in shape {
        let b = match seg {
            SketchSegmentKind::Line { .. } | SketchSegmentKind::Arc { .. } => bounds(seg)?,
            SketchSegmentKind::Circle { center, radius } => {
                let r = radius + ON_TOL;
                [center[0] - r, center[1] - r, center[0] + r, center[1] + r]
            }
            other => {
                let pts = polyline(other, 256)?;
                pts.iter().fold(out, |b, p| {
                    [
                        b[0].min(p[0] - 1e-3),
                        b[1].min(p[1] - 1e-3),
                        b[2].max(p[0] + 1e-3),
                        b[3].max(p[1] + 1e-3),
                    ]
                })
            }
        };
        out = [
            out[0].min(b[0]),
            out[1].min(b[1]),
            out[2].max(b[2]),
            out[3].max(b[3]),
        ];
    }
    Ok(out)
}

/// Reports whether two closed shapes trace the same outline.
fn same_outline(a: &[SketchSegmentKind], b: &[SketchSegmentKind]) -> Result<bool, SketchError> {
    for (from, to) in [(a, b), (b, a)] {
        for seg in from {
            for t in [0.0, 0.25, 0.5, 0.75] {
                if shape_side(to, seg.eval(t)?)? != 0 {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

/// Reports whether a drawn shape touches the face around it that the other segments form.
fn touches_surrounding_face(
    sketch: &Sketch2d,
    (shape, ids): &Drawn,
    others: &[(SketchSegmentId, [f64; 4], Shape)],
) -> Result<bool, SketchError> {
    let own = shape_box(shape)?;
    let mut met = false;
    for (sid, other_box, pieces) in others {
        if !ids.contains(sid) && !boxes_apart(own, *other_box) && shapes_meet(shape, pieces)? {
            met = true;
            break;
        }
    }
    if !met {
        return Ok(false);
    }
    let mut around: Option<(f64, Shape)> = None;
    for (area, face) in faces_without(sketch, ids)? {
        if around.as_ref().is_none_or(|(best, _)| area < *best) && lies_within(shape, &face)? {
            around = Some((area, face));
        }
    }
    match around {
        Some((_, face)) => shapes_meet(shape, &face),
        None => Ok(false),
    }
}

fn boxes_apart(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] > b[2] || b[0] > a[2] || a[1] > b[3] || b[1] > a[3]
}

/// Reports whether a drawn hole touches its outline or another hole, at a point or along an edge.
pub fn sketch_has_touching_hole(sketch: &Sketch2d) -> Result<bool, SketchError> {
    if has_pinched_face(sketch)? {
        return Ok(true);
    }
    let mut drawn: Vec<Drawn> = Vec::new();
    for (shape, ids) in closed_shapes(sketch)? {
        let mut repeated = false;
        for (kept, _) in &drawn {
            if same_outline(kept, &shape)? {
                repeated = true;
                break;
            }
        }
        if !repeated {
            drawn.push((shape, ids));
        }
    }
    let others = drawn_entities(sketch)?
        .into_iter()
        .map(|(sid, pieces)| Ok((sid, shape_box(&pieces)?, pieces)))
        .collect::<Result<Vec<_>, SketchError>>()?;
    for one in &drawn {
        if touches_surrounding_face(sketch, one, &others)? {
            return Ok(true);
        }
    }
    let shapes: Vec<&Shape> = drawn.iter().map(|(s, _)| s).collect();
    let boxes = shapes
        .iter()
        .map(|s| shape_box(s))
        .collect::<Result<Vec<_>, _>>()?;
    let holds = |a: [f64; 4], b: [f64; 4]| {
        a[0] <= b[0] + ON_TOL
            && a[1] <= b[1] + ON_TOL
            && a[2] + ON_TOL >= b[2]
            && a[3] + ON_TOL >= b[3]
    };
    for i in 0..shapes.len() {
        for j in (i + 1)..shapes.len() {
            if boxes_apart(boxes[i], boxes[j]) || !shapes_meet(shapes[i], shapes[j])? {
                continue;
            }
            if lies_within(shapes[i], shapes[j])? || lies_within(shapes[j], shapes[i])? {
                return Ok(true);
            }
            let mut around_both = 0_usize;
            for (k, around) in shapes.iter().enumerate() {
                if k != i
                    && k != j
                    && holds(boxes[k], boxes[i])
                    && holds(boxes[k], boxes[j])
                    && lies_within(shapes[i], around)?
                    && lies_within(shapes[j], around)?
                {
                    around_both += 1;
                }
            }
            if !around_both.is_multiple_of(2) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Reports whether two inline loops share a point or an edge.
pub fn loops_touch(a: &SimpleLoop, b: &SimpleLoop) -> Result<bool, SketchError> {
    let (a, b) = (a.segments(), b.segments());
    let (p, q) = (shape_box(&a)?, shape_box(&b)?);
    let apart = p[0] > q[2] || q[0] > p[2] || p[1] > q[3] || q[1] > p[3];
    Ok(!apart && shapes_meet(&a, &b)?)
}

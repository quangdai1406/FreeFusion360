//! Seam edges for round faces that a vendor file bounds with closed loops only.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use cadr::brep::{BrepModel, CoEdgeId, Curve, Curve2d, EdgeId, FaceId, LoopId, Surface, VertexId};

use crate::error::StepError;
use crate::math::{cross3, norm3, scale3, sub3};

const LOOP_SAMPLES: usize = 32;
const ANGLE_TOL: f64 = 1.0e-7;

type Bound = (EdgeId, bool, Option<Curve2d>);
type SeamCurve = (Curve, (f64, f64));

/// One coedge of a loop with the vertices in the order the loop visits them.
#[derive(Clone, Copy)]
struct Step {
    edge: EdgeId,
    sense: bool,
    from: VertexId,
}

/// Adds the missing seam edge to each round face and returns the number of faces changed.
pub(crate) fn add_missing_seams(
    model: &mut BrepModel,
    faces: &[FaceId],
) -> Result<usize, StepError> {
    let mut joined = 0;
    for &fid in faces {
        if join_face(model, fid)? {
            joined += 1;
        }
    }
    Ok(joined)
}

fn join_face(model: &mut BrepModel, fid: FaceId) -> Result<bool, StepError> {
    let Some(face) = model.faces.get(fid) else {
        return Ok(false);
    };
    if matches!(face.surface, Surface::Plane { .. } | Surface::Nurbs(_)) {
        return Ok(false);
    }
    let surface = face.surface.clone();
    let loops: Vec<LoopId> = std::iter::once(face.outer_loop)
        .chain(face.inner_loops.iter().copied())
        .collect();
    let (sense, shell) = (face.sense, face.shell);
    let mut wrapping = Vec::new();
    let mut holes = Vec::new();
    for lid in loops {
        match loop_turns(model, &surface, lid)? {
            0 => holes.push(lid),
            turns => wrapping.push((lid, turns)),
        }
    }
    let (first, turns_first, second) = match wrapping[..] {
        [(first, a), (second, b)] if a * b == -1 => (first, a, Some(second)),
        [(first, a)] if a.abs() == 1 => (first, a, None),
        _ => return Ok(false),
    };

    for &lid in std::iter::once(&first).chain(second.iter()) {
        if !agrees_with_neighbours(model, lid)? {
            return Ok(false);
        }
    }
    let Some(anchor) = loop_steps(model, first)?.first().copied() else {
        return Ok(false);
    };
    let preferred = surface.uv_project(vertex_point(model, anchor.from)?)?.0;
    let Some(u) = angle_clear_of_holes(model, &surface, &holes, preferred)? else {
        return Ok(false);
    };
    let Some(start_vertex) = vertex_at_angle(model, &surface, first, u)? else {
        return Ok(false);
    };
    let from = vertex_point(model, start_vertex)?;
    let v_from = surface.uv_project(from)?.1;
    let rising = (turns_first > 0) == sense;
    let mut far = Vec::new();
    let mut end_vertex = None;
    let to = match second {
        Some(second) => {
            let Some(vertex) = vertex_at_angle(model, &surface, second, u)? else {
                return Ok(false);
            };
            far = loop_steps(model, second)?;
            let Some(offset) = far.iter().position(|step| step.from == vertex) else {
                return Ok(false);
            };
            far.rotate_left(offset);
            end_vertex = Some(vertex);
            vertex_point(model, vertex)?
        }
        None => {
            let Some(tip) = tip_point(&surface, rising) else {
                return Ok(false);
            };
            tip
        }
    };
    let v_to = match surface {
        Surface::Sphere { .. } if second.is_none() => {
            if rising {
                FRAC_PI_2
            } else {
                -FRAC_PI_2
            }
        }
        _ => surface.uv_project(to)?.1,
    };
    let Some((curve, range)) = seam_curve(&surface, from, to, u, [v_from, v_to], rising)? else {
        return Ok(false);
    };

    let mut start = loop_steps(model, first)?;
    let Some(offset) = start.iter().position(|step| step.from == start_vertex) else {
        return Ok(false);
    };
    start.rotate_left(offset);
    let end_vertex = match end_vertex {
        Some(vertex) => vertex,
        None => model.add_vertex(to)?,
    };
    let seam = model.add_edge(start_vertex, end_vertex, curve, range);
    let mut bounds: Vec<Bound> = start.iter().map(|s| (s.edge, s.sense, None)).collect();
    bounds.push((seam, true, None));
    bounds.extend(far.iter().map(|s| (s.edge, s.sense, None)));
    bounds.push((seam, false, None));

    let temporary = model.add_face_with_loops(shell, surface, sense, &bounds, &[])?;
    let Some(new_loop) = model.faces.get(temporary).map(|f| f.outer_loop) else {
        return Ok(false);
    };
    for lid in std::iter::once(first).chain(second) {
        let coedges: Vec<CoEdgeId> = model.loop_coedges(lid)?;
        for coedge in coedges {
            model.unlink_radial(coedge)?;
            model.coedges.remove(coedge);
        }
        model.loops.remove(lid);
    }
    if let Some(lp) = model.loops.get_mut(new_loop) {
        lp.face = fid;
    }
    for &hole in &holes {
        if let Some(lp) = model.loops.get_mut(hole) {
            lp.is_outer = false;
        }
    }
    if let Some(face) = model.faces.get_mut(fid) {
        face.outer_loop = new_loop;
        face.inner_loops = holes;
    }
    if let Some(sh) = model.shells.get_mut(shell) {
        sh.faces.retain(|&id| id != temporary);
    }
    model.faces.remove(temporary);
    Ok(true)
}

/// Whether every edge of a loop is used the opposite way round by the face next to it.
fn agrees_with_neighbours(model: &BrepModel, lid: LoopId) -> Result<bool, StepError> {
    for id in model.loop_coedges(lid)? {
        let Some(coedge) = model.coedges.get(id) else {
            return Ok(false);
        };
        for other in model.edge_coedges(coedge.edge)? {
            if other != id
                && model
                    .coedges
                    .get(other)
                    .is_some_and(|o| o.sense == coedge.sense)
            {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// `preferred` if no hole covers it, else the middle of the widest angle that no hole covers.
fn angle_clear_of_holes(
    model: &BrepModel,
    surface: &Surface,
    holes: &[LoopId],
    preferred: f64,
) -> Result<Option<f64>, StepError> {
    let mut covered = Vec::with_capacity(holes.len());
    for &lid in holes {
        let mut angle: Option<f64> = None;
        let (mut low, mut high) = (0.0_f64, 0.0_f64);
        for step in loop_steps(model, lid)? {
            let Some((t0, t1)) = model.edges.get(step.edge).map(|e| e.t_range) else {
                return Ok(None);
            };
            for k in 0..=LOOP_SAMPLES {
                let share = k as f64 / LOOP_SAMPLES as f64;
                let share = if step.sense { share } else { 1.0 - share };
                let next = edge_angle(model, surface, step.edge, t0 + share * (t1 - t0))?;
                let next = angle.map_or(next, |last| last + short_way(next - last));
                if angle.is_none() {
                    (low, high) = (next, next);
                }
                (low, high) = (low.min(next), high.max(next));
                angle = Some(next);
            }
        }
        if angle.is_some() {
            covered.push((low, high - low));
        }
    }
    let clear = |u: f64| {
        covered
            .iter()
            .all(|&(low, width)| (u - low).rem_euclid(TAU) > width + ANGLE_TOL)
    };
    if clear(preferred) {
        return Ok(Some(preferred));
    }
    let mut best: Option<(f64, f64)> = None;
    for &(low, width) in &covered {
        let from = low + width;
        let gap = covered
            .iter()
            .map(|&(next, _)| (next - from).rem_euclid(TAU))
            .fold(TAU, f64::min);
        let middle = short_way(from + 0.5 * gap);
        if clear(middle) && best.is_none_or(|(widest, _)| gap > widest) {
            best = Some((gap, middle));
        }
    }
    Ok(best.map(|(_, middle)| middle))
}

/// The single point that closes a round face bounded by one circle: a cone apex or a sphere pole.
fn tip_point(surface: &Surface, rising: bool) -> Option<[f64; 3]> {
    match surface {
        Surface::Cone { apex, .. } => Some(*apex),
        Surface::Sphere {
            center,
            axis,
            radius,
            ..
        } => {
            let up = if rising { *radius } else { -*radius };
            Some([
                center[0] + up * axis[0],
                center[1] + up * axis[1],
                center[2] + up * axis[2],
            ])
        }
        _ => None,
    }
}

fn vertex_point(model: &BrepModel, vertex: VertexId) -> Result<[f64; 3], StepError> {
    model
        .vertices
        .get(vertex)
        .map(|v| v.point)
        .ok_or_else(|| StepError::Healing("seam vertex is missing".to_string()))
}

fn loop_steps(model: &BrepModel, lid: LoopId) -> Result<Vec<Step>, StepError> {
    let mut steps = Vec::new();
    for id in model.loop_coedges(lid)? {
        let missing = || StepError::Healing("seam loop is incomplete".to_string());
        let coedge = model.coedges.get(id).ok_or_else(missing)?;
        let edge = model.edges.get(coedge.edge).ok_or_else(missing)?;
        steps.push(Step {
            edge: coedge.edge,
            sense: coedge.sense,
            from: if coedge.sense { edge.start } else { edge.end },
        });
    }
    Ok(steps)
}

fn edge_angle(
    model: &BrepModel,
    surface: &Surface,
    edge: EdgeId,
    t: f64,
) -> Result<f64, StepError> {
    let edge = model
        .edges
        .get(edge)
        .ok_or_else(|| StepError::Healing("seam edge is missing".to_string()))?;
    Ok(surface.uv_project(edge.curve.try_eval(t)?)?.0)
}

fn short_way(angle: f64) -> f64 {
    (angle + PI).rem_euclid(TAU) - PI
}

/// Whole turns about the surface axis made by a loop, with its direction as the sign.
fn loop_turns(model: &BrepModel, surface: &Surface, lid: LoopId) -> Result<i64, StepError> {
    let mut total = 0.0;
    let mut previous: Option<f64> = None;
    let mut first = 0.0;
    for step in loop_steps(model, lid)? {
        let Some((t0, t1)) = model.edges.get(step.edge).map(|e| e.t_range) else {
            return Ok(0);
        };
        for k in 0..LOOP_SAMPLES {
            let share = k as f64 / LOOP_SAMPLES as f64;
            let share = if step.sense { share } else { 1.0 - share };
            let angle = edge_angle(model, surface, step.edge, t0 + share * (t1 - t0))?;
            match previous {
                Some(last) => total += short_way(angle - last),
                None => first = angle,
            }
            previous = Some(angle);
        }
    }
    if let Some(last) = previous {
        total += short_way(first - last);
    }
    Ok((total / TAU).round() as i64)
}

/// The loop's vertex at angle `u`, splitting one of its edges there if it has none.
fn vertex_at_angle(
    model: &mut BrepModel,
    surface: &Surface,
    lid: LoopId,
    u: f64,
) -> Result<Option<VertexId>, StepError> {
    let steps = loop_steps(model, lid)?;
    for step in &steps {
        let angle = surface.uv_project(vertex_point(model, step.from)?)?.0;
        if short_way(angle - u).abs() <= ANGLE_TOL {
            return Ok(Some(step.from));
        }
    }
    for step in &steps {
        let Some((t0, t1)) = model.edges.get(step.edge).map(|e| e.t_range) else {
            continue;
        };
        let at = |k: usize| t0 + (t1 - t0) * k as f64 / LOOP_SAMPLES as f64;
        for k in 0..LOOP_SAMPLES {
            let (mut low, mut high) = (at(k), at(k + 1));
            let mut low_off = short_way(edge_angle(model, surface, step.edge, low)? - u);
            let high_off = short_way(edge_angle(model, surface, step.edge, high)? - u);
            if low_off * high_off > 0.0 || (low_off - high_off).abs() >= PI {
                continue;
            }
            for _ in 0..80 {
                let mid = 0.5 * (low + high);
                let off = short_way(edge_angle(model, surface, step.edge, mid)? - u);
                if low_off * off <= 0.0 {
                    high = mid;
                } else {
                    (low, low_off) = (mid, off);
                }
            }
            let Some(point) = model.edges.get(step.edge).map(|e| e.curve.try_eval(low)) else {
                continue;
            };
            let (vertex, _, _) = model.split_edge(step.edge, point?)?;
            return Ok(Some(vertex));
        }
    }
    Ok(None)
}

/// The curve of constant `u` between the two loops, on the side the face lies.
fn seam_curve(
    surface: &Surface,
    from: [f64; 3],
    to: [f64; 3],
    u: f64,
    v: [f64; 2],
    rising: bool,
) -> Result<Option<SeamCurve>, StepError> {
    let (center, axis, ref_dir, major) = match surface {
        Surface::Cylinder { .. } | Surface::Cone { .. } => {
            let along = sub3(to, from);
            let length = norm3(along);
            if length <= 0.0 {
                return Ok(None);
            }
            return Ok(Some((Curve::line(from, along)?, (0.0, length))));
        }
        Surface::Sphere {
            center,
            axis,
            ref_dir,
            ..
        } => (*center, *axis, *ref_dir, 0.0),
        Surface::Torus {
            center,
            axis,
            ref_dir,
            major_radius,
            ..
        } => (*center, *axis, *ref_dir, *major_radius),
        Surface::Plane { .. } | Surface::Nurbs(_) => return Ok(None),
    };
    let side = cross3(axis, ref_dir);
    let radial = [
        u.cos() * ref_dir[0] + u.sin() * side[0],
        u.cos() * ref_dir[1] + u.sin() * side[1],
        u.cos() * ref_dir[2] + u.sin() * side[2],
    ];
    let hub = [
        center[0] + major * radial[0],
        center[1] + major * radial[1],
        center[2] + major * radial[2],
    ];
    let upward = if matches!(surface, Surface::Sphere { .. }) {
        v[1] > v[0]
    } else {
        rising
    };
    let turn = if upward { 1.0 } else { -1.0 };
    let normal = scale3(cross3(radial, axis), turn);
    let sweep = (turn * (v[1] - v[0])).rem_euclid(TAU);
    if sweep <= ANGLE_TOL {
        return Ok(None);
    }
    let start = sub3(from, hub);
    let radius = norm3(start);
    let curve = Curve::circle(hub, normal, Some(start), radius)?;
    Ok(Some((curve, (0.0, sweep))))
}

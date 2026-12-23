//! Parameter-space pcurves for circle edges on cylinder faces, rebuilt from 3D geometry.

use std::f64::consts::TAU;

use cadr::brep::{BrepError, BrepModel, CoEdgeId, Curve, Curve2d, SolidId, Surface};

use crate::error::FeatureError;

/// Angles within this distance of `TAU` are the same direction as `0`.
const SNAP_TOL_RAD: f64 = 1e-9;

/// Rebuilds each circle edge's horizontal pcurve on cylinder faces of `solid` from its 3D circle.
pub(super) fn rebind_cylinder_circle_pcurves(
    model: &mut BrepModel,
    solid: SolidId,
) -> Result<(), FeatureError> {
    let targets = horizontal_cylinder_coedges(model, solid)?;
    for (ce_id, frame, edge_id) in targets {
        let Some(Curve::Circle {
            center,
            axis: c_axis,
            ref_dir: c_ref,
            ..
        }) = model.edges.get(edge_id).map(|e| e.curve.clone())
        else {
            continue;
        };
        let (origin, axis, ref_dir) = frame;
        let v_dir = cross(axis, ref_dir);
        let x = dot(c_ref, ref_dir);
        let y = dot(c_ref, v_dir);
        let mut u0 = y.atan2(x).rem_euclid(TAU);
        if u0 >= TAU - SNAP_TOL_RAD {
            u0 = 0.0;
        }
        let v0 = dot(sub(center, origin), axis);
        let dir = if dot(c_axis, axis) >= 0.0 { 1.0 } else { -1.0 };
        let coedge = model
            .coedges
            .get_mut(ce_id)
            .ok_or_else(|| BrepError::InvalidEntityId(format!("missing coedge {ce_id:?}")))?;
        coedge.pcurve = Some(Curve2d::Line {
            origin: [u0, v0],
            dir: [dir, 0.0],
        });
    }
    Ok(())
}

type Frame = ([f64; 3], [f64; 3], [f64; 3]);

fn horizontal_cylinder_coedges(
    model: &BrepModel,
    solid: SolidId,
) -> Result<Vec<(CoEdgeId, Frame, cadr::brep::EdgeId)>, FeatureError> {
    let solid_rec = model
        .solids
        .get(solid)
        .ok_or_else(|| BrepError::InvalidEntityId(format!("missing solid {solid:?}")))?;
    let mut shell_ids = vec![solid_rec.outer_shell];
    shell_ids.extend(solid_rec.inner_shells.iter().copied());

    let mut out = Vec::new();
    for sid in shell_ids {
        let shell = model
            .shells
            .get(sid)
            .ok_or_else(|| BrepError::InvalidEntityId(format!("missing shell {sid:?}")))?;
        for &fid in &shell.faces {
            let face = model
                .faces
                .get(fid)
                .ok_or_else(|| BrepError::InvalidEntityId(format!("missing face {fid:?}")))?;
            let Surface::Cylinder {
                origin,
                axis,
                ref_dir,
                ..
            } = face.surface
            else {
                continue;
            };
            let loop_ids = std::iter::once(face.outer_loop).chain(face.inner_loops.iter().copied());
            for lid in loop_ids {
                let lp = model
                    .loops
                    .get(lid)
                    .ok_or_else(|| BrepError::InvalidEntityId(format!("missing loop {lid:?}")))?;
                let start = lp.coedge;
                let mut ce_id = start;
                loop {
                    let ce = model.coedges.get(ce_id).ok_or_else(|| {
                        BrepError::InvalidEntityId(format!("missing coedge {ce_id:?}"))
                    })?;
                    if matches!(&ce.pcurve, Some(Curve2d::Line { dir, .. }) if dir[0] != 0.0 && dir[1] == 0.0)
                    {
                        out.push((ce_id, (origin, axis, ref_dir), ce.edge));
                    }
                    ce_id = ce.next;
                    if ce_id == start {
                        break;
                    }
                }
            }
        }
    }
    Ok(out)
}

/// Shifts pcurve `u` origins by whole periods so each loop's uv trace is continuous.
pub(super) fn unwrap_cylinder_loops(
    model: &mut BrepModel,
    solid: SolidId,
) -> Result<(), FeatureError> {
    let loops = cylinder_loops(model, solid)?;
    for start in loops {
        unwrap_loop(model, start)?;
    }
    Ok(())
}

fn cylinder_loops(model: &BrepModel, solid: SolidId) -> Result<Vec<CoEdgeId>, FeatureError> {
    let solid_rec = model
        .solids
        .get(solid)
        .ok_or_else(|| BrepError::InvalidEntityId(format!("missing solid {solid:?}")))?;
    let mut shell_ids = vec![solid_rec.outer_shell];
    shell_ids.extend(solid_rec.inner_shells.iter().copied());
    let mut out = Vec::new();
    for sid in shell_ids {
        let shell = model
            .shells
            .get(sid)
            .ok_or_else(|| BrepError::InvalidEntityId(format!("missing shell {sid:?}")))?;
        for &fid in &shell.faces {
            let face = model
                .faces
                .get(fid)
                .ok_or_else(|| BrepError::InvalidEntityId(format!("missing face {fid:?}")))?;
            if !matches!(face.surface, Surface::Cylinder { .. }) {
                continue;
            }
            for lid in std::iter::once(face.outer_loop).chain(face.inner_loops.iter().copied()) {
                let lp = model
                    .loops
                    .get(lid)
                    .ok_or_else(|| BrepError::InvalidEntityId(format!("missing loop {lid:?}")))?;
                out.push(lp.coedge);
            }
        }
    }
    Ok(out)
}

fn unwrap_loop(model: &mut BrepModel, start: CoEdgeId) -> Result<(), FeatureError> {
    let mut ids = Vec::new();
    let mut ce_id = start;
    loop {
        let ce = model
            .coedges
            .get(ce_id)
            .ok_or_else(|| BrepError::InvalidEntityId(format!("missing coedge {ce_id:?}")))?;
        let Some(Curve2d::Line { origin, dir }) = ce.pcurve else {
            return Ok(());
        };
        let (t0, t1) = model
            .edges
            .get(ce.edge)
            .map(|e| e.t_range)
            .ok_or_else(|| BrepError::InvalidEntityId(format!("missing edge {:?}", ce.edge)))?;
        let (ts, te) = if ce.sense { (t0, t1) } else { (t1, t0) };
        ids.push((ce_id, origin[0] + ts * dir[0], origin[0] + te * dir[0]));
        ce_id = ce.next;
        if ce_id == start {
            break;
        }
    }
    let mut prev_end: Option<f64> = None;
    let mut shifts = Vec::with_capacity(ids.len());
    for &(_, su, eu) in &ids {
        let shift = prev_end.map_or(0.0, |p| ((p - su) / TAU).round() * TAU);
        shifts.push(shift);
        prev_end = Some(eu + shift);
    }
    let (Some(last), Some(&(_, first_su, _))) = (prev_end, ids.first()) else {
        return Ok(());
    };
    if ((last - first_su) / TAU).round() != 0.0 {
        return Err(BrepError::DegenerateTopology(format!(
            "cylinder loop uv trace does not close: gap {}",
            last - first_su
        ))
        .into());
    }
    for ((ce_id, _, _), shift) in ids.into_iter().zip(shifts) {
        if shift == 0.0 {
            continue;
        }
        let coedge = model
            .coedges
            .get_mut(ce_id)
            .ok_or_else(|| BrepError::InvalidEntityId(format!("missing coedge {ce_id:?}")))?;
        if let Some(Curve2d::Line { origin, .. }) = &mut coedge.pcurve {
            origin[0] += shift;
        }
    }
    Ok(())
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

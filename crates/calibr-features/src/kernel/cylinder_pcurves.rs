//! Canonical parameter-space origins for cylinder pcurves produced by cadr offset and shell.

use std::f64::consts::TAU;

use cadr::brep::{BrepError, BrepModel, CoEdgeId, Curve2d, SolidId, Surface};

use crate::error::FeatureError;

/// Angles within this distance of `TAU` are the same direction as `0`.
const SNAP_TOL_RAD: f64 = 1e-9;

/// Rewrites cadr's `TAU` circle-pcurve origins on cylinder faces to `0`, the same angle on the seam.
pub(super) fn snap_cylinder_pcurve_origins(
    model: &mut BrepModel,
    solid: SolidId,
) -> Result<(), FeatureError> {
    let targets = horizontal_cylinder_coedges(model, solid)?;
    for ce_id in targets {
        let coedge = model
            .coedges
            .get_mut(ce_id)
            .ok_or_else(|| BrepError::InvalidEntityId(format!("missing coedge {ce_id:?}")))?;
        if let Some(Curve2d::Line { origin, .. }) = &mut coedge.pcurve
            && origin[0] >= TAU - SNAP_TOL_RAD
        {
            origin[0] = 0.0;
        }
    }
    Ok(())
}

fn horizontal_cylinder_coedges(
    model: &BrepModel,
    solid: SolidId,
) -> Result<Vec<CoEdgeId>, FeatureError> {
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
                        out.push(ce_id);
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

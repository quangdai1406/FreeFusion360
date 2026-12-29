//! Evaluation of the emboss feature, checked against its closed-form volume and area.

use std::f64::consts::TAU;

use cadr::brep::{OriginFeature, Profile2d, ProfileLoop2d, RevolveConfig, Surface};

use super::features::apply_generative_target;
use super::patterns::resolve_face_selector;
use super::types::{EvalOutput, WaveEvalCtx};
use crate::error::FeatureError;
use crate::kernel::{HistoryRoleKind, KernelSolid, enrich_step_history, kernel_revolve};
use crate::spec::{BodyRole, EmbossSpec, FeatureTargetBody};
use crate::volume_check::VolumeCheck;

/// Distance (mm) within which `at` counts as lying on the face.
const ON_FACE_MM: f64 = 1e-2;
/// Angle (radians) that the patch keeps from the seam of the face.
const SEAM_CLEAR: f64 = 1e-3;
/// Relative error that the volume and area of the result may have.
const EXACT: f64 = 1e-7;

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn measure(solid: &KernelSolid) -> Result<(f64, f64), FeatureError> {
    let mass = solid.mass_properties(1.0)?;
    if !VolumeCheck::of_solid(solid, mass.volume, mass.mass).is_reliable() {
        return Err(FeatureError::UnsupportedFeature(
            "emboss cannot be verified on this body: its volume and mesh do not agree".to_string(),
        ));
    }
    Ok((mass.volume, mass.surface_area))
}

pub(super) fn eval_emboss_feature(
    fid: calibr_model::FeatureId,
    spec: &EmbossSpec,
    ctx: &WaveEvalCtx<'_>,
    origin: OriginFeature,
) -> Result<EvalOutput, FeatureError> {
    spec.validate()?;
    let refuse = |why: &str| FeatureError::InvalidParameter(format!("emboss {fid} {why}"));
    let slot = ctx
        .slots
        .get(&spec.body)
        .ok_or(FeatureError::MissingBody(spec.body))?;
    let face_id = resolve_face_selector(&slot.solid, &slot.history, &spec.face, fid)?;
    let face = slot
        .solid
        .model
        .faces
        .get(face_id)
        .ok_or_else(|| refuse("has no such face"))?;
    let Surface::Cylinder {
        origin: foot,
        axis,
        ref_dir,
        radius,
    } = face.surface
    else {
        return Err(refuse("needs a cylindrical `face`"));
    };
    if !face.sense {
        return Err(refuse("needs an outward face; this face is inside a hole"));
    }

    let rel = std::array::from_fn(|i| spec.at_mm[i] - foot[i]);
    let station = dot(rel, axis);
    let radial: [f64; 3] = std::array::from_fn(|i| rel[i] - station * axis[i]);
    if (dot(radial, radial).sqrt() - radius).abs() > ON_FACE_MM {
        return Err(refuse("has `at` off the face"));
    }
    let side = cross(axis, ref_dir);
    let angle = spec.width_mm / radius;
    let start = dot(radial, side)
        .atan2(dot(radial, ref_dir))
        .rem_euclid(TAU)
        - angle / 2.0;
    if !(start > SEAM_CLEAR && start + angle < TAU - SEAM_CLEAR) {
        return Err(refuse(
            "crosses or touches the seam of the face; move `at` or make `width` smaller",
        ));
    }
    let depth = spec.depth_mm;
    if spec.sunk && depth >= radius - 1e-3 {
        return Err(refuse("`depth` must be less than the radius of the face"));
    }
    let overlap = depth.min(radius / 2.0);
    let (inner, outer) = if spec.sunk {
        (radius - depth, radius + overlap)
    } else {
        (radius - overlap, radius + depth)
    };

    let base: [f64; 3] =
        std::array::from_fn(|i| foot[i] + axis[i] * (station - spec.height_mm / 2.0));
    let outward: [f64; 3] =
        std::array::from_fn(|i| start.cos() * ref_dir[i] + start.sin() * side[i]);
    let section = Profile2d::new(
        base,
        outward,
        axis,
        ProfileLoop2d::polygon(&[
            [inner, 0.0],
            [outer, 0.0],
            [outer, spec.height_mm],
            [inner, spec.height_mm],
        ])?,
        Vec::new(),
    )?;
    let (tool, mut history) =
        kernel_revolve(&section, RevolveConfig::new(base, axis, angle, origin))?;
    enrich_step_history(
        None,
        None,
        &tool,
        origin,
        HistoryRoleKind::Sweep,
        &mut history,
    )?;

    let before = measure(&slot.solid)?;
    let output = apply_generative_target(
        FeatureTargetBody::MergeInto(spec.body),
        spec.sunk,
        BodyRole::Solid,
        fid,
        origin,
        tool,
        history,
        ctx.slots,
    )?;
    let result = output
        .updated_bodies
        .first()
        .ok_or_else(|| refuse("made no body"))?;
    let after = measure(&result.solid)?;

    let high = radius + depth;
    let low = radius - depth;
    let (volume, area) = if spec.sunk {
        let ring = radius * radius - low * low;
        (
            -angle / 2.0 * ring * spec.height_mm,
            angle * ring - angle * depth * spec.height_mm + 2.0 * depth * spec.height_mm,
        )
    } else {
        let ring = high * high - radius * radius;
        (
            angle / 2.0 * ring * spec.height_mm,
            angle * ring + angle * depth * spec.height_mm + 2.0 * depth * spec.height_mm,
        )
    };
    let volume_off = (after.0 - before.0 - volume).abs();
    let area_off = (after.1 - before.1 - area).abs();
    let volume_limit = EXACT * before.0.max(1.0);
    let area_limit = EXACT * before.1.max(1.0);
    if volume.abs() <= 10.0 * volume_limit || volume_off > volume_limit || area_off > area_limit {
        return Err(refuse(
            "does not fit on the face: the whole patch must lie inside it, clear of its ends and of other features",
        ));
    }
    Ok(output)
}

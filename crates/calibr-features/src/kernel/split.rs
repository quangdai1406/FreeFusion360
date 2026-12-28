//! Planar split of a planar-faced solid into its two sides.

use cadr::brep::{
    BooleanOp, Curve, EvolutionHistory, ExtrudeConfig, OriginFeature, Profile2d, ProfileLoop2d,
    ProfileSegment2d, Surface,
};

use crate::error::FeatureError;
use crate::volume_check::VolumeCheck;

use super::booleans::kernel_boolean_multi;
use super::helpers::{
    add3, check_finite3, dot3, norm3, normalize3, orthonormal_basis_from_normal, scale3, sub3,
};
use super::pinch::touches_itself;
use super::primitives::kernel_extrude;
use super::solid::KernelSolid;

const SIDE_TOLERANCE_MM: f64 = 1e-6;
const VOLUME_BALANCE: f64 = 1e-6;

/// Splits `target` by a plane into the `[positive, negative]` sides of `normal`, each with its history.
pub fn kernel_split(
    target: &KernelSolid,
    origin_mm: [f64; 3],
    normal: [f64; 3],
) -> Result<[(KernelSolid, EvolutionHistory); 2], FeatureError> {
    check_finite3(origin_mm, "split plane origin")?;
    check_finite3(normal, "split plane normal")?;
    let n = normalize3(normal, "split plane normal")?;
    refuse_unsupported(target)?;
    target.validate()?;
    refuse_one_sided(target, origin_mm, n)?;

    let cutter = half_space(target, origin_mm, n)?;
    let positive = one_side(target, &cutter, BooleanOp::Intersection, "positive")?;
    let negative = one_side(target, &cutter, BooleanOp::Difference, "negative")?;

    let whole = target.mass_properties(1.0)?.volume;
    let mut sum = 0.0;
    for (solid, _) in [&positive, &negative] {
        let mass = solid.mass_properties(1.0)?;
        if !VolumeCheck::of_solid(solid, mass.volume, mass.mass).is_reliable() {
            return Err(FeatureError::NonManifold(
                "split produced a body whose kernel and mesh volume differ".to_string(),
            ));
        }
        sum += mass.volume;
    }
    if (sum - whole).abs() > VOLUME_BALANCE * whole {
        return Err(FeatureError::NonManifold(format!(
            "split volumes add to {sum} mm^3 but the target has {whole} mm^3"
        )));
    }
    Ok([positive, negative])
}

fn refused(reason: &str) -> FeatureError {
    FeatureError::UnsupportedFeature(format!("split_body refused: {reason}"))
}

fn refuse_unsupported(target: &KernelSolid) -> Result<(), FeatureError> {
    let has_cavity = target
        .model
        .solids
        .get(target.solid)
        .is_some_and(|s| !s.inner_shells.is_empty());
    if has_cavity {
        return Err(refused("the target has an internal cavity"));
    }
    for face_id in target.face_ids() {
        let face = target
            .model
            .faces
            .get(face_id)
            .ok_or_else(|| refused("the target has a missing face"))?;
        if !matches!(face.surface, Surface::Plane { .. }) {
            return Err(refused("only planar-faced solids can be split"));
        }
        if !face.inner_loops.is_empty() {
            return Err(refused("the target has a hole in a face"));
        }
    }
    let curved = target.edge_ids().into_iter().any(|id| {
        !matches!(
            target.model.edges.get(id).map(|e| &e.curve),
            Some(Curve::Line { .. })
        )
    });
    if curved {
        return Err(refused("only solids with straight edges can be split"));
    }
    Ok(())
}

fn refuse_one_sided(
    target: &KernelSolid,
    origin_mm: [f64; 3],
    n: [f64; 3],
) -> Result<(), FeatureError> {
    let (mut above, mut below) = (false, false);
    for id in target.vertex_ids() {
        let vertex = target
            .model
            .vertices
            .get(id)
            .ok_or_else(|| refused("the target has a missing vertex"))?;
        let distance = dot3(sub3(vertex.point, origin_mm), n);
        above |= distance > SIDE_TOLERANCE_MM;
        below |= distance < -SIDE_TOLERANCE_MM;
    }
    if above && below {
        Ok(())
    } else {
        Err(FeatureError::InvalidParameter(
            "split_body refused: the plane misses the body or only touches it".to_string(),
        ))
    }
}

fn half_space(
    target: &KernelSolid,
    origin_mm: [f64; 3],
    n: [f64; 3],
) -> Result<KernelSolid, FeatureError> {
    let (min, max) = target.bounding_box()?;
    let center = scale3(add3(min, max), 0.5);
    let reach = norm3(sub3(max, min));
    let foot = sub3(center, scale3(n, dot3(sub3(center, origin_mm), n)));
    let (u, v) = orthonormal_basis_from_normal(n)?;
    let corners = [
        [-reach, -reach],
        [reach, -reach],
        [reach, reach],
        [-reach, reach],
    ];
    let segments = corners
        .iter()
        .zip(corners.iter().cycle().skip(1))
        .map(|(&start, &end)| ProfileSegment2d::Line { start, end })
        .collect();
    let profile = Profile2d::new(
        foot,
        u,
        v,
        ProfileLoop2d::from_segments(segments)?,
        Vec::new(),
    )?;
    let config = ExtrudeConfig::new(reach, false, OriginFeature::new(0, 0));
    Ok(kernel_extrude(&profile, config)?.0)
}

fn one_side(
    target: &KernelSolid,
    cutter: &KernelSolid,
    op: BooleanOp,
    side: &str,
) -> Result<(KernelSolid, EvolutionHistory), FeatureError> {
    let (mut solids, history) = kernel_boolean_multi(target, cutter, op)?;
    let pieces = solids.len();
    match solids.pop() {
        Some(solid) if pieces == 1 => {
            if touches_itself(&solid)? {
                return Err(FeatureError::NonManifold(format!(
                    "split_body refused: the {side} side is not one manifold piece, \
                     it is joined only along an edge or at a point"
                )));
            }
            Ok((solid, history))
        }
        _ => Err(FeatureError::NonManifold(format!(
            "split_body refused: the {side} side has {pieces} pieces, expected exactly 1"
        ))),
    }
}

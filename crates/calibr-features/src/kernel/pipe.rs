//! Circular pipe solids swept along a single line or arc.

use std::f64::consts::PI;

use cadr::brep::{
    EntityKind, EvolutionHistory, LocalRole, OriginFeature, PathChain, PathSegment3d,
    PersistentRef, Profile2d, ProfileLoop2d, ProfileSegment2d,
};

use crate::error::FeatureError;
use crate::spec::{PipePath, PipeSpec};

use super::booleans::kernel_sweep_profile_chain_solid;
use super::helpers::{cross3, normalize3, orthonormal_basis_from_normal, sub3};
use super::solid::KernelSolid;

const DEGREES_PER_ARC_SAMPLE: f64 = 5.625;
const MIN_ARC_SAMPLES: usize = 16;

/// Builds the solid of `spec` and names its faces and edges by their place on the pipe.
pub fn kernel_pipe(
    spec: &PipeSpec,
    origin: OriginFeature,
) -> Result<(KernelSolid, EvolutionHistory), FeatureError> {
    spec.validate()?;
    let (segment, plane_origin, u_axis, v_axis, samples) = match spec.path {
        PipePath::Line { end_mm } => {
            let span = sub3(end_mm, spec.start_mm);
            let length = span[0].hypot(span[1]).hypot(span[2]);
            let u = normalize3(span, "pipe `end`")?;
            let (v, _) = orthonormal_basis_from_normal(u)?;
            let segment = ProfileSegment2d::Line {
                start: [0.0, 0.0],
                end: [length, 0.0],
            };
            (segment, spec.start_mm, u, v, 0)
        }
        PipePath::Arc {
            center_mm,
            axis,
            angle_deg,
        } => {
            let spoke = sub3(spec.start_mm, center_mm);
            let u = normalize3(spoke, "pipe `arc_center`")?;
            let v = normalize3(
                cross3(normalize3(axis, "pipe `arc_axis`")?, u),
                "pipe `arc_axis`",
            )?;
            let segment = ProfileSegment2d::Arc {
                center: [0.0, 0.0],
                radius: spoke[0].hypot(spoke[1]).hypot(spoke[2]),
                start_angle: 0.0,
                sweep: angle_deg * PI / 180.0,
            };
            let samples =
                ((angle_deg / DEGREES_PER_ARC_SAMPLE).ceil() as usize).max(MIN_ARC_SAMPLES);
            (segment, center_mm, u, v, samples)
        }
    };
    let chain = PathChain::new(vec![PathSegment3d::Sketch2d {
        segment,
        plane_origin,
        u_axis,
        v_axis,
    }])?;
    let tangent = chain.try_tangent(0.0)?;
    let (profile_u, _) = orthonormal_basis_from_normal(tangent)?;
    let outer_radius = spec.outer_diameter_mm / 2.0;
    let holes = match spec.wall_thickness_mm {
        Some(wall) => vec![ProfileLoop2d::circle([0.0, 0.0], outer_radius - wall)?],
        None => Vec::new(),
    };
    let profile = Profile2d::new(
        spec.start_mm,
        profile_u,
        cross3(tangent, profile_u),
        ProfileLoop2d::circle([0.0, 0.0], outer_radius)?,
        holes,
    )?;
    let (solid, mut history) = kernel_sweep_profile_chain_solid(&profile, &chain, samples)?;
    name_pipe_topology(
        &solid,
        origin,
        spec.wall_thickness_mm.is_some(),
        &mut history,
    );
    Ok((solid, history))
}

fn name_pipe_topology(
    solid: &KernelSolid,
    origin: OriginFeature,
    hollow: bool,
    history: &mut EvolutionHistory,
) {
    let walls: u32 = if hollow { 2 } else { 1 };
    let face_roles = (0..walls).map(|index| LocalRole::Side { index }).chain([
        LocalRole::CapStart { index: 0 },
        LocalRole::CapEnd { index: 0 },
    ]);
    for (face, role) in solid.face_ids().into_iter().zip(face_roles) {
        history.record_face_result_ref(face, PersistentRef::root(origin, EntityKind::Face, role));
    }
    let edge_roles = (0..walls).flat_map(|index| {
        [
            LocalRole::CapStart { index },
            LocalRole::Seam { index },
            LocalRole::CapEnd { index },
        ]
    });
    for (edge, role) in solid.edge_ids().into_iter().zip(edge_roles) {
        history.record_edge_result_ref(edge, PersistentRef::root(origin, EntityKind::Edge, role));
    }
}

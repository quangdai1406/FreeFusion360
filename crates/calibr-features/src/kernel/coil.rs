//! Coil solid: a circular section swept along a helix.

use std::f64::consts::TAU;

use cadr::brep::{EntityKind, EvolutionHistory, LocalRole, OriginFeature, PersistentRef};

use super::booleans::kernel_nurbs_sweep;
use super::helpers::{normalize3, orthonormal_basis_from_normal};
use super::solid::KernelSolid;
use crate::error::FeatureError;
use crate::spec::{CoilSpec, FeatureTargetBody, NurbsSectionSpec, NurbsSweepFeatureSpec};

/// Spine points and surface sections per turn of the helix.
const STATIONS_PER_TURN: f64 = 32.0;

/// Builds the wire of `spec` as one closed solid with two flat end caps.
pub fn kernel_coil(spec: &CoilSpec) -> Result<(KernelSolid, EvolutionHistory), FeatureError> {
    spec.validate()?;
    let along = normalize3(spec.axis, "coil axis")?;
    let (first, second) = orthonormal_basis_from_normal(along)?;
    let radius = spec.coil_diameter_mm / 2.0;
    let stations = ((spec.turns * STATIONS_PER_TURN).ceil() as usize).max(8);
    let hand = if spec.right_handed { 1.0 } else { -1.0 };
    let spine_points = (0..=stations)
        .map(|i| {
            let fraction = i as f64 / stations as f64;
            let (sin, cos) = (hand * TAU * spec.turns * fraction).sin_cos();
            let rise = spec.pitch_mm * spec.turns * fraction;
            std::array::from_fn(|k| {
                spec.center_mm[k] + radius * (cos * first[k] + sin * second[k]) + rise * along[k]
            })
        })
        .collect();
    kernel_nurbs_sweep(&NurbsSweepFeatureSpec {
        profile: NurbsSectionSpec::Circle {
            center_mm: [0.0, 0.0, 0.0],
            u_axis: [1.0, 0.0, 0.0],
            v_axis: [0.0, 1.0, 0.0],
            radius_mm: spec.section_diameter_mm / 2.0,
        },
        profile_sketch: None,
        spine_points,
        path_sketches: Vec::new(),
        closed_spine: false,
        spine_samples: stations + 1,
        cut: false,
        target: FeatureTargetBody::Auto(spec.body),
    })
}

/// Names the wire and its two ends by how the sweep builds them, so that a name stays on its end when the coil changes.
pub fn name_coil_topology(
    solid: &KernelSolid,
    origin: OriginFeature,
    history: &mut EvolutionHistory,
) {
    let faces = [
        LocalRole::CapStart { index: 0 },
        LocalRole::CapEnd { index: 0 },
        LocalRole::Side { index: 0 },
    ];
    for (face, role) in solid.face_ids().into_iter().zip(faces) {
        history.record_face_result_ref(face, PersistentRef::root(origin, EntityKind::Face, role));
    }
    let edges = [
        LocalRole::CapStart { index: 0 },
        LocalRole::CapEnd { index: 0 },
        LocalRole::Seam { index: 0 },
    ];
    for (edge, role) in solid.edge_ids().into_iter().zip(edges) {
        history.record_edge_result_ref(edge, PersistentRef::root(origin, EntityKind::Edge, role));
    }
}

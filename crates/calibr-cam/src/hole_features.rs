//! Turns concave cylinder faces into drillable holes.

use std::collections::BTreeMap;
use std::f64::consts::TAU;

use cadr::brep::FaceId;

use crate::brep_features::BrepHoleFeature;

const TOUCH_MM: f64 = 1.0e-3;
const FULL_GAP: f64 = TAU / 18.0;
const CORNER_GAP: f64 = 179.0 * TAU / 360.0;
const HALF_GAP: f64 = std::f64::consts::PI * 181.0 / 180.0;

struct Patch {
    faces: Vec<FaceId>,
    center: [f64; 2],
    diameter: f64,
    vertical: bool,
    z_min: f64,
    z_max: f64,
    angles: Vec<f64>,
}

/// A hole, the lowest point of its wall, and the faces that form the wall.
pub(crate) struct FoundHole {
    pub(crate) feature: BrepHoleFeature,
    pub(crate) bottom_z: f64,
    pub(crate) faces: Vec<FaceId>,
}

/// Concave cylinder faces collected by axis position and radius.
#[derive(Default)]
pub(crate) struct CylinderFaces {
    patches: BTreeMap<[i64; 3], Vec<Patch>>,
}

impl CylinderFaces {
    /// Adds one face from its axis, radius and boundary points.
    pub(crate) fn add(
        &mut self,
        face: FaceId,
        origin: [f64; 3],
        axis: [f64; 3],
        radius: f64,
        points: &[[f64; 3]],
    ) {
        let center = [origin[0], origin[1]];
        let key = [
            (center[0] * 1.0e3).round() as i64,
            (center[1] * 1.0e3).round() as i64,
            (radius * 2.0e3).round() as i64,
        ];
        let patch = Patch {
            faces: vec![face],
            center,
            diameter: 2.0 * radius,
            vertical: axis[2].abs() > 0.9999,
            z_min: points.iter().fold(f64::INFINITY, |z, p| z.min(p[2])),
            z_max: points.iter().fold(f64::NEG_INFINITY, |z, p| z.max(p[2])),
            angles: points
                .iter()
                .map(|p| (p[1] - center[1]).atan2(p[0] - center[0]))
                .collect(),
        };
        if patch.z_min.is_finite() {
            self.patches.entry(key).or_default().push(patch);
        }
    }

    /// Joins faces that meet in Z. Rounded corners are left out; partial or tilted bores are marked.
    pub(crate) fn into_holes(self, half_round: &mut Vec<String>) -> Vec<FoundHole> {
        let mut holes = Vec::new();
        for mut patches in self.patches.into_values() {
            patches.sort_by(|a, b| a.z_min.total_cmp(&b.z_min));
            let mut joined: Vec<Patch> = Vec::new();
            for patch in patches {
                match joined.last_mut() {
                    Some(last) if patch.z_min <= last.z_max + TOUCH_MM => {
                        last.z_max = last.z_max.max(patch.z_max);
                        last.vertical &= patch.vertical;
                        last.angles.extend(patch.angles);
                        last.faces.extend(patch.faces);
                    }
                    _ => joined.push(patch),
                }
            }
            for mut hole in joined {
                let gap = widest_gap(&mut hole.angles);
                if (CORNER_GAP..=HALF_GAP).contains(&gap) {
                    let [x, y] = hole.center;
                    half_round.push(format!(
                        "half-round wall D{:.2} mm at X{x:.1} Y{y:.1} is not treated as a hole",
                        hole.diameter
                    ));
                }
                if gap < CORNER_GAP {
                    holes.push(FoundHole {
                        feature: BrepHoleFeature {
                            center_xy: hole.center,
                            diameter_mm: hole.diameter,
                            top_z_mm: hole.z_max,
                            depth_mm: (hole.z_max - hole.z_min).max(0.5),
                            obstructed: !hole.vertical || gap > FULL_GAP,
                        },
                        bottom_z: hole.z_min,
                        faces: hole.faces,
                    });
                }
            }
        }
        holes
    }
}

fn widest_gap(angles: &mut [f64]) -> f64 {
    angles.sort_by(f64::total_cmp);
    let wrap = match (angles.first(), angles.last()) {
        (Some(first), Some(last)) => first + TAU - last,
        _ => TAU,
    };
    angles
        .windows(2)
        .fold(wrap, |gap, pair| gap.max(pair[1] - pair[0]))
}

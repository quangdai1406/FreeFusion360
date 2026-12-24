//! Comparison of a kernel volume with the volume of a triangle mesh.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Largest accepted kernel-to-mesh difference, as a fraction of the kernel volume.
pub const VOLUME_TOLERANCE: f64 = 0.01;
/// Outcome of comparing a kernel volume with a mesh volume.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum VolumeStatus {
    /// Both volumes agree within [`VOLUME_TOLERANCE`].
    #[default]
    #[serde(rename = "reliable")]
    Reliable,
    /// The volumes differ by more than [`VOLUME_TOLERANCE`].
    #[serde(rename = "volume not reliable")]
    NotReliable,
    /// No comparison was possible.
    #[serde(rename = "volume not checked")]
    NotChecked,
}

/// The only comparison of a kernel volume with a mesh volume.
#[must_use]
pub fn compare_volumes(kernel_mm3: f64, mesh_mm3: Option<f64>) -> VolumeStatus {
    match mesh_mm3 {
        Some(mesh)
            if kernel_mm3.is_finite() && kernel_mm3 > 0.0 && mesh.is_finite() && mesh > 0.0 =>
        {
            if (kernel_mm3 - mesh).abs() > VOLUME_TOLERANCE * kernel_mm3 {
                VolumeStatus::NotReliable
            } else {
                VolumeStatus::Reliable
            }
        }
        _ => VolumeStatus::NotChecked,
    }
}

/// `true` when every edge is used once in each direction.
#[must_use]
pub fn edges_closed(triangles: &[[usize; 3]]) -> bool {
    let mut edges: BTreeMap<(usize, usize), i64> = BTreeMap::new();
    for triangle in triangles {
        let [a, b, c] = *triangle;
        for (from, to) in [(a, b), (b, c), (c, a)] {
            if from != to {
                *edges.entry((from.min(to), from.max(to))).or_default() +=
                    if from < to { 1 } else { -1 };
            }
        }
    }
    !edges.is_empty() && edges.values().all(|&n| n == 0)
}

/// Enclosed volume of a triangle mesh, or `None` when the mesh is open.
#[must_use]
pub fn closed_triangle_volume(positions: &[[f64; 3]], triangles: &[[usize; 3]]) -> Option<f64> {
    if !edges_closed(triangles) {
        return None;
    }
    let anchor = *positions.first()?;
    let mut sum = 0.0_f64;
    for triangle in triangles {
        let mut corners = [[0.0_f64; 3]; 3];
        for (corner, &index) in corners.iter_mut().zip(triangle) {
            let point = positions.get(index)?;
            *corner = [
                point[0] - anchor[0],
                point[1] - anchor[1],
                point[2] - anchor[2],
            ];
        }
        let [a, b, c] = corners;
        sum += a[0] * (b[1] * c[2] - b[2] * c[1])
            + a[1] * (b[2] * c[0] - b[0] * c[2])
            + a[2] * (b[0] * c[1] - b[1] * c[0]);
    }
    Some(sum / 6.0)
}

//! Cross-check of kernel volumes against the volume of each body's surface mesh.

use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::sync::{Arc, OnceLock};

use cadr::brep::{TessellatedMesh, TessellationConfig, TessellationLod};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::evaluator::{BodyState, PartEvaluation};
use crate::kernel::KernelSolid;

/// Largest accepted kernel-to-mesh difference, as a fraction of the kernel volume.
pub const VOLUME_TOLERANCE: f64 = 0.01;
/// Label of a volume whose kernel and mesh values differ.
pub const NOT_RELIABLE: &str = "volume not reliable";
/// Explanation shown with [`NOT_RELIABLE`].
pub const NOT_RELIABLE_REASON: &str =
    "kernel and mesh volume differ; the volume or the exported mesh is wrong";
/// Label of a volume that has no mesh value to compare with.
pub const NOT_CHECKED: &str = "volume not checked";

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

/// Check result for one body or for a total over several bodies.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct VolumeCheck {
    /// Comparison outcome.
    pub status: VolumeStatus,
    /// Mesh volume in cubic millimeters, when every body in the value has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh_volume_mm3: Option<f64>,
    /// Mass in kilograms that follows from the mesh volume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh_mass_kg: Option<f64>,
}

/// Warning to show or serialize beside a kernel volume or mass.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VolumeWarning {
    /// [`NOT_RELIABLE`] or [`NOT_CHECKED`].
    pub label: String,
    /// Explanation of the label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Mesh volume in cubic millimeters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh_volume_mm3: Option<f64>,
    /// Mass in kilograms that follows from the mesh volume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh_mass_kg: Option<f64>,
}

impl VolumeWarning {
    /// Label and explanation as one line.
    #[must_use]
    pub fn message(&self) -> String {
        match &self.detail {
            Some(detail) => format!("{}: {detail}", self.label),
            None => self.label.clone(),
        }
    }

    /// Message followed by the mesh volume and mass, for one-line text reports.
    #[must_use]
    pub fn line(&self) -> String {
        let mut line = self.message();
        if let Some(volume) = self.mesh_volume_mm3 {
            line.push_str(&format!(" (mesh volume {volume:.3} mm^3"));
            if let Some(mass) = self.mesh_mass_kg {
                line.push_str(&format!(", mesh mass {mass:.6} kg"));
            }
            line.push(')');
        }
        line
    }
}

impl VolumeCheck {
    /// Builds a check from a kernel volume, its mass and the mesh volume.
    #[must_use]
    pub fn from_volumes(kernel_mm3: f64, mass_kg: f64, mesh_mm3: Option<f64>) -> Self {
        let status = compare_volumes(kernel_mm3, mesh_mm3);
        let mesh_volume_mm3 = mesh_mm3.filter(|_| status != VolumeStatus::NotChecked);
        Self {
            status,
            mesh_volume_mm3,
            mesh_mass_kg: mesh_volume_mm3.map(|mesh| mass_kg * mesh / kernel_mm3),
        }
    }

    /// Checks a solid that has no [`BodyState`], tessellating it on every call.
    #[must_use]
    pub fn of_solid(solid: &KernelSolid, kernel_mm3: f64, mass_kg: f64) -> Self {
        Self::from_volumes(kernel_mm3, mass_kg, mesh_volume_mm3(solid))
    }

    /// Check for a total: any unreliable part wins, then any unchecked part.
    #[must_use]
    pub fn combine(parts: impl IntoIterator<Item = Self>) -> Self {
        let mut total = Self {
            status: VolumeStatus::Reliable,
            mesh_volume_mm3: Some(0.0),
            mesh_mass_kg: Some(0.0),
        };
        for part in parts {
            total.status = match (total.status, part.status) {
                (VolumeStatus::NotReliable, _) | (_, VolumeStatus::NotReliable) => {
                    VolumeStatus::NotReliable
                }
                (VolumeStatus::NotChecked, _) | (_, VolumeStatus::NotChecked) => {
                    VolumeStatus::NotChecked
                }
                _ => VolumeStatus::Reliable,
            };
            total.mesh_volume_mm3 = total
                .mesh_volume_mm3
                .zip(part.mesh_volume_mm3)
                .map(|(a, b)| a + b);
            total.mesh_mass_kg = total
                .mesh_mass_kg
                .zip(part.mesh_mass_kg)
                .map(|(a, b)| a + b);
        }
        total
    }

    /// The check of an absent body: reliable, with zero mesh values.
    #[must_use]
    pub fn none() -> Self {
        Self::combine([])
    }

    /// Adds a `volume_warning` member to the JSON object `value` when a warning is due.
    pub fn annotate(&self, value: &mut Value) {
        if let Some(warning) = self.warning() {
            value["volume_warning"] = json!(warning);
        }
    }

    /// `true` when no warning is due.
    #[must_use]
    pub fn is_reliable(&self) -> bool {
        self.status == VolumeStatus::Reliable
    }

    /// The same check for `count` identical parts.
    #[must_use]
    pub fn times(self, count: u32) -> Self {
        Self {
            status: self.status,
            mesh_volume_mm3: self.mesh_volume_mm3.map(|v| v * f64::from(count)),
            mesh_mass_kg: self.mesh_mass_kg.map(|m| m * f64::from(count)),
        }
    }

    /// Check for a change from `old` to `new`; the mesh values are mesh deltas.
    #[must_use]
    pub fn delta(old: Self, new: Self) -> Self {
        let negated = Self {
            status: old.status,
            mesh_volume_mm3: old.mesh_volume_mm3.map(|v| -v),
            mesh_mass_kg: old.mesh_mass_kg.map(|m| -m),
        };
        Self::combine([new, negated])
    }

    /// Warning for this result, or `None` when the volume is reliable.
    #[must_use]
    pub fn warning(&self) -> Option<VolumeWarning> {
        let (label, detail) = match self.status {
            VolumeStatus::Reliable => return None,
            VolumeStatus::NotReliable => (NOT_RELIABLE, Some(NOT_RELIABLE_REASON)),
            VolumeStatus::NotChecked => (NOT_CHECKED, None),
        };
        Some(VolumeWarning {
            label: label.to_owned(),
            detail: detail.map(str::to_owned),
            mesh_volume_mm3: self.mesh_volume_mm3,
            mesh_mass_kg: self.mesh_mass_kg,
        })
    }
}

/// Mesh volume of one evaluated body, computed on first use and shared by clones.
#[derive(Debug, Clone, Default)]
pub struct MeshVolumeCache(Arc<OnceLock<Option<f64>>>);

fn check_lod() -> TessellationLod {
    TessellationLod::Custom(TessellationConfig {
        chordal_tolerance: f64::MAX,
        angular_tolerance: PI / 48.0,
        max_edge_length: None,
        min_edge_subdivisions: 1,
    })
}

fn closed_mesh_volume(mesh: &TessellatedMesh) -> Option<f64> {
    let mut edges: BTreeMap<(usize, usize), i64> = BTreeMap::new();
    for triangle in &mesh.welded_triangles {
        let [a, b, c] = *triangle;
        for (from, to) in [(a, b), (b, c), (c, a)] {
            if from != to {
                *edges.entry((from.min(to), from.max(to))).or_default() +=
                    if from < to { 1 } else { -1 };
            }
        }
    }
    (!edges.is_empty() && edges.values().all(|&n| n == 0)).then(|| mesh.signed_volume())
}

fn mesh_volume_mm3(solid: &KernelSolid) -> Option<f64> {
    let mesh = solid
        .model
        .tessellate_solid(solid.solid, check_lod())
        .ok()?;
    closed_mesh_volume(&mesh)
}

impl BodyState {
    /// Checks this body's kernel volume; open surface bodies are never checked.
    #[must_use]
    pub fn volume_check(&self) -> VolumeCheck {
        let mesh = *self.mesh_volume.0.get_or_init(|| {
            if self.open_shell.is_some() {
                None
            } else {
                mesh_volume_mm3(&self.solid)
            }
        });
        VolumeCheck::from_volumes(self.mass.volume, self.mass.mass, mesh)
    }
}

impl PartEvaluation {
    /// Checks every solid body and returns the check for the combined mass properties.
    #[must_use]
    pub fn volume_check(&self) -> VolumeCheck {
        VolumeCheck::combine(
            self.bodies
                .values()
                .filter(|body| body.open_shell.is_none())
                .map(BodyState::volume_check),
        )
    }
}

#[cfg(test)]
mod tests;

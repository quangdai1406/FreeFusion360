//! Regeneration report shared by `calibr regen` and the Python binding.

use std::path::Path;

use serde::Serialize;

use crate::features::{PartEvaluation, VolumeWarning};

/// Per-body summary emitted by `calibr regen`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RegenBodySummary {
    /// Body identifier.
    pub id: u64,
    /// Human-readable body name.
    pub name: String,
    /// Distinct vertex count.
    pub vertices: usize,
    /// Distinct edge count.
    pub edges: usize,
    /// Distinct face count.
    pub faces: usize,
    /// Enclosed volume in mm^3.
    pub volume_mm3: f64,
    /// Set when the kernel volume must not be trusted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume_warning: Option<VolumeWarning>,
}

/// JSON report emitted by `calibr regen`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RegenReport {
    /// Path evaluated.
    pub path: String,
    /// Canonical CST document hash.
    pub doc_hash: String,
    /// Active configuration identifier used, if any.
    pub active_config: Option<u64>,
    /// BLAKE3 evaluation digest.
    pub digest: String,
    /// Inactive (suppressed or rolled-back) feature IDs.
    pub skipped_features: Vec<u64>,
    /// Evaluated solid body summaries.
    pub bodies: Vec<RegenBodySummary>,
    /// Import warnings, omitted when there are none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// Summarizes an evaluated document at `path`.
pub fn build_regen_report(path: &Path, eval: &PartEvaluation) -> RegenReport {
    let bodies = eval
        .bodies
        .values()
        .map(|b| {
            let (v, e, f) = b.solid.topology_counts();
            RegenBodySummary {
                id: b.id.0,
                name: b.name.clone(),
                vertices: v,
                edges: e,
                faces: f,
                volume_mm3: b.mass.volume,
                volume_warning: b.volume_check().warning(),
            }
        })
        .collect();

    RegenReport {
        path: path.display().to_string(),
        doc_hash: eval.doc_hash.to_hex(),
        active_config: eval.active_config.map(|c| c.0),
        digest: eval.digest.to_hex(),
        skipped_features: eval.skipped_features.iter().map(|f| f.0).collect(),
        bodies,
        warnings: eval.warnings.clone(),
    }
}

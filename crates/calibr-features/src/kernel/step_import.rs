//! Splits an imported STEP text into one closed kernel solid and loose open-shell surfaces.

use std::collections::BTreeSet;

use cadr::brep::{EvolutionHistory, FaceId, OriginFeature};
use calibr_step::{StepAssemblyNode, StepBodyKind, StepDocument, StepImportConfig, import_step};

use crate::error::FeatureError;

use super::helpers::{HistoryRoleKind, enrich_step_history};
use super::solid::KernelSolid;
use super::surface::pack_faces_into_open_shell_solid;

/// Bodies read from one STEP text: at most one closed solid and at most one surface carrier.
#[derive(Debug, Clone)]
pub struct ImportedStepBodies {
    /// Closed solid with its history, if the STEP text holds one.
    pub solid: Option<(KernelSolid, EvolutionHistory)>,
    /// Open shells packed into one surface carrier with its history, if any.
    pub surfaces: Option<(KernelSolid, EvolutionHistory)>,
    /// Warnings the STEP import raised; every route that imports must show them.
    pub warnings: Vec<String>,
}

/// Imports `text` at millimetre scale; refuses assemblies, placements and more than one closed solid.
pub fn kernel_import_step_bodies(
    text: &str,
    origin: OriginFeature,
) -> Result<ImportedStepBodies, FeatureError> {
    let doc = import_step(text, &StepImportConfig::default()).map_err(|err| {
        FeatureError::InvalidParameter(format!("STEP payload could not be imported: {err}"))
    })?;
    refuse_placed_or_instanced(&doc)?;

    let mut solids = Vec::new();
    let mut surface_faces: Vec<FaceId> = Vec::new();
    for body in &doc.bodies {
        match body.kind {
            StepBodyKind::ClosedSolid(sid) => solids.push(sid),
            StepBodyKind::OpenSurface(shell) => {
                if let Some(sh) = doc.model.shells.get(shell) {
                    surface_faces.extend_from_slice(&sh.faces);
                }
            }
        }
    }
    if solids.len() > 1 {
        return Err(FeatureError::InvalidParameter(format!(
            "STEP payload holds {} bodies that are closed solids; an import takes one solid",
            solids.len()
        )));
    }

    let solid = match solids.first() {
        Some(&sid) => {
            let kernel = KernelSolid::new(doc.model.clone(), sid)?;
            let mut hist = EvolutionHistory::new();
            enrich_step_history(
                None,
                None,
                &kernel,
                origin,
                HistoryRoleKind::Primitive,
                &mut hist,
            )?;
            Some((kernel, hist))
        }
        None => None,
    };
    let surfaces = if surface_faces.is_empty() {
        None
    } else {
        Some(pack_faces_into_open_shell_solid(
            &doc.model,
            &surface_faces,
            origin,
        )?)
    };
    Ok(ImportedStepBodies {
        solid,
        surfaces,
        warnings: doc.report.warnings,
    })
}

const PLACEMENT_TOL: f64 = 1e-12;

/// Refuses placed bodies and assembly instances, since import applies no transforms.
fn refuse_placed_or_instanced(doc: &StepDocument) -> Result<(), FeatureError> {
    let mut seen = BTreeSet::new();
    let repeated = doc.body_instance_counts.values().any(|&count| count > 1);
    if repeated || tree_has_instances(&doc.assembly, &mut seen) {
        return Err(FeatureError::InvalidParameter(
            "STEP payload holds assembly instances; import takes one single-part body".to_string(),
        ));
    }
    let placed = doc
        .bodies
        .iter()
        .any(|b| !b.placement.is_identity(PLACEMENT_TOL))
        || tree_has_placement(&doc.assembly);
    if placed {
        return Err(FeatureError::InvalidParameter(
            "STEP payload has a non-identity placement; import applies no transforms, so the body is refused".to_string(),
        ));
    }
    Ok(())
}

fn tree_has_placement(nodes: &[StepAssemblyNode]) -> bool {
    nodes.iter().any(|node| {
        !node.placement.is_identity(PLACEMENT_TOL) || tree_has_placement(&node.children)
    })
}

/// True when the tree branches or a body index appears on more than one node.
fn tree_has_instances(nodes: &[StepAssemblyNode], seen: &mut BTreeSet<usize>) -> bool {
    nodes.iter().any(|node| {
        node.children.len() > 1
            || node.body_index.is_some_and(|index| !seen.insert(index))
            || tree_has_instances(&node.children, seen)
    })
}

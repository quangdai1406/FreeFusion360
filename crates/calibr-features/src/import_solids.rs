//! Turns real solids or closed meshes into a document of `import` bodies, or says why it cannot.

use std::collections::{BTreeMap, BTreeSet};

use cadr::brep::{BrepModel, SolidId};
use cadr::mesh::{HalfEdgeMesh, mesh_to_brep};
use calibr_model::{BodyId, CstDocument, encode_payload};
use calibr_step::{
    StepBody, StepBodyKind, StepExportConfig, StepLengthUnit, StepPlacement, StepProtocol,
    export_step,
};

use crate::error::FeatureError;
use crate::evaluator::{EvaluatorConfig, evaluate_document};
use crate::volume_check::{ExportMismatch, VolumeStatus, compare_volumes};

/// One solid to import: its name, the arena that holds it, and its id there.
pub struct ImportSolid<'a> {
    /// Body name; characters other than ASCII letters, digits and `_` become `_`.
    pub name: String,
    /// Arena that holds the solid.
    pub model: &'a BrepModel,
    /// Solid to import.
    pub solid: SolidId,
}

fn refused(message: String) -> FeatureError {
    FeatureError::InvalidParameter(message)
}

fn volume_of(model: &BrepModel, solid: SolidId, name: &str) -> Result<f64, FeatureError> {
    model
        .mass_properties(solid, 1.0)
        .map(|mass| mass.volume)
        .map_err(|err| refused(format!("`{name}`: volume cannot be computed: {err}")))
}

fn shell_count(mesh: &HalfEdgeMesh) -> usize {
    let mut seen = BTreeSet::new();
    let mut count = 0;
    for start in 0..mesh.face_count() {
        if !seen.insert(start) {
            continue;
        }
        count += 1;
        let mut queue = vec![start];
        while let Some(face) = queue.pop() {
            let first = mesh.faces()[face].half_edge;
            let edge = mesh.half_edges()[first];
            for index in [first, edge.next, edge.prev] {
                if let Some(twin) = mesh.half_edges()[index].twin {
                    let next = mesh.half_edges()[twin].face;
                    if seen.insert(next) {
                        queue.push(next);
                    }
                }
            }
        }
    }
    count
}

/// Builds the planar-faceted solid of one closed manifold mesh; open, non-manifold and multi-shell meshes are refused.
pub fn mesh_solid(
    name: &str,
    positions: &[[f64; 3]],
    triangles: &[[usize; 3]],
) -> Result<(BrepModel, SolidId), FeatureError> {
    let failed = |err: &dyn std::fmt::Display| refused(format!("mesh `{name}`: {err}"));
    if triangles.is_empty() {
        return Err(failed(&"no triangles"));
    }
    let (mesh, _) = HalfEdgeMesh::from_indexed_triangles(positions, triangles)
        .and_then(|mesh| mesh.weld_vertices(0.0))
        .map_err(|err| failed(&err))?;
    if !mesh.is_manifold() {
        return Err(failed(&"the mesh is non-manifold"));
    }
    if mesh.boundary_edge_count() > 0 {
        return Err(failed(&format!(
            "the mesh is open ({} boundary edges)",
            mesh.boundary_edge_count()
        )));
    }
    let shells = shell_count(&mesh);
    if shells != 1 {
        return Err(failed(&format!(
            "the mesh holds {shells} separate shells; an import takes one"
        )));
    }
    let (model, solid) = mesh_to_brep(&mesh, 0.0).map_err(|err| failed(&err))?;
    let (welded, faces) = mesh.to_indexed_triangles();
    let volume = volume_of(&model, solid, name)?;
    if let Some(row) = ExportMismatch::check(name, volume, &welded, &faces) {
        return Err(failed(&format!(
            "the built solid does not match the mesh ({})",
            row.line()
        )));
    }
    Ok((model, solid))
}

fn clean_name(name: &str, id: usize) -> String {
    let clean: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    if clean.is_empty() {
        format!("Imported_{id}")
    } else {
        clean
    }
}

/// Writes each solid as a STEP `import` body and checks that the document evaluates to the same bodies and volumes.
pub fn solids_document(solids: &[ImportSolid<'_>]) -> Result<CstDocument, FeatureError> {
    if solids.is_empty() {
        return Err(refused("the file holds no solid geometry".to_owned()));
    }
    let mut source = String::from("calibr 1\nunits mm\nlifecycle in_work\n");
    let mut expected = Vec::with_capacity(solids.len());
    for (index, item) in solids.iter().enumerate() {
        let id = index + 1;
        let name = clean_name(&item.name, id);
        let body = StepBody {
            name: name.clone(),
            kind: StepBodyKind::ClosedSolid(item.solid),
            color: None,
            face_colors: BTreeMap::new(),
            placement: StepPlacement::identity(),
        };
        let config = StepExportConfig {
            protocol: StepProtocol::Ap242,
            unit: StepLengthUnit::Millimetre,
            name: name.clone(),
            ..StepExportConfig::default()
        };
        let step = export_step(item.model, &[body], &config)?;
        source.push_str(&format!(
            "body {id} \"{name}\"\nstep_payload \"solid_{id}\" \"{}\"\nfeature {id} import \"{name}_Solid\" body={id} payload=\"solid_{id}\"\n",
            encode_payload(&step)
        ));
        expected.push((name, volume_of(item.model, item.solid, &item.name)?));
    }
    let document = CstDocument::parse(&source)?;
    let evaluation = evaluate_document(
        &document,
        None,
        &BTreeMap::new(),
        &EvaluatorConfig::default(),
    )?;
    if evaluation.bodies.len() != expected.len() {
        return Err(refused(format!(
            "the import evaluates to {} bodies, the file holds {}",
            evaluation.bodies.len(),
            expected.len()
        )));
    }
    for (index, (name, volume)) in expected.iter().enumerate() {
        let built = evaluation
            .bodies
            .get(&BodyId(index as u64 + 1))
            .map(|body| body.mass.volume);
        if compare_volumes(*volume, built) != VolumeStatus::Reliable {
            return Err(refused(format!(
                "`{name}`: the imported volume does not match the file"
            )));
        }
    }
    Ok(document)
}

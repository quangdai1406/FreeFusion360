//! STEP solids that import but fail to mesh are previewed and named in the toast.

use std::path::PathBuf;

use cadr::brep::TessellationLod;
use calibr::step::{StepBodyKind, StepImportConfig, import_step};
use calibr::view::tessellate_solid_or_preview;

use crate::error::AppError;
use crate::state::StudioState;

const BLOCK: &str =
    include_str!("../../../../calibr-step/tests/fixtures/hole_past_edge_block.step");
const BOX_AND_BLOCK: &str =
    include_str!("../../../../calibr-step/tests/fixtures/box_and_hole_past_edge_block.step");
const PUCK: &str =
    include_str!("../../../../calibr-step/tests/fixtures/seamless_rounded_puck.step");
const MESH_ERROR: &str = "constraint boundary edge intersects another constraint edge";

struct Scratch(PathBuf);

impl Scratch {
    fn file(tag: &str, name: &str, text: &str) -> Result<(Self, PathBuf), AppError> {
        let dir =
            std::env::temp_dir().join(format!("calibr-app-unmeshed-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(name);
        std::fs::write(&path, text)?;
        Ok((Self(dir), path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn opened(tag: &str, text: &str) -> Result<(StudioState, String), AppError> {
    let (_scratch, path) = Scratch::file(tag, "part.stp", text)?;
    let mut state = StudioState::blank();
    state.open_file(&path)?;
    let (flagged, toast) = state.toast.clone().unwrap_or_default();
    assert!(flagged, "toast must be flagged: {toast}");
    Ok((state, toast))
}

fn triangles(state: &StudioState) -> Vec<usize> {
    state
        .scene
        .bodies
        .values()
        .map(|b| b.mesh.welded_triangles.len())
        .collect()
}

fn names(text: &str) -> Result<Vec<String>, AppError> {
    let doc = import_step(text, &StepImportConfig::default())?;
    Ok(doc.bodies.iter().map(|b| b.name.clone()).collect())
}

#[test]
fn a_solid_that_fails_to_mesh_opens_as_a_named_preview() -> Result<(), AppError> {
    let (state, toast) = opened("one", BLOCK)?;
    assert_eq!(names(BLOCK)?.len(), 1);
    let name = state
        .bodies
        .first()
        .map(|b| b.label.clone())
        .unwrap_or_default();
    assert!(
        !name.is_empty() && toast.contains(&format!("body '{name}'")),
        "{toast}"
    );
    assert!(toast.contains(MESH_ERROR), "{toast}");
    assert!(toast.contains("rough preview"), "{toast}");
    assert_eq!(state.bodies.len(), 1);
    let tris = triangles(&state);
    assert!(tris.len() == 1 && tris[0] > 0, "{tris:?}");
    for body in state.scene.bodies.values() {
        let mesh = &body.mesh;
        assert!(
            mesh.welded_positions
                .iter()
                .flatten()
                .all(|v| v.is_finite())
        );
        let n = mesh.welded_positions.len();
        assert!(mesh.welded_triangles.iter().flatten().all(|&i| i < n));
        for p in &mesh.welded_positions {
            assert!((-0.5 - 1e-6..=20.5 + 1e-6).contains(&p[0]), "{p:?}");
            assert!((-1e-6..=10.0 + 1e-6).contains(&p[2]), "{p:?}");
        }
    }
    Ok(())
}

#[test]
fn only_the_solid_that_fails_is_named_and_the_good_one_is_exact() -> Result<(), AppError> {
    let (state, toast) = opened("two", BOX_AND_BLOCK)?;
    assert_eq!(names(BOX_AND_BLOCK)?.len(), 2);
    let labels: Vec<String> = state.bodies.iter().map(|b| b.label.clone()).collect();
    assert_eq!(labels.len(), 2, "{labels:?}");
    assert_eq!(toast.matches("could not be meshed").count(), 1, "{toast}");
    let named = labels
        .iter()
        .filter(|l| toast.contains(&format!("body '{l}'")))
        .count();
    assert_eq!(named, 1, "{labels:?} {toast}");
    let doc = import_step(BOX_AND_BLOCK, &StepImportConfig::default())?;
    let StepBodyKind::ClosedSolid(good) = doc.bodies[0].kind else {
        return Err(AppError::Cli("first body must be a solid".to_string()));
    };
    let exact = doc.model.tessellate_solid(good, TessellationLod::Fine)?;
    assert!(triangles(&state).contains(&exact.welded_triangles.len()));
    Ok(())
}

#[test]
fn regenerating_keeps_the_preview_and_its_warning() -> Result<(), AppError> {
    let (mut state, _) = opened("regen", BLOCK)?;
    let before = triangles(&state);
    state.evaluate_and_sync_scene()?;
    assert_eq!(triangles(&state), before);
    assert!(
        state
            .import_warnings()
            .iter()
            .any(|w| w.contains(MESH_ERROR))
    );
    state.last_eval_digest = None;
    state.evaluate_and_sync_scene()?;
    assert_eq!(triangles(&state), before);
    assert!(
        state
            .import_warnings()
            .iter()
            .any(|w| w.contains(MESH_ERROR))
    );
    Ok(())
}

#[test]
fn a_solid_that_meshes_is_bit_identical_and_has_no_warning() -> Result<(), AppError> {
    let doc = import_step(PUCK, &StepImportConfig::default())?;
    for body in &doc.bodies {
        let StepBodyKind::ClosedSolid(solid) = body.kind else {
            continue;
        };
        let exact = doc.model.tessellate_solid(solid, TessellationLod::Fine)?;
        let (mesh, warning) =
            tessellate_solid_or_preview(&doc.model, solid, TessellationLod::Fine, &body.name)?;
        assert!(warning.is_none());
        assert_eq!(mesh.welded_positions, exact.welded_positions);
        assert_eq!(mesh.welded_triangles, exact.welded_triangles);
        assert_eq!(mesh.triangle_faces, exact.triangle_faces);
    }
    Ok(())
}

#[test]
fn imports_never_skip_a_failed_mesh_without_a_warning() {
    let source: String = include_str!("../../document.rs")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let silent = source
        .matches("letOk(mesh)=model.tessellate_solid(")
        .count()
        + source
            .matches("letOk(mesh)=imported.model.tessellate_solid(")
            .count()
        + source.matches("letOk(mesh)=body_state").count()
        + source
            .matches("letOk(mesh)=report.model.tessellate_solid(")
            .count();
    assert_eq!(
        silent, 4,
        "only the DXF, SVG and IGES paths may skip a failed mesh"
    );
}

#[test]
fn only_a_body_made_by_an_import_alone_may_be_previewed() -> Result<(), AppError> {
    use calibr::features::step_file::{Opened, open_step};
    use calibr::model::{BodyId, CstDocument};

    use crate::state::evaluate::imported_only;

    let Opened::GeometryOnly { doc, .. } = open_step(BLOCK)? else {
        return Err(AppError::Cli(
            "block must open as geometry only".to_string(),
        ));
    };
    assert!(imported_only(&doc, BodyId(1)));
    assert!(!imported_only(&doc, BodyId(2)));
    let modeled = CstDocument::parse(
        "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"A\"\nfeature 1 cylinder \"Cyl\" body=1 {\n    plane = xy\n    center = [0 mm, 0 mm]\n    radius = 5 mm\n    height = 10 mm\n}\n",
    )?;
    assert!(!imported_only(&modeled, BodyId(1)));
    Ok(())
}

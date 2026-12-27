//! Mesh imports without a usable body must keep the current document.

use std::collections::BTreeMap;
use std::path::Path;

use cadr::brep::TessellatedMesh;
use calibr::model::BodyId;

use crate::document::ImportedFileResult;
use crate::error::AppError;
use crate::state::StudioState;

type Bodies = Vec<(BodyId, String, TessellatedMesh)>;

fn bodies(triangles: &[&[[usize; 3]]]) -> Bodies {
    triangles
        .iter()
        .zip(1_u64..)
        .map(|(tris, id)| {
            let mesh = TessellatedMesh {
                welded_positions: vec![[0.0, 0.0, 0.0], [9.0, 0.0, 0.0], [0.0, 9.0, 0.0]],
                welded_triangles: tris.to_vec(),
                face_normals: vec![[[0.0, 0.0, 1.0]; 3]; tris.len()],
                triangle_faces: Vec::new(),
                edges: Vec::new(),
                vertices: BTreeMap::new(),
            };
            (BodyId(id), format!("Body {id}"), mesh)
        })
        .collect()
}

const GOOD: &[[usize; 3]] = &[[0, 1, 2]];
const BAD: &[[usize; 3]] = &[[0, 0, 1]];
const EMPTY: &[[usize; 3]] = &[];

fn snapshot(state: &StudioState) -> impl PartialEq + std::fmt::Debug + use<> {
    (
        (
            state.history.doc.clone(),
            state.history.file_path.clone(),
            state.history.dirty,
            state.doc_title.clone(),
        ),
        (
            state.scene.bodies.keys().copied().collect::<Vec<_>>(),
            state.bodies.iter().map(|b| b.id).collect::<Vec<_>>(),
            state.mesh_bodies.keys().copied().collect::<Vec<_>>(),
        ),
        (
            state.recent_files.clone(),
            state.view_only_source.clone(),
            state.document_generation,
            state.import_in_progress,
        ),
    )
}

fn loaded() -> Result<StudioState, AppError> {
    let mut state = StudioState::default();
    let _ = state.evaluate_and_sync_scene()?;
    state.apply_imported_file_result(
        Path::new("kept.stl"),
        ImportedFileResult::Meshes(bodies(&[GOOD])),
    )?;
    state.view_only_source = Some("viewed.step".into());
    Ok(state)
}

fn toast_of(state: &StudioState) -> (bool, String) {
    state.toast.clone().unwrap_or_default()
}

#[test]
fn a_mesh_import_with_no_triangles_keeps_the_document() -> Result<(), AppError> {
    let mut state = loaded()?;
    let before = snapshot(&state);
    for list in [bodies(&[]), bodies(&[EMPTY, EMPTY])] {
        let result = state.apply_imported_file_result(
            Path::new("/tmp/hollow.iges"),
            ImportedFileResult::Meshes(list),
        );
        let message = result.err().map(|e| e.to_string()).unwrap_or_default();
        assert!(
            message.contains("hollow.iges: no bodies; nothing was opened"),
            "{message}"
        );
        assert_eq!(snapshot(&state), before);
    }
    Ok(())
}

#[test]
fn empty_stl_and_faceless_obj_files_are_refused() -> Result<(), AppError> {
    let dir = std::env::temp_dir().join(format!("calibr-app-mesh-open-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let mut state = loaded()?;
    let before = snapshot(&state);
    for (name, text) in [
        ("empty.stl", "solid x\nendsolid x\n"),
        ("points.obj", "v 0 0 0\nv 1 0 0\nv 0 1 0\n"),
    ] {
        let path = dir.join(name);
        std::fs::write(&path, text)?;
        let message = state
            .open_file(&path)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        assert!(message.contains("nothing was opened"), "{name}: {message}");
        assert!(message.contains(name), "{message}");
        assert_eq!(snapshot(&state), before);
    }
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn skipped_and_uneditable_bodies_are_reported() -> Result<(), AppError> {
    let cases: [(&str, Bodies, usize, usize, &str); 4] = [
        (
            "a.obj",
            bodies(&[GOOD, EMPTY, GOOD]),
            2,
            2,
            "Imported a.obj (2 mesh bodies). Warning: 1 of 3 bodies had no triangles and were skipped",
        ),
        (
            "b.obj",
            bodies(&[GOOD, BAD]),
            2,
            1,
            "Imported b.obj (2 mesh bodies). Warning: 1 of 2 bodies are shown but cannot be mesh-edited",
        ),
        (
            "c.obj",
            bodies(&[BAD, BAD]),
            2,
            0,
            "Imported c.obj (2 mesh bodies). Warning: 2 of 2 bodies are shown but cannot be mesh-edited",
        ),
        (
            "d.obj",
            bodies(&[GOOD, GOOD]),
            2,
            2,
            "Imported d.obj (2 mesh bodies)",
        ),
    ];
    for (name, list, shown, editable, text) in cases {
        let mut state = StudioState::blank();
        state.apply_imported_file_result(Path::new(name), ImportedFileResult::Meshes(list))?;
        assert_eq!(
            toast_of(&state),
            (text.contains("Warning"), text.to_owned())
        );
        assert_eq!(state.scene.bodies.len(), shown, "{name}");
        assert_eq!(state.mesh_bodies.len(), editable, "{name}");
    }
    Ok(())
}

#[test]
fn the_3dm_units_warning_is_joined_with_body_warnings() -> Result<(), AppError> {
    let mut state = StudioState::blank();
    state.apply_imported_file_result(
        Path::new("part.3dm"),
        ImportedFileResult::Meshes(bodies(&[BAD, EMPTY])),
    )?;
    let (warned, text) = toast_of(&state);
    assert!(warned);
    for part in [
        calibr::io::THREE_DM_UNITS_WARNING,
        "; 1 of 2 bodies had no triangles and were skipped",
        "; 1 of 1 bodies are shown but cannot be mesh-edited",
    ] {
        assert!(text.contains(part), "{text}");
    }
    Ok(())
}

//! SVG and view-only STEP imports that bring nothing must keep the current document.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cadr::brep::TessellatedMesh;
use calibr::model::BodyId;

use crate::document::{ImportedFileResult, import_file_from_disk};
use crate::error::AppError;
use crate::state::StudioState;

const SQUARE_SVG: &str =
    r#"<svg xmlns="http://www.w3.org/2000/svg"><rect x="0" y="0" width="20" height="10"/></svg>"#;
const BLANK_SVG: &str =
    r#"<svg xmlns="http://www.w3.org/2000/svg"><text x="1" y="1">a</text></svg>"#;
const HOLLOW_STEP: &str = "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('','',(''),(''),'','','');\nFILE_SCHEMA(('AP242'));\nENDSEC;\nDATA;\n#1=CARTESIAN_POINT('',(0.,0.,0.));\nENDSEC;\nEND-ISO-10303-21;\n";

fn file(tag: &str, name: &str, text: &str) -> Result<PathBuf, AppError> {
    let dir = std::env::temp_dir().join(format!(
        "calibr-app-empty-import-{tag}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(name);
    std::fs::write(&path, text)?;
    Ok(path)
}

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
        ),
        (
            state.recent_files.clone(),
            state.view_only_source.clone(),
            state.document_generation,
        ),
    )
}

fn discard(path: &Path) -> Result<(), AppError> {
    if let Some(dir) = path.parent() {
        std::fs::remove_dir_all(dir)?;
    }
    Ok(())
}

fn loaded(tag: &str) -> Result<StudioState, AppError> {
    let mut state = StudioState::blank();
    let path = file(tag, "kept.svg", SQUARE_SVG)?;
    state.open_file(&path)?;
    discard(&path)?;
    state.history.file_path = Some("kept.calibr".into());
    Ok(state)
}

fn assert_refused(state: &mut StudioState, path: &Path, res: ImportedFileResult, reason: &str) {
    let before = snapshot(state);
    let message = state
        .apply_imported_file_result(path, res)
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(message.contains(reason), "{message}");
    assert_eq!(snapshot(state), before);
}

fn view_only(
    tag: &str,
    bodies: Vec<(BodyId, String, TessellatedMesh)>,
) -> Result<ImportedFileResult, AppError> {
    let path = file(tag, "hollow.step", HOLLOW_STEP)?;
    let mut res = import_file_from_disk(&path)?;
    discard(&path)?;
    if let ImportedFileResult::Step { bodies: list, .. } = &mut res {
        *list = bodies;
    }
    Ok(res)
}

#[test]
fn an_svg_with_no_shapes_keeps_the_document() -> Result<(), AppError> {
    let mut state = loaded("svg")?;
    assert!(state.history.dirty);
    assert!(!state.scene.bodies.is_empty());
    let empty = ImportedFileResult::Svg {
        profiles: Vec::new(),
        bodies: Vec::new(),
    };
    assert_refused(
        &mut state,
        Path::new("/tmp/blank.svg"),
        empty,
        "blank.svg: no closed shapes; nothing was opened",
    );
    Ok(())
}

#[test]
fn a_view_only_step_with_no_solids_keeps_the_document() -> Result<(), AppError> {
    let mut state = loaded("step")?;
    assert_refused(
        &mut state,
        Path::new("/tmp/hollow.step"),
        view_only("hollow", Vec::new())?,
        "hollow.step: no solid bodies; nothing was opened (no Calibr history in this file",
    );
    Ok(())
}

#[test]
fn files_with_nothing_in_them_are_refused_from_disk() -> Result<(), AppError> {
    let mut state = loaded("disk")?;
    let before = snapshot(&state);
    for (name, text) in [("blank.svg", BLANK_SVG), ("hollow.step", HOLLOW_STEP)] {
        let path = file(name, name, text)?;
        let message = state
            .open_file(&path)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        discard(&path)?;
        assert!(message.contains(name), "{message}");
        assert!(message.contains("nothing was opened"), "{message}");
        assert_eq!(snapshot(&state), before);
    }
    Ok(())
}

#[test]
fn imports_that_bring_something_still_apply() -> Result<(), AppError> {
    let mut state = loaded("good")?;
    assert!(state.recent_files.iter().any(|f| f.ends_with("kept.svg")));
    let mesh = TessellatedMesh {
        welded_positions: vec![[0.0, 0.0, 0.0], [9.0, 0.0, 0.0], [0.0, 9.0, 0.0]],
        welded_triangles: vec![[0, 1, 2]],
        face_normals: vec![[[0.0, 0.0, 1.0]; 3]],
        triangle_faces: Vec::new(),
        edges: Vec::new(),
        vertices: BTreeMap::new(),
    };
    let res = view_only("seen", vec![(BodyId(1), "Seen".to_owned(), mesh)])?;
    state.apply_imported_file_result(Path::new("seen.step"), res)?;
    assert_eq!(state.doc_title, "seen_copy.step");
    assert_eq!(state.view_only_source, Some("seen.step".into()));
    assert_eq!(state.scene.bodies.len(), 1);
    Ok(())
}

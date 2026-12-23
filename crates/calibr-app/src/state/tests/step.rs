//! STEP as the native document: open, save and file-name handling.

use std::path::PathBuf;

use calibr::features::step_file::{Opened, open_step, save_step};
use calibr::model::CstDocument;

use crate::document::strip_document_suffix;
use crate::error::AppError;
use crate::state::{StudioState, WorkspaceMode};

const PLAIN_PUCK: &str =
    include_str!("../../../../calibr-step/tests/fixtures/seamless_rounded_puck.step");

fn scratch_dir(name: &str) -> Result<PathBuf, AppError> {
    let dir = std::env::temp_dir().join(format!("calibr-app-step-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

const TWO_SOLIDS: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"A\"\nbody 2 \"B\"\n\
feature 1 cylinder \"Cyl A\" body=1 {\n    plane = xy\n    center = [0 mm, 0 mm]\n    radius = 5 mm\n    height = 10 mm\n}\n\
feature 2 cylinder \"Cyl B\" body=2 {\n    plane = xy\n    center = [30 mm, 0 mm]\n    radius = 5 mm\n    height = 10 mm\n}\n";

/// Two closed solids written by Calibr's own exporter, with the Calibr history comment removed.
fn two_solid_step_text() -> Result<String, AppError> {
    let doc = CstDocument::parse(TWO_SOLIDS)?;
    let text = save_step(&doc, "pair")?.text;
    let plain: String = text
        .lines()
        .filter(|line| !line.starts_with("/* CALIBR1"))
        .map(|line| format!("{line}\n"))
        .collect();
    assert!(
        matches!(open_step(&plain)?, Opened::GeometryOnly { .. }),
        "fixture must open as geometry only"
    );
    assert_eq!(
        plain.matches("MANIFOLD_SOLID_BREP").count(),
        2,
        "fixture must hold two solids"
    );
    Ok(plain)
}

fn toast_text(state: &StudioState) -> String {
    state
        .toast
        .as_ref()
        .map(|(_, text)| text.clone())
        .unwrap_or_default()
}

#[test]
fn opening_step_gives_an_editable_body() -> Result<(), AppError> {
    let dir = scratch_dir("editable")?;
    let path = dir.join("puck.step");
    std::fs::write(&path, PLAIN_PUCK)?;

    let mut state = StudioState::default();
    state.open_file(&path)?;

    assert_eq!(state.history.doc.features().len(), 1);
    assert_eq!(state.scene.bodies.len(), 1);
    assert_eq!(state.history.file_path.as_deref(), Some(path.as_path()));
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn a_geometry_only_open_shows_the_reason() -> Result<(), AppError> {
    let dir = scratch_dir("reason")?;
    let path = dir.join("plain.step");
    std::fs::write(&path, PLAIN_PUCK)?;

    let mut state = StudioState::default();
    state.open_file(&path)?;

    assert!(
        toast_text(&state).contains("no Calibr history in this file"),
        "toast was: {}",
        toast_text(&state)
    );
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn save_writes_step_that_reopens_with_history() -> Result<(), AppError> {
    let dir = scratch_dir("roundtrip")?;
    let path = dir.join("bracket.step");

    let mut state = StudioState::default();
    state.open_sample("mounting-bracket")?;
    let features = state.history.doc.features().len();
    state.save_document(&path)?;

    let text = std::fs::read_to_string(&path)?;
    assert!(text.starts_with("ISO-10303-21;"), "not STEP text");

    let mut reopened = StudioState::default();
    reopened.open_file(&path)?;
    assert_eq!(reopened.history.doc.features().len(), features);
    assert!(!toast_text(&reopened).contains("not editable"));
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn save_writes_calibr_text_for_calibr_paths() -> Result<(), AppError> {
    let dir = scratch_dir("calibr")?;
    let path = dir.join("bracket.calibr");

    let mut state = StudioState::default();
    state.open_sample("mounting-bracket")?;
    let features = state.history.doc.features().len();
    state.save_document(&path)?;

    let text = std::fs::read_to_string(&path)?;
    assert!(text.starts_with("calibr 1"), "expected .calibr text");

    let mut reopened = StudioState::default();
    reopened.open_file(&path)?;
    assert_eq!(reopened.history.doc.features().len(), features);
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn saving_over_a_foreign_step_file_keeps_a_backup() -> Result<(), AppError> {
    let dir = scratch_dir("backup")?;
    let path = dir.join("other_cad.step");
    std::fs::write(&path, PLAIN_PUCK)?;

    let mut state = StudioState::default();
    state.open_sample("mounting-bracket")?;
    state.save_document(&path)?;

    let backup = dir.join("other_cad.step.bak");
    assert_eq!(std::fs::read_to_string(&backup)?, PLAIN_PUCK);
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn document_suffix_is_stripped_for_step_and_calibr() {
    assert_eq!(strip_document_suffix("bracket.step"), "bracket");
    assert_eq!(strip_document_suffix("bracket.stp"), "bracket");
    assert_eq!(strip_document_suffix("bracket.calibr"), "bracket");
    assert_eq!(strip_document_suffix("bracket.txt"), "bracket.txt");
}

#[test]
fn view_only_step_is_never_overwritten_by_save_or_save_as() -> Result<(), AppError> {
    let dir = scratch_dir("view_only")?;
    let source = dir.join("pair.step");
    std::fs::write(&source, two_solid_step_text()?)?;
    let original = std::fs::read(&source)?;

    let mut state = StudioState::default();
    state.open_file(&source)?;
    assert!(toast_text(&state).contains("not editable"));
    assert!(
        toast_text(&state).contains("STEP payload holds"),
        "toast was: {}",
        toast_text(&state)
    );
    assert_eq!(state.doc_title, "pair_copy.step");

    let direct = state.save_document(&source);
    assert!(direct.is_err(), "save over the source must be refused");
    assert!(toast_text(&state).contains("different file name"));

    std::fs::create_dir_all(dir.join("sub"))?;
    let spelled = dir.join("sub").join("..").join("pair.step");
    assert!(state.save_document(&spelled).is_err());

    #[cfg(unix)]
    {
        let link = dir.join("link.step");
        std::os::unix::fs::symlink(&source, &link)?;
        assert!(state.save_document(&link).is_err());
    }

    assert_eq!(std::fs::read(&source)?, original, "source bytes changed");
    assert!(!dir.join("pair.step.bak").exists(), "a backup was written");
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn new_blank_part_saves_as_step_and_reopens() -> Result<(), AppError> {
    let dir = scratch_dir("blank")?;
    let mut state = StudioState::with_start_hub();
    state.create_new_document_for_mode(WorkspaceMode::Part);
    assert_eq!(state.doc_title, "untitled_part.step");
    let path = dir.join(&state.doc_title);
    state.save_document(&path)?;

    let mut reopened = StudioState::default();
    reopened.open_file(&path)?;
    assert!(!toast_text(&reopened).contains("not editable"));
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

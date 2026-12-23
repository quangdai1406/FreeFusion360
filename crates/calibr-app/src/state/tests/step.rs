//! STEP as the native document: open, save and file-name handling.

use std::path::PathBuf;

use crate::document::strip_document_suffix;
use crate::error::AppError;
use crate::state::StudioState;

const PLAIN_PUCK: &str =
    include_str!("../../../../calibr-step/tests/fixtures/seamless_rounded_puck.step");

fn scratch_dir(name: &str) -> Result<PathBuf, AppError> {
    let dir = std::env::temp_dir().join(format!("calibr-app-step-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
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

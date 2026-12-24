//! STEP as the native document: open, save and file-name handling.

use std::path::PathBuf;

use calibr::features::step_file::{Opened, open_step, save_step};
use calibr::model::CstDocument;
use calibr_axp::StudioAction;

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
pub(super) fn two_solid_step_text() -> Result<String, AppError> {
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
    assert!(toast_text(&state).contains("geometry only"));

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

#[test]
fn every_export_route_refuses_the_view_only_source() -> Result<(), AppError> {
    let dir = scratch_dir("export_guard")?;
    let source = dir.join("pair.step");
    std::fs::write(&source, two_solid_step_text()?)?;
    let original = std::fs::read(&source)?;

    let mut state = StudioState::default();
    state.open_file(&source)?;
    assert!(
        state.export_to_disk(&source).is_err(),
        "export_to_disk overwrote the source"
    );
    let action = StudioAction::ExportExecute {
        format: "STEP AP242".to_owned(),
        path: source.display().to_string(),
        allow_volume_mismatch: false,
    };
    assert!(
        state.dispatch_human_action(&action).is_err(),
        "ExportExecute overwrote the source"
    );
    assert_eq!(std::fs::read(&source)?, original, "source bytes changed");
    assert!(!dir.join("pair.step.bak").exists(), "a backup was written");

    #[cfg(unix)]
    {
        let hard = dir.join("hard.step");
        std::fs::hard_link(&source, &hard)?;
        assert!(
            state.export_to_disk(&hard).is_err(),
            "a hard link to the source was overwritten"
        );
        assert_eq!(
            std::fs::read(&source)?,
            original,
            "source bytes changed through a hard link"
        );
    }
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn doc_save_writes_step_and_refuses_the_view_only_source() -> Result<(), AppError> {
    let dir = scratch_dir("doc_save")?;
    let source = dir.join("pair.step");
    std::fs::write(&source, two_solid_step_text()?)?;
    let original = std::fs::read(&source)?;

    let mut state = StudioState::default();
    state.open_sample("mounting-bracket")?;
    let target = dir.join("saved.step");
    state.dispatch_human_action(&StudioAction::DocSave {
        path: target.display().to_string(),
    })?;
    assert!(std::fs::read_to_string(&target)?.starts_with("ISO-10303-21;"));

    let mut viewed = StudioState::default();
    viewed.open_file(&source)?;
    let refused = viewed.dispatch_human_action(&StudioAction::DocSave {
        path: source.display().to_string(),
    });
    assert!(refused.is_err(), "doc_save overwrote the view-only source");
    assert_eq!(std::fs::read(&source)?, original);
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn step_export_keeps_a_copy_of_the_file_it_replaces() -> Result<(), AppError> {
    let dir = scratch_dir("export_copy")?;
    let path = dir.join("part.step");

    let mut state = StudioState::default();
    state.open_sample("mounting-bracket")?;
    state.save_document(&path)?;
    let before = std::fs::read(&path)?;

    state.export_to_disk(&path)?;
    assert_ne!(
        std::fs::read(&path)?,
        before,
        "export should replace the file"
    );
    assert_eq!(
        std::fs::read(dir.join("part.step.bak"))?,
        before,
        "copy was not kept"
    );
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

const ASCII_STL: &str = "solid tri\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 10 0 0\nvertex 0 10 0\nendloop\nendfacet\nendsolid tri\n";

#[test]
fn view_only_state_refuses_every_document_save() -> Result<(), AppError> {
    let dir = scratch_dir("refuse_all")?;
    let source = dir.join("pair.step");
    std::fs::write(&source, two_solid_step_text()?)?;
    let original = std::fs::read(&source)?;

    let mut state = StudioState::default();
    state.open_file(&source)?;
    assert!(
        state.history.doc.features().is_empty(),
        "view-only must not keep the previous document"
    );
    for target in [dir.join("new.calibr"), dir.join("new.step")] {
        assert!(
            state.save_document(&target).is_err(),
            "save of {} was not refused",
            target.display()
        );
        assert!(
            !target.exists(),
            "a file was written for {}",
            target.display()
        );
    }
    assert!(toast_text(&state).contains("geometry only"));
    assert_eq!(std::fs::read(&source)?, original);
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn view_only_open_does_not_keep_the_previous_document() -> Result<(), AppError> {
    let dir = scratch_dir("previous_doc")?;
    let source = dir.join("pair.step");
    std::fs::write(&source, two_solid_step_text()?)?;

    let mut state = StudioState::default();
    state.open_sample("mounting-bracket")?;
    assert!(!state.history.doc.features().is_empty());
    state.open_file(&source)?;
    assert!(state.history.doc.features().is_empty());
    assert!(state.history.file_path.is_none());
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn opening_a_mesh_after_a_step_drops_the_step_as_document() -> Result<(), AppError> {
    let dir = scratch_dir("mesh_after_step")?;
    let step = dir.join("puck.step");
    std::fs::write(&step, PLAIN_PUCK)?;
    let stl = dir.join("tri.stl");
    std::fs::write(&stl, ASCII_STL)?;

    let mut state = StudioState::default();
    state.open_file(&step)?;
    assert!(state.history.file_path.is_some());
    state.open_file(&stl)?;
    assert!(
        state.history.file_path.is_none(),
        "the STEP stayed the document"
    );
    assert!(state.history.doc.features().is_empty());
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn save_over_a_calibr_that_is_not_the_document_keeps_a_copy() -> Result<(), AppError> {
    let dir = scratch_dir("calibr_copy")?;
    let other = dir.join("other.calibr");
    std::fs::write(&other, b"old")?;

    let mut state = StudioState::default();
    state.open_sample("mounting-bracket")?;
    state.save_document(&other)?;
    assert_eq!(std::fs::read(dir.join("other.calibr.bak"))?, b"old");
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn stl_export_over_a_step_keeps_a_copy() -> Result<(), AppError> {
    let dir = scratch_dir("stl_copy")?;
    let target = dir.join("a.step");
    std::fs::write(&target, PLAIN_PUCK)?;

    let mut state = StudioState::default();
    state.open_sample("mounting-bracket")?;
    state.dispatch_human_action(&StudioAction::ExportExecute {
        format: "STL".to_owned(),
        path: target.display().to_string(),
        allow_volume_mismatch: false,
    })?;
    assert_eq!(
        std::fs::read(dir.join("a.step.bak"))?,
        PLAIN_PUCK.as_bytes()
    );
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn document_save_refuses_suffixes_other_than_step_and_calibr() -> Result<(), AppError> {
    let dir = scratch_dir("suffix")?;
    let mut state = StudioState::default();
    state.open_sample("mounting-bracket")?;
    for name in ["tri.stl", "notes.txt"] {
        let target = dir.join(name);
        assert!(state.save_document(&target).is_err(), "{name} was accepted");
        assert!(!target.exists(), "{name} was written");
    }
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn output_through_a_symlink_keeps_a_copy_of_the_real_file() -> Result<(), AppError> {
    let dir = scratch_dir("symlink_copy")?;
    let real = dir.join("real.step");
    std::fs::write(&real, PLAIN_PUCK)?;
    let link = dir.join("link.txt");
    std::os::unix::fs::symlink(&real, &link)?;

    crate::document::write_output_file(&link, b"new bytes", None)?;
    assert_eq!(std::fs::read(&real)?, b"new bytes");
    assert_eq!(
        std::fs::read(dir.join("real.step.bak"))?,
        PLAIN_PUCK.as_bytes()
    );
    assert!(std::fs::symlink_metadata(&link)?.file_type().is_symlink());
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn save_without_an_extension_appends_step() -> Result<(), AppError> {
    let dir = scratch_dir("no_extension")?;
    let mut state = StudioState::default();
    state.open_sample("mounting-bracket")?;
    state.save_document(&dir.join("part"))?;
    assert!(dir.join("part.step").is_file(), "part.step was not written");
    assert!(
        !dir.join("part").exists(),
        "a file without extension was written"
    );
    assert_eq!(state.doc_title, "part.step");
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn export_through_a_step_named_link_keeps_a_copy_of_the_target() -> Result<(), AppError> {
    let dir = scratch_dir("step_link_export")?;
    let blob = dir.join("blob");
    std::fs::write(&blob, PLAIN_PUCK)?;
    let link = dir.join("part.step");
    std::os::unix::fs::symlink(&blob, &link)?;

    crate::document::write_output_file(&link, b"new bytes", None)?;
    assert_eq!(std::fs::read(&blob)?, b"new bytes");
    assert_eq!(std::fs::read(dir.join("blob.bak"))?, PLAIN_PUCK.as_bytes());
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn save_through_a_step_named_link_writes_the_target_with_a_copy() -> Result<(), AppError> {
    let dir = scratch_dir("step_link_save")?;
    let blob = dir.join("blob");
    std::fs::write(&blob, PLAIN_PUCK)?;
    let link = dir.join("part.step");
    std::os::unix::fs::symlink(&blob, &link)?;

    let mut state = StudioState::default();
    state.open_sample("mounting-bracket")?;
    state.save_document(&link)?;
    assert!(std::fs::read_to_string(&blob)?.starts_with("ISO-10303-21;"));
    assert_eq!(std::fs::read(dir.join("blob.bak"))?, PLAIN_PUCK.as_bytes());
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn save_through_a_txt_link_to_a_step_writes_the_step_with_a_copy() -> Result<(), AppError> {
    let dir = scratch_dir("txt_link_save")?;
    let real = dir.join("real.step");
    std::fs::write(&real, PLAIN_PUCK)?;
    let link = dir.join("link.txt");
    std::os::unix::fs::symlink(&real, &link)?;

    let mut state = StudioState::default();
    state.open_sample("mounting-bracket")?;
    state.save_document(&link)?;
    assert!(std::fs::read_to_string(&real)?.starts_with("ISO-10303-21;"));
    assert_eq!(
        std::fs::read(dir.join("real.step.bak"))?,
        PLAIN_PUCK.as_bytes()
    );
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
fn an_empty_part_saves_after_a_model_was_open() -> Result<(), AppError> {
    let dir = scratch_dir("empty_after_model")?;
    let mut state = StudioState::default();
    state.open_sample("mounting-bracket")?;
    state.create_new_document_for_mode(WorkspaceMode::Part);
    let target = dir.join("empty.step");
    state.save_document(&target)?;
    assert!(target.is_file());
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

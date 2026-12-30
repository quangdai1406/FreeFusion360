//! Tests for the safety gates in front of every app post.

use super::{CamOpKind, gated_post};
use crate::error::AppError;
use crate::state::StudioState;
use calibr::cam::{PostDialect, ToolMove, TriangleSurface, post_process_gcode};
use calibr_axp::StudioAction;

const PLATE: &str = "calibr 1\nunits mm\nlifecycle in_work\n\nbody 1 \"Plate\"\n\n\
    feature 1 box \"Base\" body=1 {\n    width = 40 mm\n    depth = 30 mm\n    height = 10 mm\n}\n";

fn plate_with(kinds: &[CamOpKind]) -> Result<StudioState, AppError> {
    let mut state = StudioState::default();
    state.dispatch_action(&StudioAction::DocApplyCst {
        cst_source: PLATE.to_owned(),
    })?;
    state.dispatch_action(&StudioAction::WorkspaceSet {
        workspace: "cam".to_owned(),
    })?;
    state.cam.operations.clear();
    for kind in kinds {
        state.add_cam_operation(*kind);
    }
    Ok(state)
}

fn clean_plate() -> Result<StudioState, AppError> {
    let mut state = plate_with(&[CamOpKind::Face, CamOpKind::Contour2d])?;
    state.generate_cam_workbench_program()?;
    state.simulate_cam_stock()?;
    Ok(state)
}

fn gouge(state: &mut StudioState) {
    for op in state.cam.program.iter_mut().flat_map(|p| &mut p.operations) {
        for step in &mut op.moves {
            if let ToolMove::Linear { target, .. } = step {
                target[0] = 20.0;
                target[1] = 15.0;
                target[2] = 2.0;
            }
        }
    }
}

fn surface(state: &StudioState) -> Result<TriangleSurface, AppError> {
    state.cam_target_surface()
}

fn assert_no_gcode(state: &StudioState) {
    assert!(state.cam.gcode_text.is_empty(), "G-code left behind");
    assert!(state.cam.gcode_summary.is_none());
    assert!(state.cam.gcode_lint.is_none());
}

#[test]
fn app_post_of_a_clean_program_passes() -> Result<(), AppError> {
    let mut state = clean_plate()?;
    for dialect in [
        PostDialect::Fanuc,
        PostDialect::Haas,
        PostDialect::Siemens,
        PostDialect::Grbl,
        PostDialect::LinuxCnc,
    ] {
        state.post_process_cam_dialect(dialect)?;
        assert!(!state.cam.gcode_text.is_empty(), "{:?}", state.cam.error);
        let plain = state
            .cam
            .program
            .as_ref()
            .and_then(|program| post_process_gcode(program, dialect).ok());
        assert_eq!(Some(&state.cam.gcode_text), plain.as_ref());
        assert!(
            !state.cam.gcode_text.contains("NOT CHECKED"),
            "{}",
            state.cam.status.clone().unwrap_or_default()
        );
    }
    Ok(())
}

#[test]
fn app_post_of_a_known_gouge_is_refused() -> Result<(), AppError> {
    let mut state = clean_plate()?;
    state.post_process_cam_dialect(state.cam.dialect)?;
    assert!(!state.cam.gcode_text.is_empty());
    gouge(&mut state);
    state.post_process_cam_dialect(state.cam.dialect)?;
    assert_no_gcode(&state);
    let reason = state.cam.post_block_reason().unwrap_or_default();
    assert!(reason.contains("gouge of"), "{reason}");
    Ok(())
}

#[test]
fn app_post_warns_when_material_is_left() -> Result<(), AppError> {
    let mut state = plate_with(&[CamOpKind::Contour2d])?;
    state.generate_cam_workbench_program()?;
    state.simulate_cam_stock()?;
    state.post_process_cam_dialect(PostDialect::Siemens)?;
    assert!(
        state
            .cam
            .gcode_text
            .lines()
            .take(3)
            .any(|line| line.starts_with("; WARNING: MATERIAL LEFT UNCUT")),
        "{}",
        state.cam.gcode_text
    );
    let status = state.cam.status.clone().unwrap_or_default();
    assert!(status.contains("MATERIAL LEFT UNCUT"), "{status}");
    assert!(state.toast.as_ref().is_some_and(|(warn, _)| *warn));
    Ok(())
}

#[test]
fn a_dialect_change_after_a_refusal_keeps_the_reason() -> Result<(), AppError> {
    let mut state = plate_with(&[CamOpKind::Contour2d])?;
    state.generate_cam_workbench_program()?;
    state.cam.gate_refusal = Some("Safety gates failed, no G-code: test".to_owned());
    state.post_process_cam_dialect(PostDialect::Haas)?;
    assert_no_gcode(&state);
    let reason = state.cam.post_block_reason().unwrap_or_default();
    assert!(reason.contains("Safety gates failed"), "{reason}");
    Ok(())
}

#[test]
fn app_post_marks_a_gate_that_did_not_run() -> Result<(), AppError> {
    let mut state = clean_plate()?;
    let target = surface(&state)?;
    let program = state
        .cam
        .program
        .as_mut()
        .ok_or_else(|| AppError::Cli("no program".into()))?;
    let tilted = program
        .operations
        .iter_mut()
        .flat_map(|op| &mut op.moves)
        .find_map(|step| match step {
            ToolMove::Rapid { axis, .. } => Some(axis),
            _ => None,
        });
    if let Some(axis) = tilted {
        *axis = [0.0, 0.1, 0.995];
    }
    let posted = gated_post(program, &target, state.cam.dialect).map_err(AppError::Render)?;
    assert!(!posted.notes.is_empty());
    assert!(posted.gcode.contains("NOT CHECKED: "), "{}", posted.gcode);
    Ok(())
}

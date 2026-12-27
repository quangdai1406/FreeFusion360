//! App generation refuses a rapid that enters stock.

use super::{CamEdit, CamOpKind};
use crate::error::AppError;
use crate::state::StudioState;
use calibr_axp::StudioAction;

const POCKET: &str = "feature 2 cut \"c\" body=1 deps=1 {\n    plane = \"xy@5 mm\"\n    origin_uv = [10 mm, 5 mm]\n    width = 20 mm\n    height = 20 mm\n    distance = 5 mm\n}\n";
const HOLE: &str = "feature 2 hole \"h\" body=1 deps=1 {\n    entry_point = [20 mm, 15 mm, 10 mm]\n    direction = -z\n    diameter = 8 mm\n    depth = 6 mm\n}\n";

fn cam_state(feature: &str, kinds: &[CamOpKind], stock_top: f64) -> Result<StudioState, AppError> {
    let mut state = StudioState::default();
    state.dispatch_action(&StudioAction::DocApplyCst {
        cst_source: format!(
            "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"P\"\nfeature 1 box \"b\" body=1 {{\n    width = 40 mm\n    depth = 30 mm\n    height = 10 mm\n}}\n{feature}"
        ),
    })?;
    state.dispatch_action(&StudioAction::WorkspaceSet {
        workspace: "cam".to_owned(),
    })?;
    state.cam.operations.clear();
    for &kind in kinds {
        state.add_cam_operation(kind);
    }
    state
        .apply_cam_edit(CamEdit::StockMax(2, stock_top))
        .map_err(|message| AppError::Cli(message.to_owned()))?;
    Ok(state)
}

fn assert_accepted(state: &mut StudioState) -> Result<(), AppError> {
    state.generate_cam_workbench_program()?;
    assert!(!state.cam.gcode_text.is_empty());
    Ok(())
}

fn assert_refused(state: &mut StudioState, op: &str) -> Result<(), AppError> {
    let Err(err) = state.generate_cam_workbench_program() else {
        return Err(AppError::Cli("should have refused".to_owned()));
    };
    let reason = format!("rapid into stock in '{op}");
    assert!(err.to_string().contains(&reason), "{err}");
    assert!(err.to_string().contains("lower the stock top"), "{err}");
    assert!(state.cam.program.is_none());
    assert!(state.cam.gcode_text.is_empty());
    state.post_process_cam_dialect(state.cam.dialect)?;
    assert!(state.cam.gcode_text.is_empty());
    assert!(state.simulate_cam_stock().is_err());
    assert!(state.cam.gcode_text.is_empty());
    Ok(())
}

#[test]
fn pocket_accepts_touching_stock_and_refuses_above_it() -> Result<(), AppError> {
    let kinds = [CamOpKind::AdaptivePocket];
    assert_accepted(&mut cam_state(POCKET, &kinds, 11.0)?)?;
    assert_refused(&mut cam_state(POCKET, &kinds, 11.01)?, "Adaptive Pocket")
}

#[test]
fn drill_accepts_stock_at_the_r_plane_and_refuses_above_it() -> Result<(), AppError> {
    let kinds = [CamOpKind::Drill];
    assert_accepted(&mut cam_state(HOLE, &kinds, 12.0)?)?;
    assert_refused(&mut cam_state(HOLE, &kinds, 12.01)?, "Drill")
}

#[test]
fn facing_counts_only_when_it_is_listed_first() -> Result<(), AppError> {
    for (feature, kind, name) in [
        (POCKET, CamOpKind::AdaptivePocket, "Adaptive Pocket"),
        (HOLE, CamOpKind::Drill, "Drill"),
    ] {
        assert_accepted(&mut cam_state(feature, &[CamOpKind::Face, kind], 13.0)?)?;
        assert_refused(
            &mut cam_state(feature, &[kind, CamOpKind::Face], 13.0)?,
            name,
        )?;
    }
    Ok(())
}

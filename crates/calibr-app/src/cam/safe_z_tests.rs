//! A typed Safe Z is kept, and generation refuses one that is too low.

use super::{CamEdit, CamOpKind, CamWorkbenchState};
use crate::components::icons::CadIcon;
use crate::components::tool_strip::execute_toolbar_action;
use crate::error::AppError;
use crate::state::StudioState;
use calibr_axp::StudioAction;

const POCKET: &str = "feature 2 cut \"c\" body=1 deps=1 {\n    plane = \"xy@5 mm\"\n    origin_uv = [10 mm, 5 mm]\n    width = 20 mm\n    height = 20 mm\n    distance = 5 mm\n}\n";
const HOLE: &str = "feature 2 hole \"h\" body=1 deps=1 {\n    entry_point = [20 mm, 15 mm, 10 mm]\n    direction = -z\n    diameter = 8 mm\n    depth = 6 mm\n}\n";
const TOP: f64 = 10.0;

fn apply_part(state: &mut StudioState, height: f64, extra: &str) -> Result<(), AppError> {
    state.dispatch_action(&StudioAction::DocApplyCst {
        cst_source: format!(
            "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"P\"\nfeature 1 box \"b\" body=1 {{\n    width = 40 mm\n    depth = 30 mm\n    height = {height} mm\n}}\n{extra}"
        ),
    })?;
    Ok(())
}

fn cam_state(extra: &str, kind: CamOpKind) -> Result<StudioState, AppError> {
    let mut state = StudioState::default();
    apply_part(&mut state, TOP, extra)?;
    state.dispatch_action(&StudioAction::WorkspaceSet {
        workspace: "cam".to_owned(),
    })?;
    state.cam.operations.clear();
    state.add_cam_operation(kind);
    Ok(state)
}

fn edit(state: &mut StudioState, edit: CamEdit) -> Result<(), AppError> {
    state
        .apply_cam_edit(edit)
        .map_err(|message| AppError::Cli(message.to_owned()))
}

fn assert_generates_at(state: &mut StudioState, safe_z: f64) -> Result<(), AppError> {
    state.generate_cam_workbench_program()?;
    assert_eq!(state.cam.safe_z_mm, safe_z);
    let operations = state
        .cam
        .program
        .as_ref()
        .map(|program| program.operations.as_slice())
        .unwrap_or_default();
    assert!(!operations.is_empty());
    for op in operations {
        assert_eq!(op.safe_z_mm, safe_z, "{}", op.name);
    }
    assert!(!state.cam.gcode_text.is_empty());
    Ok(())
}

fn assert_gates_refuse_at(
    state: &mut StudioState,
    safe_z: f64,
    gate: &str,
) -> Result<(), AppError> {
    let Err(err) = state.generate_cam_workbench_program() else {
        return Err(AppError::Cli("the gates should have refused".to_owned()));
    };
    assert!(err.to_string().contains(gate), "{err}");
    assert_eq!(state.cam.safe_z_mm, safe_z);
    let operations = state
        .cam
        .program
        .as_ref()
        .map(|program| program.operations.as_slice())
        .unwrap_or_default();
    assert!(!operations.is_empty());
    assert!(operations.iter().all(|op| op.safe_z_mm == safe_z));
    assert!(state.cam.gcode_text.is_empty());
    Ok(())
}

fn assert_refusal(
    state: &mut StudioState,
    result: Result<(), AppError>,
    typed: f64,
    floor: f64,
) -> Result<(), AppError> {
    let Err(err) = result else {
        return Err(AppError::Cli("should have refused".to_owned()));
    };
    let reason = format!("Safe Z {typed} mm is too low; it must be at least {floor} mm");
    assert!(err.to_string().contains(&reason), "{err}");
    assert!(
        state
            .cam
            .error
            .as_deref()
            .is_some_and(|e| e.contains(&reason))
    );
    assert!(
        state
            .toast
            .as_ref()
            .is_some_and(|(warn, text)| *warn && text.contains(&reason))
    );
    assert!(state.cam.program.is_none());
    assert!(state.cam.gcode_text.is_empty());
    assert!(state.cam.gcode_summary.is_none());
    assert!(state.cam.gcode_lint.is_none());
    assert_eq!(state.cam.safe_z_mm, typed);
    Ok(())
}

fn refuses(state: &mut StudioState, typed: f64, floor: f64) -> Result<(), AppError> {
    let result = state.generate_cam_workbench_program();
    assert_refusal(state, result, typed, floor)
}

#[test]
fn typed_safe_z_reaches_the_field_and_every_operation() -> Result<(), AppError> {
    let mut state = cam_state("", CamOpKind::Contour2d)?;
    state.add_cam_operation(CamOpKind::Face);
    state.add_cam_operation(CamOpKind::ParallelFinish);
    edit(&mut state, CamEdit::SafeZ(TOP + 25.0))?;
    assert_generates_at(&mut state, TOP + 25.0)
}

#[test]
fn typed_safe_z_survives_reopening_sync_fit_and_model_change() -> Result<(), AppError> {
    let mut state = cam_state("", CamOpKind::Contour2d)?;
    edit(&mut state, CamEdit::SafeZ(35.0))?;
    state.open_cam_setup();
    assert_eq!(state.cam.safe_z_mm, 35.0);
    state.sync_cam_from_eval(false);
    state.open_cam_setup();
    assert_eq!(state.cam.safe_z_mm, 35.0);
    edit(&mut state, CamEdit::FitStock)?;
    assert_eq!(state.cam.safe_z_mm, 35.0);
    apply_part(&mut state, 14.0, "")?;
    state.open_cam_setup();
    assert_generates_at(&mut state, 35.0)
}

#[test]
fn a_part_grown_past_safe_z_is_refused_by_every_caller() -> Result<(), AppError> {
    let mut state = cam_state("", CamOpKind::Contour2d)?;
    edit(&mut state, CamEdit::SafeZ(15.0))?;
    state.simulate_cam_stock()?;
    state.post_process_cam_dialect(state.cam.dialect)?;
    assert!(!state.cam.gcode_text.is_empty());
    apply_part(&mut state, 20.0, "")?;
    refuses(&mut state, 15.0, 23.0)?;
    let result = state
        .dispatch_action(&StudioAction::CamSimulateStock)
        .map(|_| ());
    assert_refusal(&mut state, result, 15.0, 23.0)?;
    for label in ["Generate", "Simulate"] {
        state.toast = None;
        let result = execute_toolbar_action(&mut state, label, CadIcon::PatternLinear);
        assert_refusal(&mut state, result, 15.0, 23.0)?;
    }
    Ok(())
}

#[test]
fn manual_stock_above_safe_z_is_refused_for_every_operation() -> Result<(), AppError> {
    let cases = [
        ("", CamOpKind::Contour2d),
        (POCKET, CamOpKind::AdaptivePocket),
        (HOLE, CamOpKind::Drill),
        ("", CamOpKind::ParallelFinish),
        ("", CamOpKind::Face),
    ];
    for (extra, kind) in cases {
        let mut state = cam_state(extra, kind)?;
        edit(&mut state, CamEdit::SafeZ(20.0))?;
        assert_generates_at(&mut state, 20.0)?;
        edit(&mut state, CamEdit::StockMax(2, 25.0))?;
        refuses(&mut state, 20.0, 27.0)?;
    }
    Ok(())
}

#[test]
fn the_floor_generates_and_just_below_refuses_until_retyped() -> Result<(), AppError> {
    let mut auto = cam_state("", CamOpKind::Contour2d)?;
    edit(&mut auto, CamEdit::SafeZ(12.99))?;
    refuses(&mut auto, 12.99, 13.0)?;
    edit(&mut auto, CamEdit::SafeZ(13.0))?;
    assert_generates_at(&mut auto, 13.0)?;

    let mut low_stock = cam_state("", CamOpKind::Contour2d)?;
    edit(&mut low_stock, CamEdit::StockMax(2, 8.0))?;
    edit(&mut low_stock, CamEdit::SafeZ(11.99))?;
    refuses(&mut low_stock, 11.99, 12.0)?;
    edit(&mut low_stock, CamEdit::SafeZ(12.0))?;
    assert_gates_refuse_at(&mut low_stock, 12.0, "gouge")
}

#[test]
fn a_non_finite_safe_z_is_rejected() -> Result<(), AppError> {
    let mut state = cam_state("", CamOpKind::Contour2d)?;
    for value in [f64::NAN, f64::INFINITY] {
        assert!(state.apply_cam_edit(CamEdit::SafeZ(value)).is_err());
    }
    assert!(!state.cam.safe_z_manual);
    assert_eq!(state.cam.safe_z_mm, TOP + 10.0);
    Ok(())
}

#[test]
fn untyped_safe_z_follows_the_part_and_clears_the_stock() -> Result<(), AppError> {
    let mut state = cam_state("", CamOpKind::Contour2d)?;
    assert_eq!(state.cam.safe_z_mm, 20.0);
    apply_part(&mut state, 14.0, "")?;
    state.open_cam_setup();
    assert_generates_at(&mut state, 24.0)?;
    edit(&mut state, CamEdit::StockMax(2, 16.0))?;
    assert_generates_at(&mut state, 24.0)?;
    edit(&mut state, CamEdit::StockMax(2, 40.0))?;
    assert_eq!(state.cam.safe_z_mm, 42.0);
    assert_gates_refuse_at(&mut state, 42.0, "flute length")?;
    apply_part(&mut state, 50.0, "")?;
    assert_gates_refuse_at(&mut state, 60.0, "gouge")
}

#[test]
fn saved_state_keeps_whether_safe_z_was_typed() -> Result<(), serde_json::Error> {
    let mut old = serde_json::to_value(CamWorkbenchState::default())?;
    if let Some(map) = old.as_object_mut() {
        assert!(map.remove("safe_z_manual").is_some());
    }
    let loaded: CamWorkbenchState = serde_json::from_value(old)?;
    assert!(!loaded.safe_z_manual);
    let typed = CamWorkbenchState {
        safe_z_manual: true,
        ..CamWorkbenchState::default()
    };
    let loaded: CamWorkbenchState = serde_json::from_str(&serde_json::to_string(&typed)?)?;
    assert!(loaded.safe_z_manual);
    Ok(())
}

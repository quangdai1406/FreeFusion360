//! The panel refuses outline operations on curved or protruding parts.

use super::CamOpKind;
use crate::components::icons::CadIcon;
use crate::components::tool_strip::execute_toolbar_action;
use crate::error::AppError;
use crate::state::{StudioState, WorkspaceMode};
use calibr::cam::{CURVED_REFUSAL, ContourSide, OperationKind};
use calibr_axp::StudioAction;

const HEAD: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"P\"\n";
const PLATE: &str =
    "feature 1 box \"b\" body=1 {\n    width = 40 mm\n    depth = 30 mm\n    height = 10 mm\n}\n";
const CYLINDER: &str =
    "feature 1 cylinder \"c\" body=1 {\n    radius = 20 mm\n    height = 10 mm\n}\n";
const HOLE: &str = "feature 2 hole \"h\" body=1 deps=1 {\n    entry_point = [20 mm, 15 mm, 10 mm]\n    direction = -z\n    diameter = 8 mm\n    depth = 6 mm\n}\n";
const POCKET: &str = "feature 2 cut \"c\" body=1 deps=1 {\n    plane = \"xy@5 mm\"\n    origin_uv = [10 mm, 5 mm]\n    width = 20 mm\n    height = 20 mm\n    distance = 5 mm\n}\n";
const POCKET_HOLE: &str = "feature 3 hole \"h\" body=1 deps=2 {\n    entry_point = [5 mm, 5 mm, 10 mm]\n    direction = -z\n    diameter = 4 mm\n    depth = 6 mm\n}\n";
const L_PRISM: &str = "feature 1 extrude \"e\" body=1 {\n    plane = xy\n    points = [(0 mm, 0 mm), (60 mm, 0 mm), (60 mm, 20 mm), (30 mm, 20 mm), (30 mm, 40 mm), (0 mm, 40 mm)]\n    distance = 10 mm\n}\n";
const VERTICAL_EDGES: &str =
    "near:[0 mm, 0 mm, 5 mm] | [40 mm, 0 mm, 5 mm] | [40 mm, 30 mm, 5 mm] | [0 mm, 30 mm, 5 mm]";

fn filleted(radius: f64, edges: &str) -> String {
    format!(
        "{PLATE}feature 2 fillet \"f\" body=1 deps=1 {{\n    radius = {radius} mm\n    edges = {edges}\n}}\n"
    )
}

fn lipped(protrusion: f64) -> String {
    format!(
        "{PLATE}feature 2 box \"t\" body=1 deps=1 {{\n    origin = [39 mm, 10 mm, 0 mm]\n    width = {} mm\n    depth = 10 mm\n    height = 5 mm\n}}\n",
        1.0 + protrusion
    )
}

fn apply(state: &mut StudioState, body: &str) -> Result<(), AppError> {
    state.dispatch_action(&StudioAction::DocApplyCst {
        cst_source: format!("{HEAD}{body}"),
    })?;
    Ok(())
}

fn use_operations(state: &mut StudioState, kinds: &[CamOpKind]) {
    state.cam.operations.clear();
    for &kind in kinds {
        state.add_cam_operation(kind);
    }
}

fn cam_state(body: &str, kinds: &[CamOpKind]) -> Result<StudioState, AppError> {
    let mut state = StudioState::default();
    apply(&mut state, body)?;
    state.dispatch_action(&StudioAction::WorkspaceSet {
        workspace: "cam".to_owned(),
    })?;
    assert_eq!(state.workspace, WorkspaceMode::Cam);
    use_operations(&mut state, kinds);
    Ok(state)
}

fn assert_nothing(state: &StudioState, step: &str) {
    assert!(state.cam.program.is_none(), "{step}: program");
    assert!(state.cam.gcode_text.is_empty(), "{step}: G-code");
    assert!(state.cam.gcode_summary.is_none(), "{step}: summary");
    assert!(state.cam.gcode_lint.is_none(), "{step}: lint");
}

fn assert_refused(
    state: &mut StudioState,
    result: Result<(), AppError>,
    reason: &str,
    step: &str,
) -> Result<(), AppError> {
    let Err(err) = result else {
        return Err(AppError::Cli(format!("{step}: should have refused")));
    };
    assert!(err.to_string().contains(reason), "{step}: {err}");
    assert_nothing(state, step);
    Ok(())
}

fn refuses(body: &str, kind: CamOpKind, reason: &str) -> Result<(), AppError> {
    let mut state = cam_state(body, &[kind])?;
    let result = state.generate_cam_workbench_program();
    assert_refused(&mut state, result, reason, body)
}

#[test]
fn contour_on_a_cylinder_is_refused() -> Result<(), AppError> {
    refuses(CYLINDER, CamOpKind::Contour2d, CURVED_REFUSAL)
}

#[test]
fn contour_on_a_drilled_or_filleted_box_is_refused_at_any_radius() -> Result<(), AppError> {
    let parts = [
        format!("{PLATE}{HOLE}"),
        filleted(3.0, VERTICAL_EDGES),
        filleted(0.2, VERTICAL_EDGES),
        filleted(2.0, "all"),
    ];
    for part in &parts {
        refuses(part, CamOpKind::Contour2d, CURVED_REFUSAL)?;
    }
    Ok(())
}

#[test]
fn adaptive_pocket_on_a_curved_solid_is_refused() -> Result<(), AppError> {
    let round = format!("{PLATE}{HOLE}");
    let straight_and_hole = format!("{PLATE}{POCKET}{POCKET_HOLE}");
    for part in [round, straight_and_hole] {
        refuses(&part, CamOpKind::AdaptivePocket, CURVED_REFUSAL)?;
    }
    Ok(())
}

#[test]
fn a_good_program_does_not_survive_an_edit_to_a_curved_part() -> Result<(), AppError> {
    let mut state = cam_state(PLATE, &[CamOpKind::Contour2d])?;
    state.simulate_cam_stock()?;
    state.post_process_cam_dialect(state.cam.dialect)?;
    assert!(!state.cam.gcode_text.is_empty());

    apply(&mut state, CYLINDER)?;
    state.post_process_cam_dialect(state.cam.dialect)?;
    assert_nothing(&state, "post");
    let result = state.simulate_cam_stock();
    assert_refused(&mut state, result, CURVED_REFUSAL, "simulate")
}

#[test]
fn simulate_action_and_toolbar_give_the_same_refusal() -> Result<(), AppError> {
    let mut state = cam_state(CYLINDER, &[CamOpKind::Contour2d])?;
    let result = state
        .dispatch_action(&StudioAction::CamSimulateStock)
        .map(|_| ());
    assert_refused(&mut state, result, CURVED_REFUSAL, "action")?;
    for label in ["Generate", "Simulate"] {
        let result = execute_toolbar_action(&mut state, label, CadIcon::PatternLinear);
        assert_refused(&mut state, result, CURVED_REFUSAL, label)?;
    }
    Ok(())
}

#[test]
fn contour_on_a_part_past_its_outline_is_refused() -> Result<(), AppError> {
    for (protrusion, allowed_by_features) in [(0.1, true), (1.0, false)] {
        let part = lipped(protrusion);
        let mut state = cam_state(&part, &[CamOpKind::Contour2d])?;
        state.sync_cam_from_eval(false);
        let obstructed = state
            .cam
            .extracted_features
            .as_ref()
            .map(|features| features.outer_obstructed);
        assert_eq!(obstructed, Some(!allowed_by_features), "{protrusion}");
        let result = state.generate_cam_workbench_program();
        assert_refused(&mut state, result, "extends past the outline", &part)?;
    }
    Ok(())
}

#[test]
fn straight_outlines_generate_verify_and_post() -> Result<(), AppError> {
    for part in [PLATE, L_PRISM] {
        for allowance in [0.2, 0.0] {
            let mut state = cam_state(part, &[CamOpKind::Contour2d])?;
            state.cam.operations[0].stock_to_leave_mm = allowance;
            state.generate_cam_workbench_program()?;
            state.simulate_cam_stock()?;
            assert_eq!(state.cam.post_block_reason(), None, "{part} {allowance}");
            state.post_process_cam_dialect(state.cam.dialect)?;
            assert!(!state.cam.gcode_text.is_empty(), "{part} {allowance}");
        }
    }
    Ok(())
}

#[test]
fn a_straight_pocket_still_generates() -> Result<(), AppError> {
    let part = format!("{PLATE}{POCKET}");
    let mut state = cam_state(&part, &[CamOpKind::AdaptivePocket])?;
    state.generate_cam_workbench_program()?;
    assert!(state.cam.program.is_some());
    assert!(
        state
            .cam
            .gcode_text
            .contains("(NOTE: low rapids stay inside the stock"),
        "{}",
        state.cam.gcode_text
    );
    Ok(())
}

#[test]
fn curved_parts_keep_operations_that_do_not_follow_the_outline() -> Result<(), AppError> {
    let part = format!("{PLATE}{HOLE}");
    let kinds = [
        CamOpKind::Contour2d,
        CamOpKind::AdaptivePocket,
        CamOpKind::Drill,
        CamOpKind::ParallelFinish,
        CamOpKind::Face,
    ];
    let mut state = cam_state(&part, &kinds)?;
    for op in &mut state.cam.operations {
        op.enabled = !matches!(op.kind, CamOpKind::Contour2d | CamOpKind::AdaptivePocket);
    }
    state.generate_cam_workbench_program()?;
    let made: Vec<OperationKind> = state
        .cam
        .program
        .as_ref()
        .map(|program| program.operations.iter().map(|op| op.kind).collect())
        .unwrap_or_default();
    assert_eq!(made.len(), 3, "{made:?}");
    Ok(())
}

#[test]
fn an_enabled_contour_aborts_the_whole_generation() -> Result<(), AppError> {
    let mut state = cam_state(CYLINDER, &[CamOpKind::Face, CamOpKind::Contour2d])?;
    let result = state.generate_cam_workbench_program();
    assert_refused(&mut state, result, CURVED_REFUSAL, "face then contour")
}

#[test]
fn the_inside_side_is_still_refused() -> Result<(), AppError> {
    let mut state = cam_state(PLATE, &[CamOpKind::Contour2d])?;
    state.cam.operations[0].contour_side = ContourSide::Inner;
    let result = state.generate_cam_workbench_program();
    assert_refused(&mut state, result, "inside side", "inner")
}

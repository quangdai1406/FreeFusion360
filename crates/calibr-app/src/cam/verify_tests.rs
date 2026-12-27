//! Tests for the verification gate in front of CAM posting.

use super::{CamOpKind, verify_program};
use crate::error::AppError;
use crate::state::StudioState;
use calibr::cam::{CollisionReport, MachiningPlane, ToolMove, TriangleSurface};
use calibr_axp::StudioAction;
use serde_json::{Value, json};

fn verified_plate() -> Result<StudioState, AppError> {
    let mut state = StudioState::default();
    state.dispatch_action(&StudioAction::DocApplyCst {
        cst_source: "calibr 1\nunits mm\nlifecycle in_work\n\nbody 1 \"Plate\"\n\n\
                     feature 1 box \"Base\" body=1 {\n    width = 40 mm\n    depth = 30 mm\n    \
                     height = 10 mm\n}\n"
            .to_owned(),
    })?;
    state.dispatch_action(&StudioAction::WorkspaceSet {
        workspace: "cam".to_owned(),
    })?;
    state.cam.operations.clear();
    state.add_cam_operation(CamOpKind::Contour2d);
    state.generate_cam_workbench_program()?;
    Ok(state)
}

fn add_unchecked_operation(state: &mut StudioState) {
    if let Some(program) = state.cam.program.as_mut()
        && let Some(first) = program.operations.first()
    {
        let mut other = first.clone();
        other.name = "Side Op".to_owned();
        other.plane = MachiningPlane::Xz;
        program.operations.push(other);
    }
}

fn blocked_message(state: &mut StudioState) -> Result<String, AppError> {
    state.post_process_cam_dialect(state.cam.dialect)?;
    assert!(state.cam.gcode_text.is_empty(), "posted while blocked");
    Ok(state
        .toast
        .as_ref()
        .map_or_else(String::new, |(_, text)| text.clone()))
}

#[test]
fn checked_and_passed_program_is_verified_and_posts() -> Result<(), AppError> {
    let mut state = verified_plate()?;
    state.simulate_cam_stock()?;
    assert!(state.cam.is_verified_for_post());
    state.post_process_cam_dialect(state.cam.dialect)?;
    assert!(!state.cam.gcode_text.is_empty());
    Ok(())
}

#[test]
fn refused_collision_check_blocks_and_names_the_operation() -> Result<(), AppError> {
    let mut state = verified_plate()?;
    add_unchecked_operation(&mut state);
    state.simulate_cam_stock()?;
    assert!(!state.cam.is_verified_for_post());
    let toast = state.toast.clone();
    assert!(
        toast
            .as_ref()
            .is_some_and(|(warn, text)| *warn && text.contains("Side Op")),
        "{toast:?}"
    );
    let message = blocked_message(&mut state)?;
    assert!(message.contains("Side Op"), "{message}");
    Ok(())
}

#[test]
fn missing_collision_report_is_not_verified() -> Result<(), AppError> {
    let mut state = verified_plate()?;
    state.simulate_cam_stock()?;
    state.cam.collision_report = None;
    assert!(!state.cam.is_verified_for_post());
    blocked_message(&mut state)?;
    Ok(())
}

#[test]
fn collision_hits_are_named_as_the_reason() -> Result<(), AppError> {
    let mut state = verified_plate()?;
    state.simulate_cam_stock()?;
    state.cam.collision_report = Some(CollisionReport {
        shank_collision_count: 0,
        holder_collision_count: 3,
        rapid_collision_count: 0,
        min_clearance_mm: -1.0,
        passed: false,
    });
    let message = blocked_message(&mut state)?;
    assert!(message.contains("3 hits"), "{message}");
    Ok(())
}

#[test]
fn gouge_check_that_cannot_run_blocks_and_says_so() -> Result<(), AppError> {
    let mut state = verified_plate()?;
    state.simulate_cam_stock()?;
    let downward = TriangleSurface::new(
        vec![[0.0, 0.0, -1.0], [0.0, 1.0, -1.0], [1.0, 0.0, -1.0]],
        vec![[0, 1, 2]],
    )
    .map_err(|e| AppError::Render(e.to_string()))?;
    let checks = match (&state.cam.dexel_grid, &state.cam.program) {
        (Some(grid), Some(program)) => verify_program(grid, &program.operations, &downward),
        _ => return Err(AppError::Cli("expected a simulated program".to_owned())),
    };
    assert!(checks.gouge.is_none());
    state.cam.gouge_report = checks.gouge;
    state.cam.collision_report = checks.collision;
    state.cam.verification_error = checks.error;
    let message = blocked_message(&mut state)?;
    assert!(message.contains("gouge check failed to run"), "{message}");
    Ok(())
}

#[test]
fn regenerating_drops_the_old_failure_reason() -> Result<(), AppError> {
    let mut state = verified_plate()?;
    add_unchecked_operation(&mut state);
    state.simulate_cam_stock()?;
    state.generate_cam_workbench_program()?;
    let message = blocked_message(&mut state)?;
    assert!(!message.contains("Side Op"), "{message}");
    state.simulate_cam_stock()?;
    assert!(state.cam.is_verified_for_post());
    Ok(())
}

fn post_actions() -> [StudioAction; 3] {
    [
        StudioAction::CamSetDialect {
            dialect: "grbl".to_owned(),
        },
        StudioAction::ToolInvoke {
            label: "Post G-Code".to_owned(),
        },
        StudioAction::PaletteExecute {
            label: "post g-code".to_owned(),
        },
    ]
}

#[test]
fn refused_post_actions_do_not_claim_success() -> Result<(), AppError> {
    let mut state = verified_plate()?;
    add_unchecked_operation(&mut state);
    state.simulate_cam_stock()?;
    for action in post_actions() {
        let result = state.dispatch_action(&action)?;
        let reason = state.cam.post_block_reason();
        assert_eq!(result.data["posted"], json!(false), "{action:?}");
        assert_eq!(result.data["blocked_reason"], json!(reason), "{action:?}");
        assert_eq!(Some(result.summary), reason, "{action:?}");
        assert!(state.cam.gcode_text.is_empty(), "{action:?}");
        if let Some(lines) = result.data.get("gcode_line_count") {
            assert_eq!(*lines, json!(0));
        }
    }
    Ok(())
}

#[test]
fn verified_post_actions_report_posted() -> Result<(), AppError> {
    let mut state = verified_plate()?;
    state.simulate_cam_stock()?;
    for action in post_actions() {
        let result = state.dispatch_action(&action)?;
        assert_eq!(result.data["posted"], json!(true), "{action:?}");
        assert_eq!(result.data["blocked_reason"], Value::Null, "{action:?}");
        assert!(!state.cam.gcode_text.is_empty(), "{action:?}");
    }
    Ok(())
}

#[test]
fn simulate_action_fails_when_only_the_gouge_check_passes() -> Result<(), AppError> {
    let mut state = verified_plate()?;
    add_unchecked_operation(&mut state);
    let result = state.dispatch_action(&StudioAction::CamSimulateStock)?;
    let reason = state.cam.post_block_reason();
    assert_eq!(result.data["gouge_passed"], json!(true));
    assert_eq!(result.data["passed"], json!(false));
    assert!(reason.is_some());
    assert_eq!(result.data["blocked_reason"], json!(reason));
    Ok(())
}

#[test]
fn program_with_only_side_operations_is_refused_by_name() -> Result<(), AppError> {
    let mut state = verified_plate()?;
    if let Some(program) = state.cam.program.as_mut() {
        for op in &mut program.operations {
            op.name = "Side Op".to_owned();
            op.plane = MachiningPlane::Xz;
        }
    }
    state.simulate_cam_stock()?;
    let message = blocked_message(&mut state)?;
    assert!(message.contains("Side Op"), "{message}");
    Ok(())
}

#[test]
fn lint_warning_does_not_block_a_verified_program() -> Result<(), AppError> {
    let mut state = verified_plate()?;
    state.simulate_cam_stock()?;
    if let Some(lint) = state.cam.gcode_lint.as_mut() {
        lint.passed = false;
    }
    assert!(state.cam.gcode_lint.as_ref().is_some_and(|l| !l.passed));
    let result = state.dispatch_action(&StudioAction::CamSimulateStock)?;
    assert_eq!(result.data["passed"], json!(true));
    assert_eq!(result.data["blocked_reason"], Value::Null);
    assert!(state.cam.gcode_lint.as_ref().is_some_and(|l| !l.passed));
    state.post_process_cam_dialect(state.cam.dialect)?;
    assert!(!state.cam.gcode_text.is_empty());
    Ok(())
}

fn centre_of_feed_moves(state: &StudioState) -> [f64; 2] {
    let mut low = [f64::MAX; 2];
    let mut high = [f64::MIN; 2];
    for op in state.cam.program.iter().flat_map(|p| &p.operations) {
        for step in &op.moves {
            if let ToolMove::Linear { target, .. } = step {
                for axis in 0..2 {
                    low[axis] = low[axis].min(target[axis]);
                    high[axis] = high[axis].max(target[axis]);
                }
            }
        }
    }
    [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0]
}

fn assert_simulate_action_refuses(state: &mut StudioState, expected: &str) -> Result<(), AppError> {
    let result = state.dispatch_action(&StudioAction::CamSimulateStock)?;
    let reason = state.cam.post_block_reason();
    assert!(
        reason.as_ref().is_some_and(|r| r.contains(expected)),
        "{reason:?}"
    );
    assert_eq!(result.data["passed"], json!(false));
    assert_eq!(result.data["blocked_reason"], json!(reason));
    Ok(())
}

#[test]
fn simulate_action_fails_on_a_gouge() -> Result<(), AppError> {
    let mut state = verified_plate()?;
    let [x, y] = centre_of_feed_moves(&state);
    for op in state.cam.program.iter_mut().flat_map(|p| &mut p.operations) {
        for step in &mut op.moves {
            if let ToolMove::Linear { target, .. } = step {
                target[0] = x;
                target[1] = y;
            }
        }
    }
    assert_simulate_action_refuses(&mut state, "gouge")
}

#[test]
fn simulate_action_fails_on_a_collision_hit() -> Result<(), AppError> {
    let mut state = verified_plate()?;
    let [x, y] = centre_of_feed_moves(&state);
    for op in state.cam.program.iter_mut().flat_map(|p| &mut p.operations) {
        let safe_z = op.safe_z_mm;
        for z in [safe_z, -5.0, safe_z] {
            op.moves.push(ToolMove::Rapid {
                target: [x, y, z],
                axis: [0.0, 0.0, 1.0],
            });
        }
    }
    assert_simulate_action_refuses(&mut state, "collision check found")
}

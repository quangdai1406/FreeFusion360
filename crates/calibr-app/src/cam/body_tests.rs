//! CAM refuses a part with more than one body.

use crate::components::icons::CadIcon;
use crate::components::tool_strip::execute_toolbar_action;
use crate::error::AppError;
use crate::state::{StudioState, WorkspaceMode};
use calibr_axp::StudioAction;

const HEAD: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"P\"\n";
const PLATE: &str =
    "feature 1 box \"b\" body=1 {\n    width = 40 mm\n    depth = 30 mm\n    height = 10 mm\n}\n";
const REASON: &str = "CAM generation machines one body and this part has 2, nothing written";

fn second(origin_x: f64) -> String {
    format!(
        "body 2 \"Q\"\n{PLATE}feature 2 box \"q\" body=2 {{\n    origin = [{origin_x} mm, 0 mm, 0 mm]\n    width = 10 mm\n    depth = 10 mm\n    height = 5 mm\n}}\n"
    )
}

fn apply(state: &mut StudioState, body: &str) -> Result<(), AppError> {
    state.dispatch_action(&StudioAction::DocApplyCst {
        cst_source: format!("{HEAD}{body}"),
    })?;
    Ok(())
}

fn cam_state(body: &str) -> Result<StudioState, AppError> {
    let mut state = StudioState::default();
    apply(&mut state, body)?;
    state.dispatch_action(&StudioAction::WorkspaceSet {
        workspace: "cam".to_owned(),
    })?;
    assert_eq!(state.workspace, WorkspaceMode::Cam);
    Ok(state)
}

fn assert_nothing(state: &StudioState, step: &str) {
    let cam = &state.cam;
    assert!(cam.program.is_none(), "{step}: program");
    assert!(cam.gcode_text.is_empty(), "{step}: G-code");
    assert!(cam.gcode_summary.is_none(), "{step}: summary");
    assert!(cam.gcode_lint.is_none(), "{step}: lint");
    assert!(cam.dexel_grid.is_none(), "{step}: dexel grid");
    assert!(cam.gouge_report.is_none(), "{step}: gouge report");
    assert!(cam.collision_report.is_none(), "{step}: collision report");
    assert!(cam.extracted_features.is_none(), "{step}: features");
    assert!(state.overlay_3d_lines.is_empty(), "{step}: overlay lines");
    assert!(
        state.scene.overlay_meshes.is_empty(),
        "{step}: overlay meshes"
    );
}

fn assert_refused(
    state: &StudioState,
    result: Result<(), AppError>,
    step: &str,
) -> Result<(), AppError> {
    let Err(err) = result else {
        return Err(AppError::Cli(format!("{step}: should have refused")));
    };
    assert!(err.to_string().contains(REASON), "{step}: {err}");
    assert_nothing(state, step);
    Ok(())
}

#[test]
fn panel_generate_and_simulate_refuse_two_bodies() -> Result<(), AppError> {
    let mut state = cam_state(&second(100.0))?;
    let result = state.generate_cam_workbench_program();
    assert_refused(&state, result, "generate")?;
    let result = state.simulate_cam_stock();
    assert_refused(&state, result, "simulate")?;
    let result = state
        .dispatch_action(&StudioAction::CamSimulateStock)
        .map(|_| ());
    assert_refused(&state, result, "simulate action")
}

#[test]
fn toolbar_and_sidebar_generate_refuse_two_bodies() -> Result<(), AppError> {
    let mut state = cam_state(&second(100.0))?;
    let result = execute_toolbar_action(&mut state, "Generate", CadIcon::PatternLinear);
    assert_refused(&state, result, "toolbar")?;
    let result = state
        .dispatch_action(&StudioAction::ToolInvoke {
            label: "Generate".to_owned(),
        })
        .map(|_| ());
    assert_refused(&state, result, "sidebar")
}

#[test]
fn opening_cam_setup_shows_why_and_changes_no_stock_or_operations() -> Result<(), AppError> {
    let mut state = cam_state(&second(100.0))?;
    state.cam.error = None;
    let stock = state.cam.stock;
    let operations = state.cam.operations.len();
    state.open_cam_setup();
    assert_eq!(state.cam.error.as_deref(), Some(REASON));
    assert_eq!(state.cam.stock, stock);
    assert_eq!(state.cam.operations.len(), operations);
    assert_nothing(&state, "setup");
    Ok(())
}

#[test]
fn a_second_body_drops_the_program_and_removing_it_recovers() -> Result<(), AppError> {
    let mut state = cam_state(PLATE)?;
    state.open_cam_setup();
    state.simulate_cam_stock()?;
    state.post_process_cam_dialect(state.cam.dialect)?;
    assert!(!state.cam.gcode_text.is_empty());

    apply(&mut state, &second(100.0))?;
    assert_nothing(&state, "edit");
    state.post_process_cam_dialect(state.cam.dialect)?;
    assert_nothing(&state, "post");

    apply(&mut state, PLATE)?;
    state.open_cam_setup();
    assert_eq!(state.cam.error, None);
    state.generate_cam_workbench_program()?;
    assert!(state.cam.program.is_some());
    Ok(())
}

#[test]
fn a_hidden_or_clear_second_body_is_still_refused() -> Result<(), AppError> {
    for origin_x in [10.0, 500.0] {
        let mut state = cam_state(&second(origin_x))?;
        state.dispatch_action(&StudioAction::SidebarToggleBodyVisibility { body_id: 2 })?;
        assert!(
            state
                .scene
                .bodies
                .get(&calibr::model::BodyId(2))
                .is_some_and(|body| !body.visible)
        );
        let result = state.generate_cam_workbench_program();
        assert_refused(&state, result, "hidden")?;
    }
    Ok(())
}

#[test]
fn a_part_with_no_body_keeps_the_old_message() -> Result<(), AppError> {
    let mut state = cam_state("")?;
    let Err(err) = state.generate_cam_workbench_program() else {
        return Err(AppError::Cli("nothing to machine".to_owned()));
    };
    assert!(err.to_string().contains("no evaluated 3D bodies"), "{err}");
    assert!(state.cam.program.is_none());
    Ok(())
}

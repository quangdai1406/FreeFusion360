//! CAM refuses a solid whose mesh does not match it.

use calibr_axp::StudioAction;
use serde_json::json;

use crate::error::AppError;
use crate::state::{PreparedLiveAction, StudioState, execute_compute_job};

const HEAD: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"P\"\n";
const GOOD: &str =
    "feature 1 box \"b\" body=1 {\n    width = 40 mm\n    depth = 30 mm\n    height = 10 mm\n}\n";
const CROSS_DRILLED: &str = "feature 1 cylinder \"c\" body=1 {\n    radius = 10 mm\n    height = 20 mm\n}\nfeature 2 hole \"h\" body=1 deps=1 {\n    entry_point = [-10 mm, 0 mm, 10 mm]\n    direction = +x\n    diameter = 3 mm\n    depth = 40 mm\n}\n";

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
    Ok(state)
}

fn assert_nothing_left(state: &StudioState, step: &str) {
    let cam = &state.cam;
    assert!(cam.program.is_none(), "{step}: program");
    assert!(cam.gcode_text.is_empty(), "{step}: G-code");
    assert!(cam.gcode_summary.is_none(), "{step}: summary");
    assert!(cam.gcode_lint.is_none(), "{step}: lint");
    assert!(cam.dexel_grid.is_none(), "{step}: dexel grid");
    assert!(cam.gouge_report.is_none(), "{step}: gouge report");
    assert!(cam.collision_report.is_none(), "{step}: collision report");
    assert!(cam.extracted_features.is_none(), "{step}: features");
    assert_eq!(cam.toolpath_length_mm, 0.0, "{step}: length");
    assert_eq!(cam.cycle_time_min, 0.0, "{step}: time");
    assert!(state.overlay_3d_lines.len() <= 12, "{step}: backplot");
}

fn refusal(result: Result<(), AppError>) -> Result<String, AppError> {
    match result {
        Ok(()) => Err(AppError::Cli("CAM should have refused".to_owned())),
        Err(err) => Ok(err.to_string()),
    }
}

#[test]
fn generate_refuses_a_cross_drilled_cylinder() -> Result<(), AppError> {
    let mut state = cam_state(CROSS_DRILLED)?;
    let err = refusal(state.generate_cam_workbench_program())?;
    assert!(err.contains("mesh") && err.contains('%'), "{err}");
    assert_nothing_left(&state, "generate");
    Ok(())
}

#[test]
fn opening_cam_setup_on_a_bad_mesh_shows_why_and_seeds_nothing() -> Result<(), AppError> {
    let mut state = cam_state(CROSS_DRILLED)?;
    state.cam.error = None;
    state.toast = None;
    state.open_cam_setup();
    assert!(state.cam.operations.is_empty());
    assert!(
        state
            .cam
            .error
            .as_deref()
            .is_some_and(|e| e.contains("mesh"))
    );
    assert!(
        state
            .toast
            .as_ref()
            .is_some_and(|(warn, t)| *warn && t.contains("mesh"))
    );
    assert_nothing_left(&state, "setup");
    Ok(())
}

#[test]
fn nothing_from_a_good_part_survives_an_edit_to_a_bad_one() -> Result<(), AppError> {
    let mut state = cam_state(GOOD)?;
    state.generate_cam_workbench_program()?;
    state.simulate_cam_stock()?;
    state.post_process_cam_dialect(state.cam.dialect)?;
    assert!(!state.cam.gcode_text.is_empty());

    apply(&mut state, CROSS_DRILLED)?;
    assert_nothing_left(&state, "edit");
    state.post_process_cam_dialect(state.cam.dialect)?;
    assert_nothing_left(&state, "post");
    refusal(state.simulate_cam_stock())?;
    assert_nothing_left(&state, "simulate");
    refusal(state.generate_cam_workbench_program())?;
    assert_nothing_left(&state, "generate");

    apply(&mut state, GOOD)?;
    state.open_cam_setup();
    assert_eq!(state.cam.error, None);
    state.generate_cam_workbench_program()?;
    Ok(())
}

#[test]
fn automation_and_hosted_jobs_refuse_and_write_nothing() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("calibr_app_cam_mesh_{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let out = dir.join("bad.nc");
    let mut state = cam_state(CROSS_DRILLED)?;
    let action = StudioAction::CamGenerate {
        tool_diameter_mm: None,
        stepdown_mm: None,
        feed_mm_min: None,
        output_path: Some(out.display().to_string()),
    };
    let Err(err) = state.dispatch_action(&action) else {
        return Err("action generated".into());
    };
    assert!(err.to_string().contains("mesh"), "{err}");

    let prepared = state.prepare_live_action(&action);
    let PreparedLiveAction::Offloaded(job) = prepared else {
        return Err("expected an offloaded job".into());
    };
    let outcome = execute_compute_job(*job);
    let Err(err) = state.apply_compute_result(outcome) else {
        return Err("job committed".into());
    };
    assert!(err.to_string().contains("mesh"), "{err}");

    let (job, _) = state.run_axp_tool_and_read_state("calibr.cam.generate", json!({}), &[])?;
    assert!(job.to_string().contains("mesh"), "{job}");
    assert!(!out.exists());
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

use calibr::model::BodyId;
use calibr_axp::{StudioAction, StudioActionResult};

use crate::error::AppError;
use crate::state::StudioState;

fn falling_block(wall_z: f64, wall_height: f64) -> Result<StudioState, AppError> {
    let mut state = StudioState::blank();
    let mut src = "calibr 1\nunits mm\nlifecycle in_work\n".to_owned();
    let boxes = [
        ("Plate", 0.0, wall_z, 40.0, wall_height),
        ("Block", 10.0, 0.0, 10.0, 10.0),
        ("Far", 500.0, 0.0, 10.0, 10.0),
    ];
    for (i, (name, ..)) in boxes.iter().enumerate() {
        src.push_str(&format!("body {} \"{name}\"\n", i + 1));
    }
    for (i, (name, x, z, size, height)) in boxes.iter().enumerate() {
        let id = i + 1;
        src.push_str(&format!(
            "feature {id} box \"{name}\" body={id} {{\n    origin = [{x} mm, 0 mm, {z} mm]\n    width = {size} mm\n    depth = {size} mm\n    height = {height} mm\n}}\n"
        ));
    }
    state.dispatch_action(&StudioAction::DocApplyCst { cst_source: src })?;
    Ok(state)
}

fn pair(state: &mut StudioState, a: u64, b: u64, enabled: bool) -> Result<(), AppError> {
    state
        .dispatch_action(&StudioAction::MotionSetContactPair {
            body_a: a,
            body_b: b,
            enabled,
        })
        .map(|_| ())
}

fn run(state: &mut StudioState) -> Result<StudioActionResult, AppError> {
    state.dispatch_action(&StudioAction::MotionSimulate {
        duration_s: Some(1.0),
        time_step_s: Some(0.02),
        gravity_m_s2: Some(9.806_65),
    })
}

#[test]
fn contact_set_prevents_pass_through() -> Result<(), AppError> {
    let mut state = falling_block(-1000.0, 0.5)?;
    let free = run(&mut state)?;
    assert_eq!(free.data["step_count"], 51);
    let free_result = state.motion.result.clone();

    pair(&mut state, 1, 3, true)?;
    let other = run(&mut state)?;
    assert!(other.data["contact_stop"].is_null());
    assert_eq!(state.motion.result, free_result);

    pair(&mut state, 2, 1, true)?;
    assert!(state.motion.result.is_none());
    let res = run(&mut state)?;
    for part in ["'Plate' (#1)", "'Block' (#2)", "t = 0.440 s of 1.000 s"] {
        assert!(res.summary.contains(part), "{}", res.summary);
    }
    assert_eq!(res.data["contact_stop"]["name_b"], "Block");
    assert_eq!(res.data["step_count"], 23);
    assert_eq!(state.toast, Some((true, res.summary.clone())));
    let steps = state.motion.result.as_ref().map(|r| r.steps.clone());
    assert_eq!(
        steps.as_deref(),
        free_result.as_ref().and_then(|r| r.steps.get(..23))
    );
    let played = state.dispatch_action(&StudioAction::MotionTogglePlay)?;
    assert!(played.summary.contains("touch"), "{}", played.summary);

    pair(&mut state, 1, 2, false)?;
    run(&mut state)?;
    assert_eq!(state.motion.result, free_result);
    Ok(())
}

#[test]
fn contact_set_refuses_start_contact_and_missing_bodies() -> Result<(), AppError> {
    for wall in [(-5.0, 5.0), (-5.0, 8.0), (-5.0, 20.0)] {
        let mut state = falling_block(wall.0, wall.1)?;
        run(&mut state)?;
        pair(&mut state, 1, 2, true)?;
        let err = run(&mut state).err().map(|e| e.to_string());
        assert!(err.is_some_and(|e| e.contains("touch or overlap at the start")));
        assert!(state.motion.result.is_none());
    }
    let mut state = falling_block(-1000.0, 0.5)?;
    assert!(pair(&mut state, 1, 1, true).is_err());
    assert!(pair(&mut state, 1, 9, true).is_err());
    pair(&mut state, 1, 2, true)?;
    run(&mut state)?;
    state.dispatch_action(&StudioAction::SidebarSetFeatureSuppressed {
        feature_id: 2,
        suppressed: true,
        cascade: false,
    })?;
    assert!(!state.scene.bodies.contains_key(&BodyId(2)));
    let err = run(&mut state).err().map(|e| e.to_string());
    assert!(
        err.as_ref()
            .is_some_and(|e| e.contains("body #2 is missing")),
        "{err:?}"
    );
    pair(&mut state, 1, 2, false)?;
    run(&mut state)?;
    Ok(())
}

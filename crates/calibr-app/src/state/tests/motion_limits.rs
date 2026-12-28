use calibr::assembly::{InstanceId, JointId, KinematicJoint, KinematicJointKind, Se3};
use calibr::model::BodyId;
use calibr_axp::StudioAction;

use crate::error::AppError;
use crate::state::{PreparedLiveAction, StudioState};

const FLIPPED_X: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]];

fn slide(lower: f64, upper: f64) -> KinematicJointKind {
    KinematicJointKind::Prismatic {
        lower,
        upper,
        effort: 1.0,
        velocity: 1.0,
    }
}

fn rig(kind: KinematicJointKind) -> Result<StudioState, AppError> {
    let mut state = StudioState::blank();
    let src = concat!(
        "calibr 1\n",
        "units mm\n",
        "lifecycle in_work\n",
        "body 1 \"Base\"\n",
        "body 2 \"Carriage\"\n",
        "feature 1 box \"Base\" body=1 {\n",
        "    origin = [0 mm, 0 mm, 0 mm]\n",
        "    width = 40 mm\n",
        "    depth = 20 mm\n",
        "    height = 10 mm\n",
        "}\n",
        "feature 2 box \"Carriage\" body=2 {\n",
        "    origin = [40 mm, 0 mm, 0 mm]\n",
        "    width = 30 mm\n",
        "    depth = 10 mm\n",
        "    height = 10 mm\n",
        "}\n",
    );
    state.dispatch_action(&StudioAction::DocApplyCst {
        cst_source: src.to_owned(),
    })?;
    state.assembly_instance_transforms.insert(
        BodyId(2),
        Se3 {
            rot: FLIPPED_X,
            trans: [0.0; 3],
        },
    );
    state.assembly_joints.push(KinematicJoint {
        id: JointId(1),
        name: "Stroke".to_owned(),
        parent: InstanceId(1),
        child: InstanceId(2),
        origin_local_mm: [55.0, -5.0, -5.0],
        axis_local: [0.0, 0.0, 1.0],
        kind,
    });
    Ok(state)
}

fn run(state: &mut StudioState) -> Result<calibr_axp::StudioActionResult, AppError> {
    state.dispatch_action(&StudioAction::MotionSimulate {
        duration_s: Some(1.0),
        time_step_s: Some(0.005),
        gravity_m_s2: Some(9.806_65),
    })
}

fn last_time(state: &StudioState) -> Option<f64> {
    state
        .motion
        .result
        .as_ref()
        .and_then(|r| r.steps.last())
        .map(|s| s.time_s)
}

#[test]
fn assembly_stops_at_motion_limit() -> Result<(), AppError> {
    let mut state = rig(slide(-0.01, 5.0))?;
    state.open_motion_setup();
    let entry = &state.motion.joints[0];
    assert_eq!(entry.axis, [0.0, 0.0, -1.0]);
    assert_eq!(entry.anchor_child_mm, [55.0, -5.0, -5.0]);
    assert_eq!(entry.anchor_parent_mm, [55.0, 5.0, 5.0]);

    state.assembly_joints[0].kind = slide(-0.01, 0.05);
    let res = run(&mut state)?;
    for part in ["'Stroke'", "upper limit (0.05 m)", "t = 0.100 s of 1.000 s"] {
        assert!(res.summary.contains(part), "{}", res.summary);
    }
    assert_eq!(res.data["limit_stop"]["joint"], "Stroke");
    assert_eq!(res.data["step_count"], 21);
    assert_eq!(state.toast, Some((true, res.summary.clone())));
    state.dispatch_action(&StudioAction::MotionScrub { step: 200 })?;
    assert_eq!(state.motion.playback_step, 20);
    let played = state.dispatch_action(&StudioAction::MotionTogglePlay)?;
    assert!(played.summary.contains("upper limit"), "{}", played.summary);
    Ok(())
}

#[test]
fn bounded_joint_is_enforced_without_opening_setup() -> Result<(), AppError> {
    let mut state = rig(slide(-0.01, 0.05))?;
    run(&mut state)?;
    assert_eq!(last_time(&state), Some(0.1));
    state.assembly_joints[0].kind = slide(-10.0, 10.0);
    let res = run(&mut state)?;
    assert!(res.data["limit_stop"].is_null());
    assert_eq!(last_time(&state), Some(1.0));
    Ok(())
}

#[test]
fn motion_refuses_bad_limits_and_changed_entries() -> Result<(), AppError> {
    for kind in [
        slide(f64::NAN, 0.05),
        slide(-0.05, f64::INFINITY),
        slide(0.05, -0.05),
        slide(0.1, 0.5),
    ] {
        let mut state = rig(slide(-10.0, 10.0))?;
        run(&mut state)?;
        state.assembly_joints[0].kind = kind;
        let err = run(&mut state).err().map(|e| e.to_string());
        assert!(err.is_some_and(|e| e.contains("'Stroke'")));
        assert!(state.motion.result.is_none());
    }
    let changes: [fn(&mut StudioState); 6] = [
        |s| s.motion.joints[0].parent_body = None,
        |s| s.motion.joints[0].child_body = BodyId(9),
        |s| s.motion.joints[0].kind = crate::motion::MotionJointKind::RevoluteMotor,
        |s| s.motion.joints[0].axis = [1.0, 0.0, 0.0],
        |s| s.assembly_joints[0].origin_local_mm = [0.0; 3],
        |s| s.assembly_joints[0].child = InstanceId(9),
    ];
    for change in changes {
        let mut state = rig(slide(-10.0, 10.0))?;
        run(&mut state)?;
        change(&mut state);
        let err = run(&mut state).err().map(|e| e.to_string());
        assert!(err.is_some_and(|e| e.contains("'Stroke'")));
        assert!(state.motion.result.is_none());
    }
    Ok(())
}

#[test]
fn disabled_entry_runs_free_and_says_so() -> Result<(), AppError> {
    let mut state = rig(slide(-0.01, 0.05))?;
    state.open_motion_setup();
    state.motion.joints[0].enabled = false;
    let res = run(&mut state)?;
    assert!(
        res.summary.contains("limit of joint 'Stroke' not applied"),
        "{}",
        res.summary
    );
    assert_eq!(last_time(&state), Some(1.0));
    Ok(())
}

#[test]
fn mates_only_dynamics_refuses_bounded_joint() -> Result<(), AppError> {
    let mut state = rig(slide(-0.01, 0.05))?;
    let action = StudioAction::SimRunMbd {
        duration_s: Some(0.2),
        gravity_m_s2: Some(9.806_65),
    };
    let err = state.dispatch_action(&action).err().map(|e| e.to_string());
    assert!(err.is_some_and(|e| e.contains("'Stroke'")));
    let prepared = state.prepare_live_action(&action);
    assert!(matches!(
        prepared,
        PreparedLiveAction::Immediate(ref r) if r.is_err()
    ));
    state.assembly_joints.clear();
    assert!(state.dispatch_action(&action)?.ok);
    Ok(())
}

//! Rigid assembly mate through app actions, tool setup and the motion study.

use calibr::assembly::MateKind;
use calibr::model::BodyId;
use calibr_axp::StudioAction;

use crate::error::AppError;
use crate::state::StudioState;

fn two_boxes() -> Result<StudioState, AppError> {
    let mut state = StudioState::blank();
    let src = concat!(
        "calibr 1\n",
        "units mm\n",
        "lifecycle in_work\n",
        "body 1 \"Base\"\n",
        "body 2 \"Arm\"\n",
        "feature 1 box \"Base\" body=1 {\n",
        "    origin = [0 mm, 0 mm, 0 mm]\n",
        "    width = 40 mm\n",
        "    depth = 20 mm\n",
        "    height = 10 mm\n",
        "}\n",
        "feature 2 box \"Arm\" body=2 {\n",
        "    origin = [60 mm, 0 mm, 0 mm]\n",
        "    width = 30 mm\n",
        "    depth = 10 mm\n",
        "    height = 10 mm\n",
        "}\n",
    );
    state.dispatch_action(&StudioAction::DocApplyCst {
        cst_source: src.to_owned(),
    })?;
    Ok(state)
}

fn add(state: &mut StudioState, kind: &str) -> Result<calibr_axp::StudioActionResult, AppError> {
    state.dispatch_action(&StudioAction::AssemblyAddMate {
        part_a: Some("Base".to_owned()),
        part_b: Some("Arm".to_owned()),
        mate_kind: Some(kind.to_owned()),
        offset_mm: None,
    })
}

#[test]
fn rigid_mate_joins_two_faces_and_stays_rigid_in_motion() -> Result<(), AppError> {
    let mut state = two_boxes()?;
    let res = add(&mut state, "rigid")?;
    assert_eq!(res.data["remaining_dof"], 0);
    let kind = state.assembly_mates[0].kind;
    assert_eq!(kind, MateKind::Rigid);
    let base = state.assembled_body_aabb(BodyId(1));
    let arm = state.assembled_body_aabb(BodyId(2));
    assert!((arm.0[0] - base.1[0]).abs() < 1e-6, "{base:?} {arm:?}");

    state.motion.fixed_bodies.insert(BodyId(1));
    state.dispatch_action(&StudioAction::MotionSimulate {
        duration_s: Some(0.5),
        time_step_s: Some(0.005),
        gravity_m_s2: Some(9.806_65),
    })?;
    let steps = state.motion.result.as_ref().map(|r| r.steps.as_slice());
    let steps = steps.ok_or_else(|| AppError::Cli("no motion result".to_owned()))?;
    let (first, last) = (&steps[0].poses, &steps[steps.len() - 1].poses);
    assert_eq!(first.len(), 2);
    for (a, b) in first.iter().zip(last) {
        for k in 0..3 {
            assert!((a.trans[k] - b.trans[k]).abs() < 1e-9);
        }
    }

    Ok(())
}

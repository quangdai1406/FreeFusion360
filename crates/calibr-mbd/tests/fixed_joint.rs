//! Fixed joint: welded bodies keep their relative pose while they move.

use calibr_assembly::Se3;
use calibr_mbd::{
    JointMotorKind, JointMotorSpec, MbdError, MbdSystem, RigidBodySpec, simulate_mbd,
};

fn body(name: &str, pos: [f64; 3], fixed: bool) -> RigidBodySpec {
    let mut b = RigidBodySpec::new_diagonal(name, 2.0, [0.01, 0.02, 0.03], Se3::translation(pos));
    b.is_fixed = fixed;
    b
}

fn weld(a: Option<usize>, b: usize) -> JointMotorSpec {
    JointMotorSpec {
        name: "weld".into(),
        kind: JointMotorKind::Fixed {
            parent_body: a,
            child_body: b,
        },
    }
}

fn pin(parent: Option<usize>, child: usize) -> JointMotorSpec {
    JointMotorSpec {
        name: "pin".into(),
        kind: JointMotorKind::RevoluteMotor {
            parent_body: parent,
            child_body: child,
            anchor_parent: [0.0; 3],
            anchor_child: [-0.1, 0.0, 0.0],
            axis_parent: [0.0, 1.0, 0.0],
            axis_child: [0.0, 1.0, 0.0],
            motor_torque_nm: 0.0,
            target_omega_rad_s: None,
            motor_gain_nm_s_per_rad: 0.0,
            damping_nm_s_per_rad: 0.0,
        },
    }
}

#[test]
fn welded_pendulum_stays_rigid_and_keeps_its_energy() -> Result<(), MbdError> {
    let system = MbdSystem {
        bodies: vec![
            body("a", [0.1, 0.0, 0.0], false),
            body("b", [0.3, 0.05, 0.02], false),
            body("c", [0.4, 0.0, 0.1], false),
        ],
        joints: vec![
            pin(None, 0),
            weld(Some(0), 1),
            weld(Some(2), 1),
            weld(Some(0), 2),
        ],
        ..MbdSystem::default()
    };
    let res = simulate_mbd(&system, 0.001, 600)?;
    assert!(res.max_constraint_violation < 1e-6);
    assert!(res.max_energy_drift_j < 1e-5, "{}", res.max_energy_drift_j);
    let last = &res.steps[600];
    assert!(res.steps.iter().any(|s| s.poses[0].trans[2] < -0.05));
    let held = last.poses[0].inverse().compose(&last.poses[1]).trans;
    for (now, start) in held.iter().zip([0.2, 0.05, 0.02]) {
        assert!((now - start).abs() < 1e-6);
    }
    Ok(())
}

#[test]
fn weld_to_ground_carries_the_weight() -> Result<(), MbdError> {
    let system = MbdSystem {
        bodies: vec![
            body("base", [0.0; 3], true),
            body("a", [0.1, 0.0, 0.0], false),
        ],
        joints: vec![weld(Some(0), 1), weld(None, 1), pin(Some(0), 1)],
        ..MbdSystem::default()
    };
    let res = simulate_mbd(&system, 0.01, 20)?;
    let last = &res.steps[20];
    assert!((last.poses[1].trans[0] - 0.1).abs() < 1e-12);
    assert!(last.poses[1].trans[2].abs() < 1e-12);
    assert!((last.joint_reactions[0].force_n[2] - 2.0 * 9.80665).abs() < 1e-9);

    let mut bad = system.clone();
    bad.joints.push(weld(Some(1), 1));
    assert!(simulate_mbd(&bad, 0.01, 1).is_err());
    Ok(())
}

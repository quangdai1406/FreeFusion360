//! Rigid mate: full pose lock, honest conflicts, serialization and URDF export.

use std::f64::consts::PI;

use cadr::brep::TessellationLod;
use calibr_assembly::{
    AssemblyScene, AssemblySolveReport, ComponentDef, ComponentId, CotsMassOverride, InstanceId,
    InstanceNode, JointId, KinematicJoint, KinematicJointKind, MateFrame, MateId, MateKind,
    MateSolverConfig, MateSpec, MateStatus, PartMetadata, Se3, diagnose_mates,
    export_assembly_urdf, solve_assembly, solve_kinematic_motion,
};
use numr::dtype::DType;
use numr::runtime::Runtime;
use numr::runtime::cpu::{CpuDevice, CpuRuntime};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Vec3 = [f64; 3];

const Z: MateFrame = MateFrame {
    origin: [0.0; 3],
    axis: [0.0, 0.0, 1.0],
};
const DOWN: MateFrame = MateFrame {
    origin: [0.0; 3],
    axis: [0.0, 0.0, -1.0],
};

fn scene(poses: &[Se3]) -> AssemblyScene {
    let mut s = AssemblyScene::new();
    for (i, &local_se3) in poses.iter().enumerate() {
        s.add_component(ComponentDef {
            id: ComponentId(i as u64 + 1),
            meta: PartMetadata {
                part_number: "P".into(),
                name: "P".into(),
                revision: "A".into(),
                material: "Steel".into(),
                is_buy_cots: false,
                vendor_sku: None,
                bom_excluded: false,
            },
            solid: None,
            local_bbox: ([0.0; 3], [10.0; 3]),
            density_kg_m3: 7850.0,
            cots_mass_override: Some(CotsMassOverride {
                mass_kg: 1.0,
                centroid_mm: [5.0; 3],
                inertia_centroid_kg_mm2: [[20.0, 0.0, 0.0], [0.0, 20.0, 0.0], [0.0, 0.0, 20.0]],
            }),
            is_fastener: false,
        });
        s.add_instance(InstanceNode {
            id: InstanceId(i as u64 + 1),
            name: format!("L{}", i + 1),
            component: ComponentId(i as u64 + 1),
            parent: None,
            config_id: None,
            local_se3,
            grounded: i == 0,
            suppressed: false,
        });
    }
    s
}

fn mate(s: &mut AssemblyScene, a: u64, fa: MateFrame, b: u64, fb: MateFrame, kind: MateKind) {
    let id = s.mates.len() as u64 + 1;
    s.add_mate(MateSpec {
        id: MateId(id),
        name: format!("M{id}"),
        instance_a: InstanceId(a),
        frame_a: fa,
        instance_b: InstanceId(b),
        frame_b: fb,
        kind,
        enabled: true,
    });
}

fn solve(
    s: &mut AssemblyScene,
    dtype: DType,
) -> Result<AssemblySolveReport, calibr_assembly::AssemblyError> {
    let client = CpuRuntime::default_client(&CpuDevice::new());
    solve_assembly::<CpuRuntime>(s, &client, dtype, &MateSolverConfig::default())
}

fn pose(axis: Vec3, angle: f64, t: Vec3) -> Result<Se3, Box<dyn std::error::Error>> {
    Ok(Se3::translation(t).compose(&Se3::rotation_axis_angle(axis, angle)?))
}

fn gap(a: &Se3, b: &Se3) -> f64 {
    let mut worst = 0.0_f64;
    for i in 0..3 {
        worst = worst.max((a.trans[i] - b.trans[i]).abs());
        for j in 0..3 {
            worst = worst.max((a.rot[i][j] - b.rot[i][j]).abs());
        }
    }
    worst
}

fn world(s: &AssemblyScene, id: u64) -> Se3 {
    s.instances[&InstanceId(id)].local_se3
}

#[test]
fn rigid_locks_the_full_pose_from_any_start() -> TestResult {
    let axes = [
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 1.0, 0.0],
        [-0.3, 0.8, 0.5],
    ];
    for dtype in [DType::F64, DType::F32] {
        for axis in axes {
            for angle in [0.0, 1e-7, 0.4, PI / 2.0, 3.0, PI - 1e-9, PI, -2.5] {
                for t in [[0.0; 3], [120.0, -75.0, 340.0]] {
                    let base = pose([0.2, 0.9, -0.4], 1.1, [5.0, 6.0, 7.0])?;
                    let mut s = scene(&[base, base.compose(&pose(axis, angle, t)?)]);
                    mate(&mut s, 1, Z, 2, Z, MateKind::Rigid);
                    let rep = solve(&mut s, dtype)?;
                    assert!(rep.converged);
                    if dtype == DType::F64 {
                        assert_eq!((rep.remaining_dof, rep.redundant_equations), (0, 0));
                    }
                    let g = gap(&base, &world(&s, 2));
                    assert!(g < 2e-4, "{dtype:?} {axis:?} {angle} {t:?}: {g:e}");
                }
            }
        }
    }
    Ok(())
}

#[test]
fn rigid_chain_moves_as_one() -> TestResult {
    let step = MateFrame::new([10.0, 0.0, 3.0], [0.0, 1.0, 1.0])?;
    let mut s = scene(&[
        Se3::identity(),
        pose([1.0, 0.0, 0.0], PI, [50.0, 0.0, 0.0])?,
        pose([0.0, 1.0, 1.0], 2.0, [0.0, 90.0, 0.0])?,
        pose([0.0, 0.0, 1.0], PI, [0.0, 0.0, -80.0])?,
    ]);
    mate(&mut s, 1, Z, 2, Z, MateKind::Revolute);
    mate(&mut s, 2, step, 3, Z, MateKind::Rigid);
    mate(&mut s, 4, Z, 3, step, MateKind::Rigid);
    assert_eq!(solve(&mut s, DType::F64)?.remaining_dof, 1);
    let client = CpuRuntime::default_client(&CpuDevice::new());
    let frames = solve_kinematic_motion::<CpuRuntime>(
        &s,
        MateId(1),
        &[0.0, 0.5, 1.5, 2.5],
        &client,
        DType::F64,
        &MateSolverConfig::default(),
    )?;
    let rel = |s: &AssemblyScene, id| world(s, 2).inverse().compose(&world(s, id));
    for f in &frames {
        assert!(gap(&rel(&frames[0].scene, 3), &rel(&f.scene, 3)) < 1e-6);
        assert!(gap(&rel(&frames[0].scene, 4), &rel(&f.scene, 4)) < 1e-6);
    }
    assert!(gap(&world(&frames[0].scene, 4), &world(&frames[3].scene, 4)) > 1.0);
    Ok(())
}

#[test]
fn a_conflict_with_a_rigid_mate_is_an_error() -> TestResult {
    let kinds = [
        (MateKind::Coincident { flipped: true }, Z),
        (MateKind::Concentric { aligned: false }, Z),
        (MateKind::Revolute, DOWN),
        (MateKind::Slider, DOWN),
        (MateKind::Cylindrical, DOWN),
        (MateKind::Rigid, DOWN),
        (MateKind::Perpendicular, Z),
        (MateKind::Angle { angle_rad: PI }, Z),
        (
            MateKind::Distance {
                distance_mm: 2.0,
                flipped: false,
            },
            Z,
        ),
    ];
    for (kind, fb) in kinds {
        for start in [Se3::identity(), pose([1.0, 0.0, 0.0], PI, [9.0, 0.0, 4.0])?] {
            let mut s = scene(&[Se3::identity(), start]);
            mate(&mut s, 1, Z, 2, Z, MateKind::Rigid);
            mate(&mut s, 1, Z, 2, fb, kind);
            assert!(solve(&mut s, DType::F64).is_err(), "{kind:?}");
            assert_eq!(gap(&start, &world(&s, 2)), 0.0);

            let mut both = scene(&[Se3::identity(), Se3::identity()]);
            for node in both.instances.values_mut() {
                node.grounded = true;
            }
            both.mates = s.mates.clone();
            assert!(solve(&mut both, DType::F64).is_err(), "grounded {kind:?}");
        }
    }
    let mut s = scene(&[Se3::identity(), pose([1.0, 0.0, 0.0], PI, [0.0; 3])?]);
    mate(&mut s, 1, Z, 2, Z, MateKind::Rigid);
    for node in s.instances.values_mut() {
        node.grounded = true;
    }
    assert!(solve(&mut s, DType::F64).is_err());
    let poses = s.world_transforms()?;
    let d = &diagnose_mates(&s, &poses, 1e-3, 1e-2)[0];
    assert_eq!(d.status, MateStatus::Conflicting);
    assert!((d.angle_err_deg - 180.0).abs() < 1e-6);
    Ok(())
}

#[test]
fn rigid_agrees_with_mates_it_already_meets() -> TestResult {
    let mut s = scene(&[Se3::identity(), pose([1.0, 0.0, 0.0], PI, [9.0, 0.0, 4.0])?]);
    mate(&mut s, 1, Z, 2, Z, MateKind::Rigid);
    mate(&mut s, 1, Z, 2, Z, MateKind::Revolute);
    mate(&mut s, 1, Z, 2, Z, MateKind::Slider);
    let rep = solve(&mut s, DType::F64)?;
    assert_eq!((rep.remaining_dof, rep.redundant_equations), (0, 10));
    Ok(())
}

#[test]
fn rigid_survives_save_and_load() -> TestResult {
    assert_eq!(serde_json::to_string(&MateKind::Rigid)?, "\"Rigid\"");
    assert_eq!(
        serde_json::from_str::<MateKind>("\"Rigid\"")?,
        MateKind::Rigid
    );
    assert_eq!(serde_json::to_string(&MateKind::Slider)?, "\"Slider\"");
    Ok(())
}

fn joint(id: u64, parent: u64, child: u64, kind: KinematicJointKind) -> KinematicJoint {
    KinematicJoint {
        id: JointId(id),
        name: format!("J{id}"),
        parent: InstanceId(parent),
        child: InstanceId(child),
        origin_local_mm: [0.0; 3],
        axis_local: [0.0, 0.0, 1.0],
        kind,
    }
}

const SPIN: KinematicJointKind = KinematicJointKind::Continuous {
    effort: 1.0,
    velocity: 1.0,
};

#[test]
fn urdf_export_writes_a_fixed_joint() -> TestResult {
    let xml = |s: &AssemblyScene| {
        export_assembly_urdf(s, "bot", TessellationLod::Fine).map(|b| b.urdf_xml)
    };
    let lift = MateFrame::new([0.0, 0.0, 30.0], [0.0, 0.0, 1.0])?;
    let mut s = scene(&[Se3::identity(); 4]);
    mate(&mut s, 1, lift, 2, Z, MateKind::Rigid);
    assert!(xml(&s).is_err());
    solve(&mut s, DType::F64)?;
    let out = xml(&s)?;
    assert_eq!(out.matches("type=\"fixed\"").count(), 1, "{out}");
    assert!(out.contains("<parent link=\"L1\"") && out.contains("<child link=\"L2\""));
    assert!(
        out.contains("xyz=\"0 0 0.0299999") || out.contains("xyz=\"0 0 0.03"),
        "{out}"
    );

    mate(&mut s, 1, lift, 2, Z, MateKind::Rigid);
    assert_eq!(xml(&s)?.matches("type=\"fixed\"").count(), 1);

    let mut s = scene(&[Se3::identity(); 4]);
    mate(&mut s, 2, Z, 3, Z, MateKind::Rigid);
    mate(&mut s, 4, Z, 3, Z, MateKind::Rigid);
    mate(&mut s, 1, Z, 3, Z, MateKind::Rigid);
    assert_eq!(xml(&s)?.matches("type=\"fixed\"").count(), 3);
    s.add_joint(joint(1, 1, 2, SPIN));
    assert!(xml(&s).is_err());

    let mut s = scene(&[Se3::identity(); 4]);
    s.add_joint(joint(1, 1, 2, SPIN));
    mate(&mut s, 3, Z, 2, Z, MateKind::Rigid);
    let out = xml(&s)?;
    assert_eq!(out.matches("type=\"fixed\"").count(), 1);
    assert_eq!(out.matches("type=\"continuous\"").count(), 1);
    Ok(())
}

#[test]
fn rigid_pairs_and_chains_without_ground_solve() -> TestResult {
    let a = MateFrame::new([100.0, 50.0, 100.0], [0.0, 0.0, 1.0])?;
    let b = MateFrame::new([0.0, 50.0, 0.0], [0.0, 0.0, 1.0])?;
    let mut s = scene(&[
        Se3::identity(),
        Se3::translation([200.0, 100.0, 0.0]),
        Se3::rotation_axis_angle([1.0, 1.0, 0.0], PI)?,
    ]);
    for node in s.instances.values_mut() {
        node.grounded = false;
    }
    mate(&mut s, 1, a, 2, b, MateKind::Rigid);
    mate(&mut s, 2, a, 3, b, MateKind::Rigid);

    let report = solve(&mut s, DType::F64)?;
    assert!(report.converged);

    let worlds = s.world_transforms()?;
    assert!(
        diagnose_mates(&s, &worlds, 1e-6, 1e-4)
            .iter()
            .all(|d| d.status != MateStatus::Conflicting)
    );
    Ok(())
}

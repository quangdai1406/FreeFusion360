//! Safety gate runner tests for `calibr-cam`: pass, not-checked lathe operation and low rapid.

use calibr_cam::{
    CamError, CamProgram, Contour2dConfig, ContourSide, GateResult, LatheProfilePoint,
    LatheTurningConfig, MachiningPlane, PostDialect, PostTemplate, SafetyGateConfig,
    SafetyGateReport, StockSpec, ToolSpec, TriangleSurface, WorkCoordinateSystem,
    generate_contour_2d, generate_lathe_turning, run_safety_gates, run_safety_gates_with_template,
};

fn box_surface(max: [f64; 3]) -> Result<TriangleSurface, CamError> {
    let [x, y, z] = max;
    let positions = vec![
        [0.0, 0.0, 0.0],
        [x, 0.0, 0.0],
        [x, y, 0.0],
        [0.0, y, 0.0],
        [0.0, 0.0, z],
        [x, 0.0, z],
        [x, y, z],
        [0.0, y, z],
    ];
    let triangles = vec![
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ];
    TriangleSurface::new(positions, triangles)
}

fn contour_program(safe_z_mm: f64) -> Result<CamProgram, CamError> {
    let endmill = ToolSpec::flat_endmill(1, 6.0, 20.0, 10_000.0, 1_200.0, 300.0);
    let contour = generate_contour_2d(
        &endmill,
        &Contour2dConfig {
            name: "SAFE_CONTOUR".to_string(),
            profile_xy: vec![[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]],
            side: ContourSide::Outer,
            top_z_mm: 5.0,
            bottom_z_mm: 0.0,
            safe_z_mm,
            stepdown_mm: 5.0,
            lead_radius_mm: 2.0,
            stock_to_leave_mm: 0.0,
        },
    )?;
    Ok(CamProgram {
        program_number: 1001,
        name: "THREE_AXIS_SAFE".to_string(),
        wcs: WorkCoordinateSystem::default(),
        stock: StockSpec::BoxStock {
            min_mm: [0.0, 0.0, 0.0],
            max_mm: [20.0, 20.0, 5.0],
        },
        operations: vec![contour],
    })
}

fn config() -> SafetyGateConfig {
    SafetyGateConfig {
        dialect: PostDialect::Fanuc,
        min_rapid_z_mm: 10.0,
        gouge_tol_mm: 0.05,
        collision_tol_mm: 0.0,
        dexel_resolution_mm: 1.0,
        expect_indexed_planes: false,
    }
}

#[test]
fn gate_runner_passes_safe_contour_program() -> Result<(), CamError> {
    let program = contour_program(15.0)?;
    let target = box_surface([20.0, 20.0, 5.0])?;
    let report = run_safety_gates(&program, &target, &config())?;
    assert_eq!(report.lint_result, GateResult::Passed);
    assert_eq!(report.gouge_result, GateResult::Passed);
    assert_eq!(report.collisions.len(), 1);
    assert_eq!(report.collisions[0].1, GateResult::Passed);
    assert!(report.passed);
    Ok(())
}

#[test]
fn gate_runner_reports_not_checked_for_lathe_ops() -> Result<(), CamError> {
    let insert = ToolSpec::lathe_insert(4, 0.4, 1_800.0, 180.0);
    let lathe_op = generate_lathe_turning(
        &insert,
        &LatheTurningConfig {
            name: "SHAFT_TURN".to_string(),
            profile: vec![
                LatheProfilePoint {
                    z_mm: 0.0,
                    radius_mm: 10.0,
                },
                LatheProfilePoint {
                    z_mm: -25.0,
                    radius_mm: 10.0,
                },
            ],
            stock_radius_mm: 12.0,
            stock_z_min_mm: -30.0,
            stock_z_max_mm: 0.0,
            depth_of_cut_mm: 1.0,
            finish_allowance_mm: 0.5,
            retract_clearance_mm: 2.0,
            rough_feed_mm_min: 220.0,
            finish_feed_mm_min: 110.0,
        },
    )?;
    let program = CamProgram {
        program_number: 2001,
        name: "LATHE_SAFE".to_string(),
        wcs: WorkCoordinateSystem::default(),
        stock: StockSpec::CylinderStock {
            center_mm: [0.0, 0.0, -30.0],
            radius_mm: 12.0,
            height_mm: 30.0,
            axis: [0.0, 0.0, 1.0],
        },
        operations: vec![lathe_op],
    };
    let target = box_surface([20.0, 20.0, 5.0])?;
    let report = run_safety_gates(&program, &target, &config())?;
    assert!(matches!(
        report.collisions[0].1,
        GateResult::NotChecked { .. }
    ));
    assert!(matches!(report.gouge_result, GateResult::NotChecked { .. }));
    assert!(!report.passed);
    assert_unposted(&report);

    let mut kind_only = program.clone();
    kind_only.operations[0].plane = MachiningPlane::Xy;
    let mut mixed = program.clone();
    mixed.operations.extend(contour_program(15.0)?.operations);
    for other in [kind_only, mixed] {
        let report = run_safety_gates(&other, &target, &config())?;
        assert_unposted(&report);
        assert!(matches!(
            report.collisions[0].1,
            GateResult::NotChecked { .. }
        ));
    }
    Ok(())
}

fn assert_unposted(report: &SafetyGateReport) {
    assert!(report.gcode.is_empty());
    assert!(matches!(report.lint_result, GateResult::NotChecked { .. }));
    assert!(matches!(report.gouge_result, GateResult::NotChecked { .. }));
    assert!(matches!(report.uncut_result, GateResult::NotChecked { .. }));
    assert!(!report.lint.passed);
    assert!(report.rapids_unchecked);
    assert!(!report.passed);
}

#[test]
fn gate_runner_fails_when_rapid_is_below_min_z() -> Result<(), CamError> {
    let program = contour_program(8.0)?;
    let target = box_surface([20.0, 20.0, 5.0])?;
    let report = run_safety_gates(&program, &target, &config())?;
    assert_eq!(report.lint_result, GateResult::Failed);
    assert!(!report.passed);
    Ok(())
}

#[test]
fn gate_runner_reports_not_checked_when_target_does_not_overlap_stock() -> Result<(), CamError> {
    let program = contour_program(15.0)?;
    let far = TriangleSurface::new(
        vec![
            [100.0, 100.0, 0.0],
            [110.0, 100.0, 0.0],
            [100.0, 110.0, 0.0],
        ],
        vec![[0, 1, 2]],
    )?;
    let report = run_safety_gates(&program, &far, &config())?;
    assert!(matches!(report.gouge_result, GateResult::NotChecked { .. }));
    assert!(!report.passed);
    Ok(())
}

#[test]
fn gate_runner_fails_lint_for_template_without_spindle_stop() -> Result<(), CamError> {
    let base = include_str!("../posts/fanuc.post");
    let broken = base.replace("[spindle_off]\nM05\n", "[spindle_off]\n");
    let template = PostTemplate::parse("no_m05", PostDialect::Fanuc, &broken)?;
    let program = contour_program(15.0)?;
    let target = box_surface([20.0, 20.0, 5.0])?;
    let report = run_safety_gates_with_template(&program, &target, &config(), &template)?;
    assert_eq!(report.lint_result, GateResult::Failed);
    assert!(!report.passed);
    Ok(())
}

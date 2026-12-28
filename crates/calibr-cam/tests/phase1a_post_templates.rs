//! Post-processor golden output tests for `calibr-cam`: byte-exact G-code for each dialect.

use std::fs;
use std::path::PathBuf;

use cadr::brep::{TessellationLod, make_sphere};
use calibr_cam::{
    AdaptivePocketConfig, CamError, CamProgram, Contour2dConfig, ContourSide, DrillCycleConfig,
    DrillHole, LatheProfilePoint, LatheTurningConfig, MachiningPlane, OperationKind,
    ParallelFinishConfig, PostDialect, PostTemplate, StockSpec, ToolSpec, TriangleSurface,
    WorkCoordinateSystem, WorkOffset, generate_adaptive_pocket, generate_contour_2d,
    generate_drill_cycles, generate_lathe_turning, generate_parallel_surface_finish,
    lint_gcode_safety, post_process_gcode, post_process_with_template,
};

const DIALECTS: [(PostDialect, &str); 5] = [
    (PostDialect::Fanuc, "fanuc"),
    (PostDialect::Haas, "haas"),
    (PostDialect::Siemens, "siemens"),
    (PostDialect::LinuxCnc, "linuxcnc"),
    (PostDialect::Grbl, "grbl"),
];

fn three_axis_safe() -> Result<CamProgram, CamError> {
    let endmill = ToolSpec::flat_endmill(1, 6.0, 20.0, 10_000.0, 1_200.0, 300.0);
    let contour = generate_contour_2d(
        &endmill,
        &Contour2dConfig {
            name: "SAFE_CONTOUR".to_string(),
            profile_xy: vec![[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]],
            side: ContourSide::Outer,
            top_z_mm: 5.0,
            bottom_z_mm: 0.0,
            safe_z_mm: 15.0,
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

fn bracket() -> Result<CamProgram, CamError> {
    let endmill = ToolSpec::flat_endmill(1, 6.0, 24.0, 12_000.0, 1_500.0, 350.0);
    let drill = ToolSpec::twist_drill(2, 6.0, 30.0, 3_200.0, 220.0);
    let pocket_op = generate_adaptive_pocket(
        &endmill,
        &AdaptivePocketConfig {
            name: "BRACKET POCKET".to_string(),
            boundary_xy: vec![[20.0, 15.0], [60.0, 15.0], [60.0, 45.0], [20.0, 45.0]],
            top_z_mm: 20.0,
            bottom_z_mm: 10.0,
            safe_z_mm: 30.0,
            stepover_mm: 2.5,
            stepdown_mm: 5.0,
            stock_to_leave_mm: 0.0,
            trochoidal_pitch_mm: Some(6.0),
        },
    )?;
    let contour_op = generate_contour_2d(
        &endmill,
        &Contour2dConfig {
            name: "BRACKET OUTER CONTOUR".to_string(),
            profile_xy: vec![[0.0, 0.0], [80.0, 0.0], [80.0, 60.0], [0.0, 60.0]],
            side: ContourSide::Outer,
            top_z_mm: 20.0,
            bottom_z_mm: 0.0,
            safe_z_mm: 30.0,
            stepdown_mm: 10.0,
            lead_radius_mm: 4.0,
            stock_to_leave_mm: 0.0,
        },
    )?;
    let drill_op = generate_drill_cycles(
        &drill,
        &DrillCycleConfig {
            name: "MOUNTING HOLES PECK".to_string(),
            holes: vec![
                DrillHole {
                    center_xy: [10.0, 10.0],
                    top_z_mm: 20.0,
                    depth_mm: 20.0,
                },
                DrillHole {
                    center_xy: [70.0, 50.0],
                    top_z_mm: 20.0,
                    depth_mm: 20.0,
                },
            ],
            safe_z_mm: 30.0,
            retract_clearance_mm: 2.0,
            peck_depth_mm: Some(4.0),
        },
    )?;
    Ok(CamProgram {
        program_number: 1001,
        name: "MACHINED BRACKET".to_string(),
        wcs: WorkCoordinateSystem {
            offset: WorkOffset::G54,
            origin_mm: [0.0, 0.0, 0.0],
            orientation_deg: [0.0, 0.0, 0.0],
        },
        stock: StockSpec::BoxStock {
            min_mm: [-6.0, -6.0, 0.0],
            max_mm: [86.0, 66.0, 20.0],
        },
        operations: vec![pocket_op, contour_op, drill_op],
    })
}

fn five_axis_dome() -> Result<CamProgram, CamError> {
    let (sphere_model, sphere_solid) = make_sphere(20.0)?;
    let dome_surface =
        TriangleSurface::from_brep_solid(&sphere_model, sphere_solid, TessellationLod::Fine)?;
    let ball_mill = ToolSpec::ball_endmill(3, 6.0, 20.0, 16_000.0, 1_800.0, 400.0);
    let finish_op = generate_parallel_surface_finish(
        &ball_mill,
        &dome_surface,
        &ParallelFinishConfig {
            name: "FIVE AXIS DOME FINISH".to_string(),
            stepover_mm: 2.0,
            sample_step_mm: 1.5,
            scan_angle_deg: 0.0,
            safe_z_mm: 30.0,
            stock_to_leave_mm: 0.0,
            lead_angle_deg: 8.0,
            tilt_angle_deg: 4.0,
            five_axis_normal_follow: true,
            min_z_mm: Some(0.0),
        },
    )?;
    Ok(CamProgram {
        program_number: 2002,
        name: "FIVE AXIS DOME".to_string(),
        wcs: WorkCoordinateSystem::default(),
        stock: StockSpec::BoxStock {
            min_mm: [-22.0, -22.0, 0.0],
            max_mm: [22.0, 22.0, 22.0],
        },
        operations: vec![finish_op],
    })
}

fn lathe_stepped_shaft() -> Result<CamProgram, CamError> {
    let insert = ToolSpec::lathe_insert(4, 0.4, 1_800.0, 180.0);
    let profile = [
        (0.0, 10.0),
        (-25.0, 10.0),
        (-25.0, 15.0),
        (-55.0, 15.0),
        (-55.0, 20.0),
        (-80.0, 20.0),
    ]
    .into_iter()
    .map(|(z_mm, radius_mm)| LatheProfilePoint { z_mm, radius_mm })
    .collect();
    let lathe_op = generate_lathe_turning(
        &insert,
        &LatheTurningConfig {
            name: "STEPPED SHAFT OD TURN".to_string(),
            profile,
            stock_radius_mm: 22.0,
            stock_z_min_mm: -85.0,
            stock_z_max_mm: 0.0,
            depth_of_cut_mm: 2.0,
            finish_allowance_mm: 0.5,
            retract_clearance_mm: 2.0,
            rough_feed_mm_min: 220.0,
            finish_feed_mm_min: 110.0,
        },
    )?;
    Ok(CamProgram {
        program_number: 3003,
        name: "STEPPED SHAFT".to_string(),
        wcs: WorkCoordinateSystem::default(),
        stock: StockSpec::CylinderStock {
            center_mm: [0.0, 0.0, -85.0],
            radius_mm: 22.0,
            height_mm: 85.0,
            axis: [0.0, 0.0, 1.0],
        },
        operations: vec![lathe_op],
    })
}

fn inner_contour_and_spot() -> Result<CamProgram, CamError> {
    let endmill = ToolSpec::flat_endmill(5, 6.0, 20.0, 10_000.0, 1_200.0, 300.0);
    let drill = ToolSpec::twist_drill(6, 5.0, 25.0, 3_600.0, 200.0);
    let inner_op = generate_contour_2d(
        &endmill,
        &Contour2dConfig {
            name: "INNER WINDOW CONTOUR".to_string(),
            profile_xy: vec![[10.0, 10.0], [50.0, 10.0], [50.0, 40.0], [10.0, 40.0]],
            side: ContourSide::Inner,
            top_z_mm: 15.0,
            bottom_z_mm: 5.0,
            safe_z_mm: 25.0,
            stepdown_mm: 5.0,
            lead_radius_mm: 3.0,
            stock_to_leave_mm: 0.0,
        },
    )?;
    let spot_op = generate_drill_cycles(
        &drill,
        &DrillCycleConfig {
            name: "SPOT DRILL HOLES".to_string(),
            holes: vec![DrillHole {
                center_xy: [30.0, 25.0],
                top_z_mm: 15.0,
                depth_mm: 4.0,
            }],
            safe_z_mm: 25.0,
            retract_clearance_mm: 2.0,
            peck_depth_mm: None,
        },
    )?;
    Ok(CamProgram {
        program_number: 4004,
        name: "INNER CONTOUR AND SPOT".to_string(),
        wcs: WorkCoordinateSystem {
            offset: WorkOffset::G56,
            origin_mm: [100.0, 50.0, 0.0],
            orientation_deg: [0.0, 0.0, 0.0],
        },
        stock: StockSpec::BoxStock {
            min_mm: [0.0, 0.0, 0.0],
            max_mm: [60.0, 50.0, 15.0],
        },
        operations: vec![inner_op, spot_op],
    })
}

fn programs() -> Result<Vec<(&'static str, CamProgram)>, CamError> {
    Ok(vec![
        ("three_axis_safe", three_axis_safe()?),
        ("bracket", bracket()?),
        ("five_axis_dome", five_axis_dome()?),
        ("inner_contour_and_spot", inner_contour_and_spot()?),
    ])
}

fn golden_path(dialect: &str, program: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join(format!("{dialect}_{program}.nc"))
}

#[test]
fn every_dialect_and_entry_point_refuses_lathe_operations() -> Result<(), CamError> {
    let lathe = lathe_stepped_shaft()?;
    let mut mixed = three_axis_safe()?;
    mixed.operations.extend(lathe.operations.clone());
    let mut plane_only = three_axis_safe()?;
    plane_only.operations[0].plane = MachiningPlane::Xz;
    let mut kind_only = three_axis_safe()?;
    kind_only.operations[0].kind = OperationKind::LatheTurning;
    for program in [lathe, mixed, plane_only, kind_only] {
        for (dialect, dialect_name) in DIALECTS {
            for result in [
                post_process_gcode(&program, dialect),
                post_process_with_template(&program, &PostTemplate::builtin(dialect)),
            ] {
                assert!(
                    matches!(&result, Err(e) if e.to_string().contains(
                        "lathe output not checked: this post writes G17 XY operations only"
                    )),
                    "{dialect_name} {result:?}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn current_post_output_matches_golden_bytes() -> Result<(), Box<dyn std::error::Error>> {
    let write = std::env::var_os("CALIBR_WRITE_GOLDEN").is_some();
    let mut checked = 0_usize;
    for (program_name, program) in programs()? {
        for (dialect, dialect_name) in DIALECTS {
            let gcode = post_process_gcode(&program, dialect)?;
            let path = golden_path(dialect_name, program_name);
            if write {
                fs::write(&path, gcode.as_bytes())?;
            }
            let golden = fs::read(&path)?;
            assert_eq!(
                gcode.as_bytes(),
                golden.as_slice(),
                "{dialect_name} {program_name} differs from {}",
                path.display()
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 20);
    Ok(())
}

#[test]
fn builtin_templates_match_golden_bytes() -> Result<(), Box<dyn std::error::Error>> {
    let mut checked = 0_usize;
    for (program_name, program) in programs()? {
        for (dialect, dialect_name) in DIALECTS {
            let gcode = post_process_with_template(&program, &PostTemplate::builtin(dialect))?;
            let golden = fs::read(golden_path(dialect_name, program_name))?;
            assert_eq!(
                gcode.as_bytes(),
                golden.as_slice(),
                "{dialect_name} {program_name}"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 20);
    Ok(())
}

#[test]
fn custom_template_without_m05_fails_lint() -> Result<(), CamError> {
    let base = include_str!("../posts/fanuc.post");
    let broken = base.replace("[spindle_off]\nM05\n", "[spindle_off]\n");
    assert_ne!(base, broken);
    let template = PostTemplate::parse("no_m05", PostDialect::Fanuc, &broken)?;
    let text = post_process_with_template(&three_axis_safe()?, &template)?;
    let report = lint_gcode_safety(&text, 0.0, false)?;
    assert!(report.missing_spindle_stop);
    assert!(!report.passed);
    Ok(())
}

#[test]
fn template_parse_rejects_unknown_block_field_and_missing_block() {
    let base = include_str!("../posts/fanuc.post");
    assert!(
        PostTemplate::parse("t", PostDialect::Fanuc, &format!("{base}[bogus]\nM00\n")).is_err()
    );
    assert!(
        PostTemplate::parse(
            "t",
            PostDialect::Fanuc,
            &base.replace("S{rpm} M03", "S{speed} M03")
        )
        .is_err()
    );
    assert!(PostTemplate::parse("t", PostDialect::Fanuc, "[header]\n%\n").is_err());
}

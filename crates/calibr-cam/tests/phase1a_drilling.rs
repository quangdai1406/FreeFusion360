//! Drilling cycle tests: chip break, tap, bore and fine bore.

use calibr_cam::{BrepHoleFeature, ToolLibrary, drill_cycle_for_hole};
use calibr_cam::{
    CamError, CamProgram, DrillCycleConfig, DrillCycleKind, DrillHole, GateResult,
    IndexedOperation, IndexedWorkPlane, PostDialect, SafetyGateConfig, StockSpec, ToolKind,
    ToolMove, ToolSpec, ToolpathOperation, WorkCoordinateSystem, build_indexed_world_operations,
    generate_hole_cycle, lint_gcode_safety, post_process_gcode,
};
use calibr_cam::{TriangleSurface, run_safety_gates};

fn tap_tool() -> Result<ToolSpec, CamError> {
    ToolSpec::builder(ToolKind::Tap)
        .id(5)
        .diameter_mm(6.0)
        .flute_length_mm(20.0)
        .thread_pitch_mm(1.0)
        .rpm(500.0)
        .feed_mm_min(500.0)
        .plunge_mm_min(500.0)
        .validate()
}

fn drill_tool() -> ToolSpec {
    ToolSpec::twist_drill(1, 6.0, 20.0, 500.0, 500.0)
}

fn bore_tool() -> ToolSpec {
    ToolSpec::flat_endmill(2, 6.0, 20.0, 500.0, 500.0, 500.0)
}

fn holes(tool: &ToolSpec, cycle: DrillCycleKind) -> Result<ToolpathOperation, CamError> {
    let hole = |x| DrillHole {
        center_xy: [x, 10.0],
        top_z_mm: 10.0,
        depth_mm: 8.0,
    };
    generate_hole_cycle(
        tool,
        &DrillCycleConfig {
            name: "HOLES".to_string(),
            holes: vec![hole(10.0), hole(20.0)],
            peck_depth_mm: None,
            retract_clearance_mm: 2.0,
            safe_z_mm: 20.0,
        },
        cycle,
    )
}

fn program(op: ToolpathOperation) -> CamProgram {
    CamProgram {
        program_number: 1001,
        name: "DRILL".to_string(),
        wcs: WorkCoordinateSystem::default(),
        stock: StockSpec::BoxStock {
            min_mm: [0.0, 0.0, 0.0],
            max_mm: [30.0, 20.0, 10.0],
        },
        operations: vec![op],
    }
}

#[test]
fn tap_cycle_feed_equals_rpm_times_pitch() -> Result<(), CamError> {
    let cycle = DrillCycleKind::Tap {
        pitch_mm: 1.0,
        rigid: false,
    };
    let code = post_process_gcode(&program(holes(&tap_tool()?, cycle)?), PostDialect::Fanuc)?;
    assert!(
        code.contains("G84 G98 X10.000 Y10.000 Z2.000 R12.000 F500.0"),
        "{code}"
    );
    let mut slow = holes(&tap_tool()?, cycle)?;
    for mv in &mut slow.moves {
        if let ToolMove::DrillCycle { feed_mm_min, .. } = mv {
            *feed_mm_min = 200.0;
        }
    }
    assert!(post_process_gcode(&program(slow), PostDialect::Fanuc).is_err());
    let wrong_pitch = DrillCycleKind::Tap {
        pitch_mm: 0.8,
        rigid: false,
    };
    assert!(holes(&tap_tool()?, wrong_pitch).is_err());
    assert!(holes(&drill_tool(), cycle).is_err());
    Ok(())
}

#[test]
fn chip_break_and_bore_cycles_post_on_fanuc_and_haas() -> Result<(), CamError> {
    let cases = [
        (DrillCycleKind::ChipBreak { q_mm: 1.5 }, "G73", "Q1.500"),
        (
            DrillCycleKind::Bore {
                dwell_s: None,
                spindle_stop: false,
            },
            "G85",
            "",
        ),
        (
            DrillCycleKind::Bore {
                dwell_s: None,
                spindle_stop: true,
            },
            "G86",
            "",
        ),
        (DrillCycleKind::FineBore { shift_mm: 0.2 }, "G76", "Q0.200"),
    ];
    for dialect in [PostDialect::Fanuc, PostDialect::Haas] {
        for (cycle, code_word, q_word) in cases {
            let tool = match cycle {
                DrillCycleKind::ChipBreak { .. } => drill_tool(),
                _ => bore_tool(),
            };
            let code = post_process_gcode(&program(holes(&tool, cycle)?), dialect)?;
            let line = code.lines().find(|l| l.starts_with(code_word));
            assert!(line.is_some_and(|l| l.contains(q_word)), "{code}");
            assert!(code.contains("G80"));
            assert!(lint_gcode_safety(&code, 12.0, false)?.passed, "{code}");
        }
    }
    Ok(())
}

#[test]
fn grbl_expands_tap_cycle_or_rejects_it_with_clear_error() -> Result<(), CamError> {
    let tap = DrillCycleKind::Tap {
        pitch_mm: 1.0,
        rigid: false,
    };
    for dialect in [
        PostDialect::Grbl,
        PostDialect::LinuxCnc,
        PostDialect::Siemens,
    ] {
        let result = post_process_gcode(&program(holes(&tap_tool()?, tap)?), dialect);
        assert!(
            matches!(&result, Err(e) if e.to_string().contains("tap")),
            "{dialect:?}: {result:?}"
        );
    }
    Ok(())
}

#[test]
fn rigid_tap_and_bore_dwell_are_rejected() -> Result<(), CamError> {
    let rigid = DrillCycleKind::Tap {
        pitch_mm: 1.0,
        rigid: true,
    };
    assert!(post_process_gcode(&program(holes(&tap_tool()?, rigid)?), PostDialect::Fanuc).is_err());
    let dwell = DrillCycleKind::Bore {
        dwell_s: Some(1.0),
        spindle_stop: false,
    };
    assert!(post_process_gcode(&program(holes(&bore_tool(), dwell)?), PostDialect::Fanuc).is_err());
    Ok(())
}

#[test]
fn lint_counts_g73_g84_g85_g86_g76_as_cutting_moves() -> Result<(), CamError> {
    for code_word in ["G73", "G84", "G85", "G86", "G76"] {
        let code = format!(
            "G90 G21\nG28 G91 Z0.000\nG90\nG00 X0 Y0 Z20.000\n{code_word} G98 X10 Y10 Z2 R12 Q1 F100\nG80\nM30\n"
        );
        let report = lint_gcode_safety(&code, 12.0, false)?;
        assert_eq!(report.spindle_off_cut_count, 1, "{code_word}");
    }
    Ok(())
}

#[test]
fn indexed_planes_reject_cycles_they_cannot_expand() -> Result<(), CamError> {
    let tap = DrillCycleKind::Tap {
        pitch_mm: 1.0,
        rigid: false,
    };
    let tilted = IndexedOperation {
        workplane: IndexedWorkPlane::top(),
        local_operation: holes(&tap_tool()?, tap)?,
        clearance_sphere_radius_mm: 100.0,
    };
    let result = build_indexed_world_operations(&[tilted], [0.0, 0.0, 0.0]);
    assert!(
        matches!(&result, Err(e) if e.to_string().contains("cycle")),
        "{result:?}"
    );
    Ok(())
}

fn floor_surface(max: [f64; 2]) -> Result<TriangleSurface, CamError> {
    let [x, y] = max;
    TriangleSurface::new(
        vec![[0.0, 0.0, 2.0], [x, 0.0, 2.0], [x, y, 2.0], [0.0, y, 2.0]],
        vec![[0, 1, 2], [0, 2, 3]],
    )
}

#[test]
fn hole_cycles_cut_cleanly_but_leave_the_floor_uncut() -> Result<(), CamError> {
    let cfg = SafetyGateConfig {
        dialect: PostDialect::Fanuc,
        min_rapid_z_mm: 12.0,
        gouge_tol_mm: 0.05,
        collision_tol_mm: 0.05,
        dexel_resolution_mm: 0.5,
        expect_indexed_planes: false,
    };
    let tap = DrillCycleKind::Tap {
        pitch_mm: 1.0,
        rigid: false,
    };
    let chip_break = DrillCycleKind::ChipBreak { q_mm: 1.5 };
    for size in [[30.0, 20.0], [50.0, 30.0], [40.0, 60.0]] {
        for op in [holes(&tap_tool()?, tap)?, holes(&drill_tool(), chip_break)?] {
            let mut part = program(op);
            part.stock = StockSpec::BoxStock {
                min_mm: [0.0, 0.0, 0.0],
                max_mm: [size[0], size[1], 10.0],
            };
            let report = run_safety_gates(&part, &floor_surface(size)?, &cfg)?;
            assert_eq!(report.lint_result, GateResult::Passed, "{report:?}");
            assert_eq!(report.gouge_result, GateResult::Passed, "{report:?}");
            assert!(
                report
                    .collisions
                    .iter()
                    .all(|(_, result, _)| *result == GateResult::Passed),
                "{report:?}"
            );
            assert!(report.flute_overruns.is_empty(), "{report:?}");
            assert_eq!(report.uncut_result, GateResult::Failed, "{report:?}");
            assert!(!report.passed, "{report:?}");
        }
    }
    Ok(())
}

fn brep_hole(diameter_mm: f64) -> BrepHoleFeature {
    BrepHoleFeature {
        center_xy: [10.0, 12.5],
        diameter_mm,
        top_z_mm: 10.0,
        depth_mm: 8.0,
        obstructed: false,
    }
}

fn twist(id: u32, diameter_mm: f64, flute_mm: f64) -> ToolSpec {
    ToolSpec::twist_drill(id, diameter_mm, flute_mm, 500.0, 500.0)
}

fn refusal(hole: &BrepHoleFeature, tools: &ToolLibrary) -> Result<String, String> {
    match drill_cycle_for_hole(hole, tools) {
        Ok(steps) => Err(format!("{hole:?} accepted: {steps:?}")),
        Err(err) => Ok(err.to_string()),
    }
}

#[test]
fn a_brep_hole_gets_one_unaltered_twist_drill_and_a_peck() -> Result<(), CamError> {
    let tap = ToolSpec::builder(ToolKind::Tap)
        .id(1)
        .diameter_mm(5.0)
        .flute_length_mm(20.0)
        .thread_pitch_mm(0.8)
        .rpm(500.0)
        .feed_mm_min(400.0)
        .plunge_mm_min(400.0)
        .validate()?;
    let sizes = [(4.134, 6.201), (4.2, 6.3), (1.0, 2.0), (6.0, 9.0)];
    for (diameter, q_mm) in sizes {
        let drill = twist(7, diameter, 8.0);
        let tools = ToolLibrary::new(vec![tap.clone(), drill.clone()])?;
        let steps = drill_cycle_for_hole(&brep_hole(diameter), &tools)?;
        let [(tool, DrillCycleKind::Peck { q_mm: q })] = steps.as_slice() else {
            return Err(CamError::InvalidParameter(format!("{steps:?}")));
        };
        assert_eq!(tool, &drill);
        assert!((q - q_mm).abs() < 1.0e-9, "{q}");
    }
    Ok(())
}

#[test]
fn only_an_exact_long_enough_twist_drill_is_chosen_by_lowest_id() -> Result<(), CamError> {
    let spot = ToolSpec::builder(ToolKind::SpotDrill)
        .id(1)
        .diameter_mm(6.0)
        .flute_length_mm(20.0)
        .point_angle_deg(90.0)
        .rpm(500.0)
        .feed_mm_min(500.0)
        .plunge_mm_min(500.0)
        .validate()?;
    let mill = ToolSpec::flat_endmill(2, 6.0, 20.0, 500.0, 500.0, 500.0);
    let wrong = [
        spot,
        mill,
        twist(3, 5.998, 20.0),
        twist(4, 6.002, 20.0),
        twist(5, 6.0, 7.999),
    ];
    let none = ToolLibrary::new(wrong.to_vec())?;
    let message = refusal(&brep_hole(6.0), &none).map_err(CamError::InvalidParameter)?;
    for part in ["D6 mm", "X10", "Y12.5", "no twist drill"] {
        assert!(message.contains(part), "{message}");
    }
    let mut all = wrong.to_vec();
    all.extend([twist(9, 6.0, 30.0), twist(8, 6.0005, 8.0)]);
    let steps = drill_cycle_for_hole(&brep_hole(6.0), &ToolLibrary::new(all)?)?;
    assert_eq!(steps.iter().map(|s| s.0.id).collect::<Vec<_>>(), [8]);
    Ok(())
}

#[test]
fn obstructed_tiny_and_non_finite_holes_are_refused_with_a_reason() -> Result<(), CamError> {
    let tools = ToolLibrary::new(vec![
        twist(1, 6.0, 20.0),
        twist(2, 0.2, 20.0),
        twist(3, 0.1, 20.0),
    ])?;
    let good = brep_hole(6.0);
    let mut bad = vec![
        BrepHoleFeature {
            obstructed: true,
            ..good
        },
        brep_hole(0.2),
        brep_hole(0.1),
        brep_hole(0.0),
        brep_hole(-6.0),
        brep_hole(f64::NAN),
        brep_hole(f64::INFINITY),
    ];
    for value in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        bad.push(BrepHoleFeature {
            depth_mm: value,
            ..good
        });
    }
    for value in [f64::NAN, f64::NEG_INFINITY] {
        bad.push(BrepHoleFeature {
            top_z_mm: value,
            ..good
        });
        bad.push(BrepHoleFeature {
            center_xy: [value, 12.5],
            ..good
        });
        bad.push(BrepHoleFeature {
            center_xy: [10.0, value],
            ..good
        });
    }
    for hole in bad {
        let message = refusal(&hole, &tools).map_err(CamError::InvalidParameter)?;
        let [x, y] = hole.center_xy;
        for part in [
            format!("D{} mm", hole.diameter_mm),
            format!("X{x} Y{y}"),
            "is not drilled: ".to_string(),
        ] {
            assert!(message.contains(&part), "{message}");
        }
    }
    Ok(())
}

#[test]
fn an_accepted_brep_hole_posts_g83_to_its_true_depth() -> Result<(), CamError> {
    for (depth_mm, z_word) in [(8.0, "Z2.000"), (0.3, "Z9.700")] {
        let hole = BrepHoleFeature {
            depth_mm,
            ..brep_hole(6.0)
        };
        let tools = ToolLibrary::new(vec![drill_tool()])?;
        for (tool, cycle) in drill_cycle_for_hole(&hole, &tools)? {
            let cfg = DrillCycleConfig {
                name: "HOLE".to_string(),
                holes: vec![DrillHole {
                    center_xy: hole.center_xy,
                    top_z_mm: hole.top_z_mm,
                    depth_mm: hole.depth_mm,
                }],
                peck_depth_mm: None,
                retract_clearance_mm: 2.0,
                safe_z_mm: 20.0,
            };
            let op = generate_hole_cycle(&tool, &cfg, cycle)?;
            let code = post_process_gcode(&program(op), PostDialect::Fanuc)?;
            let line = code.lines().find(|l| l.starts_with("G83"));
            assert!(
                line.is_some_and(|l| l.contains(z_word) && l.contains("Q9.000")),
                "{code}"
            );
        }
    }
    Ok(())
}

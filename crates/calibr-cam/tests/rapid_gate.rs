//! No rapid may enter material still present at that moment.

use calibr_cam::{
    AdaptivePocketConfig, CamError, CamProgram, DrillCycleConfig, DrillHole, FaceConfig,
    MachiningPlane, OperationKind, PostDialect, RapidCheck, SafetyGateConfig, StockSpec, ToolMove,
    ToolSpec, ToolpathOperation, TriangleSurface, WorkCoordinateSystem, build_setup_sheet,
    check_program_rapids, generate_adaptive_pocket, generate_drill_cycles, generate_face,
    rapid_refusal_lines, run_safety_gates,
};

const Z: [f64; 3] = [0.0, 0.0, 1.0];

fn stock(top: f64) -> StockSpec {
    StockSpec::BoxStock {
        min_mm: [0.0, 0.0, 0.0],
        max_mm: [40.0, 40.0, top],
    }
}

fn mill() -> ToolSpec {
    ToolSpec::flat_endmill(1, 6.0, 20.0, 8000.0, 600.0, 200.0)
}

fn pocket(stepdown: f64) -> Result<ToolpathOperation, CamError> {
    generate_adaptive_pocket(
        &mill(),
        &AdaptivePocketConfig {
            name: "Pocket".to_string(),
            boundary_xy: vec![[10.0, 10.0], [30.0, 10.0], [30.0, 30.0], [10.0, 30.0]],
            top_z_mm: 10.0,
            bottom_z_mm: 5.0,
            safe_z_mm: 25.0,
            stepover_mm: 2.4,
            stepdown_mm: stepdown,
            stock_to_leave_mm: 0.0,
            trochoidal_pitch_mm: None,
        },
    )
}

fn drill() -> Result<ToolpathOperation, CamError> {
    let holes = [[10.0, 20.0], [30.0, 20.0]]
        .into_iter()
        .map(|center_xy| DrillHole {
            center_xy,
            top_z_mm: 10.0,
            depth_mm: 6.0,
        })
        .collect();
    generate_drill_cycles(
        &ToolSpec::twist_drill(2, 5.0, 30.0, 3000.0, 150.0),
        &DrillCycleConfig {
            name: "Drill".to_string(),
            holes,
            safe_z_mm: 25.0,
            retract_clearance_mm: 2.0,
            peck_depth_mm: Some(3.0),
        },
    )
}

fn face(top: f64) -> Result<ToolpathOperation, CamError> {
    generate_face(
        &ToolSpec::flat_endmill(3, 10.0, 20.0, 8000.0, 600.0, 200.0),
        &FaceConfig {
            name: "Face".to_string(),
            min_xy: [0.0, 0.0],
            max_xy: [40.0, 40.0],
            top_z_mm: top,
            bottom_z_mm: 10.0,
            stepdown_mm: 3.0,
            stepover_mm: 5.0,
            safe_z_mm: 25.0,
        },
    )
}

fn hand(name: &str, moves: Vec<ToolMove>) -> ToolpathOperation {
    ToolpathOperation {
        name: name.to_string(),
        kind: OperationKind::AdaptivePocket,
        plane: MachiningPlane::Xy,
        tool: mill(),
        coolant: false,
        safe_z_mm: 25.0,
        moves,
        stock_to_leave_mm: 0.0,
    }
}

fn rapid(x: f64, y: f64, z: f64) -> ToolMove {
    ToolMove::Rapid {
        target: [x, y, z],
        axis: Z,
    }
}

fn feed(x: f64, y: f64, z: f64) -> ToolMove {
    ToolMove::Linear {
        target: [x, y, z],
        feed_mm_min: 200.0,
        axis: Z,
    }
}

fn check(top: f64, ops: &[ToolpathOperation]) -> Result<RapidCheck, CamError> {
    check_program_rapids(&stock(top), ops, 1.0)
}

#[test]
fn pocket_under_tall_stock_is_refused_and_fails_the_gates() -> Result<(), CamError> {
    let program = CamProgram {
        program_number: 1,
        name: "p".to_string(),
        wcs: WorkCoordinateSystem::default(),
        stock: stock(13.0),
        operations: vec![pocket(5.0)?],
    };
    let target = TriangleSurface::new(
        vec![[0.0, 0.0, 0.0], [40.0, 0.0, 0.0], [0.0, 40.0, 0.0]],
        vec![[0, 1, 2]],
    )?;
    let cfg = SafetyGateConfig {
        dialect: PostDialect::Fanuc,
        min_rapid_z_mm: 13.0,
        gouge_tol_mm: 0.05,
        collision_tol_mm: 0.0,
        dexel_resolution_mm: 1.0,
        expect_indexed_planes: false,
    };
    let report = run_safety_gates(&program, &target, &cfg)?;
    assert!(!report.passed);
    let sheet = build_setup_sheet(&program, &report)?.to_text();
    assert!(
        sheet.contains("FAILED: rapid into stock in 'Pocket'"),
        "{sheet}"
    );
    let lines = rapid_refusal_lines(&report.rapid_hits);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains("'Pocket' at X"), "{}", lines[0]);
    assert!(lines[0].contains("2.000 mm deep"), "{}", lines[0]);
    Ok(())
}

#[test]
fn drill_is_refused_at_the_r_plane_approach() -> Result<(), CamError> {
    let found = check(12.5, &[drill()?])?;
    assert!(found.hits.iter().any(|h| h.tip_z == 12.0));
    assert!(found.hits.iter().all(|h| h.tip_z < 25.0));
    assert!(check(12.0, &[drill()?])?.hits.is_empty());
    assert!(!check(12.01, &[drill()?])?.hits.is_empty());
    Ok(())
}

#[test]
fn facing_counts_only_before_the_operation() -> Result<(), CamError> {
    for op in [pocket(5.0)?, drill()?] {
        assert!(check(13.0, &[face(13.0)?, op.clone()])?.hits.is_empty());
        let late = check(13.0, &[op.clone(), face(13.0)?])?;
        assert!(late.hits.iter().any(|h| h.op == op.name));
    }
    Ok(())
}

#[test]
fn touching_is_allowed_and_a_hundredth_below_is_not() -> Result<(), CamError> {
    assert!(check(11.0, &[pocket(5.0)?])?.hits.is_empty());
    assert!(!check(11.01, &[pocket(5.0)?])?.hits.is_empty());
    Ok(())
}

#[test]
fn retracts_air_and_cut_through_cells_are_accepted() -> Result<(), CamError> {
    assert_eq!(check(11.0, &[pocket(2.0)?])?, RapidCheck::default());
    assert_eq!(check(11.0, &[drill()?, drill()?])?, RapidCheck::default());
    let through = hand(
        "Through",
        vec![
            rapid(20.0, 20.0, 25.0),
            feed(20.0, 20.0, -1.0),
            rapid(20.0, 20.0, 25.0),
            rapid(20.0, 20.0, -0.5),
            rapid(20.0, 20.0, 25.0),
            rapid(35.0, 35.0, 10.0),
        ],
    );
    assert_eq!(check(10.0, &[through])?, RapidCheck::default());
    Ok(())
}

#[test]
fn a_rapid_is_tested_along_its_whole_xy_line_at_its_lower_z() -> Result<(), CamError> {
    let slot = |name: &str, x: f64| {
        hand(
            name,
            vec![
                rapid(x, 20.0, 25.0),
                feed(x, 20.0, 5.0),
                rapid(x, 20.0, 25.0),
            ],
        )
    };
    let mut cross = slot("Right", 35.0);
    cross.moves.truncate(2);
    cross
        .moves
        .extend([rapid(5.0, 20.0, 5.0), rapid(5.0, 20.0, 25.0)]);
    let found = check(10.0, &[slot("Left", 5.0), cross])?;
    assert_eq!(found.hits.len(), 1);
    assert_eq!((found.hits[0].tip_z, found.hits[0].depth_mm), (5.0, 5.0));

    let diagonal = hand(
        "Diagonal",
        vec![rapid(-10.0, 20.0, 25.0), rapid(20.0, 20.0, 9.0)],
    );
    assert_eq!(check(10.0, &[diagonal])?.hits.len(), 1);
    Ok(())
}

#[test]
fn the_first_rapid_of_every_operation_is_a_descent_onto_its_target() -> Result<(), CamError> {
    let above = hand("First", vec![rapid(20.0, 20.0, 25.0)]);
    let buried = hand("Second", vec![rapid(20.0, 20.0, 8.0)]);
    let found = check(10.0, &[above, buried])?;
    assert_eq!(found.hits.len(), 1);
    assert_eq!(found.hits[0].op, "Second");
    assert_eq!(found.hits[0].depth_mm, 2.0);
    Ok(())
}

#[test]
fn a_tilted_rapid_is_reported_as_not_checked() -> Result<(), CamError> {
    let tilted = hand(
        "Tilted",
        vec![ToolMove::Rapid {
            target: [20.0, 20.0, 2.0],
            axis: [0.5, 0.0, 0.75_f64.sqrt()],
        }],
    );
    let found = check(10.0, &[tilted])?;
    assert!(found.unchecked);
    assert!(found.hits.is_empty());
    Ok(())
}

#[test]
fn the_first_rapid_of_a_later_operation_starts_where_the_last_one_ended() -> Result<(), CamError> {
    let deep = hand(
        "Deep",
        vec![
            rapid(10.0, 5.0, 25.0),
            feed(10.0, 5.0, 0.0),
            feed(10.0, 8.0, 0.0),
        ],
    );
    let next = hand("Next", vec![rapid(10.0, 30.0, 25.0)]);
    let found = check(10.0, &[deep, next.clone()])?;
    assert!(found.hits.iter().any(|h| h.op == "Next" && h.tip_z == 0.0));
    assert!(check(10.0, &[next])?.hits.is_empty());
    Ok(())
}

#[test]
fn a_tilted_end_leaves_the_next_operations_first_rapid_unchecked() -> Result<(), CamError> {
    let tilted = ToolMove::Linear {
        target: [20.0, 20.0, 25.0],
        feed_mm_min: 200.0,
        axis: [0.0, 0.6, 0.8],
    };
    let ops = [
        hand("Tilted", vec![tilted]),
        hand("Next", vec![rapid(30.0, 30.0, 25.0)]),
    ];
    assert!(check(10.0, &ops)?.unchecked);
    Ok(())
}

//! 2D strategy tests: face, slot, trace, engrave, bore, circular, thread mill and chamfer.

use calibr_cam::{
    CamError, CamProgram, Chamfer2dConfig, DexelGrid, FaceConfig, FollowCurveConfig, GateResult,
    HelicalConfig, PostDialect, SafetyGateConfig, SafetyGateReport, StockSpec, ToolKind, ToolMove,
    ToolSpec, ToolpathOperation, TriangleSurface, WorkCoordinateSystem, generate_bore,
    generate_chamfer_2d, generate_circular, generate_engrave, generate_face, generate_slot,
    generate_thread_mill, generate_trace, run_safety_gates,
};

const PARTS: [[f64; 2]; 3] = [[30.0, 30.0], [50.0, 30.0], [40.0, 60.0]];

fn endmill(diameter: f64) -> ToolSpec {
    ToolSpec::flat_endmill(1, diameter, 20.0, 8_000.0, 800.0, 200.0)
}

fn thread_mill(diameter: f64, pitch: f64) -> Result<ToolSpec, CamError> {
    ToolSpec::builder(ToolKind::ThreadMill)
        .id(2)
        .diameter_mm(diameter)
        .flute_length_mm(20.0)
        .thread_pitch_mm(pitch)
        .rpm(4_000.0)
        .feed_mm_min(300.0)
        .plunge_mm_min(100.0)
        .validate()
}

fn chamfer_mill() -> Result<ToolSpec, CamError> {
    ToolSpec::builder(ToolKind::ChamferMill)
        .id(3)
        .diameter_mm(8.0)
        .flute_length_mm(20.0)
        .point_angle_deg(90.0)
        .rpm(6_000.0)
        .feed_mm_min(400.0)
        .plunge_mm_min(100.0)
        .validate()
}

fn box_surface(max: [f64; 3]) -> Result<TriangleSurface, CamError> {
    let [x, y, z] = max;
    let p = vec![
        [0.0, 0.0, 0.0],
        [x, 0.0, 0.0],
        [x, y, 0.0],
        [0.0, y, 0.0],
        [0.0, 0.0, z],
        [x, 0.0, z],
        [x, y, z],
        [0.0, y, z],
    ];
    let quads = [
        [0, 3, 2, 1],
        [4, 5, 6, 7],
        [0, 1, 5, 4],
        [1, 2, 6, 5],
        [2, 3, 7, 6],
        [3, 0, 4, 7],
    ];
    let mut tris = Vec::new();
    for [a, b, c, d] in quads {
        tris.push([a, b, c]);
        tris.push([a, c, d]);
    }
    TriangleSurface::new(p, tris)
}

fn program(size: [f64; 2], stock_top: f64, op: ToolpathOperation) -> CamProgram {
    CamProgram {
        program_number: 1001,
        name: "STRATEGY".to_string(),
        wcs: WorkCoordinateSystem::default(),
        stock: StockSpec::BoxStock {
            min_mm: [0.0, 0.0, 0.0],
            max_mm: [size[0], size[1], stock_top],
        },
        operations: vec![op],
    }
}

fn gates(
    size: [f64; 2],
    target_top: f64,
    op: ToolpathOperation,
) -> Result<SafetyGateReport, CamError> {
    let cfg = SafetyGateConfig {
        dialect: PostDialect::Fanuc,
        min_rapid_z_mm: 10.0,
        gouge_tol_mm: 0.05,
        collision_tol_mm: 0.05,
        dexel_resolution_mm: 0.5,
        expect_indexed_planes: false,
    };
    let target = box_surface([size[0], size[1], target_top])?;
    let report = run_safety_gates(&program(size, 10.0, op), &target, &cfg)?;
    assert_eq!(
        report.lint_result,
        GateResult::Passed,
        "{:?}",
        report.lint.warnings
    );
    Ok(report)
}

fn assert_gates_pass(
    size: [f64; 2],
    target_top: f64,
    op: ToolpathOperation,
) -> Result<(), CamError> {
    let report = gates(size, target_top, op)?;
    assert!(
        report.passed,
        "gouge {:?} collisions {:?}",
        report.gouge_result, report.collisions
    );
    Ok(())
}

/// For a single feature cut, which leaves the rest of the face standing by design.
fn assert_cuts_cleanly_but_partially(
    size: [f64; 2],
    target_top: f64,
    op: ToolpathOperation,
) -> Result<(), CamError> {
    let report = gates(size, target_top, op)?;
    assert_eq!(report.gouge_result, GateResult::Passed);
    assert!(
        report
            .collisions
            .iter()
            .all(|(_, result, _)| *result == GateResult::Passed),
        "{:?}",
        report.collisions
    );
    assert!(report.flute_overruns.is_empty());
    assert_eq!(report.uncut_result, GateResult::Failed);
    assert!(!report.passed);
    Ok(())
}

fn face_config(size: [f64; 2]) -> FaceConfig {
    FaceConfig {
        name: "FACE".to_string(),
        min_xy: [0.0, 0.0],
        max_xy: size,
        top_z_mm: 10.0,
        bottom_z_mm: 8.0,
        stepdown_mm: 1.0,
        stepover_mm: 6.0,
        safe_z_mm: 20.0,
    }
}

fn follow_config(points: Vec<[f64; 2]>) -> FollowCurveConfig {
    FollowCurveConfig {
        name: "CURVE".to_string(),
        path_xy: points,
        top_z_mm: 10.0,
        bottom_z_mm: 8.0,
        stepdown_mm: 1.0,
        safe_z_mm: 20.0,
    }
}

fn helical_config(diameter: f64) -> HelicalConfig {
    HelicalConfig {
        name: "HOLE".to_string(),
        center_xy: [15.0, 15.0],
        diameter_mm: diameter,
        top_z_mm: 10.0,
        bottom_z_mm: 4.0,
        pitch_mm: 1.5,
        safe_z_mm: 20.0,
    }
}

fn simulate(size: [f64; 2], op: &ToolpathOperation) -> Result<DexelGrid, CamError> {
    let stock = StockSpec::BoxStock {
        min_mm: [0.0, 0.0, 0.0],
        max_mm: [size[0], size[1], 10.0],
    };
    let mut dexel = DexelGrid::from_stock(&stock, 0.25)?;
    dexel.simulate_operation(op)?;
    Ok(dexel)
}

fn height_at(dexel: &DexelGrid, x: f64, y: f64) -> f64 {
    let mut best = (f64::INFINITY, 0.0);
    for iy in 0..dexel.ny {
        for ix in 0..dexel.nx {
            let [cx, cy] = dexel.cell_center_xy(ix, iy);
            let d = (cx - x).hypot(cy - y);
            if d < best.0 {
                best = (d, dexel.z_top[iy * dexel.nx + ix]);
            }
        }
    }
    best.1
}

#[test]
fn face_covers_stock_top_with_stepover() -> Result<(), CamError> {
    let size = [40.0, 30.0];
    let op = generate_face(&endmill(10.0), &face_config(size))?;
    let dexel = simulate(size, &op)?;
    assert!(dexel.z_top.iter().all(|&z| (z - 8.0).abs() < 1.0e-9));
    Ok(())
}

#[test]
fn face_rejects_ball_mill_and_wide_stepover() {
    let ball = ToolSpec::ball_endmill(1, 10.0, 20.0, 8_000.0, 800.0, 200.0);
    assert!(generate_face(&ball, &face_config([40.0, 30.0])).is_err());
    let mut cfg = face_config([40.0, 30.0]);
    cfg.stepover_mm = 11.0;
    assert!(generate_face(&endmill(10.0), &cfg).is_err());
}

#[test]
fn face_passes_gates_on_three_parts() -> Result<(), CamError> {
    for size in PARTS {
        assert_gates_pass(
            size,
            8.0,
            generate_face(&endmill(10.0), &face_config(size))?,
        )?;
    }
    Ok(())
}

#[test]
fn slot_width_equals_tool_diameter() -> Result<(), CamError> {
    let op = generate_slot(
        &endmill(6.0),
        &follow_config(vec![[5.0, 15.0], [35.0, 15.0]]),
    )?;
    let dexel = simulate([40.0, 30.0], &op)?;
    assert!(height_at(&dexel, 20.0, 17.6) < 8.001);
    assert!(height_at(&dexel, 20.0, 18.4) > 9.999);
    assert!(height_at(&dexel, 20.0, 12.4) < 8.001);
    assert!(height_at(&dexel, 20.0, 11.6) > 9.999);
    Ok(())
}

#[test]
fn trace_follows_open_polyline() -> Result<(), CamError> {
    let points = vec![[5.0, 5.0], [25.0, 5.0], [25.0, 25.0]];
    let op = generate_trace(&endmill(3.0), &follow_config(points.clone()))?;
    let visited: Vec<[f64; 2]> = op
        .moves
        .iter()
        .filter_map(|mv| match *mv {
            ToolMove::Linear { target, .. } if target[2] == 8.0 => Some([target[0], target[1]]),
            _ => None,
        })
        .collect();
    assert!(visited.ends_with(&points), "{visited:?}");
    Ok(())
}

#[test]
fn engrave_depth_is_constant() -> Result<(), CamError> {
    let mut cfg = follow_config(vec![[5.0, 5.0], [20.0, 20.0]]);
    assert!(generate_engrave(&endmill(1.0), &cfg).is_err());
    cfg.stepdown_mm = 2.0;
    let op = generate_engrave(&endmill(1.0), &cfg)?;
    let depths: Vec<f64> = op
        .moves
        .iter()
        .filter_map(|mv| match *mv {
            ToolMove::Linear { target, .. } => Some(target[2]),
            _ => None,
        })
        .collect();
    assert!(!depths.is_empty() && depths.iter().all(|&z| z == 8.0));
    Ok(())
}

#[test]
fn follow_curve_cuts_cleanly_but_leaves_the_face() -> Result<(), CamError> {
    for size in PARTS {
        let points = vec![[5.0, 5.0], [size[0] - 5.0, size[1] - 5.0]];
        assert_cuts_cleanly_but_partially(
            size,
            8.0,
            generate_slot(&endmill(6.0), &follow_config(points))?,
        )?;
    }
    Ok(())
}

#[test]
fn helical_bore_reaches_final_diameter() -> Result<(), CamError> {
    let op = generate_bore(&endmill(8.0), &helical_config(14.0))?;
    let dexel = simulate([30.0, 30.0], &op)?;
    assert!(height_at(&dexel, 15.0 + 6.8, 15.0) < 4.001);
    assert!(height_at(&dexel, 15.0, 15.0 - 6.8) < 4.001);
    assert!(height_at(&dexel, 15.0 + 7.4, 15.0) > 9.999);
    assert!(height_at(&dexel, 15.0, 15.0) < 4.001);
    Ok(())
}

#[test]
fn helix_rejects_tool_larger_than_hole() {
    assert!(generate_bore(&endmill(16.0), &helical_config(14.0)).is_err());
    assert!(generate_circular(&endmill(16.0), &helical_config(14.0)).is_err());
}

#[test]
fn helical_bore_rejects_a_tool_that_would_leave_a_core() {
    assert!(generate_bore(&endmill(4.0), &helical_config(14.0)).is_err());
}

#[test]
fn thread_mill_pitch_per_turn() -> Result<(), CamError> {
    let tool = thread_mill(8.0, 1.5)?;
    let op = generate_thread_mill(&tool, &helical_config(14.0))?;
    let turns: Vec<f64> = op
        .moves
        .iter()
        .filter_map(|mv| match *mv {
            ToolMove::ArcCcw {
                target,
                center_offset,
                ..
            } if (target[0] - 18.0).abs() < 1.0e-9 && center_offset[0] > 2.9 => Some(target[2]),
            _ => None,
        })
        .collect();
    assert!(turns.len() >= 2, "{turns:?}");
    assert!(
        turns.windows(2).all(|w| (w[1] - w[0] - 1.5).abs() < 1.0e-9),
        "{turns:?}"
    );
    Ok(())
}

#[test]
fn thread_mill_rejects_a_pitch_that_differs_from_the_tool() -> Result<(), CamError> {
    let tool = thread_mill(8.0, 1.0)?;
    assert!(generate_thread_mill(&tool, &helical_config(14.0)).is_err());
    Ok(())
}

#[test]
fn helical_family_cuts_cleanly_but_leaves_the_face() -> Result<(), CamError> {
    for size in PARTS {
        assert_cuts_cleanly_but_partially(
            size,
            4.0,
            generate_bore(&endmill(8.0), &helical_config(14.0))?,
        )?;
        assert_cuts_cleanly_but_partially(
            size,
            4.0,
            generate_circular(&endmill(8.0), &helical_config(14.0))?,
        )?;
    }
    Ok(())
}

fn chamfer_config(size: [f64; 2]) -> Chamfer2dConfig {
    Chamfer2dConfig {
        name: "CHAMFER".to_string(),
        profile_xy: vec![
            [5.0, 5.0],
            [size[0] - 5.0, 5.0],
            [size[0] - 5.0, size[1] - 5.0],
            [5.0, size[1] - 5.0],
        ],
        top_z_mm: 10.0,
        width_mm: 1.0,
        tip_offset_mm: 1.0,
        safe_z_mm: 20.0,
    }
}

#[test]
fn chamfer_width_from_tool_angle() -> Result<(), CamError> {
    let op = generate_chamfer_2d(&chamfer_mill()?, &chamfer_config([30.0, 30.0]))?;
    let depth = op
        .moves
        .iter()
        .filter_map(|mv| match *mv {
            ToolMove::Linear { target, .. } => Some(target[2]),
            _ => None,
        })
        .fold(f64::INFINITY, f64::min);
    assert!((depth - 8.0).abs() < 1.0e-9, "{depth}");
    let dexel = simulate([30.0, 30.0], &op)?;
    assert!((height_at(&dexel, 15.0, 5.125) - 9.125).abs() < 0.26);
    assert!(height_at(&dexel, 15.0, 6.5) > 9.999);
    Ok(())
}

#[test]
fn chamfer_rejects_flat_end_mill_and_oversize_width() -> Result<(), CamError> {
    assert!(generate_chamfer_2d(&endmill(8.0), &chamfer_config([30.0, 30.0])).is_err());
    let mut cfg = chamfer_config([30.0, 30.0]);
    cfg.width_mm = 3.5;
    assert!(generate_chamfer_2d(&chamfer_mill()?, &cfg).is_err());
    Ok(())
}

#[test]
fn chamfer_and_thread_mill_cut_cleanly_but_leave_the_face() -> Result<(), CamError> {
    let tool = thread_mill(8.0, 1.5)?;
    for size in PARTS {
        assert_cuts_cleanly_but_partially(
            size,
            8.0,
            generate_chamfer_2d(&chamfer_mill()?, &chamfer_config(size))?,
        )?;
        assert_cuts_cleanly_but_partially(
            size,
            4.0,
            generate_thread_mill(&tool, &helical_config(14.0))?,
        )?;
    }
    Ok(())
}

#[test]
fn face_rejects_a_stepover_that_leaves_ridges_under_a_corner_radius() -> Result<(), CamError> {
    let tool = ToolSpec::builder(ToolKind::FaceMill)
        .id(4)
        .diameter_mm(10.0)
        .corner_radius_mm(1.0)
        .flute_length_mm(20.0)
        .rpm(8_000.0)
        .feed_mm_min(800.0)
        .plunge_mm_min(200.0)
        .validate()?;
    let mut cfg = face_config([40.0, 30.0]);
    cfg.stepover_mm = 8.5;
    assert!(generate_face(&tool, &cfg).is_err());
    cfg.stepover_mm = 8.0;
    assert!(generate_face(&tool, &cfg).is_ok());
    Ok(())
}

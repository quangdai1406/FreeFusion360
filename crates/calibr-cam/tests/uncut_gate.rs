//! The uncut material gate judges the stock left after every operation.

use calibr_cam::{
    AdaptivePocketConfig, CamError, CamProgram, DrillCycleConfig, DrillHole, GateResult,
    MachiningPlane, Pocket2dConfig, PostDialect, SafetyGateConfig, SafetyGateReport, StockSpec,
    ToolKind, ToolMove, ToolSpec, ToolpathOperation, TriangleSurface, WorkCoordinateSystem,
    build_setup_sheet, generate_adaptive_pocket, generate_drill_cycles, generate_pocket_2d,
    run_safety_gates,
};

const TOP: f64 = 16.0;
const FLOOR: f64 = 6.0;
const POCKET: [f64; 4] = [20.0, 15.0, 70.0, 45.0];

fn endmill(diameter: f64) -> ToolSpec {
    ToolSpec::flat_endmill(1, diameter, 30.0, 8_000.0, 800.0, 200.0)
}

fn rect([x0, y0, x1, y1]: [f64; 4]) -> Vec<[f64; 2]> {
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

fn offset_pocket(tool: f64, boundary: Vec<[f64; 2]>) -> Result<ToolpathOperation, CamError> {
    generate_pocket_2d(
        &endmill(tool),
        &Pocket2dConfig {
            name: "POCKET".to_string(),
            boundary_xy: boundary,
            islands_xy: Vec::new(),
            top_z_mm: TOP,
            bottom_z_mm: FLOOR,
            stepdown_mm: 3.0,
            stepover_mm: 0.45 * tool,
            safe_z_mm: 30.0,
        },
    )
}

fn adaptive(tool: f64, area: [f64; 4], allowance: f64) -> Result<ToolpathOperation, CamError> {
    generate_adaptive_pocket(
        &endmill(tool),
        &AdaptivePocketConfig {
            name: "ADAPTIVE".to_string(),
            boundary_xy: rect(area),
            top_z_mm: TOP,
            bottom_z_mm: FLOOR,
            safe_z_mm: 30.0,
            stepover_mm: 0.45 * tool,
            stepdown_mm: TOP - FLOOR,
            stock_to_leave_mm: allowance,
            trochoidal_pitch_mm: None,
        },
    )
}

fn quads(list: &[[[f64; 3]; 4]]) -> Result<TriangleSurface, CamError> {
    let (mut positions, mut triangles) = (Vec::new(), Vec::new());
    for quad in list {
        let n = positions.len();
        positions.extend_from_slice(quad);
        triangles.extend([[n, n + 1, n + 2], [n, n + 2, n + 3]]);
    }
    TriangleSurface::new(positions, triangles)
}

fn flat([x0, y0, x1, y1]: [f64; 4], z: f64) -> [[f64; 3]; 4] {
    [[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]]
}

fn pocket_part() -> Result<TriangleSurface, CamError> {
    let [x0, y0, x1, y1] = POCKET;
    let mut list = vec![flat(POCKET, FLOOR)];
    for area in [
        [0.0, 0.0, 90.0, y0],
        [0.0, y1, 90.0, 60.0],
        [0.0, y0, x0, y1],
        [x1, y0, 90.0, y1],
    ] {
        list.push(flat(area, TOP));
    }
    quads(&list)
}

fn program(stock_bottom: f64, operations: Vec<ToolpathOperation>) -> CamProgram {
    CamProgram {
        program_number: 1001,
        name: "UNCUT".to_string(),
        wcs: WorkCoordinateSystem::default(),
        stock: StockSpec::BoxStock {
            min_mm: [0.0, 0.0, stock_bottom],
            max_mm: [90.0, 60.0, TOP],
        },
        operations,
    }
}

fn gates(
    program: &CamProgram,
    target: &TriangleSurface,
    resolution: f64,
) -> Result<SafetyGateReport, CamError> {
    run_safety_gates(
        program,
        target,
        &SafetyGateConfig {
            dialect: PostDialect::Fanuc,
            min_rapid_z_mm: TOP,
            gouge_tol_mm: 0.05,
            collision_tol_mm: 0.05,
            dexel_resolution_mm: resolution,
            expect_indexed_planes: false,
        },
    )
}

fn sheet_text(program: &CamProgram, report: &SafetyGateReport) -> Result<String, CamError> {
    Ok(build_setup_sheet(program, report)?.to_text())
}

fn judge(operations: Vec<ToolpathOperation>, passes: bool, words: &str) -> Result<(), CamError> {
    let part = program(0.0, operations);
    let report = gates(&part, &pocket_part()?, 0.25)?;
    let text = sheet_text(&part, &report)?;
    assert_eq!(report.passed, passes, "{text}");
    assert!(text.contains(words), "{text}");
    Ok(())
}

#[test]
fn sharp_pocket_corners_pass_with_a_note() -> Result<(), CamError> {
    for tool in [6.0, 12.0] {
        judge(
            vec![offset_pocket(tool, rect(POCKET))?],
            true,
            "inside corners",
        )?;
        judge(vec![adaptive(tool, POCKET, 0.0)?], true, "inside corners")?;
    }
    Ok(())
}

#[test]
fn a_declared_wall_allowance_passes() -> Result<(), CamError> {
    judge(
        vec![adaptive(6.0, POCKET, 0.6)?],
        true,
        "declared stock allowance",
    )
}

#[test]
fn a_strip_wider_than_the_allowance_fails() -> Result<(), CamError> {
    let short = [POCKET[0], POCKET[1], POCKET[2] - 1.0, POCKET[3]];
    judge(
        vec![adaptive(6.0, short, 0.2)?],
        false,
        "Uncut material check: FAILED",
    )
}

#[test]
fn a_corner_larger_than_the_tool_forces_fails() -> Result<(), CamError> {
    let [x0, y0, x1, y1] = POCKET;
    let clipped = vec![[x0, y0], [x1 - 9.0, y0], [x1, y0 + 9.0], [x1, y1], [x0, y1]];
    judge(
        vec![offset_pocket(6.0, clipped)?],
        false,
        "Uncut material check: FAILED",
    )
}

#[test]
fn a_gap_narrower_than_the_tool_is_not_a_corner() -> Result<(), CamError> {
    let island = [38.0, 24.0, 52.0, 36.0];
    let mut op = offset_pocket(10.0, rect(POCKET))?;
    let [x0, y0, x1, y1] = POCKET;
    op.moves = generate_pocket_2d(
        &endmill(10.0),
        &Pocket2dConfig {
            name: "POCKET".to_string(),
            boundary_xy: rect(POCKET),
            islands_xy: vec![rect(island)],
            top_z_mm: TOP,
            bottom_z_mm: FLOOR,
            stepdown_mm: 3.0,
            stepover_mm: 4.5,
            safe_z_mm: 30.0,
        },
    )?
    .moves;
    let mut list = Vec::new();
    for (area, z) in [
        ([0.0, 0.0, 90.0, y0], TOP),
        ([0.0, y1, 90.0, 60.0], TOP),
        ([0.0, y0, x0, y1], TOP),
        ([x1, y0, 90.0, y1], TOP),
        ([x0, y0, island[0], y1], FLOOR),
        ([island[2], y0, x1, y1], FLOOR),
        ([island[0], y0, island[2], island[1]], FLOOR),
        ([island[0], island[3], island[2], y1], FLOOR),
        (island, TOP),
    ] {
        list.push(flat(area, z));
    }
    let part = program(0.0, vec![op]);
    let report = gates(&part, &quads(&list)?, 0.5)?;
    let text = sheet_text(&part, &report)?;
    assert!(!report.passed);
    assert!(text.contains("Uncut material check: FAILED"), "{text}");
    Ok(())
}

#[test]
fn a_slot_of_exactly_the_tool_width_keeps_its_sharp_corners() -> Result<(), CamError> {
    let slot = [20.0, 27.0, 70.0, 33.0];
    let [x0, y0, x1, y1] = slot;
    let mut list = vec![flat(slot, FLOOR)];
    for area in [
        [0.0, 0.0, 90.0, y0],
        [0.0, y1, 90.0, 60.0],
        [0.0, y0, x0, y1],
        [x1, y0, 90.0, y1],
    ] {
        list.push(flat(area, TOP));
    }
    let part = program(0.0, vec![offset_pocket(6.0, rect(slot))?]);
    let report = gates(&part, &quads(&list)?, 0.3)?;
    let text = sheet_text(&part, &report)?;
    assert!(report.passed, "{text}");
    assert!(text.contains("inside corners"), "{text}");
    Ok(())
}

fn channel_part(near: f64, far: f64) -> Result<TriangleSurface, CamError> {
    let (a, b) = (0.5 * near, 0.5 * far);
    let at = |pts: [[f64; 2]; 4], z: f64| pts.map(|p| [p[0], p[1], z]);
    quads(&[
        flat([5.0, 15.0, 30.0, 30.0 - a], FLOOR),
        flat([5.0, 30.0 - a, 30.0, 30.0 + a], FLOOR),
        flat([5.0, 30.0 + a, 30.0, 45.0], FLOOR),
        at(
            [
                [30.0, 30.0 - a],
                [80.0, 30.0 - b],
                [80.0, 30.0 + b],
                [30.0, 30.0 + a],
            ],
            FLOOR,
        ),
        flat([0.0, 0.0, 90.0, 15.0], TOP),
        flat([0.0, 45.0, 90.0, 60.0], TOP),
        flat([0.0, 15.0, 5.0, 45.0], TOP),
        at(
            [
                [30.0, 15.0],
                [90.0, 15.0],
                [80.0, 30.0 - b],
                [30.0, 30.0 - a],
            ],
            TOP,
        ),
        at(
            [
                [90.0, 15.0],
                [90.0, 45.0],
                [80.0, 30.0 + b],
                [80.0, 30.0 - b],
            ],
            TOP,
        ),
        at(
            [
                [90.0, 45.0],
                [30.0, 45.0],
                [30.0, 30.0 + a],
                [80.0, 30.0 + b],
            ],
            TOP,
        ),
    ])
}

#[test]
fn a_long_narrow_channel_is_not_a_corner() -> Result<(), CamError> {
    let part = program(0.0, vec![adaptive(6.0, [5.0, 15.0, 30.0, 45.0], 0.0)?]);
    for (near, far) in [
        (5.9, 5.9),
        (5.9, 5.89),
        (5.9, 5.0),
        (5.0, 4.0),
        (3.0, 3.001),
    ] {
        for resolution in [0.5, 2.0] {
            let report = gates(&part, &channel_part(near, far)?, resolution)?;
            let text = sheet_text(&part, &report)?;
            assert!(!report.passed, "{near} to {far} at {resolution}: {text}");
            assert!(text.contains("Uncut material check: FAILED"), "{text}");
        }
    }
    Ok(())
}

#[test]
fn an_allowance_does_not_excuse_a_finishing_pass_that_stops_halfway() -> Result<(), CamError> {
    let everywhere = [-6.0, -6.0, 96.0, 66.0];
    let mut rough = adaptive(10.0, everywhere, 0.5)?;
    for mv in &mut rough.moves {
        if let ToolMove::Linear { target, .. } | ToolMove::ArcCcw { target, .. } = mv
            && target[2] < FLOOR + 0.45
        {
            target[2] = FLOOR + 0.45;
        }
    }
    let whole = adaptive(10.0, everywhere, 0.0)?;
    let half = adaptive(10.0, [-6.0, -6.0, 45.0, 66.0], 0.0)?;
    let floor = quads(&[flat([0.0, 0.0, 90.0, 60.0], FLOOR)])?;
    for (operations, passes) in [
        (vec![rough.clone()], true),
        (vec![rough.clone(), whole], true),
        (vec![rough.clone(), half.clone()], false),
        (vec![half, rough], false),
    ] {
        let part = program(0.0, operations);
        let report = gates(&part, &floor, 0.5)?;
        assert_eq!(
            report.uncut_result == GateResult::Passed,
            passes,
            "{}",
            sheet_text(&part, &report)?
        );
    }
    Ok(())
}

fn disc(sides: usize) -> Result<TriangleSurface, CamError> {
    let (mut positions, mut triangles) = (Vec::new(), Vec::new());
    for z in [TOP, 0.0] {
        let base = positions.len();
        for i in 0..sides {
            let (sin, cos) = (i as f64 / sides as f64 * std::f64::consts::TAU).sin_cos();
            positions.push([40.0 + 25.0 * cos, 40.0 + 25.0 * sin, z]);
        }
        for i in 1..sides - 1 {
            let (a, b) = (base + i, base + i + 1);
            triangles.push(if z > 0.0 { [base, a, b] } else { [base, b, a] });
        }
    }
    TriangleSurface::new(positions, triangles)
}

fn profiled_disc(sides: usize, path_radius: f64, resolution: f64) -> Result<bool, CamError> {
    let axis = [0.0, 0.0, 1.0];
    let start = 40.0 + path_radius;
    let mut op = adaptive(6.0, POCKET, 0.0)?;
    op.moves = vec![
        ToolMove::Rapid {
            target: [start, 40.0, 30.0],
            axis,
        },
        ToolMove::Linear {
            target: [start, 40.0, 0.0],
            feed_mm_min: 200.0,
            axis,
        },
        ToolMove::ArcCcw {
            target: [start, 40.0, 0.0],
            center_offset: [-path_radius, 0.0],
            feed_mm_min: 800.0,
            axis,
        },
        ToolMove::Rapid {
            target: [start, 40.0, 30.0],
            axis,
        },
    ];
    let mut part = program(0.0, vec![op]);
    part.stock = StockSpec::BoxStock {
        min_mm: [9.0, 9.0, 0.0],
        max_mm: [71.0, 71.0, TOP],
    };
    let report = gates(&part, &disc(sides)?, resolution)?;
    Ok(report.uncut.is_some_and(|r| r.uncut_cells == 0))
}

#[test]
fn chord_error_within_the_lateral_tolerance_is_not_uncut() -> Result<(), CamError> {
    for resolution in [0.5, 1.0, 2.0] {
        assert!(profiled_disc(64, 28.0, resolution)?, "64 at {resolution}");
        assert!(profiled_disc(50, 28.0, resolution)?, "50 at {resolution}");
    }
    assert!(!profiled_disc(32, 28.0, 0.25)?);
    assert!(!profiled_disc(64, 28.2, 0.25)?);
    Ok(())
}

#[test]
fn a_cell_a_ten_thousandth_beyond_the_path_is_not_uncut() -> Result<(), CamError> {
    let mut op = adaptive(6.0, POCKET, 0.0)?;
    let axis = [0.0, 0.0, 1.0];
    let x = 3.25 + 3.0 + 0.0001;
    let line = |y: f64| ToolMove::Linear {
        target: [x, y, FLOOR],
        feed_mm_min: 800.0,
        axis,
    };
    op.moves = vec![
        ToolMove::Rapid {
            target: [x, -4.0, 30.0],
            axis,
        },
        line(-4.0),
        line(14.0),
    ];
    let mut part = program(0.0, vec![op]);
    part.stock = StockSpec::BoxStock {
        min_mm: [3.0, 0.0, 0.0],
        max_mm: [9.0, 10.0, TOP],
    };
    let floor = quads(&[flat([3.0, 0.0, 9.0, 10.0], FLOOR)])?;
    let report = gates(&part, &floor, 0.5)?;
    assert!(
        report.uncut.is_some_and(|r| r.uncut_cells == 0),
        "{report:?}"
    );
    Ok(())
}

fn run_to(
    mut op: ToolpathOperation,
    points: &[[f64; 2]],
    z: f64,
) -> Result<ToolpathOperation, CamError> {
    let axis = [0.0, 0.0, 1.0];
    let at = |p: [f64; 2], z: f64| [p[0], p[1], z];
    let first = points
        .first()
        .copied()
        .ok_or_else(|| CamError::InvalidParameter("empty path".to_string()))?;
    let last = points.last().copied().unwrap_or(first);
    op.moves = vec![ToolMove::Rapid {
        target: at(first, 30.0),
        axis,
    }];
    op.moves.extend(points.iter().map(|&p| ToolMove::Linear {
        target: at(p, z),
        feed_mm_min: 800.0,
        axis,
    }));
    op.moves.push(ToolMove::Rapid {
        target: at(last, 30.0),
        axis,
    });
    Ok(op)
}

fn raster([x0, y0, x1, y1]: [f64; 4]) -> Vec<[f64; 2]> {
    let lanes = ((y1 - y0) / 2.4).ceil().max(1.0) as usize;
    let mut points = vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]];
    for lane in 0..=lanes {
        let y = y0 + (y1 - y0) * lane as f64 / lanes as f64;
        let ends = if lane % 2 == 0 { [x0, x1] } else { [x1, x0] };
        points.extend(ends.map(|x| [x, y]));
    }
    points
}

fn around(floors: &[[f64; 4]], walls: &[[f64; 4]]) -> Result<TriangleSurface, CamError> {
    let list: Vec<_> = floors
        .iter()
        .map(|&area| flat(area, FLOOR))
        .chain(walls.iter().map(|&area| flat(area, TOP)))
        .collect();
    quads(&list)
}

fn uncut(
    operations: Vec<ToolpathOperation>,
    target: &TriangleSurface,
    resolution: f64,
) -> Result<(bool, String), CamError> {
    let part = program(0.0, operations);
    let report = gates(&part, target, resolution)?;
    Ok((
        report.uncut_result == GateResult::Passed,
        sheet_text(&part, &report)?,
    ))
}

#[test]
fn a_wall_jog_shorter_than_the_tool_radius_passes() -> Result<(), CamError> {
    for step in [0.5, 1.0, 2.0] {
        let top = 45.0 - step;
        let part = around(
            &[
                [20.0, 15.0, 45.0, top],
                [20.0, top, 45.0, 45.0],
                [45.0, 15.0, 70.0, top],
            ],
            &[
                [0.0, 0.0, 45.0, 15.0],
                [45.0, 0.0, 90.0, 15.0],
                [0.0, 45.0, 45.0, 60.0],
                [45.0, 45.0, 90.0, 60.0],
                [45.0, top, 70.0, 45.0],
                [0.0, 15.0, 20.0, top],
                [0.0, top, 20.0, 45.0],
                [70.0, 15.0, 90.0, top],
                [70.0, top, 90.0, 45.0],
            ],
        )?;
        let mut path = vec![[23.0, 18.0], [67.0, 18.0], [67.0, top - 3.0]];
        let end = -std::f64::consts::PI + ((top - 42.0) / 3.0_f64).asin();
        for i in 0..=60 {
            let turn = -std::f64::consts::FRAC_PI_2;
            let (sin, cos) = (turn + (end - turn) * f64::from(i) / 60.0).sin_cos();
            path.push([45.0 + 3.0 * cos, top + 3.0 * sin]);
        }
        path.extend([[23.0, 42.0], [23.0, 18.0]]);
        path.extend(raster([23.0, 18.0, 42.0, 42.0]));
        path.extend([[42.0, 18.0]]);
        path.extend(raster([42.0, 18.0, 67.0, top - 3.0]));
        let op = run_to(adaptive(6.0, POCKET, 0.0)?, &path, FLOOR)?;
        for resolution in [0.3, 1.0, 2.0] {
            let (passed, text) = uncut(vec![op.clone()], &part, resolution)?;
            assert!(passed, "jog {step} at {resolution}: {text}");
        }
    }
    Ok(())
}

fn rounded_pocket(radius: f64) -> Result<TriangleSurface, CamError> {
    const STEPS: usize = 8;
    let [x0, y0, x1, y1] = POCKET;
    let mut ring = Vec::new();
    for (cx, cy, from) in [
        (x1 - radius, y0 + radius, -90.0_f64),
        (x1 - radius, y1 - radius, 0.0),
        (x0 + radius, y1 - radius, 90.0),
        (x0 + radius, y0 + radius, 180.0),
    ] {
        for i in 0..=STEPS {
            let (sin, cos) = (from + 90.0 * i as f64 / STEPS as f64)
                .to_radians()
                .sin_cos();
            ring.push([cx + radius * cos, cy + radius * sin]);
        }
    }
    let outer = [[90.0, 0.0], [90.0, 60.0], [0.0, 60.0], [0.0, 0.0]];
    let (mut positions, mut triangles) = (Vec::new(), Vec::new());
    let mut add = |points: [[f64; 2]; 3], z: f64| {
        let n = positions.len();
        positions.extend(points.map(|p| [p[0], p[1], z]));
        triangles.push([n, n + 1, n + 2]);
    };
    for i in 0..ring.len() {
        add([[45.0, 30.0], ring[i], ring[(i + 1) % ring.len()]], FLOOR);
    }
    for (side, &corner) in outer.iter().enumerate() {
        let base = side * (STEPS + 1);
        for i in 0..STEPS {
            add([corner, ring[base + i + 1], ring[base + i]], TOP);
        }
        let (a, b) = (ring[base + STEPS], ring[(base + STEPS + 1) % ring.len()]);
        let next = outer[(side + 1) % 4];
        add([corner, next, b], TOP);
        add([corner, b, a], TOP);
    }
    TriangleSurface::new(positions, triangles)
}

#[test]
fn a_drawn_inside_radius_below_the_tool_radius_passes() -> Result<(), CamError> {
    let op = run_to(
        adaptive(6.0, POCKET, 0.0)?,
        &raster([23.0, 18.0, 67.0, 42.0]),
        FLOOR,
    )?;
    for radius in [0.001, 0.2, 1.0, 2.0, 2.8] {
        for resolution in [0.3, 1.0] {
            let (passed, text) = uncut(vec![op.clone()], &rounded_pocket(radius)?, resolution)?;
            assert!(passed, "radius {radius} at {resolution}: {text}");
        }
    }
    Ok(())
}

#[test]
fn a_finishing_pass_in_one_pocket_keeps_the_allowance_of_another() -> Result<(), CamError> {
    let part = around(
        &[[5.0, 10.0, 40.0, 50.0], [50.0, 10.0, 85.0, 50.0]],
        &[
            [0.0, 0.0, 90.0, 10.0],
            [0.0, 50.0, 90.0, 60.0],
            [0.0, 10.0, 5.0, 50.0],
            [40.0, 10.0, 50.0, 50.0],
            [85.0, 10.0, 90.0, 50.0],
        ],
    )?;
    let base = adaptive(6.0, POCKET, 0.0)?;
    let mut left = run_to(base.clone(), &raster([8.5, 13.5, 36.5, 46.5]), FLOOR)?;
    left.stock_to_leave_mm = 0.5;
    let mut right = run_to(base.clone(), &raster([53.5, 13.5, 81.5, 46.5]), FLOOR)?;
    right.stock_to_leave_mm = 0.5;
    let finish = run_to(
        base,
        &[
            [8.0, 13.0],
            [37.0, 13.0],
            [37.0, 47.0],
            [8.0, 47.0],
            [8.0, 13.0],
        ],
        FLOOR,
    )?;
    let (passed, text) = uncut(vec![left, finish, right], &part, 0.5)?;
    assert!(passed, "{text}");
    Ok(())
}

#[test]
fn a_finishing_pass_running_high_over_the_floor_fails() -> Result<(), CamError> {
    let floor = quads(&[flat([0.0, 0.0, 90.0, 60.0], FLOOR)])?;
    let base = adaptive(6.0, POCKET, 0.0)?;
    let area = raster([0.0, 0.0, 90.0, 60.0]);
    let mut rough = run_to(base.clone(), &area, FLOOR + 0.3)?;
    rough.stock_to_leave_mm = 0.3;
    let high = run_to(base, &area, FLOOR + 0.3)?;
    let (passed, text) = uncut(vec![rough, high], &floor, 0.5)?;
    assert!(!passed, "{text}");
    Ok(())
}

#[test]
fn operations_are_judged_together() -> Result<(), CamError> {
    let [x0, y0, x1, y1] = POCKET;
    let left = adaptive(6.0, [x0, y0, 45.0, y1], 0.0)?;
    let right = adaptive(6.0, [39.0, y0, x1, y1], 0.0)?;
    judge(vec![left.clone()], false, "Uncut material check: FAILED")?;
    judge(vec![left, right], true, "Uncut material check: PASSED")
}

#[test]
fn stock_below_the_part_does_not_fail() -> Result<(), CamError> {
    let part = program(-5.0, vec![adaptive(6.0, POCKET, 0.0)?]);
    let report = gates(&part, &pocket_part()?, 0.5)?;
    assert!(report.passed, "{}", sheet_text(&part, &report)?);
    Ok(())
}

fn holed_plate() -> Result<TriangleSurface, CamError> {
    const SIDES: usize = 32;
    let (mut positions, mut triangles) = (Vec::new(), Vec::new());
    for z in [TOP, 0.0] {
        let base = positions.len();
        for i in 0..SIDES {
            let angle = i as f64 / SIDES as f64 * std::f64::consts::TAU;
            let (sin, cos) = angle.sin_cos();
            let reach = 15.0 / cos.abs().max(sin.abs());
            positions.push([15.0 + 5.0 * cos, 15.0 + 5.0 * sin, z]);
            positions.push([15.0 + reach * cos, 15.0 + reach * sin, z]);
        }
        for i in 0..SIDES {
            let (a, b) = (base + 2 * i, base + 2 * ((i + 1) % SIDES));
            let pair = [[a, a + 1, b + 1], [a, b + 1, b]];
            for [p, q, r] in pair {
                triangles.push(if z > 0.0 { [p, q, r] } else { [p, r, q] });
            }
        }
    }
    TriangleSurface::new(positions, triangles)
}

fn drilled(depth: f64) -> Result<SafetyGateReport, CamError> {
    let tool = ToolSpec::builder(ToolKind::TwistDrill)
        .id(2)
        .diameter_mm(10.0)
        .flute_length_mm(40.0)
        .stickout_mm(50.0)
        .rpm(2_000.0)
        .feed_mm_min(200.0)
        .plunge_mm_min(150.0)
        .validate()?;
    let op = generate_drill_cycles(
        &tool,
        &DrillCycleConfig {
            name: "DRILL".to_string(),
            holes: vec![DrillHole {
                center_xy: [15.0, 15.0],
                top_z_mm: TOP,
                depth_mm: depth,
            }],
            safe_z_mm: 30.0,
            retract_clearance_mm: 2.0,
            peck_depth_mm: None,
        },
    )?;
    let mut part = program(0.0, vec![op]);
    part.stock = StockSpec::BoxStock {
        min_mm: [0.0, 0.0, 0.0],
        max_mm: [30.0, 30.0, TOP],
    };
    gates(&part, &holed_plate()?, 0.5)
}

#[test]
fn a_hole_drilled_past_its_point_passes() -> Result<(), CamError> {
    let report = drilled(TOP + 3.1)?;
    assert!(report.passed, "{report:?}");
    Ok(())
}

#[test]
fn a_drill_point_left_in_the_hole_fails() -> Result<(), CamError> {
    assert!(!drilled(TOP)?.passed);
    Ok(())
}

#[test]
fn a_g18_operation_is_not_checked() -> Result<(), CamError> {
    let mut op = adaptive(6.0, POCKET, 0.0)?;
    op.plane = MachiningPlane::Xz;
    let part = program(0.0, vec![adaptive(6.0, POCKET, 0.0)?, op]);
    let report = gates(&part, &pocket_part()?, 0.5)?;
    let text = sheet_text(&part, &report)?;
    assert!(!report.passed);
    assert!(text.contains("Uncut material check: NOT CHECKED"), "{text}");
    Ok(())
}

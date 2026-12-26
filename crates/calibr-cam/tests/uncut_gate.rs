//! The uncut material gate judges the stock left after every operation.

use calibr_cam::{
    AdaptivePocketConfig, CamError, CamProgram, DrillCycleConfig, DrillHole, MachiningPlane,
    Pocket2dConfig, PostDialect, SafetyGateConfig, SafetyGateReport, StockSpec, ToolKind, ToolSpec,
    ToolpathOperation, TriangleSurface, WorkCoordinateSystem, build_setup_sheet,
    generate_adaptive_pocket, generate_drill_cycles, generate_pocket_2d, run_safety_gates,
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

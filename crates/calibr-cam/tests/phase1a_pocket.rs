//! Offset pocket tests, with and without islands.

use calibr_cam::{
    CamError, CamProgram, DexelGrid, GateResult, Pocket2dConfig, PostDialect, SafetyGateConfig,
    StockSpec, ToolSpec, ToolpathOperation, TriangleSurface, WorkCoordinateSystem,
    generate_pocket_2d, run_safety_gates,
};

const TOP: f64 = 10.0;
const FLOOR: f64 = 7.0;

fn endmill(diameter: f64) -> ToolSpec {
    ToolSpec::flat_endmill(1, diameter, 20.0, 8_000.0, 800.0, 200.0)
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<[f64; 2]> {
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

fn config(boundary: Vec<[f64; 2]>, islands: Vec<Vec<[f64; 2]>>) -> Pocket2dConfig {
    Pocket2dConfig {
        name: "POCKET".to_string(),
        boundary_xy: boundary,
        islands_xy: islands,
        top_z_mm: TOP,
        bottom_z_mm: FLOOR,
        stepdown_mm: 1.5,
        stepover_mm: 2.5,
        safe_z_mm: 20.0,
    }
}

fn inside(point: [f64; 2], polygon: &[[f64; 2]]) -> bool {
    let mut odd = false;
    for (i, a) in polygon.iter().enumerate() {
        let b = polygon[(i + 1) % polygon.len()];
        if (a[1] > point[1]) != (b[1] > point[1])
            && point[0] < a[0] + (point[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1])
        {
            odd = !odd;
        }
    }
    odd
}

fn wall_distance(point: [f64; 2], polygon: &[[f64; 2]]) -> f64 {
    polygon
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let b = polygon[(i + 1) % polygon.len()];
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let t = (((point[0] - a[0]) * dx + (point[1] - a[1]) * dy) / (dx * dx + dy * dy))
                .clamp(0.0, 1.0);
            (point[0] - a[0] - t * dx).hypot(point[1] - a[1] - t * dy)
        })
        .fold(f64::INFINITY, f64::min)
}

fn assert_cells(cfg: &Pocket2dConfig, diameter: f64) -> Result<(), CamError> {
    let op = generate_pocket_2d(&endmill(diameter), cfg)?;
    let stock = StockSpec::BoxStock {
        min_mm: [0.0, 0.0, 0.0],
        max_mm: [50.0, 40.0, TOP],
    };
    let mut dexel = DexelGrid::from_stock(&stock, 0.25)?;
    dexel.simulate_operation(&op)?;
    let (mut cleared, mut kept) = (0, 0);
    for iy in 0..dexel.ny {
        for ix in 0..dexel.nx {
            let p = dexel.cell_center_xy(ix, iy);
            let z = dexel.z_top[iy * dexel.nx + ix];
            let in_pocket = inside(p, &cfg.boundary_xy)
                && !cfg.islands_xy.iter().any(|island| inside(p, island));
            let distance = cfg
                .islands_xy
                .iter()
                .map(|island| wall_distance(p, island))
                .fold(wall_distance(p, &cfg.boundary_xy), f64::min);
            if !in_pocket && distance > 0.01 {
                assert!(z > TOP - 1.0e-6, "gouge at {p:?}: {z}");
                kept += 1;
            } else if in_pocket && distance >= 0.5 * diameter {
                assert!(z < FLOOR + 1.0e-6, "uncut at {p:?}: {z}");
                cleared += 1;
            }
            assert!(z > FLOOR - 1.0e-6, "below floor at {p:?}: {z}");
        }
    }
    assert!(cleared > 0 && kept > 0);
    Ok(())
}

#[test]
fn offset_pocket_clears_island_free_pocket() -> Result<(), CamError> {
    assert_cells(&config(rect(5.0, 5.0, 45.0, 35.0), Vec::new()), 6.0)
}

#[test]
fn offset_pocket_respects_island() -> Result<(), CamError> {
    let island = rect(20.0, 15.0, 30.0, 25.0);
    assert_cells(&config(rect(5.0, 5.0, 45.0, 35.0), vec![island]), 6.0)
}

#[test]
fn offset_pocket_handles_narrow_gaps_and_a_concave_boundary() -> Result<(), CamError> {
    let boundary = vec![
        [5.0, 5.0],
        [45.0, 5.0],
        [45.0, 20.0],
        [25.0, 20.0],
        [25.0, 35.0],
        [5.0, 35.0],
    ];
    let islands = vec![rect(9.0, 9.0, 17.0, 17.0), rect(30.0, 9.0, 38.0, 14.0)];
    assert_cells(&config(boundary, islands), 6.0)
}

#[test]
fn offset_pocket_rejects_tool_too_large_for_corner() {
    let triangle = vec![[5.0, 5.0], [45.0, 5.0], [5.0, 9.0]];
    let result = generate_pocket_2d(&endmill(6.0), &config(triangle, Vec::new()));
    assert!(result.is_err());
}

#[test]
fn offset_pocket_rejects_bad_geometry_and_stepover() {
    let boundary = || rect(5.0, 5.0, 45.0, 35.0);
    let bad = [
        config(boundary(), vec![rect(46.0, 5.0, 49.0, 9.0)]),
        config(boundary(), vec![rect(40.0, 10.0, 48.0, 15.0)]),
        config(
            boundary(),
            vec![rect(10.0, 10.0, 20.0, 20.0), rect(12.0, 12.0, 14.0, 14.0)],
        ),
        config(
            vec![[5.0, 5.0], [45.0, 35.0], [45.0, 5.0], [5.0, 35.0]],
            Vec::new(),
        ),
    ];
    for cfg in &bad {
        assert!(generate_pocket_2d(&endmill(6.0), cfg).is_err(), "{cfg:?}");
    }
    let mut wide = config(boundary(), Vec::new());
    wide.stepover_mm = 3.1;
    assert!(generate_pocket_2d(&endmill(6.0), &wide).is_err());
}

fn target(size: [f64; 2], cfg: &Pocket2dConfig) -> Result<TriangleSurface, CamError> {
    let mut xs = vec![0.0, size[0]];
    let mut ys = vec![0.0, size[1]];
    for point in cfg.islands_xy.iter().flatten().chain(&cfg.boundary_xy) {
        xs.push(point[0]);
        ys.push(point[1]);
    }
    xs.sort_by(f64::total_cmp);
    ys.sort_by(f64::total_cmp);
    xs.dedup();
    ys.dedup();
    let (mut positions, mut triangles) = (Vec::new(), Vec::new());
    for x in xs.windows(2) {
        for y in ys.windows(2) {
            let mid = [0.5 * (x[0] + x[1]), 0.5 * (y[0] + y[1])];
            let cut = inside(mid, &cfg.boundary_xy)
                && !cfg.islands_xy.iter().any(|island| inside(mid, island));
            let z = if cut { FLOOR } else { TOP };
            let n = positions.len();
            positions.extend([
                [x[0], y[0], z],
                [x[1], y[0], z],
                [x[1], y[1], z],
                [x[0], y[1], z],
            ]);
            triangles.extend([[n, n + 1, n + 2], [n, n + 2, n + 3]]);
        }
    }
    TriangleSurface::new(positions, triangles)
}

fn program(size: [f64; 2], op: ToolpathOperation) -> CamProgram {
    CamProgram {
        program_number: 1001,
        name: "POCKET".to_string(),
        wcs: WorkCoordinateSystem::default(),
        stock: StockSpec::BoxStock {
            min_mm: [0.0, 0.0, 0.0],
            max_mm: [size[0], size[1], TOP],
        },
        operations: vec![op],
    }
}

#[test]
fn offset_pocket_passes_gates_on_three_parts() -> Result<(), CamError> {
    let gates = SafetyGateConfig {
        dialect: PostDialect::Fanuc,
        min_rapid_z_mm: TOP,
        gouge_tol_mm: 0.05,
        collision_tol_mm: 0.05,
        dexel_resolution_mm: 0.5,
        expect_indexed_planes: false,
    };
    let parts = [
        ([40.0, 30.0], config(rect(5.0, 5.0, 35.0, 25.0), Vec::new())),
        (
            [50.0, 40.0],
            config(
                rect(5.0, 5.0, 45.0, 35.0),
                vec![rect(20.0, 15.0, 30.0, 25.0)],
            ),
        ),
        ([30.0, 30.0], config(rect(5.0, 5.0, 25.0, 25.0), Vec::new())),
    ];
    for (size, cfg) in parts {
        let op = generate_pocket_2d(&endmill(6.0), &cfg)?;
        let report = run_safety_gates(&program(size, op), &target(size, &cfg)?, &gates)?;
        assert_eq!(
            report.lint_result,
            GateResult::Passed,
            "{:?}",
            report.lint.warnings
        );
        assert!(
            report.passed,
            "{:?} {:?}",
            report.gouge_result, report.collisions
        );
    }
    Ok(())
}

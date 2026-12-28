use super::{
    DropSurface, Grid, RasterFinishConfig, drop_cutter_tip_z, generate_raster_finish, pass_heights,
    post_up, shape_of,
};
use crate::error::CamError;
use crate::toolpath::{ToolMove, ToolpathOperation, TriangleSurface};
use crate::tools::{ToolKind, ToolSpec};

const TOL: f64 = 1.0e-6;

fn prism(outline: &[[f64; 2]]) -> TriangleSurface {
    let n = outline.len();
    let positions = [0.0, 10.0]
        .iter()
        .flat_map(|&y| outline.iter().map(move |p| [p[0], y, p[1]]))
        .collect();
    let mut triangles = Vec::new();
    for i in 1..n - 1 {
        triangles.push([0, i, i + 1]);
        triangles.push([n, n + i + 1, n + i]);
    }
    for i in 0..n {
        let j = (i + 1) % n;
        triangles.push([i, n + i, n + j]);
        triangles.push([i, n + j, j]);
    }
    TriangleSurface {
        positions,
        triangles,
    }
}

fn box_mesh() -> TriangleSurface {
    prism(&[[0.0, 0.0], [10.0, 0.0], [10.0, 5.0], [0.0, 5.0]])
}

fn wedge() -> TriangleSurface {
    prism(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]])
}

fn tent() -> TriangleSurface {
    prism(&[
        [1.0, 0.0],
        [19.0, 0.0],
        [19.0, 1.0],
        [10.0, 10.0],
        [1.0, 1.0],
    ])
}

fn ball() -> ToolSpec {
    ToolSpec::ball_endmill(1, 6.0, 10.0, 8000.0, 600.0, 200.0)
}

fn flat() -> ToolSpec {
    ToolSpec::flat_endmill(2, 6.0, 10.0, 8000.0, 600.0, 200.0)
}

fn config() -> RasterFinishConfig {
    RasterFinishConfig {
        name: "raster".to_string(),
        stepover_mm: 2.5,
        step_mm: 0.5,
        bottom_z_mm: 0.0,
        safe_z_mm: 30.0,
    }
}

type Outcome = Result<(), CamError>;

fn some<T>(value: Option<T>) -> Result<T, CamError> {
    value.ok_or_else(|| CamError::Toolpath("missing value".to_string()))
}

fn point(tool: &ToolSpec, mesh: &TriangleSurface, x: f64, y: f64) -> Result<Option<f64>, CamError> {
    drop_cutter_tip_z(tool, mesh, x, y)
}

fn close(got: Option<f64>, want: f64) {
    assert!(
        got.is_some_and(|z| (z - want).abs() <= TOL),
        "{got:?} != {want}"
    );
}

fn feeds(op: &ToolpathOperation, feed: f64) -> Vec<([f64; 3], [f64; 3])> {
    op.moves
        .windows(2)
        .filter_map(|w| match w[1] {
            ToolMove::Linear {
                target,
                feed_mm_min,
                ..
            } if feed_mm_min == feed => Some((w[0].target(), target)),
            _ => None,
        })
        .collect()
}

fn refusal(tool: &ToolSpec, mesh: &TriangleSurface, cfg: &RasterFinishConfig) -> String {
    match generate_raster_finish(tool, mesh, cfg) {
        Err(error) => error.to_string(),
        Ok(_) => String::new(),
    }
}

#[test]
fn c1_point_on_box_top() -> Outcome {
    close(point(&ball(), &box_mesh(), 5.0, 5.0)?, 5.0);
    close(point(&flat(), &box_mesh(), 5.0, 5.0)?, 5.0);
    Ok(())
}

#[test]
fn c2_edges_vertices_and_no_contact() -> Outcome {
    let mesh = box_mesh();
    for (x, y, b, f) in [
        (12.0, 5.0, 4.236_068, 5.0),
        (13.0, 5.0, 2.0, 5.0),
        (12.0, 12.0, 3.0, 5.0),
    ] {
        close(point(&ball(), &mesh, x, y)?, b);
        close(point(&flat(), &mesh, x, y)?, f);
    }
    for (x, y) in [(13.001, 5.0), (12.5, 12.5)] {
        assert_eq!(point(&ball(), &mesh, x, y)?, None);
        assert_eq!(point(&flat(), &mesh, x, y)?, None);
    }
    Ok(())
}

#[test]
fn c3_slopes_ridge_and_order_independence() -> Outcome {
    let checks: [(TriangleSurface, ToolSpec, f64, f64, f64); 5] = [
        (wedge(), ball(), 5.0, 5.0, 6.242_641),
        (wedge(), flat(), 5.0, 5.0, 8.0),
        (wedge(), ball(), 5.0, 12.0, 5.162_278),
        (wedge(), flat(), 5.0, 12.0, 7.236_068),
        (tent(), ball(), 10.0, 5.0, 10.0),
    ];
    for (mesh, tool, x, y, want) in checks {
        close(point(&tool, &mesh, x, y)?, want);
        let mut shuffled = mesh.clone();
        shuffled.triangles.reverse();
        for t in &mut shuffled.triangles {
            t.rotate_left(1);
        }
        close(point(&tool, &shuffled, x, y)?, want);
    }
    Ok(())
}

#[test]
fn c4_bad_meshes_are_refused() -> Outcome {
    let mesh = box_mesh();
    let mut empty = mesh.clone();
    empty.triangles.clear();
    let mut nan = mesh.clone();
    nan.positions[0][2] = f64::NAN;
    let mut range = mesh.clone();
    range.triangles[0][0] = 99;
    let mut open = mesh.clone();
    open.triangles.pop();
    let mut unwelded = mesh.clone();
    unwelded.positions.push(unwelded.positions[0]);
    unwelded.triangles[0][0] = unwelded.positions.len() - 1;
    let mut inward = mesh.clone();
    for t in &mut inward.triangles {
        t.swap(1, 2);
    }
    let mut flat_sheet = mesh.clone();
    flat_sheet.triangles = vec![[0, 1, 2], [0, 2, 1]];
    for bad in [empty, nan, range, open, unwelded, inward, flat_sheet] {
        assert!(drop_cutter_tip_z(&ball(), &bad, 5.0, 5.0).is_err());
        assert!(generate_raster_finish(&ball(), &bad, &config()).is_err());
    }
    Ok(())
}

#[test]
fn c4_zero_area_triangles_change_nothing() -> Outcome {
    let mut mesh = box_mesh();
    mesh.triangles.push([0, 1, 1]);
    mesh.triangles.push([0, 1, 1]);
    mesh.triangles.push([2, 2, 2]);
    for tool in [ball(), flat()] {
        close(point(&tool, &mesh, 5.0, 5.0)?, 5.0);
        assert_eq!(point(&tool, &mesh, 14.0, 5.0)?, None);
    }
    Ok(())
}

#[test]
fn c4_bad_tools_are_refused() -> Outcome {
    let mesh = box_mesh();
    let mut invalid = ball();
    invalid.rpm = 0.0;
    let thick = ball().with_shank_and_stickout(8.0, 20.0);
    let bull = ToolSpec::bull_nose_endmill(3, 6.0, 10.0, 1.0, 8000.0, 600.0, 200.0);
    let drill = ToolSpec::twist_drill(4, 6.0, 10.0, 8000.0, 200.0);
    let mut face = flat();
    face.kind = ToolKind::FaceMill;
    for tool in [invalid, thick, bull, drill, face] {
        assert!(drop_cutter_tip_z(&tool, &mesh, 5.0, 5.0).is_err());
        assert!(generate_raster_finish(&tool, &mesh, &config()).is_err());
    }
    Ok(())
}

#[test]
fn c5_neighbour_maximum_prevents_gouge_between_points() -> Outcome {
    let mesh = tent();
    let cfg = RasterFinishConfig {
        step_mm: 2.0,
        ..config()
    };
    let tool = ball();
    let surface = DropSurface::new(&mesh)?;
    let grid = Grid::new(&tool, &surface, &cfg)?;
    let heights = pass_heights(&surface, shape_of(&tool)?, 3.0, &grid, 5.0, &cfg);
    let op = generate_raster_finish(&tool, &mesh, &cfg)?;
    for x in [9.0, 11.0] {
        let i = some(grid.xs.iter().position(|&v| v == x))?;
        close(Some(heights[i]), 10.872_983);
        assert!(
            op.moves
                .iter()
                .any(|m| m.target()[0] == x && m.target()[2] == 10.873)
        );
    }
    Ok(())
}

#[test]
fn c6_no_point_of_any_feed_segment_gouges() -> Outcome {
    for mesh in [box_mesh(), wedge(), tent()] {
        for tool in [ball(), flat()] {
            let cfg = RasterFinishConfig {
                step_mm: 2.0,
                ..config()
            };
            let op = generate_raster_finish(&tool, &mesh, &cfg)?;
            let segments = feeds(&op, tool.feed_mm_min);
            assert!(!segments.is_empty());
            for (a, b) in segments {
                for k in 0..100 {
                    let t = f64::from(k) / 99.0;
                    let p = [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t);
                    if let Some(z) = point(&tool, &mesh, p[0], p[1])? {
                        assert!(z <= p[2] + TOL, "{z} above {p:?}");
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn c6_excess_stock_on_a_horizontal_face() -> Outcome {
    for (tool, want) in [(ball(), 5.25), (flat(), 5.0)] {
        let op = generate_raster_finish(&tool, &box_mesh(), &config())?;
        let top = feeds(&op, tool.feed_mm_min)
            .iter()
            .fold(f64::MIN, |m, s| m.max(s.1[2]));
        close(Some(top), want);
    }
    Ok(())
}

#[test]
fn c7_posted_values_round_up_in_z_and_are_on_the_grid() -> Outcome {
    assert_eq!(post_up(4.236_068), 4.237);
    assert_eq!(post_up(5.0), 5.0);
    assert_eq!(post_up(5.000_000_000_000_001), 5.0);
    assert_eq!(post_up(5.000_1), 5.001);
    let mut mesh = wedge();
    for p in &mut mesh.positions {
        p[0] *= 1.000_037;
        p[1] *= 0.999_963;
    }
    for tool in [ball(), flat()] {
        let op = generate_raster_finish(&tool, &mesh, &config())?;
        for mv in &op.moves {
            for v in mv.target() {
                assert_eq!(format!("{v:.3}").parse::<f64>().ok(), Some(v));
            }
        }
        for (_, b) in feeds(&op, tool.feed_mm_min) {
            if let Some(z) = point(&tool, &mesh, b[0], b[1])? {
                assert!(b[2] >= z - TOL);
            }
        }
    }
    let flat_op = generate_raster_finish(&flat(), &box_mesh(), &config())?;
    assert!(
        feeds(&flat_op, 600.0)
            .iter()
            .all(|s| s.0[2] == 5.0 && s.1[2] == 5.0)
    );
    Ok(())
}

#[test]
fn c8_passes_cover_the_box_including_both_ends() -> Outcome {
    let op = generate_raster_finish(&flat(), &box_mesh(), &config())?;
    let points: Vec<[f64; 3]> = op.moves.iter().map(ToolMove::target).collect();
    for x in [0.0, 10.0] {
        for y in [0.0, 2.5, 5.0, 7.5, 10.0] {
            assert!(points.iter().any(|p| p[0] == x && p[1] == y));
        }
    }
    Ok(())
}

#[test]
fn c8_bottom_z_limits_the_path() -> Outcome {
    let cfg = RasterFinishConfig {
        bottom_z_mm: 6.0,
        ..config()
    };
    let op = generate_raster_finish(&flat(), &box_mesh(), &cfg)?;
    assert!(feeds(&op, 600.0).iter().all(|s| s.1[2] == 6.0));
    Ok(())
}

#[test]
fn c8_points_without_contact_use_bottom_z() -> Outcome {
    let mesh = prism(&[[0.0, 0.0], [20.0, 0.0], [0.0, 0.1]]);
    let mut two = mesh.clone();
    let offset = two.positions.len();
    two.positions
        .extend(mesh.positions.iter().map(|p| [p[0] + 40.0, p[1], p[2]]));
    two.triangles
        .extend(mesh.triangles.iter().map(|t| t.map(|i| i + offset)));
    let op = generate_raster_finish(&flat(), &two, &config())?;
    let gap: Vec<_> = feeds(&op, 600.0)
        .into_iter()
        .filter(|s| s.1[0] == 30.0)
        .collect();
    assert!(!gap.is_empty());
    assert!(gap.iter().all(|s| s.1[2] == 0.0));
    Ok(())
}

#[test]
fn c8_bad_parameters_are_refused() -> Outcome {
    let base = config();
    let edits: [fn(&mut RasterFinishConfig); 9] = [
        |c| c.stepover_mm = 0.0,
        |c| c.stepover_mm = 3.001,
        |c| c.stepover_mm = f64::NAN,
        |c| c.step_mm = 0.0,
        |c| c.step_mm = f64::INFINITY,
        |c| c.step_mm = 1.0e-7,
        |c| c.bottom_z_mm = -0.001,
        |c| c.bottom_z_mm = f64::NAN,
        |c| c.safe_z_mm = f64::INFINITY,
    ];
    for edit in edits {
        let mut cfg = base.clone();
        edit(&mut cfg);
        assert!(generate_raster_finish(&ball(), &box_mesh(), &cfg).is_err());
    }
    let mut feed = ball();
    feed.feed_mm_min = f64::INFINITY;
    assert!(generate_raster_finish(&feed, &box_mesh(), &base).is_err());
    Ok(())
}

#[test]
fn c9_every_pass_is_rapid_plunge_feed_retract() -> Outcome {
    let tool = ball();
    let op = generate_raster_finish(&tool, &box_mesh(), &config())?;
    let mut passes = 0;
    let mut moves = op.moves.iter().peekable();
    while let Some(start) = moves.next() {
        assert!(matches!(start, ToolMove::Rapid { .. }));
        let s = start.target();
        assert_eq!(s[2], 30.0);
        let plunge = some(moves.next())?;
        assert!(matches!(
            plunge,
            ToolMove::Linear { feed_mm_min, .. } if *feed_mm_min == tool.plunge_mm_min
        ));
        let mut last = plunge.target();
        assert_eq!([last[0], last[1]], [s[0], s[1]]);
        while let Some(ToolMove::Linear {
            target,
            feed_mm_min,
            ..
        }) = moves.peek()
        {
            assert_eq!(*feed_mm_min, tool.feed_mm_min);
            assert_eq!(target[1], s[1]);
            last = *target;
            moves.next();
        }
        let retract = some(moves.next())?;
        assert!(matches!(retract, ToolMove::Rapid { .. }));
        assert_eq!(retract.target(), [last[0], last[1], 30.0]);
        passes += 1;
    }
    assert_eq!(passes, 5);
    Ok(())
}

#[test]
fn c9_low_safe_z_is_refused() -> Outcome {
    for safe_z_mm in [5.0, 5.25, 5.250_4, 4.0] {
        let cfg = RasterFinishConfig {
            safe_z_mm,
            ..config()
        };
        assert!(refusal(&ball(), &box_mesh(), &cfg).contains("safe_z"));
    }
    let cfg = RasterFinishConfig {
        safe_z_mm: 5.0,
        ..config()
    };
    assert!(refusal(&flat(), &box_mesh(), &cfg).contains("safe_z"));
    Ok(())
}

#[test]
fn c10_holder_collision_is_refused() -> Outcome {
    let step = prism(&[
        [0.0, 0.0],
        [20.0, 0.0],
        [20.0, 1.0],
        [10.0, 1.0],
        [10.0, 6.0],
        [0.0, 6.0],
    ]);
    let short = ToolSpec::flat_endmill(5, 6.0, 3.0, 8000.0, 600.0, 200.0)
        .with_shank_and_stickout(6.0, 4.0)
        .with_holder_diameter(40.0);
    let result = generate_raster_finish(&short, &step, &config());
    assert!(
        matches!(result, Err(CamError::Toolpath(m)) if m.contains("holder") && !m.contains(" 0 holder"))
    );
    let long = short.with_shank_and_stickout(6.0, 20.0);
    assert!(generate_raster_finish(&long, &step, &config()).is_ok());
    Ok(())
}

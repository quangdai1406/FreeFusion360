use std::f64::consts::{PI, SQRT_2};

use super::{WaterlineConfig, generate_waterline};
use crate::dexel::{DexelGrid, verify_toolpath_gouges};
use crate::error::CamError;
use crate::rapid::check_program_rapids;
use crate::toolpath::{OperationKind, ToolMove, ToolpathOperation, TriangleSurface, Z_AXIS};
use crate::tools::{StockSpec, ToolKind, ToolSpec};

type P = [f64; 3];

fn rings(profile: &[(f64, f64)], n: usize, phase: f64) -> TriangleSurface {
    let mut positions = Vec::new();
    for &(radius, z) in profile {
        for i in 0..n {
            let a = phase + 2.0 * PI * i as f64 / n as f64;
            positions.push([radius * a.cos(), radius * a.sin(), z]);
        }
    }
    let mut triangles = Vec::new();
    for k in 0..profile.len() - 1 {
        for i in 0..n {
            let (a, b) = (k * n + i, k * n + (i + 1) % n);
            triangles.push([a, b, b + n]);
            triangles.push([a, b + n, a + n]);
        }
    }
    let low = positions.len();
    positions.push([0.0, 0.0, profile[0].1]);
    positions.push([0.0, 0.0, profile[profile.len() - 1].1]);
    let last = (profile.len() - 1) * n;
    for i in 0..n {
        triangles.push([low, (i + 1) % n, i]);
        triangles.push([low + 1, last + i, last + (i + 1) % n]);
    }
    TriangleSurface {
        positions,
        triangles,
    }
}

fn cylinder(n: usize) -> TriangleSurface {
    rings(&[(20.0, 0.0), (20.0, 30.0)], n, 0.0)
}

fn frustum(n: usize) -> TriangleSurface {
    rings(&[(20.0, 0.0), (10.0, 30.0)], n, 0.0)
}

fn box_boss() -> TriangleSurface {
    let r = 10.0 * SQRT_2;
    rings(&[(r, 0.0), (r, 30.0)], 4, PI / 4.0)
}

fn l_prism() -> TriangleSurface {
    let outline = [
        [0.0, 0.0],
        [20.0, 0.0],
        [20.0, 10.0],
        [10.0, 10.0],
        [10.0, 20.0],
        [0.0, 20.0],
    ];
    let mut positions: Vec<P> = outline.iter().map(|p| [p[0], p[1], 0.0]).collect();
    positions.extend(outline.iter().map(|p| [p[0], p[1], 30.0]));
    let mut triangles = Vec::new();
    for i in 0..6 {
        let j = (i + 1) % 6;
        triangles.push([i, j, j + 6]);
        triangles.push([i, j + 6, i + 6]);
    }
    for i in 1..5 {
        triangles.push([0, i + 1, i]);
        triangles.push([6, 6 + i, 7 + i]);
    }
    TriangleSurface {
        positions,
        triangles,
    }
}

fn config(chord_tol_mm: f64) -> WaterlineConfig {
    WaterlineConfig {
        name: "waterline".to_string(),
        top_z_mm: 30.0,
        bottom_z_mm: 0.0,
        stepdown_mm: 4.0,
        safe_z_mm: 40.0,
        chord_tol_mm,
    }
}

fn ball() -> ToolSpec {
    ToolSpec::ball_endmill(1, 10.0, 40.0, 8000.0, 800.0, 200.0)
}

fn run(mesh: &TriangleSurface, cfg: &WaterlineConfig) -> Result<ToolpathOperation, CamError> {
    generate_waterline(&ball(), mesh, cfg)
}

fn refusal(tool: &ToolSpec, mesh: &TriangleSurface, cfg: &WaterlineConfig) -> String {
    let why = generate_waterline(tool, mesh, cfg)
        .err()
        .map(|err| err.to_string())
        .unwrap_or_default();
    assert!(!why.is_empty(), "accepted {cfg:?}");
    why
}

fn blocks(op: &ToolpathOperation) -> Vec<&[ToolMove]> {
    let mut out = Vec::new();
    let mut start = 0;
    for i in 1..op.moves.len() {
        let rapid = |k: usize| matches!(op.moves[k], ToolMove::Rapid { .. });
        if rapid(i) && rapid(i - 1) {
            out.push(&op.moves[start..i]);
            start = i;
        }
    }
    out.push(&op.moves[start..]);
    out
}

fn level_loops(op: &ToolpathOperation) -> Vec<(f64, Vec<P>)> {
    blocks(op)
        .iter()
        .map(|block| {
            let points: Vec<P> = block[1..block.len() - 1]
                .iter()
                .map(ToolMove::target)
                .collect();
            (points[0][2], points)
        })
        .collect()
}

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: P, b: P) -> P {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn at(a: P, d: P, t: f64) -> P {
    [a[0] + d[0] * t, a[1] + d[1] * t, a[2] + d[2] * t]
}

fn seg_seg(p: P, q: P, a: P, b: P) -> f64 {
    let (d1, d2, w) = (sub(q, p), sub(b, a), sub(p, a));
    let (l1, l2, m) = (dot(d1, d1), dot(d2, d2), dot(d1, d2));
    let (c, f) = (dot(d1, w), dot(d2, w));
    let den = l1 * l2 - m * m;
    let mut s = if den > 1.0e-12 * l1 * l2 {
        ((m * f - c * l2) / den).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut t = if l2 > 0.0 { (m * s + f) / l2 } else { 0.0 };
    if !(0.0..=1.0).contains(&t) {
        t = t.clamp(0.0, 1.0);
        s = ((m * t - c) / l1).clamp(0.0, 1.0);
    }
    let gap = sub(at(p, d1, s), at(a, d2, t));
    dot(gap, gap).sqrt()
}

fn point_face(p: P, tri: [P; 3], n: P) -> Option<f64> {
    let inside = (0..3).all(|i| {
        let (a, b) = (tri[i], tri[(i + 1) % 3]);
        dot(cross(sub(b, a), sub(p, a)), n) >= 0.0
    });
    inside.then(|| dot(sub(p, tri[0]), n).abs() / dot(n, n).sqrt())
}

fn ray_distance(mesh: &TriangleSurface, centre: P, reach: f64) -> f64 {
    let end = [centre[0], centre[1], centre[2] + 1000.0];
    let mut best = f64::INFINITY;
    for t in &mesh.triangles {
        let tri = [
            mesh.positions[t[0]],
            mesh.positions[t[1]],
            mesh.positions[t[2]],
        ];
        let far = (0..2).any(|k| {
            tri.iter().all(|v| v[k] < centre[k] - reach)
                || tri.iter().all(|v| v[k] > centre[k] + reach)
        });
        if far {
            continue;
        }
        for i in 0..3 {
            best = best.min(seg_seg(centre, end, tri[i], tri[(i + 1) % 3]));
        }
        let n = cross(sub(tri[1], tri[0]), sub(tri[2], tri[0]));
        if dot(n, n) <= 0.0 {
            continue;
        }
        for p in [centre, end] {
            if let Some(d) = point_face(p, tri, n) {
                best = best.min(d);
            }
        }
        if n[2].abs() > 0.0 {
            let z = tri[0][2]
                - (n[0] * (centre[0] - tri[0][0]) + n[1] * (centre[1] - tri[0][1])) / n[2];
            if z >= centre[2] && point_face([centre[0], centre[1], z], tri, n).is_some() {
                best = 0.0;
            }
        }
    }
    best
}

fn assert_exact_offset(mesh: &TriangleSurface, op: &ToolpathOperation, tol: f64) {
    let r = 5.0;
    let mut previous: Option<P> = None;
    let mut worst_in = f64::INFINITY;
    for mv in &op.moves {
        let target = mv.target();
        if let (Some(from), ToolMove::Linear { .. }) = (previous, mv) {
            let d = sub(target, from);
            let steps = (dot(d, d).sqrt() / 0.01).ceil().max(2.0) as usize;
            let steps = steps + steps % 2;
            for i in 0..=steps {
                let tip = at(from, d, i as f64 / steps as f64);
                let centre = [tip[0], tip[1], tip[2] + r];
                let gap = ray_distance(mesh, centre, r + tol + 0.1);
                worst_in = worst_in.min(gap);
                assert!(gap >= r - 1.0e-6, "gouge {gap} at {tip:?}");
                if d[2] == 0.0 {
                    assert!(gap <= r + tol, "stray {gap} at {tip:?}");
                }
            }
        }
        previous = Some(target);
    }
    assert!(worst_in < r + tol);
}

#[test]
fn waterline_z_levels_follow_stepdown() -> Result<(), CamError> {
    let got: Vec<f64> = level_loops(&run(&cylinder(64), &config(0.01))?)
        .iter()
        .map(|l| l.0)
        .collect();
    assert_eq!(got, [26.0, 22.0, 18.0, 14.0, 10.0, 6.0, 2.0, 0.0]);
    let mut cfg = config(0.01);
    cfg.stepdown_mm = 10.0;
    let got: Vec<f64> = level_loops(&run(&cylinder(64), &cfg)?)
        .iter()
        .map(|l| l.0)
        .collect();
    assert_eq!(got, [20.0, 10.0, 0.0]);
    Ok(())
}

#[test]
fn waterline_refuses_bad_heights() {
    let mesh = cylinder(32);
    let edits: [fn(&mut WaterlineConfig); 12] = [
        |c| c.top_z_mm = f64::NAN,
        |c| c.bottom_z_mm = f64::NEG_INFINITY,
        |c| c.stepdown_mm = f64::INFINITY,
        |c| c.safe_z_mm = f64::NAN,
        |c| c.chord_tol_mm = f64::NAN,
        |c| c.stepdown_mm = 0.0,
        |c| c.chord_tol_mm = -0.01,
        |c| c.bottom_z_mm = 30.0,
        |c| c.top_z_mm = 29.0,
        |c| c.top_z_mm = 31.0,
        |c| c.bottom_z_mm = -0.5,
        |c| c.safe_z_mm = 30.0,
    ];
    for edit in edits {
        let mut cfg = config(0.01);
        edit(&mut cfg);
        refusal(&ball(), &mesh, &cfg);
    }
    let mut cfg = config(0.01);
    cfg.stepdown_mm = 1.0e-9;
    refusal(&ball(), &mesh, &cfg);
    refusal(&ball(), &mesh, &config(1.0e-12));
}

#[test]
fn waterline_refuses_other_tools() {
    let mesh = cylinder(32);
    for kind in [
        ToolKind::FlatEndMill,
        ToolKind::BullNoseEndMill,
        ToolKind::TwistDrill,
        ToolKind::LatheTurningInsert,
        ToolKind::Tap,
        ToolKind::ThreadMill,
        ToolKind::ChamferMill,
        ToolKind::SpotDrill,
        ToolKind::FaceMill,
        ToolKind::Engraver,
        ToolKind::BoringBar,
        ToolKind::GroovingInsert,
        ToolKind::ThreadingInsert,
    ] {
        let mut tool = ball();
        tool.kind = kind;
        tool.corner_radius_mm = match kind {
            ToolKind::FlatEndMill => 0.0,
            ToolKind::BullNoseEndMill | ToolKind::BoringBar => 1.0,
            _ => tool.corner_radius_mm,
        };
        tool.point_angle_deg = Some(90.0);
        tool.thread_pitch_mm = Some(1.0);
        tool.insert_width_mm = Some(3.0);
        let why = refusal(&tool, &mesh, &config(0.01));
        assert!(why.contains(&format!("{kind:?}")), "{kind:?}: {why}");
    }
    let mut tool = ball();
    tool.shank_diameter_mm = 10.5;
    assert!(refusal(&tool, &mesh, &config(0.01)).contains("shank"));
    let mut tool = ball();
    tool.corner_radius_mm = 1.0;
    refusal(&tool, &mesh, &config(0.01));
}

#[test]
fn waterline_refuses_meshes_that_are_not_convex_bosses() {
    let mut open = cylinder(32);
    open.triangles.pop();
    let mut inward = cylinder(32);
    for t in &mut inward.triangles {
        t.swap(1, 2);
    }
    let pocket = rings(
        &[(20.0, 0.0), (20.0, 30.0), (10.0, 30.0), (10.0, 15.0)],
        32,
        0.0,
    );
    let stepped = rings(
        &[(20.0, 0.0), (20.0, 5.0), (10.0, 5.0), (10.0, 30.0)],
        32,
        0.0,
    );
    let mut pair = cylinder(32);
    let other = cylinder(32);
    let base = pair.positions.len();
    pair.positions
        .extend(other.positions.iter().map(|p| [p[0] + 41.0, p[1], p[2]]));
    pair.triangles
        .extend(other.triangles.iter().map(|t| t.map(|i| i + base)));
    let overhang = rings(&[(10.0, 0.0), (20.0, 30.0)], 32, 0.0);
    let profile: Vec<(f64, f64)> = (1..16)
        .map(|k| {
            let a = PI * k as f64 / 16.0;
            (15.0 * a.sin(), 15.0 - 15.0 * a.cos())
        })
        .collect();
    let sphere = rings(&profile, 32, 0.0);
    let mut sphere_cfg = config(0.01);
    sphere_cfg.top_z_mm = sphere.positions.iter().fold(0.0, |m, p| p[2].max(m));
    sphere_cfg.bottom_z_mm = sphere.positions.iter().fold(30.0, |m, p| p[2].min(m));
    let why = refusal(&ball(), &sphere, &sphere_cfg);
    assert!(why.contains("undercut"), "{why}");
    let cases = [
        (open, "open"),
        (inward, "inward"),
        (pocket, "concave"),
        (stepped, "concave"),
        (pair, "concave"),
        (overhang, "undercut"),
        (l_prism(), "concave"),
    ];
    for (mesh, reason) in cases {
        let why = refusal(&ball(), &mesh, &config(0.01));
        assert!(why.contains(reason), "{reason}: {why}");
    }
    let mut bad = cylinder(32);
    bad.triangles[0][0] = 9999;
    refusal(&ball(), &bad, &config(0.01));
    let mut bad = cylinder(32);
    bad.positions[0][0] = f64::NAN;
    refusal(&ball(), &bad, &config(0.01));
}

#[test]
fn waterline_ignores_zero_area_triangles() -> Result<(), CamError> {
    let mut mesh = cylinder(32);
    mesh.triangles.push([0, 0, 1]);
    mesh.triangles.push([1, 1, 0]);
    run(&mesh, &config(0.01))?;
    Ok(())
}

#[test]
fn waterline_never_gouges_and_stays_within_chord_tolerance() -> Result<(), CamError> {
    let cone = rings(&[(20.0, 0.0), (0.5, 30.0)], 24, 0.1);
    for mesh in [cylinder(48), frustum(48), box_boss(), cone] {
        let op = run(&mesh, &config(0.01))?;
        assert_exact_offset(&mesh, &op, 0.01);
    }
    let coarse = run(&frustum(12), &config(1.0))?;
    assert_exact_offset(&frustum(12), &coarse, 1.0);
    Ok(())
}

#[test]
fn waterline_cylinder_radius_matches_hand_values() -> Result<(), CamError> {
    let n = 1440;
    let sagitta = 20.0 * (1.0 - (PI / n as f64).cos());
    let op = run(&cylinder(n), &config(0.01))?;
    for (z, points) in level_loops(&op) {
        let d: f64 = 30.0 - z;
        let want = if d < 5.0 {
            20.0 + (25.0 - (5.0 - d).powi(2)).sqrt()
        } else {
            25.0
        };
        for p in points {
            let got = p[0].hypot(p[1]);
            assert!((got - want).abs() <= 0.01 + sagitta, "{z}: {got} {want}");
        }
    }
    Ok(())
}

#[test]
fn waterline_frustum_and_box_match_hand_values() -> Result<(), CamError> {
    let n = 1440;
    let sagitta = 20.0 * (1.0 - (PI / n as f64).cos());
    let want = 15.0 + 5.0 / (1.0_f64 / 3.0).atan().cos();
    assert!((want - 20.270).abs() < 1.0e-3);
    let mut cfg = config(0.01);
    cfg.stepdown_mm = 20.0;
    let got = level_loops(&run(&frustum(n), &cfg)?);
    assert_eq!(got[0].0, 10.0);
    for p in &got[0].1 {
        assert!((p[0].hypot(p[1]) - want).abs() <= 0.01 + sagitta);
    }
    for (z, points) in level_loops(&run(&box_boss(), &config(0.01))?) {
        if 30.0 - z < 5.0 {
            continue;
        }
        let mut extreme = [0.0_f64; 2];
        for p in points {
            let out = [(p[0].abs() - 10.0).max(0.0), (p[1].abs() - 10.0).max(0.0)];
            let gap = out[0].hypot(out[1]);
            assert!((5.0..=5.01).contains(&gap), "{z}: {gap} at {p:?}");
            extreme = [extreme[0].max(p[0].abs()), extreme[1].max(p[1].abs())];
        }
        assert!((extreme[0] - 15.0).abs() < 1.0e-6 && (extreme[1] - 15.0).abs() < 1.0e-6);
    }
    Ok(())
}

#[test]
fn waterline_motion_is_rapid_plunge_clockwise_loop_retract() -> Result<(), CamError> {
    let op = run(&box_boss(), &config(0.01))?;
    assert_eq!(op.kind, OperationKind::Waterline);
    assert_eq!(op.stock_to_leave_mm, 0.0);
    assert!(op.validate().is_ok());
    for block in blocks(&op) {
        let start = block[1].target();
        assert!(
            matches!(block[0], ToolMove::Rapid { target, .. } if target == [start[0], start[1], 40.0])
        );
        assert!(matches!(block[1], ToolMove::Linear { feed_mm_min, .. } if feed_mm_min == 200.0));
        let body = &block[2..block.len() - 1];
        let mut area = 0.0;
        let mut from = start;
        for mv in body {
            assert!(matches!(mv, ToolMove::Linear { feed_mm_min, .. } if *feed_mm_min == 800.0));
            let to = mv.target();
            assert_eq!(to[2], start[2]);
            area += from[0] * to[1] - to[0] * from[1];
            from = to;
        }
        assert!(area < 0.0);
        assert_eq!(from, start);
        assert!(
            matches!(block[block.len() - 1], ToolMove::Rapid { target, .. } if target == [start[0], start[1], 40.0])
        );
    }
    for mv in &op.moves {
        assert_eq!(mv.axis(), Z_AXIS);
        assert!(mv.target().iter().all(|v| v.is_finite()));
    }
    Ok(())
}

#[test]
fn waterline_refuses_holder_collision() {
    let mut tool = ToolSpec::ball_endmill(1, 10.0, 10.0, 8000.0, 800.0, 200.0);
    tool.stickout_mm = 10.0;
    tool.holder_diameter_mm = 40.0;
    let why = refusal(&tool, &frustum(64), &config(0.01));
    assert!(why.contains("holder"), "{why}");
}

#[test]
fn waterline_passes_dexel_gouge_and_rapid_checks() -> Result<(), CamError> {
    for mesh in [cylinder(96), frustum(96)] {
        let op = run(&mesh, &config(0.01))?;
        let stock = StockSpec::BoxStock {
            min_mm: [-20.0, -20.0, 0.0],
            max_mm: [20.0, 20.0, 30.0],
        };
        let mut grid = DexelGrid::from_stock(&stock, 0.5)?;
        grid.simulate_operation(&op)?;
        let report = verify_toolpath_gouges(&grid, &mesh, 0.01)?;
        assert!(report.passed, "{report:?}");
        assert!(report.compared_cell_count > 0);
        let rapids = check_program_rapids(&stock, &[op], 0.5)?;
        assert!(rapids.hits.is_empty() && !rapids.unchecked);
    }
    Ok(())
}

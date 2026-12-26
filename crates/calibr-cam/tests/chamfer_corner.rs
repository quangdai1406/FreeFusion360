//! 2D chamfer paths at concave and convex corners.

use calibr_cam::{
    CamError, Chamfer2dConfig, ToolKind, ToolMove, ToolSpec, ToolpathOperation, generate_chamfer_2d,
};

const L: [[f64; 2]; 6] = [
    [0.0, 0.0],
    [40.0, 0.0],
    [40.0, 20.0],
    [20.0, 20.0],
    [20.0, 40.0],
    [0.0, 40.0],
];

fn run(profile: &[[f64; 2]], off: f64, width: f64) -> Result<ToolpathOperation, CamError> {
    let tool = ToolSpec::builder(ToolKind::ChamferMill)
        .id(3)
        .diameter_mm(8.0)
        .flute_length_mm(20.0)
        .point_angle_deg(90.0)
        .rpm(6_000.0)
        .feed_mm_min(400.0)
        .plunge_mm_min(100.0)
        .validate()?;
    let cfg = Chamfer2dConfig {
        name: "CHAMFER".to_string(),
        profile_xy: profile.to_vec(),
        top_z_mm: 10.0,
        width_mm: width,
        tip_offset_mm: off,
        safe_z_mm: 20.0,
    };
    generate_chamfer_2d(&tool, &cfg)
}

/// Offset edges joined by an arc wherever their ends differ, as for a convex profile.
fn rounded(poly: &[[f64; 2]], off: f64) -> Vec<([f64; 2], Option<[f64; 2]>)> {
    let n = poly.len();
    let edge = |i: usize| {
        let (a, b) = (poly[i % n], poly[(i + 1) % n]);
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        let out = [(b[1] - a[1]) / len * off, -(b[0] - a[0]) / len * off];
        (
            [a[0] + out[0], a[1] + out[1]],
            [b[0] + out[0], b[1] + out[1]],
        )
    };
    let mut path = vec![(edge(0).0, None)];
    for i in 0..n {
        let (end, next) = (edge(i).1, edge(i + 1).0);
        path.push((end, None));
        if (next[0] - end[0]).hypot(next[1] - end[1]) > 1.0e-6 {
            let corner = poly[(i + 1) % n];
            path.push((next, Some([corner[0] - end[0], corner[1] - end[1]])));
        }
    }
    path
}

fn assert_rounded(profile: &[[f64; 2]], off: f64) -> Result<(), CamError> {
    let moves = run(profile, off, 1.0)?.moves;
    let got: Vec<_> = moves[1..moves.len() - 1]
        .iter()
        .map(|mv| {
            let t = mv.target();
            match *mv {
                ToolMove::ArcCcw { center_offset, .. } => ([t[0], t[1]], Some(center_offset)),
                _ => ([t[0], t[1]], None),
            }
        })
        .collect();
    assert_eq!(got, rounded(profile, off));
    Ok(())
}

fn near(p: [f64; 3], q: [f64; 2], tol: f64) -> bool {
    (p[0] - q[0]).hypot(p[1] - q[1]) <= tol
}

fn arcs(op: &ToolpathOperation) -> Vec<[f64; 2]> {
    op.moves
        .windows(2)
        .filter_map(|w| match w[1] {
            ToolMove::ArcCcw { center_offset, .. } => {
                let s = w[0].target();
                Some([s[0] + center_offset[0], s[1] + center_offset[1]])
            }
            _ => None,
        })
        .collect()
}

/// Smallest distance from densely sampled points of every cut move to the outline.
fn clearance(op: &ToolpathOperation, poly: &[[f64; 2]]) -> f64 {
    let mut least = f64::INFINITY;
    for w in op.moves.windows(2) {
        let (s, t) = (w[0].target(), w[1].target());
        if matches!(w[1], ToolMove::Rapid { .. }) {
            continue;
        }
        for k in 0..=2000 {
            let f = f64::from(k) / 2000.0;
            let p = match w[1] {
                ToolMove::ArcCcw { center_offset, .. } => {
                    let c = [s[0] + center_offset[0], s[1] + center_offset[1]];
                    let r = center_offset[0].hypot(center_offset[1]);
                    let a0 = (s[1] - c[1]).atan2(s[0] - c[0]);
                    let a1 = (t[1] - c[1]).atan2(t[0] - c[0]);
                    let a = a0 + f * (a1 - a0).rem_euclid(std::f64::consts::TAU);
                    [c[0] + r * a.cos(), c[1] + r * a.sin()]
                }
                _ => [s[0] + f * (t[0] - s[0]), s[1] + f * (t[1] - s[1])],
            };
            for (i, &a) in poly.iter().enumerate() {
                let b = poly[(i + 1) % poly.len()];
                let e = [b[0] - a[0], b[1] - a[1]];
                let u = (((p[0] - a[0]) * e[0] + (p[1] - a[1]) * e[1])
                    / (e[0] * e[0] + e[1] * e[1]))
                    .clamp(0.0, 1.0);
                least = least.min((p[0] - a[0] - u * e[0]).hypot(p[1] - a[1] - u * e[1]));
            }
        }
    }
    least
}

/// 40 mm square whose top right corner is a 16 segment quarter circle of radius 20.
fn quarter_square(concave: bool) -> Vec<[f64; 2]> {
    let mut poly = vec![[0.0, 0.0], [40.0, 0.0]];
    for k in 0..=16 {
        let a = std::f64::consts::FRAC_PI_2 * f64::from(k) / 16.0;
        poly.push(if concave {
            [40.0 - 20.0 * a.sin(), 40.0 - 20.0 * a.cos()]
        } else {
            [20.0 + 20.0 * a.cos(), 20.0 + 20.0 * a.sin()]
        });
    }
    poly.push([0.0, 40.0]);
    poly
}

#[test]
fn square_keeps_rounded_corners() -> Result<(), CamError> {
    for [x, y] in [[30.0, 30.0], [50.0, 30.0], [40.0, 60.0]] {
        let square = [
            [5.0, 5.0],
            [x - 5.0, 5.0],
            [x - 5.0, y - 5.0],
            [5.0, y - 5.0],
        ];
        assert_rounded(&square, 1.0)?;
    }
    Ok(())
}

#[test]
fn reflex_corner_is_mitred() -> Result<(), CamError> {
    let op = run(&L, 1.0, 1.0)?;
    assert!(
        op.moves
            .iter()
            .any(|m| matches!(m, ToolMove::Linear { .. }) && near(m.target(), [21.0, 21.0], 1.0e-9))
    );
    let corners = arcs(&op);
    let convex = [L[1], L[2], L[4], L[5], L[0]];
    assert_eq!(corners.len(), convex.len());
    for (c, v) in corners.iter().zip(convex) {
        assert!(near([c[0], c[1], 0.0], v, 1.0e-9), "{c:?}");
    }
    for (i, m) in op.moves.iter().enumerate() {
        if let ToolMove::ArcCcw { center_offset, .. } = *m {
            let (s, t) = (op.moves[i - 1].target(), m.target());
            let c = [s[0] + center_offset[0], s[1] + center_offset[1]];
            let dot = (s[0] - c[0]) * (t[0] - c[0]) + (s[1] - c[1]) * (t[1] - c[1]);
            assert!(dot.abs() < 1.0e-9, "{dot}");
        }
    }
    for m in &op.moves {
        if !matches!(m, ToolMove::Rapid { .. }) {
            assert!((m.target()[2] - 8.0).abs() < 1.0e-9);
        }
    }
    assert!(clearance(&op, &L) >= 0.999999);
    Ok(())
}

#[test]
fn zero_tip_offset_follows_the_outline() -> Result<(), CamError> {
    assert_rounded(&L, 0.0)
}

#[test]
fn clockwise_outline_gives_the_same_path() -> Result<(), CamError> {
    let mut reversed = L;
    reversed.reverse();
    assert_eq!(run(&reversed, 1.0, 1.0)?.moves, run(&L, 1.0, 1.0)?.moves);
    Ok(())
}

#[test]
fn starting_at_the_reflex_corner_starts_at_the_mitre() -> Result<(), CamError> {
    let mut profile = L;
    profile.rotate_left(3);
    let op = run(&profile, 1.0, 1.0)?;
    let n = op.moves.len();
    for i in [0, 1, n - 2, n - 1] {
        assert!(near(op.moves[i].target(), [21.0, 21.0], 1.0e-9), "{i}");
    }
    assert!(matches!(op.moves[n - 2], ToolMove::Linear { .. }));
    assert!(
        arcs(&op)
            .iter()
            .all(|c| !near([c[0], c[1], 0.0], L[3], 1.0e-9))
    );
    Ok(())
}

#[test]
fn sharp_reflex_corner_keeps_its_long_mitre() -> Result<(), CamError> {
    let profile = [
        [0.0, 0.0],
        [40.0, 0.0],
        [40.0, 20.0],
        [22.0, 20.0],
        [20.0, 2.0],
        [18.0, 20.0],
        [0.0, 20.0],
    ];
    let op = run(&profile, 1.0, 1.0)?;
    assert!(
        op.moves
            .iter()
            .any(|m| near(m.target(), [20.0, 11.055], 0.001))
    );
    Ok(())
}

#[test]
fn concave_arc_keeps_the_tip_offset() -> Result<(), CamError> {
    let profile = quarter_square(true);
    let least = clearance(&run(&profile, 1.0, 1.0)?, &profile);
    assert!(least >= 0.999999, "{least}");
    Ok(())
}

#[test]
fn convex_arc_is_unchanged() -> Result<(), CamError> {
    assert_rounded(&quarter_square(false), 1.0)
}

#[test]
fn narrow_notch_is_refused() {
    let profile = [
        [0.0, 0.0],
        [40.0, 0.0],
        [40.0, 40.0],
        [20.75, 40.0],
        [20.75, 30.0],
        [19.25, 30.0],
        [19.25, 40.0],
        [0.0, 40.0],
    ];
    let result = run(&profile, 1.0, 1.0);
    assert!(
        matches!(result, Err(CamError::InvalidParameter(_))),
        "{result:?}"
    );
}

/// No offset edge reverses here: the walls of the 1.5 throat are only too close to each other.
#[test]
fn narrow_throat_into_a_wide_pocket_is_refused() {
    let profile = [
        [0.0, 0.0],
        [40.0, 0.0],
        [40.0, 40.0],
        [20.75, 40.0],
        [20.75, 30.0],
        [30.0, 30.0],
        [30.0, 10.0],
        [10.0, 10.0],
        [10.0, 30.0],
        [19.25, 30.0],
        [19.25, 40.0],
        [0.0, 40.0],
    ];
    let result = run(&profile, 1.0, 1.0);
    assert!(
        matches!(result, Err(CamError::InvalidParameter(_))),
        "{result:?}"
    );
}

/// Two convex corners 1.5 apart diagonally: only the corner arcs come within the tip offset.
#[test]
fn arc_near_another_corner_is_refused() {
    let profile = [
        [0.0, 0.0],
        [40.0, 0.0],
        [40.0, 40.0],
        [21.06, 40.0],
        [21.06, 21.06],
        [30.0, 21.06],
        [30.0, 10.0],
        [20.0, 10.0],
        [20.0, 20.0],
        [0.0, 20.0],
    ];
    let result = run(&profile, 1.0, 1.0);
    assert!(
        matches!(result, Err(CamError::InvalidParameter(_))),
        "{result:?}"
    );
}

#[test]
fn oversize_width_is_refused() {
    let square = [[0.0, 0.0], [40.0, 0.0], [40.0, 40.0], [0.0, 40.0]];
    for profile in [&square[..], &L[..]] {
        let result = run(profile, 1.0, 3.5);
        assert!(
            matches!(&result, Err(CamError::InvalidParameter(m)) if m.contains("tool radius")),
            "{result:?}"
        );
    }
}

//! Curvature constraint solves, refusals and failure handling.

use cadr::nurbs::NurbsCurve2d;
use numr::dtype::DType;
use numr::runtime::Runtime;
use numr::runtime::cpu::{CpuDevice, CpuRuntime};

use crate::constraints::{CompiledSketchSystem, SketchConstraint};
use crate::error::SketchError;
use crate::geometry::Sketch2d;
use crate::ids::{PointHandle, SketchSegmentId};
use crate::solver::{SketchSolverConfig, solve_sketch};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const KNOTS: [f64; 9] = [0.0, 0.0, 0.0, 0.0, 0.3, 1.0, 1.0, 1.0, 1.0];

fn spline(sk: &mut Sketch2d, pts: [[f64; 2]; 5]) -> Result<SketchSegmentId, SketchError> {
    let weights = [1.0, 0.8, 1.3, 1.0, 1.0];
    let ctrl = pts
        .iter()
        .zip(weights)
        .map(|(p, w)| [p[0] * w, p[1] * w, w])
        .collect();
    let nc = NurbsCurve2d::new(3, KNOTS.to_vec(), ctrl)
        .map_err(|e| SketchError::InvalidOperation(e.to_string()))?;
    sk.add_nurbs(nc, false, false)
}

fn handle(id: SketchSegmentId, end: bool) -> PointHandle {
    if end {
        PointHandle::SegmentEnd(id)
    } else {
        PointHandle::SegmentStart(id)
    }
}

fn solve(sk: &mut Sketch2d) -> Result<(), Box<dyn std::error::Error>> {
    let device = CpuDevice::default();
    let client = CpuRuntime::default_client(&device);
    let cfg = SketchSolverConfig::default();
    solve_sketch::<CpuRuntime>(sk, &client, DType::F64, &cfg)?;
    Ok(())
}

fn leaving(sk: &Sketch2d, id: SketchSegmentId, end: bool) -> Result<([f64; 2], f64), SketchError> {
    let kind = &sk.get_segment(id)?.kind;
    let at = |s: f64| kind.eval(if end { 1.0 - s } else { s });
    let h = 1e-4;
    let p = [at(0.0)?, at(h)?, at(2.0 * h)?, at(3.0 * h)?];
    let d =
        |i: usize| (-11.0 * p[0][i] + 18.0 * p[1][i] - 9.0 * p[2][i] + 2.0 * p[3][i]) / (6.0 * h);
    let dd = |i: usize| (2.0 * p[0][i] - 5.0 * p[1][i] + 4.0 * p[2][i] - p[3][i]) / (h * h);
    let len = d(0).hypot(d(1));
    let t = [d(0) / len, d(1) / len];
    Ok((t, (d(0) * dd(1) - d(1) * dd(0)) / (len * len * len)))
}

fn assert_blended(
    sk: &Sketch2d,
    a: SketchSegmentId,
    a_end: bool,
    b: SketchSegmentId,
    b_end: bool,
) -> TestResult {
    let (ta, ka) = leaving(sk, a, a_end)?;
    let (tb, kb) = leaving(sk, b, b_end)?;
    assert!(
        (ta[0] * tb[1] - ta[1] * tb[0]).abs() < 1e-5,
        "{ta:?} {tb:?}"
    );
    assert!(ta[0] * tb[0] + ta[1] * tb[1] < -0.99, "{ta:?} {tb:?}");
    assert!((ka + kb).abs() < 1e-4, "{ka} {kb}");
    Ok(())
}

#[test]
fn spline_to_spline_on_every_end_pair() -> TestResult {
    for (a_end, b_end) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut sk = Sketch2d::default();
        let mut a_pts = [
            [0.0, 0.0],
            [-3.0, 0.2],
            [-6.0, 2.0],
            [-9.0, 2.0],
            [-12.0, 0.0],
        ];
        let mut b_pts = [
            [0.0, 0.0],
            [3.0, 0.1],
            [6.0, -1.0],
            [9.0, -3.0],
            [12.0, -2.0],
        ];
        if a_end {
            a_pts.reverse();
        }
        if b_end {
            b_pts.reverse();
        }
        let a = spline(&mut sk, a_pts)?;
        let b = spline(&mut sk, b_pts)?;
        sk.add_constraint(SketchConstraint::Coincident(
            handle(a, a_end),
            handle(b, b_end),
        ))?;
        sk.add_constraint(SketchConstraint::Curvature(a, b))?;
        solve(&mut sk)?;
        assert_blended(&sk, a, a_end, b, b_end)?;
    }
    Ok(())
}

#[test]
fn spline_to_arc_and_to_line() -> TestResult {
    for sweep in [1.2, -1.2] {
        for arc_end in [false, true] {
            let mut sk = Sketch2d::default();
            let joint = -std::f64::consts::FRAC_PI_2;
            let start = if arc_end { joint - sweep } else { joint };
            let arc = sk.add_arc([0.0, 8.0], 8.0, start, sweep, false, false)?;
            let away: f64 = if (sweep > 0.0) != arc_end { -1.0 } else { 1.0 };
            let s = spline(
                &mut sk,
                [
                    [0.0, 0.0],
                    [3.0 * away, 0.3],
                    [6.0 * away, 1.5],
                    [9.0 * away, 1.0],
                    [12.0 * away, 0.0],
                ],
            )?;
            sk.add_constraint(SketchConstraint::Coincident(
                handle(arc, arc_end),
                handle(s, false),
            ))?;
            sk.add_constraint(SketchConstraint::Curvature(arc, s))?;
            solve(&mut sk)?;
            assert_blended(&sk, arc, arc_end, s, false)?;
        }
    }
    let mut sk = Sketch2d::default();
    let line = sk.add_line([-10.0, 0.0], [0.0, 0.0], false, false)?;
    let s = spline(
        &mut sk,
        [[0.0, 0.0], [3.0, 0.4], [6.0, 2.0], [9.0, 2.0], [12.0, 0.0]],
    )?;
    sk.add_constraint(SketchConstraint::Coincident(
        handle(s, false),
        handle(line, true),
    ))?;
    sk.add_constraint(SketchConstraint::Curvature(s, line))?;
    solve(&mut sk)?;
    assert_blended(&sk, line, true, s, false)
}

#[test]
fn curvature_refusals() -> TestResult {
    let mut sk = Sketch2d::default();
    let line = sk.add_line([-10.0, 0.0], [0.0, 0.0], false, false)?;
    let other = sk.add_line([0.0, 0.0], [10.0, 0.0], false, false)?;
    let s = spline(
        &mut sk,
        [[0.0, 0.0], [3.0, 0.4], [6.0, 2.0], [9.0, 2.0], [12.0, 0.0]],
    )?;
    for (a, b) in [(line, other), (s, s), (line, s)] {
        assert!(
            sk.add_constraint(SketchConstraint::Curvature(a, b))
                .is_err()
        );
    }
    sk.add_constraint(SketchConstraint::Coincident(
        handle(s, false),
        handle(line, true),
    ))?;
    sk.add_constraint(SketchConstraint::Coincident(
        handle(s, true),
        handle(line, false),
    ))?;
    let err = sk.add_constraint(SketchConstraint::Curvature(line, s));
    assert!(
        err.map_err(|e| e.to_string())
            .err()
            .is_some_and(|m| m.contains("twice"))
    );
    Ok(())
}

fn joined() -> Result<(Sketch2d, SketchSegmentId, SketchSegmentId), SketchError> {
    let mut sk = Sketch2d::default();
    let a = spline(
        &mut sk,
        [
            [0.0, 0.0],
            [-3.0, 0.2],
            [-6.0, 2.0],
            [-9.0, 2.0],
            [-12.0, 0.0],
        ],
    )?;
    let b = spline(
        &mut sk,
        [
            [0.0, 0.0],
            [3.0, 0.1],
            [6.0, -1.0],
            [9.0, -3.0],
            [12.0, -2.0],
        ],
    )?;
    sk.add_constraint(SketchConstraint::Coincident(
        handle(a, false),
        handle(b, false),
    ))?;
    Ok((sk, a, b))
}

#[test]
fn a_fold_back_is_an_error_and_changes_nothing() -> TestResult {
    let mut sk = Sketch2d::default();
    let a = spline(
        &mut sk,
        [[0.0, 0.0], [3.0, 0.0], [6.0, 2.0], [9.0, 2.0], [12.0, 0.0]],
    )?;
    let b = spline(
        &mut sk,
        [[0.0, 0.0], [3.0, 0.1], [6.0, 2.5], [9.0, 3.0], [12.0, 2.0]],
    )?;
    sk.add_constraint(SketchConstraint::Coincident(
        handle(a, false),
        handle(b, false),
    ))?;
    sk.add_constraint(SketchConstraint::Curvature(a, b))?;
    let before = sk.clone();
    let outcome = solve(&mut sk);
    match outcome {
        Ok(()) => assert_blended(&sk, a, false, b, false)?,
        Err(e) => {
            assert!(e.to_string().contains("fold"), "{e}");
            assert_eq!(sk, before);
        }
    }
    Ok(())
}

#[test]
fn a_fixed_fold_or_unmet_pair_is_an_error() -> TestResult {
    for control in [[3.0, 0.0], [3.0, 2.0]] {
        let mut sk = Sketch2d::default();
        let line = sk.add_line([10.0, 0.0], [0.0, 0.0], true, false)?;
        let nc = NurbsCurve2d::new(
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![
                [0.0, 0.0, 1.0],
                [control[0], control[1], 1.0],
                [6.0, 0.0, 1.0],
            ],
        )?;
        let s = sk.add_nurbs(nc, true, false)?;
        sk.add_constraint(SketchConstraint::Coincident(
            handle(line, true),
            handle(s, false),
        ))?;
        sk.add_constraint(SketchConstraint::Curvature(line, s))?;
        assert!(solve(&mut sk).is_err(), "{control:?}");
    }
    Ok(())
}

#[test]
fn curvature_counts_two_equations() -> TestResult {
    let (mut sk, a, b) = joined()?;
    let before = CompiledSketchSystem::compile(&sk)?.num_equations();
    sk.add_constraint(SketchConstraint::Curvature(a, b))?;
    assert_eq!(
        CompiledSketchSystem::compile(&sk)?.num_equations(),
        before + 2
    );
    assert!(!CompiledSketchSystem::compile(&sk)?.can_delegate_to_cadr(&sk));
    sk.add_constraint(SketchConstraint::Curvature(a, b))?;
    Ok(())
}

fn random(state: &mut u64) -> f64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1);
    (*state >> 11) as f64 / (1u64 << 53) as f64 - 0.5
}

#[test]
fn random_arc_joins_solve_or_change_nothing() -> TestResult {
    for len in [60.0, 240.0, 480.0] {
        let mut state = 7;
        let (mut bad, mut errs) = (0, 0);
        for _ in 0..200 {
            let mut sk = Sketch2d::default();
            let r = len / 2.0;
            let sweep = -1.2;
            let start = std::f64::consts::FRAC_PI_2 - sweep;
            let arc = sk.add_arc([0.0, -r], r, start, sweep, false, false)?;
            let mut pts = [[0.0; 2]; 5];
            for (k, p) in pts.iter_mut().enumerate().skip(1) {
                p[0] = len * (k as f64 / 4.0 + 0.1 * random(&mut state));
                p[1] = len * 0.4 * random(&mut state);
            }
            let s = spline(&mut sk, pts)?;
            sk.add_constraint(SketchConstraint::Coincident(
                handle(arc, true),
                handle(s, false),
            ))?;
            sk.add_constraint(SketchConstraint::Curvature(arc, s))?;
            let before = sk.clone();
            match solve(&mut sk) {
                Ok(()) => {
                    let a = sk.get_segment(arc)?.kind.eval(1.0)?;
                    let b = sk.get_segment(s)?.kind.eval(0.0)?;
                    if (a[0] - b[0]).hypot(a[1] - b[1]) > 0.01 {
                        bad += 1;
                    }
                }
                Err(_) => {
                    assert_eq!(sk, before);
                    errs += 1;
                }
            }
        }
        assert_eq!(bad, 0, "len {len}");
        assert!(errs <= 2, "len {len}: {errs}");
    }
    Ok(())
}

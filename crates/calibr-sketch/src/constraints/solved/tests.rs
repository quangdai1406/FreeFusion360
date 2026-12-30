use cadr::constraints::ConstraintStatus;
use numr::dtype::DType;
use numr::runtime::cpu::{CpuClient, CpuDevice, CpuRuntime};

use crate::constraints::{CompiledSketchSystem, SketchConstraint};
use crate::error::SketchError;
use crate::geometry::{RecomputeMode, Sketch2d, SketchSegmentKind, dist2};
use crate::ids::{PointHandle, SketchEntityRef, SketchSegmentId};
use crate::solver::{
    DragTarget, SketchSolveReport, SketchSolverConfig, drag_solve, solve_if_immediate, solve_sketch,
};

fn solve(sk: &mut Sketch2d) -> Result<SketchSolveReport, SketchError> {
    let client = CpuClient::new(CpuDevice::new());
    solve_sketch::<CpuRuntime>(sk, &client, DType::F64, &SketchSolverConfig::default())
}

fn corner(
    size: f64,
    leave_deg: f64,
) -> Result<(Sketch2d, SketchSegmentId, SketchSegmentId), SketchError> {
    let mut sk = Sketch2d::xy();
    let dir = leave_deg.to_radians();
    let line = sk.add_line(
        [-size * dir.cos(), -size * dir.sin()],
        [0.0, 0.0],
        false,
        false,
    )?;
    let arc = sk.add_segment(
        SketchSegmentKind::Arc {
            center: [0.0, size * 0.5],
            radius: size * 0.5,
            start_angle: -std::f64::consts::FRAC_PI_2,
            sweep: std::f64::consts::FRAC_PI_2,
        },
        false,
        false,
    )?;
    sk.add_constraint(SketchConstraint::Coincident(
        PointHandle::SegmentEnd(line),
        PointHandle::SegmentStart(arc),
    ))?;
    solve(&mut sk)?;
    Ok((sk, line, arc))
}

fn tangent_error(
    sk: &Sketch2d,
    line: SketchSegmentId,
    arc: SketchSegmentId,
) -> Result<f64, SketchError> {
    let SketchSegmentKind::Line { start, end } = sk.get_segment(line)?.kind else {
        return Err(SketchError::InvalidOperation("not a line".to_owned()));
    };
    let SketchSegmentKind::Arc { center, radius, .. } = sk.get_segment(arc)?.kind else {
        return Err(SketchError::InvalidOperation("not an arc".to_owned()));
    };
    let (dx, dy) = (end[0] - start[0], end[1] - start[1]);
    let cross = (center[0] - start[0]) * dy - (center[1] - start[1]) * dx;
    Ok((cross.abs() / dx.hypot(dy) - radius).abs())
}

#[test]
fn unsolved_tangent_returns_an_error_and_moves_nothing() -> Result<(), SketchError> {
    let mut refused = 0;
    for size in [0.05, 10.0, 500.0] {
        for leave in [5.0, 30.0, 60.0, 90.0, 135.0, 170.0] {
            let (mut sk, line, arc) = corner(size, leave)?;
            sk.add_constraint(SketchConstraint::Tangent(line, arc))?;
            let before = sk.segments.clone();
            match solve(&mut sk) {
                Ok(_) => {
                    let off = tangent_error(&sk, line, arc)?;
                    assert!(off <= 1e-6, "size {size} leave {leave}: success, off {off}");
                }
                Err(_) => {
                    refused += 1;
                    assert_eq!(sk.segments, before, "size {size} leave {leave}");
                }
            }
        }
    }
    assert!(
        refused > 0,
        "no sharp corner was hard enough to test the refusal"
    );
    Ok(())
}

#[test]
fn solvable_tangent_still_solves() -> Result<(), SketchError> {
    for size in [0.05, 10.0, 500.0, 5000.0] {
        let mut sk = Sketch2d::xy();
        let line = sk.add_line([-size, 0.1 * size], [size, 0.1 * size], false, false)?;
        let circle = sk.add_circle([0.0, size * 0.5], size * 0.3, false, false)?;
        sk.add_constraint(SketchConstraint::Tangent(line, circle))?;
        let rep = solve(&mut sk);
        assert!(rep.is_ok(), "size {size}: {rep:?}");
    }
    Ok(())
}

#[test]
fn dragged_tangent_joint_stays_closed_and_tangent() -> Result<(), SketchError> {
    let client = CpuClient::new(CpuDevice::new());
    let cfg = SketchSolverConfig {
        max_iterations: 25,
        ..SketchSolverConfig::default()
    };
    for size in [10.0, 100.0, 1000.0] {
        let (mut sk, line, arc) = corner(size, 0.0)?;
        sk.add_constraint(SketchConstraint::Tangent(line, arc))?;
        let handle = PointHandle::SegmentStart(line);
        let from = sk.resolve_point_handle(handle)?;
        for step in 1..=10 {
            let t = f64::from(step) / 10.0;
            let target_xy = [from[0] + 0.3 * size * t, from[1] + 0.4 * size * t];
            let target = DragTarget { handle, target_xy };
            drag_solve::<CpuRuntime>(&mut sk, &[target], &client, DType::F64, &cfg)?;
            let gap = dist2(
                sk.resolve_point_handle(PointHandle::SegmentEnd(line))?,
                sk.resolve_point_handle(PointHandle::SegmentStart(arc))?,
            );
            assert!(gap <= 1e-6, "size {size} step {step}: joint open by {gap}");
            assert!(
                tangent_error(&sk, line, arc)? <= 1e-6,
                "size {size} step {step}"
            );
        }
    }
    Ok(())
}

#[test]
fn drivers_of_every_size_are_judged_in_millimetres() -> Result<(), SketchError> {
    for length in [0.01, 40.0, 10_000.0] {
        for (wanted, fits) in [(length, true), (length * 1.25, false)] {
            let mut sk = Sketch2d::xy();
            let line = sk.add_line([0.0, 0.0], [length, 0.0], true, false)?;
            sk.add_constraint(SketchConstraint::Distance(
                PointHandle::SegmentStart(line),
                PointHandle::SegmentEnd(line),
                wanted,
            ))?;
            assert_eq!(
                solve(&mut sk).is_ok(),
                fits,
                "length {length} wanted {wanted}"
            );
        }
    }
    Ok(())
}

fn two_lengths(second: f64) -> Result<Sketch2d, SketchError> {
    let mut sk = Sketch2d::xy();
    let line = sk.add_line([0.0, 0.0], [40.0, 0.0], false, false)?;
    for length in [40.0, second] {
        sk.add_constraint(SketchConstraint::Distance(
            PointHandle::SegmentStart(line),
            PointHandle::SegmentEnd(line),
            length,
        ))?;
    }
    Ok(sk)
}

#[test]
fn conflicting_lengths_move_nothing_and_equal_ones_are_accepted() -> Result<(), SketchError> {
    let mut sk = two_lengths(50.0)?;
    let before = sk.clone();
    assert!(solve(&mut sk).is_err());
    assert_eq!(sk, before);
    let rep = solve(&mut two_lengths(40.0)?)?;
    assert!(matches!(
        rep.status,
        ConstraintStatus::OverConstrained { .. }
    ));
    Ok(())
}

#[test]
fn driven_and_disabled_constraints_are_not_judged() -> Result<(), SketchError> {
    for driven in [true, false] {
        let mut sk = two_lengths(50.0)?;
        let id = sk.constraints.keys().next_back().copied();
        let id = id.ok_or_else(|| SketchError::InvalidOperation("none".to_owned()))?;
        if driven {
            sk.set_constraint_driven(id, true)?;
        } else {
            sk.set_constraint_enabled(id, false)?;
        }
        solve(&mut sk)?;
    }
    Ok(())
}

#[test]
fn a_miss_that_is_not_a_number_is_refused() -> Result<(), SketchError> {
    let sk = two_lengths(40.0)?;
    let mut compiled = CompiledSketchSystem::compile(&sk)?;
    compiled.vars.fill(f64::NAN);
    assert!(compiled.reject_unmet(&sk, 1e-7).is_err());
    Ok(())
}

#[test]
fn deferred_sketch_still_reports_an_unmet_constraint() -> Result<(), SketchError> {
    let client = CpuClient::new(CpuDevice::new());
    let mut sk = two_lengths(50.0)?;
    sk.set_recompute_mode(RecomputeMode::DeferredOnExit);
    let before = sk.segments.clone();
    let rep = solve_if_immediate::<CpuRuntime>(
        &mut sk,
        &client,
        DType::F64,
        &SketchSolverConfig::default(),
    )?;
    assert!(rep.deferred);
    assert_eq!(rep.status, ConstraintStatus::Inconsistent);
    assert_eq!(sk.segments, before);
    Ok(())
}

#[test]
fn a_solve_never_moves_fixed_geometry_to_meet_a_constraint() -> Result<(), SketchError> {
    for size in [10.0, 100.0, 300.0] {
        for round in [false, true] {
            let mut sk = Sketch2d::xy();
            let line = sk.add_line([-size, 0.0], [size, 0.0], false, false)?;
            let (centre, radius) = ([0.0, size * 0.5], size * 0.45);
            let other = if round {
                sk.add_circle(centre, radius, false, false)?
            } else {
                sk.add_segment(
                    SketchSegmentKind::Arc {
                        center: centre,
                        radius,
                        start_angle: -std::f64::consts::FRAC_PI_2,
                        sweep: std::f64::consts::FRAC_PI_2,
                    },
                    false,
                    false,
                )?
            };
            for held in [line, other] {
                sk.add_constraint(SketchConstraint::Fixed(SketchEntityRef::Segment(held)))?;
            }
            solve(&mut sk)?;
            sk.add_constraint(SketchConstraint::Tangent(line, other))?;
            let before = sk.segments.clone();
            assert!(solve(&mut sk).is_err(), "size {size} round {round}");
            assert_eq!(sk.segments, before, "size {size} round {round}");
        }
    }
    Ok(())
}

#[test]
fn a_fixed_line_is_not_stretched_to_meet_a_length() -> Result<(), SketchError> {
    for length in [1000.0, 10_000.0] {
        let mut sk = Sketch2d::xy();
        let line = sk.add_line([0.0, 0.0], [length, 0.0], false, false)?;
        sk.add_segment(
            SketchSegmentKind::Arc {
                center: [0.0, 100.0],
                radius: 10.0,
                start_angle: 0.0,
                sweep: 1.0,
            },
            false,
            false,
        )?;
        sk.add_constraint(SketchConstraint::Fixed(SketchEntityRef::Segment(line)))?;
        sk.add_constraint(SketchConstraint::Distance(
            PointHandle::SegmentStart(line),
            PointHandle::SegmentEnd(line),
            length * 1.0005,
        ))?;
        let before = sk.segments.clone();
        assert!(solve(&mut sk).is_err(), "length {length}");
        assert_eq!(sk.segments, before, "length {length}");
    }
    Ok(())
}

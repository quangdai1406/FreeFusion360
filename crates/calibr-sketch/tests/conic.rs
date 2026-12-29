//! Conic curves: the shoulder point, the circle case, end tangents and refusals.

use calibr_sketch::{Sketch2d, SketchSegmentKind};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn conic(points: [[f64; 2]; 3], rho: f64) -> Result<SketchSegmentKind, Box<dyn std::error::Error>> {
    let mut sk = Sketch2d::xy();
    let id = sk.add_conic(points[0], points[1], points[2], rho, false, false)?;
    Ok(sk.get_segment(id)?.kind.clone())
}

#[test]
fn the_middle_sits_at_rho_between_chord_and_apex() -> TestResult {
    for rho in [0.001, 0.3, 0.5, 0.7, 0.8] {
        let kind = conic([[0.0, 0.0], [5.0, 8.0], [10.0, 0.0]], rho)?;
        let middle = kind.eval(0.5)?;
        assert!((middle[0] - 5.0).abs() < 1e-9 && (middle[1] - 8.0 * rho).abs() < 1e-9);
        assert_eq!(kind.eval(0.0)?, [0.0, 0.0]);
        assert_eq!(kind.eval(1.0)?, [10.0, 0.0]);
        let start = kind.unit_tangent(0.0)?;
        assert!((start[1] / start[0] - 1.6).abs() < 1e-6, "{start:?}");
    }
    Ok(())
}

#[test]
fn the_circle_weight_gives_a_true_quarter_circle() -> TestResult {
    let weight = std::f64::consts::FRAC_1_SQRT_2;
    let kind = conic(
        [[10.0, 0.0], [10.0, 10.0], [0.0, 10.0]],
        weight / (1.0 + weight),
    )?;
    for step in 0..=20 {
        let p = kind.eval(f64::from(step) / 20.0)?;
        assert!((p[0].hypot(p[1]) - 10.0).abs() < 1e-9, "{p:?}");
    }
    Ok(())
}

#[test]
fn impossible_conics_are_refused() {
    let good = [[0.0, 0.0], [5.0, 8.0], [10.0, 0.0]];
    for rho in [0.0, 1.0, -0.1, 1.5, f64::NAN, 0.000_5, 0.801, 0.99] {
        assert!(conic(good, rho).is_err(), "{rho}");
    }
    for points in [
        [[0.0, 0.0], [5.0, 0.0], [10.0, 0.0]],
        [[0.0, 0.0], [5.0, 8.0], [0.0, 0.0]],
        [[0.0, 0.0], [0.0, 0.0], [10.0, 0.0]],
        [[0.0, 0.0], [f64::INFINITY, 8.0], [10.0, 0.0]],
    ] {
        assert!(conic(points, 0.5).is_err(), "{points:?}");
    }
}

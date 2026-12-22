//! The contour path must stay clear of the outline it follows.

use calibr_cam::{CamError, Contour2dConfig, ContourSide, ToolMove, ToolSpec, generate_contour_2d};

fn distance(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let e = [b[0] - a[0], b[1] - a[1]];
    let length = e[0] * e[0] + e[1] * e[1];
    let t = (((p[0] - a[0]) * e[0] + (p[1] - a[1]) * e[1]) / length).clamp(0.0, 1.0);
    (p[0] - a[0] - t * e[0]).hypot(p[1] - a[1] - t * e[1])
}

fn closest_straight_move(outline: &[[f64; 2]]) -> Result<f64, CamError> {
    let tool = ToolSpec::flat_endmill(1, 6.0, 20.0, 12_000.0, 500.0, 100.0);
    let op = generate_contour_2d(
        &tool,
        &Contour2dConfig {
            name: "outer".to_owned(),
            profile_xy: outline.to_vec(),
            side: ContourSide::Outer,
            top_z_mm: 10.0,
            bottom_z_mm: 0.0,
            safe_z_mm: 20.0,
            stepdown_mm: 10.0,
            lead_radius_mm: 3.0,
            stock_to_leave_mm: 0.2,
        },
    )?;
    let mut at = [0.0_f64; 3];
    let mut closest = f64::INFINITY;
    for step in &op.moves {
        let to = step.target();
        if matches!(step, ToolMove::Linear { .. }) && at[2] < 10.0 && to[2] < 10.0 {
            for i in 0..=400 {
                let f = f64::from(i) / 400.0;
                let p = [at[0] + f * (to[0] - at[0]), at[1] + f * (to[1] - at[1])];
                for (&a, &b) in outline.iter().zip(outline.iter().cycle().skip(1)) {
                    closest = closest.min(distance(p, a, b));
                }
            }
        }
        at = to;
    }
    Ok(closest)
}

#[test]
fn inside_corners_are_not_cut() -> Result<(), CamError> {
    let l_shape = [
        [0.0, 0.0],
        [40.0, 0.0],
        [40.0, 15.0],
        [15.0, 15.0],
        [15.0, 40.0],
        [0.0, 40.0],
    ];
    let u_shape = [
        [0.0, 0.0],
        [40.0, 0.0],
        [40.0, 40.0],
        [30.0, 40.0],
        [30.0, 20.0],
        [10.0, 20.0],
        [10.0, 40.0],
        [0.0, 40.0],
    ];
    for outline in [&l_shape[..], &u_shape[..]] {
        let closest = closest_straight_move(outline)?;
        assert!(closest > 3.19, "{closest}");
    }
    Ok(())
}

#[test]
fn a_slot_narrower_than_the_tool_is_refused() {
    let slot = [
        [0.0, 0.0],
        [40.0, 0.0],
        [40.0, 40.0],
        [22.0, 40.0],
        [22.0, 20.0],
        [18.0, 20.0],
        [18.0, 40.0],
        [0.0, 40.0],
    ];
    assert!(closest_straight_move(&slot).is_err());
}

#[test]
fn a_filleted_inside_corner_gets_a_contour_from_any_start_vertex() -> Result<(), CamError> {
    let mut outline = vec![[0.0, 0.0], [40.0, 0.0], [40.0, 15.0]];
    for i in 0..=12 {
        let angle = (270.0 - 7.5 * f64::from(i)).to_radians();
        outline.push([20.0 + 5.0 * angle.cos(), 20.0 + 5.0 * angle.sin()]);
    }
    outline.extend([[15.0, 40.0], [0.0, 40.0]]);
    for start in 0..outline.len() {
        let mut turned = outline.clone();
        turned.rotate_left(start);
        let closest = closest_straight_move(&turned)?;
        assert!(closest > 3.19, "start {start}: {closest}");
    }
    Ok(())
}

#[test]
fn a_large_outline_that_does_not_fit_is_refused() {
    let mut outline: Vec<[f64; 2]> = (0..496)
        .map(|i| {
            let angle = 0.05 + f64::from(i) / 496.0 * (std::f64::consts::TAU - 0.1);
            [100.0 * angle.cos(), 100.0 * angle.sin()]
        })
        .collect();
    outline.extend([[100.0, -2.0], [60.0, -2.0], [60.0, 2.0], [100.0, 2.0]]);
    assert!(closest_straight_move(&outline).is_err());
}

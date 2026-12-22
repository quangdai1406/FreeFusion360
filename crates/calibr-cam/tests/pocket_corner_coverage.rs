//! Filleted pockets must be cleared to the middle.

use calibr_cam::{AdaptivePocketConfig, ToolSpec, generate_adaptive_pocket};

fn rounded_square(side: f64, radius: f64) -> Vec<[f64; 2]> {
    let corners = [
        ([side - radius, radius], -90.0_f64),
        ([side - radius, side - radius], 0.0),
        ([radius, side - radius], 90.0),
        ([radius, radius], 180.0),
    ];
    let mut outline = Vec::new();
    for (center, start) in corners {
        for step in 0..=8 {
            let angle = (start + 90.0 * f64::from(step) / 8.0).to_radians();
            outline.push([
                center[0] + radius * angle.cos(),
                center[1] + radius * angle.sin(),
            ]);
        }
    }
    outline
}

#[test]
fn rings_continue_past_corners_that_collapse() -> Result<(), Box<dyn std::error::Error>> {
    for (radius, tool_d) in [(4.0, 6.0), (4.0, 3.0), (6.0, 6.0), (2.0, 6.0)] {
        let tool = ToolSpec::flat_endmill(1, tool_d, 20.0, 8000.0, 500.0, 150.0);
        let op = generate_adaptive_pocket(
            &tool,
            &AdaptivePocketConfig {
                name: "p".to_owned(),
                boundary_xy: rounded_square(30.0, radius),
                top_z_mm: 5.0,
                bottom_z_mm: 0.0,
                safe_z_mm: 15.0,
                stepover_mm: 0.45 * tool_d,
                stepdown_mm: 5.0,
                stock_to_leave_mm: 0.1,
                trochoidal_pitch_mm: None,
            },
        )?;
        let innermost = op
            .moves
            .iter()
            .map(|step| step.target())
            .filter(|t| t[2] < 0.001)
            .map(|t| (t[0] - 15.0).abs().max((t[1] - 15.0).abs()))
            .fold(f64::INFINITY, f64::min);
        assert!(
            innermost <= tool_d / 2.0,
            "R{radius} D{tool_d}: {innermost}"
        );
    }
    Ok(())
}

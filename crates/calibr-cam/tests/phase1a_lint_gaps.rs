//! Safety lint gaps found in the W-1A.3 check: incremental rapids and rapids with unknown Z.

use calibr_cam::{CamError, lint_gcode_safety};

const MIN_Z: f64 = 5.0;

fn lint_low_rapids(body: &str) -> Result<usize, CamError> {
    let text = format!("%\nG90 G21 G17\n{body}\nM05\nM30\n%\n");
    Ok(lint_gcode_safety(&text, MIN_Z, false)?.low_rapid_count)
}

#[test]
fn incremental_rapid_down_below_min_z_is_counted() -> Result<(), CamError> {
    let body = "G53 G00 Z0.000\nG00 X0.000 Y0.000 Z10.000\nS1000 M03\nG91\nG00 Z-8.000\nG90";
    assert_eq!(lint_low_rapids(body)?, 1);
    Ok(())
}

#[test]
fn incremental_rapid_that_stays_above_min_z_is_not_counted() -> Result<(), CamError> {
    let body = "G53 G00 Z0.000\nG00 X0.000 Y0.000 Z10.000\nS1000 M03\nG91\nG00 Z-3.000\nG90";
    assert_eq!(lint_low_rapids(body)?, 0);
    Ok(())
}

#[test]
fn incremental_rapid_with_unknown_start_z_is_counted() -> Result<(), CamError> {
    let body = "S1000 M03\nG91\nG00 Z-8.000\nG90";
    assert_eq!(lint_low_rapids(body)?, 1);
    Ok(())
}

#[test]
fn lateral_rapid_with_no_known_z_and_no_retract_is_counted() -> Result<(), CamError> {
    assert_eq!(lint_low_rapids("S1000 M03\nG00 X10.000 Y10.000")?, 1);
    Ok(())
}

#[test]
fn lateral_rapid_right_after_machine_retract_is_not_counted() -> Result<(), CamError> {
    assert_eq!(
        lint_low_rapids("G53 G00 Z0.000\nG00 X10.000 Y10.000\nS1000 M03")?,
        0
    );
    Ok(())
}

#[test]
fn incremental_feed_down_moves_the_modal_z_for_the_next_lateral_rapid() -> Result<(), CamError> {
    let body = "G53 G00 Z0.000\nG00 X0.000 Y0.000 Z10.000\nS1000 M03\nG91\nG01 Z-9.000 F100.0\nG90\nG00 X5.000";
    assert_eq!(lint_low_rapids(body)?, 1);
    Ok(())
}

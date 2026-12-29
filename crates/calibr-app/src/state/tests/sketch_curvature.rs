//! Curvature sketch constraint through app state and save/load.

use calibr::sketch::{IconCullConfig, PointHandle, Sketch2d, SketchConstraint};

use crate::error::AppError;
use crate::state::StudioState;

#[test]
fn curvature_applies_saves_and_reloads() -> Result<(), AppError> {
    let mut sk = Sketch2d::xy();
    let a = sk.add_line([-10.0, 0.0], [0.0, 0.0], true, false)?;
    let b = sk.add_arc(
        [0.0, 5.0],
        5.0,
        -std::f64::consts::FRAC_PI_2,
        1.0,
        false,
        false,
    )?;
    sk.add_constraint(SketchConstraint::Coincident(
        PointHandle::SegmentEnd(a),
        PointHandle::SegmentStart(b),
    ))?;
    let mut state = StudioState {
        active_sketch: Some((sk, IconCullConfig::default())),
        ..StudioState::default()
    };
    state.selected_sketch_segments.insert(a);
    let err = state.apply_constraint_to_selected_segments("curvature");
    assert!(err.is_err_and(|e| {
        e.to_string()
            .contains("Curvature requires 2 selected segments")
    }));
    state.selected_sketch_segments.insert(b);
    let err = state.apply_constraint_to_selected_segments("curvature");
    assert!(err.is_err_and(|e| e.to_string().contains("needs a spline")));

    let json = serde_json::to_string(&SketchConstraint::Curvature(a, b))
        .map_err(|e| AppError::Cli(e.to_string()))?;
    assert_eq!(json, "{\"Curvature\":[0,1]}");
    let back: SketchConstraint =
        serde_json::from_str(&json).map_err(|e| AppError::Cli(e.to_string()))?;
    assert_eq!(back, SketchConstraint::Curvature(a, b));
    Ok(())
}

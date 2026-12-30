//! A constraint that does not solve is reported and not kept.

use calibr::sketch::{
    IconCullConfig, PointHandle, Sketch2d, SketchConstraint, SketchSegmentId, SketchSegmentKind,
};

use crate::error::AppError;
use crate::state::StudioState;

fn sharp_corner() -> Result<(StudioState, SketchSegmentId, SketchSegmentId), AppError> {
    let mut sk = Sketch2d::xy();
    let line = sk.add_line([-433.012_701_892_219_3, -250.0], [0.0, 0.0], false, false)?;
    let arc = sk.add_segment(
        SketchSegmentKind::Arc {
            center: [0.0, 250.0],
            radius: 250.0,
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
    let state = StudioState {
        active_sketch: Some((sk, IconCullConfig::default())),
        ..StudioState::default()
    };
    Ok((state, line, arc))
}

fn sketch(state: &StudioState) -> Result<Sketch2d, AppError> {
    state
        .active_sketch
        .as_ref()
        .map(|(sk, _)| sk.clone())
        .ok_or_else(|| AppError::Cli("no sketch".to_owned()))
}

#[test]
fn unsolved_tangent_is_not_kept() -> Result<(), AppError> {
    let (mut state, line, arc) = sharp_corner()?;
    let before = sketch(&state)?;
    state.selected_sketch_segments.insert(line);
    state.selected_sketch_segments.insert(arc);
    let err = state.apply_constraint_to_selected_segments("tangent");
    assert!(err.is_err_and(|e| e.to_string().contains("did not solve")));
    let after = sketch(&state)?;
    assert_eq!(after.constraints.len(), before.constraints.len());
    assert_eq!(after.segments, before.segments);
    assert!(state.sketch_undo_stack.is_empty());

    let spec =
        state.sketch_add_constraint_spec("tangent", Some(line.0), Some(arc.0), None, None, None);
    assert!(spec.is_err());
    assert_eq!(sketch(&state)?.constraints.len(), before.constraints.len());
    Ok(())
}

fn conflicting_lengths(driven: bool) -> Result<StudioState, AppError> {
    let mut sk = Sketch2d::xy();
    let line = sk.add_line([0.0, 0.0], [40.0, 0.0], true, false)?;
    let id = sk.add_constraint(SketchConstraint::Distance(
        PointHandle::SegmentStart(line),
        PointHandle::SegmentEnd(line),
        40.0,
    ))?;
    sk.set_constraint_driven(id, driven)?;
    Ok(StudioState {
        active_sketch: Some((sk, IconCullConfig::default())),
        ..StudioState::default()
    })
}

#[test]
fn refused_dimension_edit_restores_value_and_undo() -> Result<(), AppError> {
    let mut state = conflicting_lengths(false)?;
    let before = sketch(&state)?;
    let id = before
        .constraints
        .keys()
        .next()
        .copied()
        .ok_or_else(|| AppError::Cli("no constraint".to_owned()))?;
    assert!(state.commit_sketch_dim_edit(id, "50", false).is_err());
    assert_eq!(sketch(&state)?, before);
    assert!(state.sketch_undo_stack.is_empty());
    Ok(())
}

#[test]
fn refused_toggle_to_driving_stays_driven() -> Result<(), AppError> {
    let mut state = conflicting_lengths(true)?;
    let id = sketch(&state)?
        .constraints
        .keys()
        .next()
        .copied()
        .ok_or_else(|| AppError::Cli("no constraint".to_owned()))?;
    if let Some((sk, _)) = &mut state.active_sketch {
        sk.set_constraint_value(id, 50.0)?;
    }
    assert!(state.toggle_sketch_constraint_driven(id).is_err());
    assert!(sketch(&state)?.get_constraint(id)?.driven);
    assert!(state.sketch_undo_stack.is_empty());
    Ok(())
}

#[test]
fn finish_with_unmet_constraint_keeps_the_sketch_open() -> Result<(), AppError> {
    let mut state = conflicting_lengths(false)?;
    if let Some((sk, _)) = &mut state.active_sketch {
        let id = sk.constraints.keys().next().copied();
        if let Some(id) = id {
            sk.set_constraint_value(id, 50.0)?;
        }
    }
    let before = sketch(&state)?;
    assert!(state.sketch_finish(false).is_err());
    assert_eq!(sketch(&state)?, before);
    state.sketch_finish(true)?;
    assert!(state.active_sketch.is_none());
    Ok(())
}

//! Collinear sketch constraint through app state and save/load.

use calibr::sketch::{
    IconCullConfig, Sketch2d, SketchConstraint, SketchSegmentKind, SketchSolverConfig, solve_sketch,
};
use numr::dtype::DType;
use numr::runtime::cpu::{CpuClient, CpuDevice, CpuRuntime};

use crate::error::AppError;
use crate::state::StudioState;

#[test]
fn collinear_applies_saves_and_reloads() -> Result<(), AppError> {
    let mut sk = Sketch2d::xy();
    let a = sk.add_line([0.0, 0.0], [10.0, 0.0], true, false)?;
    let b = sk.add_line([2.0, 1.0], [7.0, 3.0], false, false)?;
    let mut unsolved = sk.clone();
    unsolved.add_constraint(SketchConstraint::Collinear(a, b))?;
    let json = serde_json::to_string(&unsolved).map_err(|e| AppError::Cli(e.to_string()))?;
    assert!(json.contains("{\"Collinear\":[0,1]}"), "{json}");
    let mut reloaded: Sketch2d =
        serde_json::from_str(&json).map_err(|e| AppError::Cli(e.to_string()))?;
    assert_eq!(reloaded, unsolved);

    let mut state = StudioState {
        active_sketch: Some((sk, IconCullConfig::default())),
        ..StudioState::default()
    };
    state.selected_sketch_segments.insert(a);
    let err = state.apply_constraint_to_selected_segments("collinear");
    assert!(err.is_err_and(|e| {
        e.to_string()
            .contains("Collinear requires 2 selected segments")
    }));
    state.selected_sketch_segments.insert(b);
    assert_eq!(state.apply_constraint_to_selected_segments("collinear")?, 1);

    let old = serde_json::to_string(&SketchConstraint::Parallel(a, b))
        .map_err(|e| AppError::Cli(e.to_string()))?;
    assert_eq!(old, "{\"Parallel\":[0,1]}");

    let cpu = CpuClient::new(CpuDevice::new());
    solve_sketch::<CpuRuntime>(
        &mut reloaded,
        &cpu,
        DType::F64,
        &SketchSolverConfig::default(),
    )?;
    let ends = reloaded.get_segment(b)?.kind.clone();
    let SketchSegmentKind::Line { start, end } = ends else {
        return Err(AppError::Cli("not a line".to_owned()));
    };
    assert!(start[1].abs() <= 1e-6 && end[1].abs() <= 1e-6);
    assert!((start[0] - 2.0).abs() <= 1e-6 && (end[0] - 7.0).abs() <= 1e-6);
    Ok(())
}

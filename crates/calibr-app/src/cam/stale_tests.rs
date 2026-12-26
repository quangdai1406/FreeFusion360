//! Edits in CAM setup discard the generated program, so stale G-code cannot be posted.

use super::{
    CAM_POST_VERIFY_GATE_MSG, CamEdit, CamOpKind, build_stock_box_preview_mesh, parse_post_dialect,
};
use crate::error::AppError;
use crate::state::{StudioState, WorkspaceMode};
use calibr::cam::{ContourSide, ToolKind, WorkOffset};
use calibr_axp::StudioAction;

const PLATE: &str = "calibr 1
units mm
lifecycle in_work

body 1 \"Plate\"

feature 1 box \"Base\" body=1 {
    width = 40 mm
    depth = 30 mm
    height = 10 mm
}
";

const LIBRARY: &str = "format_version = 1

[tool 1]
kind = FlatEndMill
diameter_mm = 8
flute_length_mm = 20
corner_radius_mm = 0
shank_diameter_mm = 8
stickout_mm = 30
holder_diameter_mm = 20
rpm = 9000
feed_mm_min = 700
plunge_mm_min = 250
";

fn plate(library: bool) -> Result<StudioState, AppError> {
    let mut state = StudioState::default();
    state.dispatch_action(&StudioAction::DocApplyCst {
        cst_source: PLATE.to_owned(),
    })?;
    state.dispatch_action(&StudioAction::WorkspaceSet {
        workspace: "cam".to_owned(),
    })?;
    if library {
        state.cam.load_tool_library_text(LIBRARY)?;
    }
    state.cam.operations.clear();
    state.add_cam_operation(CamOpKind::Contour2d);
    if library {
        state.cam.pick_operation_tool(0, 1);
    }
    state.cam.show_backplot = true;
    state.cam.show_dexel_preview = true;
    Ok(state)
}

fn post(state: &mut StudioState) -> Result<(), AppError> {
    state.post_process_cam_dialect(state.cam.dialect)
}

fn verify_and_post(state: &mut StudioState) -> Result<(), AppError> {
    state.simulate_cam_stock()?;
    post(state)?;
    assert_eq!(state.cam.post_block_reason(), None);
    assert!(!state.cam.gcode_text.is_empty());
    assert!(state.overlay_3d_lines.len() > 12);
    Ok(())
}

fn posted(library: bool) -> Result<StudioState, AppError> {
    let mut state = plate(library)?;
    verify_and_post(&mut state)?;
    Ok(state)
}

fn assert_discarded(state: &mut StudioState, step: &str) -> Result<(), AppError> {
    post(state)?;
    let cam = &state.cam;
    assert!(cam.program.is_none(), "{step}: program");
    assert!(cam.dexel_grid.is_none(), "{step}: dexel grid");
    assert!(cam.gouge_report.is_none(), "{step}: gouge report");
    assert!(cam.collision_report.is_none(), "{step}: collision report");
    assert!(cam.verification_error.is_none(), "{step}: verification");
    assert!(cam.gcode_text.is_empty(), "{step}: G-code");
    assert!(cam.gcode_summary.is_none(), "{step}: summary");
    assert!(cam.gcode_lint.is_none(), "{step}: lint");
    assert_eq!(cam.toolpath_length_mm, 0.0, "{step}: length");
    assert_eq!(cam.cycle_time_min, 0.0, "{step}: time");
    assert_eq!(
        cam.post_block_reason().as_deref(),
        Some(CAM_POST_VERIFY_GATE_MSG),
        "{step}: post"
    );
    assert!(state.overlay_3d_lines.len() <= 12, "{step}: backplot");
    let stock = build_stock_box_preview_mesh(&state.cam.stock).map(|mesh| mesh.positions.len());
    for mesh in &state.scene.overlay_meshes {
        assert_eq!(Some(mesh.positions.len()), stock, "{step}: simulated stock");
    }
    Ok(())
}

fn apply(state: &mut StudioState, edit: CamEdit) -> Result<(), AppError> {
    state
        .apply_cam_edit(edit)
        .map_err(|message| AppError::Cli(message.to_owned()))
}

fn each_edit_discards(library: bool, edits: &[CamEdit]) -> Result<(), AppError> {
    for edit in edits {
        let mut state = posted(library)?;
        apply(&mut state, *edit)?;
        assert_discarded(&mut state, &format!("{edit:?} library={library}"))?;
    }
    Ok(())
}

const TOOL_EDITS: [CamEdit; 6] = [
    CamEdit::ToolKind(0, ToolKind::BallEndMill),
    CamEdit::Diameter(0, 7.0),
    CamEdit::FluteLength(0, 25.0),
    CamEdit::Spindle(0, 8_000.0),
    CamEdit::Feed(0, 600.0),
    CamEdit::Plunge(0, 200.0),
];

#[test]
fn operation_parameter_edits_discard_the_program() -> Result<(), AppError> {
    let edits = [
        CamEdit::Stepdown(0, 1.0),
        CamEdit::Stepover(0, 1.0),
        CamEdit::Allowance(0, 0.5),
        CamEdit::ScanAngle(0, 45.0),
        CamEdit::ContourSide(0, ContourSide::Inner),
    ];
    each_edit_discards(false, &edits)?;
    each_edit_discards(true, &edits)
}

#[test]
fn toggling_an_operation_off_or_on_discards_the_program() -> Result<(), AppError> {
    each_edit_discards(false, &[CamEdit::ToggleOperation(0)])?;
    let mut state = plate(false)?;
    state.add_cam_operation(CamOpKind::Contour2d);
    apply(&mut state, CamEdit::ToggleOperation(1))?;
    verify_and_post(&mut state)?;
    apply(&mut state, CamEdit::ToggleOperation(1))?;
    assert!(state.cam.operations[1].enabled);
    assert_discarded(&mut state, "toggle on")
}

#[test]
fn adding_an_operation_of_each_kind_discards_the_program() -> Result<(), AppError> {
    let kinds = [
        CamOpKind::Face,
        CamOpKind::Contour2d,
        CamOpKind::AdaptivePocket,
        CamOpKind::Drill,
        CamOpKind::ParallelFinish,
    ];
    each_edit_discards(false, &kinds.map(CamEdit::AddOperation))?;
    let mut state = posted(false)?;
    state.add_cam_operation(CamOpKind::Face);
    assert_discarded(&mut state, "sidebar and tool strip add")
}

#[test]
fn tool_edits_without_a_library_discard_the_program() -> Result<(), AppError> {
    each_edit_discards(false, &TOOL_EDITS)
}

#[test]
fn tool_edits_with_a_library_discard_the_program() -> Result<(), AppError> {
    each_edit_discards(true, &TOOL_EDITS)
}

#[test]
fn picking_or_confirming_a_tool_discards_the_program() -> Result<(), AppError> {
    each_edit_discards(false, &[CamEdit::PickTool(0, 1), CamEdit::PickTool(0, 2)])?;
    each_edit_discards(true, &[CamEdit::PickTool(0, 1)])
}

#[test]
fn a_library_load_discards_and_a_failed_load_keeps_the_program() -> Result<(), AppError> {
    for library in [false, true] {
        let mut state = posted(library)?;
        let gcode = state.cam.gcode_text.clone();
        assert!(
            state
                .cam
                .load_tool_library_text("format_version = 2\n")
                .is_err()
        );
        assert!(state.cam.program.is_some());
        assert_eq!(state.cam.gcode_text, gcode);
        state.cam.load_tool_library_text(LIBRARY)?;
        state.refresh_cam_overlays();
        assert_discarded(&mut state, "load")?;
    }
    Ok(())
}

#[test]
fn stock_edits_and_fit_stock_discard_the_program() -> Result<(), AppError> {
    each_edit_discards(
        false,
        &[CamEdit::StockMin(0, -5.0), CamEdit::StockMax(2, 15.0)],
    )?;
    let mut state = plate(false)?;
    apply(&mut state, CamEdit::StockMax(2, 15.0))?;
    verify_and_post(&mut state)?;
    apply(&mut state, CamEdit::FitStock)?;
    assert!(!state.cam.stock_manual);
    assert_discarded(&mut state, "fit stock")
}

#[test]
fn work_offset_origin_and_safe_z_edits_discard_the_program() -> Result<(), AppError> {
    each_edit_discards(
        false,
        &[
            CamEdit::WcsOffset(WorkOffset::G55),
            CamEdit::WcsOrigin(0, 5.0),
            CamEdit::SafeZ(30.0),
        ],
    )
}

#[test]
fn adding_a_tool_discards_the_program() -> Result<(), AppError> {
    let edits = [
        ToolKind::FlatEndMill,
        ToolKind::BallEndMill,
        ToolKind::TwistDrill,
    ]
    .map(CamEdit::AddTool);
    each_edit_discards(false, &edits)?;
    each_edit_discards(true, &edits)?;
    let mut state = posted(false)?;
    state.add_cam_tool(ToolKind::BullNoseEndMill);
    assert_discarded(&mut state, "sidebar add")
}

#[test]
fn simulate_after_an_edit_builds_from_the_current_values() -> Result<(), AppError> {
    let edits = [
        CamEdit::Stepdown(0, 1.0),
        CamEdit::Allowance(0, 0.5),
        CamEdit::Feed(0, 600.0),
        CamEdit::StockMax(2, 15.0),
        CamEdit::WcsOffset(WorkOffset::G55),
    ];
    for edit in edits {
        let mut edited = posted(false)?;
        let old = edited.cam.program.clone();
        apply(&mut edited, edit)?;
        edited.simulate_cam_stock()?;
        post(&mut edited)?;
        let mut fresh = plate(false)?;
        apply(&mut fresh, edit)?;
        fresh.simulate_cam_stock()?;
        post(&mut fresh)?;
        assert_eq!(edited.cam.program, fresh.cam.program, "{edit:?}");
        assert_eq!(edited.cam.gcode_text, fresh.cam.gcode_text, "{edit:?}");
        assert_ne!(edited.cam.program, old, "{edit:?}");
    }
    let mut state = posted(false)?;
    apply(&mut state, CamEdit::ContourSide(0, ContourSide::Inner))?;
    assert!(state.simulate_cam_stock().is_err());
    assert_discarded(&mut state, "refused")
}

#[test]
fn changing_only_the_dialect_keeps_program_and_verification() -> Result<(), AppError> {
    let mut state = posted(false)?;
    let program = state.cam.program.clone();
    let gouge = state.cam.gouge_report;
    let old = state.cam.gcode_text.clone();
    state.post_process_cam_dialect(parse_post_dialect("grbl")?)?;
    assert_eq!(state.cam.program, program);
    assert_eq!(state.cam.gouge_report, gouge);
    assert!(state.cam.dexel_grid.is_some());
    assert!(!state.cam.gcode_text.is_empty());
    assert_ne!(state.cam.gcode_text, old);
    Ok(())
}

#[test]
fn selections_overlays_reopening_and_rejected_values_keep_the_program() -> Result<(), AppError> {
    let mut state = posted(false)?;
    let program = state.cam.program.clone();
    let gcode = state.cam.gcode_text.clone();
    state.cam.selected_op_idx = 0;
    state.cam.selected_tool_idx = 1;
    state.cam.tab = "Tools".to_owned();
    for _ in 0..2 {
        state.dispatch_action(&StudioAction::CamToggleOverlay {
            backplot: Some(false),
            stock: Some(false),
        })?;
        state.dispatch_action(&StudioAction::CamToggleOverlay {
            backplot: Some(true),
            stock: Some(true),
        })?;
        state.open_cam_setup();
    }
    let (min, max) = state.stock_bounds_or_default();
    let rejected = [
        CamEdit::Stepdown(0, 0.05),
        CamEdit::Stepover(0, 0.05),
        CamEdit::Allowance(0, -0.1),
        CamEdit::Diameter(0, 0.05),
        CamEdit::FluteLength(0, 0.5),
        CamEdit::Spindle(0, 99.0),
        CamEdit::Feed(0, 1.0),
        CamEdit::Plunge(0, 1.0),
        CamEdit::StockMin(0, max[0]),
        CamEdit::StockMax(0, min[0]),
    ];
    for edit in rejected {
        assert!(state.apply_cam_edit(edit).is_err(), "{edit:?}");
    }
    assert_eq!(state.cam.program, program);
    assert_eq!(state.cam.gcode_text, gcode);
    assert!(state.cam.dexel_grid.is_some());
    Ok(())
}

#[test]
fn model_change_undo_and_new_document_discard_the_program() -> Result<(), AppError> {
    let mut state = posted(false)?;
    state.dispatch_action(&StudioAction::DocApplyCst {
        cst_source: PLATE.replace("40 mm", "50 mm"),
    })?;
    assert_discarded(&mut state, "model change")?;
    verify_and_post(&mut state)?;
    assert!(state.undo()?);
    assert_discarded(&mut state, "undo")?;
    verify_and_post(&mut state)?;
    state.create_new_document_for_mode(WorkspaceMode::Cam);
    assert!(state.cam.program.is_none());
    assert!(state.cam.gcode_text.is_empty());
    assert!(state.cam.dexel_grid.is_none());
    Ok(())
}

#[test]
fn automation_generate_leaves_the_workbench_program_as_is() -> Result<(), AppError> {
    let mut state = posted(false)?;
    let program = state.cam.program.clone();
    let gcode = state.cam.gcode_text.clone();
    state.dispatch_action(&StudioAction::CamGenerate {
        tool_diameter_mm: None,
        stepdown_mm: None,
        feed_mm_min: None,
        output_path: None,
    })?;
    assert_eq!(state.cam.program, program);
    assert_eq!(state.cam.gcode_text, gcode);
    Ok(())
}

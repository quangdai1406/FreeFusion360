//! Tests for loading a `*.calibr-tools` library into the CAM tool list.

use super::{CamOpKind, CamWorkbenchState, require_tool_kind};
use crate::error::AppError;
use crate::state::StudioState;
use calibr::cam::{ToolKind, ToolLibrary, ToolSpec};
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

const ONLY_BALL_SEVEN: &str = "format_version = 1

[tool 7]
kind = BallEndMill
diameter_mm = 20
flute_length_mm = 40
corner_radius_mm = 10
shank_diameter_mm = 20
stickout_mm = 60
holder_diameter_mm = 40
rpm = 4000
feed_mm_min = 4000
plunge_mm_min = 1000
";

const CHANGED_TOOL_ONE: &str = "format_version = 1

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

pub(super) fn plate_with_one_contour() -> Result<StudioState, AppError> {
    let mut state = StudioState::default();
    state.dispatch_action(&StudioAction::DocApplyCst {
        cst_source: PLATE.to_owned(),
    })?;
    state.dispatch_action(&StudioAction::WorkspaceSet {
        workspace: "cam".to_owned(),
    })?;
    state.cam.operations.clear();
    state.add_cam_operation(CamOpKind::Contour2d);
    Ok(state)
}

fn plate_with_library_contour() -> Result<StudioState, AppError> {
    let mut state = plate_with_one_contour()?;
    state.cam.load_tool_library_text(CHANGED_TOOL_ONE)?;
    state.cam.operations.clear();
    state.add_cam_operation(CamOpKind::Contour2d);
    state.cam.pick_operation_tool(0, 1);
    Ok(state)
}

fn generation_error(state: &mut StudioState) -> Result<String, AppError> {
    match state.generate_cam_workbench_program() {
        Ok(()) => Err(AppError::Cli("generation should have refused".to_owned())),
        Err(err) => Ok(err.to_string()),
    }
}

const ONE_TOOL: &str = "format_version = 1

[tool 3]
kind = FlatEndMill
diameter_mm = 4
flute_length_mm = 30
corner_radius_mm = 0
shank_diameter_mm = 4
stickout_mm = 40
holder_diameter_mm = 20
rpm = 9000
feed_mm_min = 700
plunge_mm_min = 250
";

const TWO_TOOLS_OUT_OF_ORDER: &str = "format_version = 1

[tool 3]
kind = FlatEndMill
diameter_mm = 4
flute_length_mm = 30
corner_radius_mm = 0
shank_diameter_mm = 4
stickout_mm = 40
holder_diameter_mm = 20
rpm = 9000
feed_mm_min = 700
plunge_mm_min = 250

[tool 1]
kind = FlatEndMill
diameter_mm = 6
flute_length_mm = 20
corner_radius_mm = 0
shank_diameter_mm = 6
stickout_mm = 30
holder_diameter_mm = 20
rpm = 12000
feed_mm_min = 800
plunge_mm_min = 280
";

const UNKNOWN_KIND: &str = "format_version = 1

[tool 3]
kind = Hammer
diameter_mm = 4
flute_length_mm = 30
corner_radius_mm = 0
shank_diameter_mm = 4
stickout_mm = 40
holder_diameter_mm = 20
rpm = 9000
feed_mm_min = 700
plunge_mm_min = 250
";

#[test]
fn library_text_replaces_tool_list_and_selects_first_tool() -> Result<(), String> {
    let mut cam = CamWorkbenchState {
        selected_tool_idx: 3,
        ..CamWorkbenchState::default()
    };
    let count = cam
        .load_tool_library_text(ONE_TOOL)
        .map_err(|err| err.to_string())?;
    assert_eq!(count, 1);
    assert_eq!(cam.tools.len(), 1);
    assert_eq!(cam.tools[0].id, 3);
    assert_eq!(cam.selected_tool_idx, 0);
    assert!(cam.error.is_none());
    assert!(cam.status.is_some());
    Ok(())
}

#[test]
fn library_tools_are_listed_in_id_order() -> Result<(), String> {
    let mut cam = CamWorkbenchState::default();
    cam.load_tool_library_text(TWO_TOOLS_OUT_OF_ORDER)
        .map_err(|err| err.to_string())?;
    let ids: Vec<u32> = cam.tools.iter().map(|tool| tool.id).collect();
    assert_eq!(ids, vec![1, 3]);
    Ok(())
}

#[test]
fn bad_library_leaves_tool_list_unchanged() -> Result<(), String> {
    let mut cam = CamWorkbenchState::default();
    cam.load_tool_library_text(ONE_TOOL)
        .map_err(|err| err.to_string())?;
    let before = cam.tools.clone();
    assert!(cam.load_tool_library_text(UNKNOWN_KIND).is_err());
    assert_eq!(cam.tools, before);
    assert!(cam.error.is_some());
    Ok(())
}

#[test]
fn future_format_version_is_rejected_and_leaves_tools_unchanged() -> Result<(), String> {
    let mut cam = CamWorkbenchState::default();
    let before = cam.tools.clone();
    let newer = ONE_TOOL.replace("format_version = 1", "format_version = 2");
    assert!(cam.load_tool_library_text(&newer).is_err());
    assert_eq!(cam.tools, before);
    assert!(cam.error.is_some());
    Ok(())
}

#[test]
fn library_without_tools_is_rejected() {
    let mut cam = CamWorkbenchState::default();
    let before = cam.tools.clone();
    assert!(cam.load_tool_library_text("format_version = 1\n").is_err());
    assert_eq!(cam.tools, before);
    assert!(cam.error.is_some());
}

#[test]
fn missing_file_is_reported_and_leaves_tools_unchanged() {
    let mut cam = CamWorkbenchState::default();
    let before = cam.tools.clone();
    let missing = std::path::Path::new("no-such-dir/shop.calibr-tools");
    assert!(cam.load_tool_library_file(missing).is_err());
    assert_eq!(cam.tools, before);
    assert!(cam.error.is_some());
}

#[test]
fn default_tool_list_is_kept_without_a_library() {
    let cam = CamWorkbenchState::default();
    let ids: Vec<u32> = cam.tools.iter().map(|tool| tool.id).collect();
    assert_eq!(ids, vec![1, 2, 3, 4]);
    assert_eq!(cam.selected_tool_idx, 0);
}

#[test]
fn operation_with_missing_tool_refuses_and_names_operation_and_tool() -> Result<(), AppError> {
    let mut state = plate_with_library_contour()?;
    state.generate_cam_workbench_program()?;
    state.cam.load_tool_library_text(ONLY_BALL_SEVEN)?;
    let message = generation_error(&mut state)?;
    assert!(message.contains("T1"), "{message}");
    assert!(message.contains("2D Contour"), "{message}");
    assert!(message.contains("not in the tool library"), "{message}");
    assert!(state.cam.program.is_none());
    assert!(state.cam.gcode_text.is_empty());
    Ok(())
}

#[test]
fn operation_whose_tool_number_changed_meaning_refuses_until_picked_again() -> Result<(), AppError>
{
    let mut state = plate_with_library_contour()?;
    state.generate_cam_workbench_program()?;
    let nine = CHANGED_TOOL_ONE
        .replace("diameter_mm = 8", "diameter_mm = 9")
        .replace("shank_diameter_mm = 8", "shank_diameter_mm = 9");
    state.cam.load_tool_library_text(&nine)?;
    let message = generation_error(&mut state)?;
    assert!(message.contains("changed since it was picked"), "{message}");
    state.cam.pick_operation_tool(0, 1);
    state.generate_cam_workbench_program()?;
    assert!(state.cam.program.is_some());
    Ok(())
}

#[test]
fn loading_a_library_clears_program_simulation_and_posted_code() -> Result<(), AppError> {
    let mut state = plate_with_one_contour()?;
    state.generate_cam_workbench_program()?;
    state.dispatch_action(&StudioAction::CamSimulateStock)?;
    assert!(state.cam.dexel_grid.is_some());
    state.cam.load_tool_library_text(CHANGED_TOOL_ONE)?;
    assert!(state.cam.program.is_none());
    assert!(state.cam.dexel_grid.is_none());
    assert!(state.cam.gouge_report.is_none());
    assert!(state.cam.collision_report.is_none());
    assert!(state.cam.gcode_text.is_empty());
    assert!(state.cam.gcode_summary.is_none());
    assert!(state.cam.gcode_lint.is_none());
    assert!(!state.cam.is_verified_for_post());
    Ok(())
}

#[test]
fn failed_library_load_keeps_generated_results() -> Result<(), AppError> {
    let mut state = plate_with_one_contour()?;
    state.generate_cam_workbench_program()?;
    assert!(
        state
            .cam
            .load_tool_library_text("format_version = 2\n")
            .is_err()
    );
    assert!(state.cam.program.is_some());
    Ok(())
}

#[test]
fn drill_and_finish_operations_refuse_a_tool_of_another_kind() {
    let flat = ToolSpec::flat_endmill(1, 6.0, 20.0, 12_000.0, 800.0, 280.0);
    let ball = ToolSpec::ball_endmill(2, 6.0, 20.0, 14_000.0, 900.0, 300.0);
    assert!(require_tool_kind("Drill #4", &flat, ToolKind::TwistDrill).is_err());
    assert!(require_tool_kind("Finish #5", &flat, ToolKind::BallEndMill).is_err());
    assert!(require_tool_kind("Finish #5", &ball, ToolKind::BallEndMill).is_ok());
}

#[test]
fn picking_a_tool_records_that_tool_for_the_operation() -> Result<(), AppError> {
    let mut state = plate_with_one_contour()?;
    state.cam.pick_operation_tool(0, 4);
    let picked = state.cam.operations[0].picked_tool.clone();
    assert_eq!(picked.as_ref().map(|tool| tool.id), Some(4));
    state.cam.pick_operation_tool(0, 99);
    assert_eq!(state.cam.operations[0].tool_id, 99);
    assert!(state.cam.operations[0].picked_tool.is_none());
    Ok(())
}

const LIBRARY_BALL_ONE: &str = "format_version = 1

[tool 1]
kind = BallEndMill
diameter_mm = 20
flute_length_mm = 40
corner_radius_mm = 10
shank_diameter_mm = 20
stickout_mm = 60
holder_diameter_mm = 40
rpm = 4000
feed_mm_min = 4000
plunge_mm_min = 1000
";

#[test]
fn seeded_operations_keep_default_picks_without_a_library() -> Result<(), AppError> {
    let mut state = StudioState::default();
    state.dispatch_action(&StudioAction::DocApplyCst {
        cst_source: PLATE.to_owned(),
    })?;
    state.sync_cam_from_eval(true);
    assert!(!state.cam.operations.is_empty());
    assert!(
        state
            .cam
            .operations
            .iter()
            .all(|op| op.picked_tool.is_some())
    );
    state.generate_cam_workbench_program()?;
    Ok(())
}

#[test]
fn seeded_operations_get_no_tool_once_a_library_is_loaded() -> Result<(), AppError> {
    let mut state = StudioState::default();
    state.cam.load_tool_library_text(LIBRARY_BALL_ONE)?;
    state.dispatch_action(&StudioAction::DocApplyCst {
        cst_source: PLATE.to_owned(),
    })?;
    state.sync_cam_from_eval(true);
    assert!(!state.cam.operations.is_empty());
    assert!(
        state
            .cam
            .operations
            .iter()
            .all(|op| op.picked_tool.is_none())
    );
    let message = generation_error(&mut state)?;
    assert!(message.contains("has no tool"), "{message}");
    Ok(())
}

#[test]
fn operations_added_after_a_library_load_get_no_tool() -> Result<(), AppError> {
    let mut state = plate_with_one_contour()?;
    state.cam.load_tool_library_text(CHANGED_TOOL_ONE)?;
    state.cam.operations.clear();
    state.add_cam_operation(CamOpKind::Contour2d);
    assert!(state.cam.operations[0].picked_tool.is_none());
    let message = generation_error(&mut state)?;
    assert!(message.contains("2D Contour"), "{message}");
    assert!(message.contains("has no tool"), "{message}");
    Ok(())
}

#[test]
fn picking_a_tool_after_a_library_load_lets_the_operation_generate() -> Result<(), AppError> {
    let mut state = plate_with_one_contour()?;
    state.cam.load_tool_library_text(CHANGED_TOOL_ONE)?;
    state.cam.operations.clear();
    state.add_cam_operation(CamOpKind::Contour2d);
    state.cam.pick_operation_tool(0, 1);
    state.generate_cam_workbench_program()?;
    assert!(state.cam.program.is_some());
    Ok(())
}

#[test]
fn library_flag_is_set_only_by_a_successful_load() -> Result<(), AppError> {
    let mut cam = CamWorkbenchState::default();
    assert!(!cam.library_loaded);
    assert!(cam.load_tool_library_text("format_version = 2\n").is_err());
    assert!(!cam.library_loaded);
    cam.load_tool_library_text(CHANGED_TOOL_ONE)?;
    assert!(cam.library_loaded);
    Ok(())
}

#[test]
fn editing_a_tool_clears_the_verified_program() -> Result<(), AppError> {
    let mut state = plate_with_library_contour()?;
    state.generate_cam_workbench_program()?;
    state.dispatch_action(&StudioAction::CamSimulateStock)?;
    assert!(state.cam.dexel_grid.is_some());
    assert!(state.cam.edit_tool(0).is_some());
    assert!(state.cam.program.is_none());
    assert!(state.cam.dexel_grid.is_none());
    assert!(state.cam.gcode_text.is_empty());
    assert!(!state.cam.is_verified_for_post());
    Ok(())
}

#[test]
fn picking_an_operation_tool_clears_the_program() -> Result<(), AppError> {
    let mut state = plate_with_library_contour()?;
    state.generate_cam_workbench_program()?;
    state.cam.pick_operation_tool(0, 1);
    assert!(state.cam.program.is_none());
    Ok(())
}

#[test]
fn editing_a_tool_without_a_library_clears_the_program() -> Result<(), AppError> {
    let mut state = plate_with_one_contour()?;
    state.generate_cam_workbench_program()?;
    if let Some(tool) = state.cam.edit_tool(0) {
        tool.diameter_mm = 7.0;
    }
    assert!(state.cam.program.is_none());
    state.generate_cam_workbench_program()?;
    state.dispatch_action(&StudioAction::CamSimulateStock)?;
    Ok(())
}

#[test]
fn first_library_load_clears_default_picks_even_when_they_match() -> Result<(), AppError> {
    let mut state = plate_with_one_contour()?;
    if let Some(tool) = state.cam.edit_tool(0) {
        tool.diameter_mm = 10.0;
    }
    state.generate_cam_workbench_program()?;
    let builtin = calibr::cam::ToolLibrary::new(vec![ToolSpec::flat_endmill(
        1, 6.0, 20.0, 12_000.0, 800.0, 280.0,
    )])
    .map_err(|err| AppError::Render(err.to_string()))?
    .to_text();
    state.cam.load_tool_library_text(&builtin)?;
    let message = generation_error(&mut state)?;
    assert!(message.contains("has no tool"), "{message}");
    Ok(())
}

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(name: &str) -> std::io::Result<Self> {
        let dir =
            std::env::temp_dir().join(format!("calibr_camsave_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }

    fn file(&self, name: &str) -> std::path::PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn saved_tools() -> Vec<ToolSpec> {
    vec![
        ToolSpec::ball_endmill(3, 0.1 + 0.2, 20.0, 14_000.0, 900.0, 300.0),
        ToolSpec::flat_endmill(1, 6.0, 20.0, 12_000.0, 800.0, 280.0),
        ToolSpec::bull_nose_endmill(2, 8.0, 20.0, 1.0, 10_000.0, 700.0, 250.0),
    ]
}

#[test]
fn saved_library_loads_back_with_the_same_tools() -> TestResult {
    let scratch = Scratch::new("roundtrip")?;
    let path = scratch.file("shop.calibr-tools");
    let mut state = StudioState::default();
    state.cam.tools = saved_tools();
    state.save_cam_tool_library(&path)?;
    let mut loaded = StudioState::default();
    loaded.load_cam_tool_library(&path)?;
    let mut expected = saved_tools();
    expected.sort_by_key(|tool| tool.id);
    assert_eq!(loaded.cam.tools, expected);
    Ok(())
}

#[test]
fn invalid_tool_writes_nothing_and_names_its_number() -> TestResult {
    let scratch = Scratch::new("invalid")?;
    let path = scratch.file("shop.calibr-tools");
    std::fs::write(&path, "OLD")?;
    let mut bull = ToolSpec::bull_nose_endmill(8, 8.0, 20.0, 1.0, 10_000.0, 700.0, 250.0);
    bull.diameter_mm = 1.0;
    let mut state = StudioState::default();
    state.cam.tools = vec![bull];
    let Err(err) = state.save_cam_tool_library(&path) else {
        return Err("an invalid tool was saved".into());
    };
    assert!(err.to_string().contains("tool 8"), "{err}");
    assert!(matches!(&state.toast, Some((true, message)) if message.contains("tool 8")));
    assert_eq!(std::fs::read(&path)?, b"OLD");
    Ok(())
}

#[test]
fn zero_or_repeated_ids_write_nothing() -> TestResult {
    for (case, ids, needle) in [
        ("zero", [0, 2], "tool id must be >= 1"),
        ("repeat", [4, 4], "tool id 4 twice"),
    ] {
        let scratch = Scratch::new(case)?;
        let path = scratch.file("shop.calibr-tools");
        let mut state = StudioState::default();
        state.cam.tools = ids
            .iter()
            .map(|&id| ToolSpec::flat_endmill(id, 6.0, 20.0, 12_000.0, 800.0, 280.0))
            .collect();
        let Err(err) = state.save_cam_tool_library(&path) else {
            return Err(format!("{case}: saved").into());
        };
        assert!(err.to_string().contains(needle), "{case}: {err}");
        assert!(!path.exists(), "{case}: file written");
    }
    Ok(())
}

#[test]
fn empty_list_writes_nothing() -> TestResult {
    let scratch = Scratch::new("empty")?;
    let path = scratch.file("shop.calibr-tools");
    let mut state = StudioState::default();
    state.cam.tools.clear();
    let Err(err) = state.save_cam_tool_library(&path) else {
        return Err("an empty list was saved".into());
    };
    assert!(err.to_string().contains("has no tools"), "{err}");
    assert!(!path.exists());
    Ok(())
}

#[test]
fn failed_write_reports_and_keeps_the_tool_list() -> TestResult {
    let scratch = Scratch::new("failed")?;
    let directory_target = scratch.file("shop.calibr-tools");
    std::fs::create_dir(&directory_target)?;
    let missing_parent = scratch.file("no-such-dir").join("shop.calibr-tools");
    let mut state = StudioState::default();
    state.cam.tools = saved_tools();
    let before = state.cam.tools.clone();
    for target in [&directory_target, &missing_parent] {
        assert!(state.save_cam_tool_library(target).is_err());
        assert!(
            matches!(&state.toast, Some((true, message)) if message.starts_with("Write failed"))
        );
    }
    assert_eq!(state.cam.tools, before);
    Ok(())
}

#[test]
fn saving_over_a_longer_file_replaces_all_of_it() -> TestResult {
    let scratch = Scratch::new("overwrite")?;
    let path = scratch.file("shop.calibr-tools");
    std::fs::write(&path, "x".repeat(5000))?;
    let mut state = StudioState::default();
    state.cam.tools = vec![ToolSpec::flat_endmill(1, 6.0, 20.0, 12_000.0, 800.0, 280.0)];
    state.save_cam_tool_library(&path)?;
    let expected = ToolLibrary::new(state.cam.tools.clone())?.to_text();
    assert_eq!(std::fs::read_to_string(&path)?, expected);
    Ok(())
}

#[test]
fn saving_keeps_the_cam_state_unchanged() -> TestResult {
    let scratch = Scratch::new("state")?;
    let path = scratch.file("shop.calibr-tools");
    let mut state = plate_with_one_contour()?;
    state.generate_cam_workbench_program()?;
    state.dispatch_action(&StudioAction::CamSimulateStock)?;
    state.cam.library_loaded = true;
    state.cam.selected_tool_idx = 1;
    state.cam.gcode_text = "keep".to_owned();
    let tools = state.cam.tools.clone();
    let picks: Vec<_> = state
        .cam
        .operations
        .iter()
        .map(|op| op.picked_tool.clone())
        .collect();
    let program = state.cam.program.clone();
    state.save_cam_tool_library(&path)?;
    let blocked = scratch.file("no-such-dir").join("shop.calibr-tools");
    assert!(state.save_cam_tool_library(&blocked).is_err());
    assert_eq!(state.cam.tools, tools);
    assert!(state.cam.library_loaded);
    assert_eq!(state.cam.selected_tool_idx, 1);
    assert_eq!(
        state
            .cam
            .operations
            .iter()
            .map(|op| op.picked_tool.clone())
            .collect::<Vec<_>>(),
        picks
    );
    assert_eq!(state.cam.program, program);
    assert!(state.cam.dexel_grid.is_some());
    assert_eq!(state.cam.gcode_text, "keep");
    Ok(())
}

#[test]
fn view_only_target_is_refused_and_unchanged() -> TestResult {
    let scratch = Scratch::new("view_only")?;
    let path = scratch.file("part.step");
    std::fs::write(&path, "STEP-BYTES")?;
    let mut state = StudioState::default();
    state.cam.tools = saved_tools();
    state.view_only_source = Some(path.clone());
    assert!(state.save_cam_tool_library(&path).is_err());
    assert_eq!(std::fs::read(&path)?, b"STEP-BYTES");
    Ok(())
}

fn one_tool_state() -> StudioState {
    let mut state = StudioState::default();
    state.cam.tools = saved_tools();
    state
}

fn assert_write_failed(state: &StudioState) {
    assert!(
        matches!(&state.toast, Some((true, message)) if message.starts_with("Write failed")),
        "{:?}",
        state.toast
    );
}

#[test]
fn saving_swaps_in_a_new_file_and_leaves_no_temporary_file() -> TestResult {
    let scratch = Scratch::new("swap")?;
    let path = scratch.file("shop.calibr-tools");
    let witness = scratch.file("witness");
    std::fs::write(&path, "OLD")?;
    std::fs::hard_link(&path, &witness)?;
    let mut state = one_tool_state();
    state.save_cam_tool_library(&path)?;
    assert!(matches!(&state.toast, Some((false, message)) if message.starts_with("Saved")));
    assert_eq!(std::fs::read(&witness)?, b"OLD");
    assert_ne!(std::fs::read(&path)?, b"OLD");
    assert_eq!(std::fs::read_dir(&scratch.0)?.count(), 2);
    Ok(())
}

#[test]
fn write_that_cannot_finish_keeps_the_existing_file() -> TestResult {
    let scratch = Scratch::new("unfinished")?;
    let path = scratch.file(&format!("{}.calibr-tools", "a".repeat(235)));
    std::fs::write(&path, "OLD")?;
    let mut state = one_tool_state();
    assert!(state.save_cam_tool_library(&path).is_err());
    assert_write_failed(&state);
    assert_eq!(std::fs::read(&path)?, b"OLD");
    assert_eq!(std::fs::read_dir(&scratch.0)?.count(), 1);
    Ok(())
}

#[test]
fn read_only_file_is_refused_and_unchanged() -> TestResult {
    let scratch = Scratch::new("readonly")?;
    let path = scratch.file("shop.calibr-tools");
    std::fs::write(&path, "OLD")?;
    let mut permissions = std::fs::metadata(&path)?.permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&path, permissions)?;
    let mut state = one_tool_state();
    assert!(state.save_cam_tool_library(&path).is_err());
    assert_write_failed(&state);
    assert_eq!(std::fs::read(&path)?, b"OLD");
    Ok(())
}

#[cfg(unix)]
#[test]
fn saving_keeps_links_and_permissions() -> TestResult {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let scratch = Scratch::new("links")?;
    let real = scratch.file("real.calibr-tools");
    let link = scratch.file("link.calibr-tools");
    std::fs::write(&real, "OLD")?;
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o640))?;
    symlink(&real, &link)?;
    one_tool_state().save_cam_tool_library(&link)?;
    assert!(std::fs::symlink_metadata(&link)?.file_type().is_symlink());
    assert_ne!(std::fs::read(&real)?, b"OLD");
    assert_eq!(
        std::fs::metadata(&real)?.permissions().mode() & 0o777,
        0o640
    );

    let gone = scratch.file("gone.calibr-tools");
    let dangling = scratch.file("dangling.calibr-tools");
    symlink(&gone, &dangling)?;
    let mut state = one_tool_state();
    assert!(state.save_cam_tool_library(&dangling).is_err());
    assert_write_failed(&state);
    assert!(
        std::fs::symlink_metadata(&dangling)?
            .file_type()
            .is_symlink()
    );
    assert!(!gone.exists());
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn file_that_cannot_be_opened_for_writing_is_not_replaced() -> TestResult {
    let running = std::env::current_exe()?;
    let dir = running.with_file_name(format!("calibr_camsave_{}_busy", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir)?;
    let scratch = Scratch(dir);
    let path = scratch.file("shop.calibr-tools");
    std::fs::hard_link(&running, &path)?;
    let size = std::fs::metadata(&path)?.len();
    let mut state = one_tool_state();
    assert!(state.save_cam_tool_library(&path).is_err());
    assert_write_failed(&state);
    assert_eq!(std::fs::metadata(&path)?.len(), size);
    assert_eq!(std::fs::read_dir(&scratch.0)?.count(), 1);
    Ok(())
}

//! Tests for loading a `*.calibr-tools` library into the CAM tool list.

use super::CamWorkbenchState;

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

//! Part C UI state scenes: CAM panel tool-library states, a long-name model tree, an error message and an empty document.

use calibr::cam::ContourSide;
use calibr::view::ThemeMode;

use super::ShotSpec;
use super::common::bracket_state;
use crate::cam::{CamOpEntry, CamOpKind};
use crate::error::AppError;
use crate::state::{InspectorPanel, StudioState, WorkspaceMode, WorkspaceProfile};

const TOOL_LIBRARY: &str = "format_version = 1\n\n[tool 1]\nkind = FlatEndMill\ndiameter_mm = 6\nflute_length_mm = 20\ncorner_radius_mm = 0\nshank_diameter_mm = 6\nstickout_mm = 30\nholder_diameter_mm = 20\nrpm = 12000\nfeed_mm_min = 800\nplunge_mm_min = 280\n";

fn cam_panel_state() -> Result<StudioState, AppError> {
    let mut state = bracket_state(ThemeMode::Dark, false)?;
    state.active_profile = WorkspaceProfile::SimCam;
    state.inspector = InspectorPanel::CamSetup;
    Ok(state)
}

pub(super) fn shot_c01_cam_no_library() -> Result<ShotSpec, AppError> {
    let mut state = cam_panel_state()?;
    state.cam.tab = "Tools".to_owned();
    Ok(ShotSpec {
        id: "C01_cam_no_library",
        part: "C",
        theme: ThemeMode::Dark,
        filename: "ui/C01_cam_no_library.png",
        description: "CAM Tools tab with no tool library loaded",
        state,
    })
}

pub(super) fn shot_c02_cam_tool_unpicked() -> Result<ShotSpec, AppError> {
    let mut state = cam_panel_state()?;
    state.cam.load_tool_library_text(TOOL_LIBRARY)?;
    state.cam.tab = "Operations".to_owned();
    state.cam.operations.push(CamOpEntry {
        id: 1,
        name: "2.5D Outer Contour".to_owned(),
        kind: CamOpKind::Contour2d,
        tool_id: 0,
        enabled: true,
        stepdown_mm: 2.0,
        stepover_mm: 2.4,
        stock_to_leave_mm: 0.2,
        scan_angle_deg: 0.0,
        peck_depth_mm: None,
        contour_side: ContourSide::Outer,
        picked_tool: None,
    });
    state.cam.next_op_id = 2;
    Ok(ShotSpec {
        id: "C02_cam_tool_unpicked",
        part: "C",
        theme: ThemeMode::Dark,
        filename: "ui/C02_cam_tool_unpicked.png",
        description: "CAM Operations tab with a loaded tool library and an operation that has no tool picked",
        state,
    })
}

pub(super) fn shot_c03_tree_long_names() -> Result<ShotSpec, AppError> {
    let mut state = bracket_state(ThemeMode::Dark, false)?;
    for body in &mut state.bodies {
        body.label = format!(
            "{} - Rev C left-hand mirror variant with extended flange",
            body.label
        );
    }
    for feature in &mut state.features {
        feature.label = format!(
            "{} with a long feature name that must truncate cleanly",
            feature.label
        );
    }
    Ok(ShotSpec {
        id: "C03_tree_long_names",
        part: "C",
        theme: ThemeMode::Dark,
        filename: "ui/C03_tree_long_names.png",
        description: "Body and feature tree rows with names longer than the dock width",
        state,
    })
}

pub(super) fn shot_c04_error_message() -> Result<ShotSpec, AppError> {
    let mut state = cam_panel_state()?;
    state.cam.tab = "Tools".to_owned();
    let _ = state
        .cam
        .load_tool_library_text("format_version = 1\n\n[tool 1]\nkind = NoSuchKind\n");
    state
        .cam
        .error
        .as_ref()
        .ok_or_else(|| AppError::Render("tool library load did not fail".to_owned()))?;
    Ok(ShotSpec {
        id: "C04_error_message",
        part: "C",
        theme: ThemeMode::Dark,
        filename: "ui/C04_error_message.png",
        description: "CAM tool library load error shown by the real loader in the CAM panel error box",
        state,
    })
}

pub(super) fn shot_c05_empty_document() -> Result<ShotSpec, AppError> {
    let mut state = StudioState::with_start_hub();
    state.create_new_document_for_mode(WorkspaceMode::Part);
    state.theme = ThemeMode::Dark;
    state.scene.theme = ThemeMode::Dark;
    Ok(ShotSpec {
        id: "C05_empty_document",
        part: "C",
        theme: ThemeMode::Dark,
        filename: "ui/C05_empty_document.png",
        description: "New empty document with no bodies, features or inspector",
        state,
    })
}

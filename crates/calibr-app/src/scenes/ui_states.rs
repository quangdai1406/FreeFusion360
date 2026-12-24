//! Part C UI state scenes: CAM panel tool-library states, a long-name model tree, an error message and an empty document.

use calibr::cam::ContourSide;
use calibr::view::{CadScene, ThemeMode};

use super::ShotSpec;
use super::common::bracket_state;
use crate::cam::{CamOpEntry, CamOpKind};
use crate::error::AppError;
use crate::state::{InspectorPanel, StudioState, WorkspaceProfile};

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
    state.cam.library_loaded = true;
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
    let mut state = bracket_state(ThemeMode::Dark, false)?;
    state.inspector = InspectorPanel::ErrorDetail {
        title: "Rebuild Failed".to_owned(),
        code: "Feature Depends On Missing Sketch".to_owned(),
        detail: "Feature 5 \"Corner Rounds\" references edge set near:[64 mm, -21 mm, 6 mm] which no longer exists after feature 2 was edited.".to_owned(),
        hint: "Re-select the edges for Corner Rounds or roll the timeline back before feature 2.".to_owned(),
    };
    Ok(ShotSpec {
        id: "C04_error_message",
        part: "C",
        theme: ThemeMode::Dark,
        filename: "ui/C04_error_message.png",
        description: "Rebuild error detail inspector with code, message and recovery hint",
        state,
    })
}

pub(super) fn shot_c05_empty_document() -> Result<ShotSpec, AppError> {
    let mut scene = CadScene::new();
    scene.theme = ThemeMode::Dark;
    let state = StudioState {
        doc_title: "untitled.step".to_owned(),
        theme: ThemeMode::Dark,
        sketch_dof_label: "No Active Model".to_owned(),
        scene,
        ..StudioState::default()
    };
    Ok(ShotSpec {
        id: "C05_empty_document",
        part: "C",
        theme: ThemeMode::Dark,
        filename: "ui/C05_empty_document.png",
        description: "New empty document with no bodies, features or inspector",
        state,
    })
}

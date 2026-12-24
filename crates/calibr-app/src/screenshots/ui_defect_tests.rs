//! Layout tests for on-screen defects, measured on the headless rendered DOM.

use super::inspect_rendered_dom_rects;
use crate::automation::ui_semantic_slug;
use crate::components::tool_strip::tools_for_profile_and_workspace;
use crate::error::AppError;
use crate::scenes::all_shots;
use crate::state::{StudioState, WorkspaceMode, WorkspaceProfile, compute_layout};

fn scene(id: &str) -> Result<StudioState, AppError> {
    all_shots()?
        .into_iter()
        .find(|shot| shot.id == id)
        .map(|shot| shot.state)
        .ok_or_else(|| AppError::Render(format!("missing scene {id}")))
}

#[test]
fn toolbar_buttons_stay_left_of_the_right_panel() -> Result<(), AppError> {
    let base = scene("C02_cam_tool_unpicked")?;
    let mut hidden = Vec::new();
    for profile in WorkspaceProfile::ALL {
        for mode in [
            WorkspaceMode::Part,
            WorkspaceMode::Surface,
            WorkspaceMode::SheetMetal,
            WorkspaceMode::Assembly,
            WorkspaceMode::Drawing,
            WorkspaceMode::Inspect,
            WorkspaceMode::Sim,
            WorkspaceMode::Cam,
            WorkspaceMode::Motion,
            WorkspaceMode::Render,
        ] {
            for (width, height) in [(1280_u32, 800_u32), (1440, 900)] {
                let mut state = base.clone();
                state.workspace = mode;
                state.active_profile = profile;
                let [x, _, w, _] = compute_layout(&state, width, height).viewport_rect;
                let right = (x + w) as f32 + 0.5;
                let ids: Vec<String> = tools_for_profile_and_workspace(profile, mode)
                    .iter()
                    .flat_map(|group| group.iter())
                    .map(|tool| format!("tool.{}", ui_semantic_slug(tool.label)))
                    .chain(["tool.part-more".to_owned()])
                    .collect();
                let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
                for (id, [bx, _, bw, _]) in
                    inspect_rendered_dom_rects(&state, width, height, 1.0, &refs)?
                {
                    if bw > 0.0 && bx + bw > right {
                        hidden.push(format!("{profile:?} {mode:?} {width}: {id}"));
                    }
                }
            }
        }
    }
    assert!(hidden.is_empty(), "{hidden:#?}");
    Ok(())
}

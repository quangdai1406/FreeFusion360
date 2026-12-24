//! Layout tests for on-screen defects, measured on the headless rendered DOM.

use super::{build_settled_dioxus_document, inspect_rendered_dom_rects};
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

fn text_of(state: &StudioState, id: &str) -> Result<String, AppError> {
    let (doc, ..) = build_settled_dioxus_document(state, 1440, 900, 1.0)?;
    let inner = doc.inner.borrow();
    inner
        .get_element_by_id(id)
        .and_then(|node| inner.get_node(node))
        .map(|node| node.text_content().trim().to_owned())
        .ok_or_else(|| AppError::Render(format!("no element {id}")))
}

#[test]
fn unpicked_cam_tool_asks_for_a_tool_and_offers_no_confirm() -> Result<(), AppError> {
    let mut state = scene("C02_cam_tool_unpicked")?;
    assert!(text_of(&state, "cam.op_tool")?.starts_with("Pick a tool"));
    let ids = ["cam.confirm_tool"];
    assert!(inspect_rendered_dom_rects(&state, 1440, 900, 1.0, &ids)?.is_empty());
    state.cam.pick_operation_tool(0, 1);
    assert_eq!(
        inspect_rendered_dom_rects(&state, 1440, 900, 1.0, &ids)?.len(),
        1
    );
    Ok(())
}

#[test]
fn model_tree_shows_every_listed_feature_row() -> Result<(), AppError> {
    let state = scene("A14_light_maker")?;
    assert_eq!(state.features.len(), 4);
    let ids = ["sidebar.features.tree"];
    let rects = inspect_rendered_dom_rects(&state, 1440, 900, 1.0, &ids)?;
    let [_, _, _, height] = rects
        .get(ids[0])
        .copied()
        .ok_or_else(|| AppError::Render("no feature tree".to_owned()))?;
    assert!(height >= 4.0 * 26.0, "feature tree is {height} px tall");
    Ok(())
}

#[test]
fn assistant_panel_ends_above_the_status_bar() -> Result<(), AppError> {
    for id in ["A18_dark_assistant_chat", "A19_dark_assistant_settings"] {
        let state = scene(id)?;
        for (width, height) in [(1280_u32, 800_u32), (1440, 900)] {
            let metrics = compute_layout(&state, width, height);
            let status_top = (height - metrics.bottom_bar_px) as f32;
            let [_, y, _, h] =
                inspect_rendered_dom_rects(&state, width, height, 1.0, &["assistant.popup"])?
                    .get("assistant.popup")
                    .copied()
                    .ok_or_else(|| AppError::Render("no assistant popup".to_owned()))?;
            assert!(
                y + h <= status_top,
                "{id} {width}: {} > {status_top}",
                y + h
            );
        }
    }
    Ok(())
}

#[test]
fn shrunk_assistant_panel_keeps_review_buttons_and_composer() -> Result<(), AppError> {
    let state = scene("A18_dark_assistant_chat")?;
    let ids = [
        "assistant.popup",
        "assistant.input",
        "assistant.review.discard",
    ];
    let rects = inspect_rendered_dom_rects(&state, 1280, 800, 1.0, &ids)?;
    let bottom = |id: &str| {
        rects
            .get(id)
            .map(|[_, y, _, h]| y + h)
            .ok_or_else(|| AppError::Render(format!("no {id}")))
    };
    let popup = bottom("assistant.popup")?;
    assert!(bottom("assistant.input")? <= popup);
    assert!(bottom("assistant.review.discard")? <= popup);
    Ok(())
}

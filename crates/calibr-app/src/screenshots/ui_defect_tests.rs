//! Layout tests for on-screen defects, measured on the headless rendered DOM.

use super::{build_settled_dioxus_document, inspect_rendered_dom_rects};
use crate::automation::ui_semantic_slug;
use crate::components::tool_strip::tools_for_profile_and_workspace;
use crate::error::AppError;
use crate::scenes::all_shots;
use crate::state::{SimBoltPreloadItem, SimContactItem, SimThermalBcItem};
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
    let hidden = buttons_under_the_right_panel(
        100,
        &[
            (1280, 800),
            (1440, 900),
            (1600, 900),
            (1700, 900),
            (1920, 1080),
        ],
    )?;
    assert!(hidden.is_empty(), "{hidden:#?}");
    Ok(())
}

#[test]
fn zoomed_toolbar_buttons_stay_left_of_the_right_panel() -> Result<(), AppError> {
    let hidden = buttons_under_the_right_panel(125, &[(1920, 1080)])?;
    assert!(hidden.is_empty(), "{hidden:#?}");
    Ok(())
}

fn buttons_under_the_right_panel(zoom: u16, sizes: &[(u32, u32)]) -> Result<Vec<String>, AppError> {
    let mut base = scene("C02_cam_tool_unpicked")?;
    base.ui_zoom_percent = zoom;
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
            for &(width, height) in sizes {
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
    Ok(hidden)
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

#[test]
fn tree_names_fit_their_row_or_end_in_an_ellipsis() -> Result<(), AppError> {
    let mut clipped = Vec::new();
    for id in [
        "A01_dark_bracket",
        "A03_light_sketch",
        "A07_light_configs",
        "A10_dark_assembly",
        "A12_dark_sheet_metal",
        "A13_dark_sim_fea",
        "C03_tree_long_names",
    ] {
        let state = scene(id)?;
        for (width, height) in [(1280_u32, 800_u32), (1440, 900)] {
            let (doc, ..) = build_settled_dioxus_document(&state, width, height, 1.0)?;
            let inner = doc.inner.borrow();
            let labels = inner
                .query_selector_all(".browser-row-label, .virtual-tree-label")
                .map_err(|_| AppError::Render("bad label selector".to_owned()))?;
            assert!(!labels.is_empty(), "{id} has no tree labels");
            for label in labels {
                let Some(node) = inner.get_node(label) else {
                    continue;
                };
                let Some(text) = node
                    .element_data()
                    .and_then(|element| element.inline_layout_data.as_ref())
                else {
                    continue;
                };
                let room = node.final_layout().size.width;
                if room > 0.0 && text.layout.full_width() > room + 0.5 {
                    clipped.push(format!(
                        "{id} {width}: {:?} {:.0} > {room:.0}",
                        text.text,
                        text.layout.full_width()
                    ));
                }
            }
        }
    }
    assert!(clipped.is_empty(), "{clipped:#?}");
    Ok(())
}

#[test]
fn names_that_fit_are_not_shortened() -> Result<(), AppError> {
    for (id, name) in [
        ("A01_dark_bracket", "Machined Bracket"),
        ("A01_dark_bracket", "Corner Rounds R4"),
        ("A01_dark_bracket", "Shaft Bore D14"),
        ("A10_dark_assembly", "Machined Bracket"),
        ("A10_dark_assembly", "clamp_subassembly"),
    ] {
        let state = scene(id)?;
        let (doc, ..) = build_settled_dioxus_document(&state, 1440, 900, 1.0)?;
        let inner = doc.inner.borrow();
        let shown = inner
            .query_selector_all(".browser-row-label, .virtual-tree-label")
            .map_err(|_| AppError::Render("bad label selector".to_owned()))?
            .into_iter()
            .filter_map(|label| inner.get_node(label))
            .any(|node| node.text_content().trim() == name);
        assert!(shown, "{id}: {name} is shortened or missing");
    }
    Ok(())
}

#[test]
fn toolbars_that_fit_at_1440_keep_every_button() -> Result<(), AppError> {
    let mut state = scene("C02_cam_tool_unpicked")?;
    let ids = ["tool.export", "tool.design-study"];
    assert_eq!(
        inspect_rendered_dom_rects(&state, 1440, 900, 1.0, &ids)?.len(),
        2
    );
    state.workspace = WorkspaceMode::Inspect;
    let ids = ["tool.mold-draft", "tool.print-check"];
    let rects = inspect_rendered_dom_rects(&state, 1440, 900, 1.0, &ids)?;
    assert!(rects.values().filter(|[_, _, w, _]| *w > 0.0).count() == 2);
    Ok(())
}

#[test]
fn every_tree_row_label_goes_through_the_shortening_component() -> Result<(), AppError> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/components");
    let mut pending = vec![root];
    let mut raw = Vec::new();
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            if path.ends_with("elide.rs") {
                continue;
            }
            for (line, text) in std::fs::read_to_string(&path)?.lines().enumerate() {
                if text.contains("\"browser-row-label\"") || text.contains("\"virtual-tree-label\"")
                {
                    raw.push(format!("{}:{}", path.display(), line + 1));
                }
            }
        }
    }
    assert!(raw.is_empty(), "{raw:#?}");
    Ok(())
}

#[test]
fn long_names_in_every_workbench_tree_are_shortened() -> Result<(), AppError> {
    const LONG: &str = "A very long user supplied name that cannot possibly fit the browser";
    let mut states = Vec::new();

    let mut surface = scene("A17_dark_class_a_zebra")?;
    surface.workspace = WorkspaceMode::Surface;
    for body in &mut surface.bodies {
        body.label = LONG.to_owned();
        body.is_open_surface = true;
    }
    for feature in &mut surface.features {
        feature.label = LONG.to_owned();
    }
    states.push(("surface", surface));

    let mut drawing = scene("A11_light_drawing")?;
    drawing.set_workspace(WorkspaceMode::Drawing);
    for sheet in &mut drawing.paper_sheets {
        sheet.name = LONG.to_owned();
    }
    states.push(("drawing", drawing));

    let mut sim = scene("A13_dark_sim_fea")?;
    sim.sim_setup.thermal_bcs.push(SimThermalBcItem {
        name: LONG.to_owned(),
        ..SimThermalBcItem::default()
    });
    sim.sim_setup.contacts.push(SimContactItem {
        name: LONG.to_owned(),
        ..SimContactItem::default()
    });
    sim.sim_setup.bolt_preloads.push(SimBoltPreloadItem {
        name: LONG.to_owned(),
        ..SimBoltPreloadItem::default()
    });
    states.push(("sim", sim));

    for (what, state) in states {
        let (doc, ..) = build_settled_dioxus_document(&state, 1440, 900, 1.0)?;
        let inner = doc.inner.borrow();
        let mut seen = 0;
        for label in inner
            .query_selector_all(".browser-row-label, .virtual-tree-label")
            .map_err(|_| AppError::Render("bad label selector".to_owned()))?
        {
            let Some(node) = inner.get_node(label) else {
                continue;
            };
            let Some(text) = node
                .element_data()
                .and_then(|element| element.inline_layout_data.as_ref())
            else {
                continue;
            };
            let room = node.final_layout().size.width;
            assert!(
                room <= 0.0 || text.layout.full_width() <= room + 0.5,
                "{what}: {:?} {} > {room}",
                text.text,
                text.layout.full_width()
            );
            seen += usize::from(text.text.contains('…'));
        }
        assert!(seen > 0, "{what}: no long name was on screen");
    }
    Ok(())
}

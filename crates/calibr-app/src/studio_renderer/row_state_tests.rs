//! Rendered inspector value rows and clickable rows, reached by real pointer moves and clicks.

use std::collections::BTreeSet;

use blitz_dom::{Document as _, NodeId};
use blitz_traits::events::{
    BlitzImeEvent, BlitzKeyEvent, BlitzPointerEvent, BlitzPointerId, KeyState, MouseEventButton,
    MouseEventButtons, Point, PointerCoords, PointerDetails, UiEvent,
};
use dioxus_native::prelude::dioxus_html::input_data::keyboard_types::{
    Code, Key, Location, Modifiers,
};

use super::PersistentStudioRenderer;
use crate::error::AppError;
use crate::scenes::{all_shots, default_launch_state};
use crate::state::{InspectorPanel, StudioState};

fn settle(renderer: &mut PersistentStudioRenderer) {
    for _ in 0..3 {
        renderer.poll_and_settle();
    }
}

fn mount(state: &StudioState) -> Result<PersistentStudioRenderer, AppError> {
    PersistentStudioRenderer::new(state, 1440, 1800, 1.0).map_err(AppError::Render)
}

fn attribute(renderer: &PersistentStudioRenderer, id: NodeId, name: &str) -> Option<String> {
    let inner = renderer.doc.inner.borrow();
    let element = inner.get_node(id)?.element_data()?;
    element
        .attrs()
        .iter()
        .find(|a| &*a.name.local == name)
        .map(|a| a.value.to_string())
}

fn with_class(renderer: &PersistentStudioRenderer, class: &str) -> Vec<NodeId> {
    let mut all = Vec::new();
    renderer.doc.inner.borrow().visit(|id, _| all.push(id));
    all.retain(|id| {
        attribute(renderer, *id, "class").is_some_and(|c| c.split(' ').any(|c| c == class))
    });
    all
}

fn children(renderer: &PersistentStudioRenderer, id: NodeId) -> Vec<NodeId> {
    let inner = renderer.doc.inner.borrow();
    inner
        .get_node(id)
        .map(|node| node.children.to_vec())
        .unwrap_or_default()
}

fn text(renderer: &PersistentStudioRenderer, id: NodeId) -> String {
    let inner = renderer.doc.inner.borrow();
    inner
        .get_node(id)
        .map(|node| node.text_content().trim().to_owned())
        .unwrap_or_default()
}

fn has_descendant(renderer: &PersistentStudioRenderer, id: NodeId, class: &str) -> bool {
    children(renderer, id).into_iter().any(|child| {
        attribute(renderer, child, "class").is_some_and(|c| c.split(' ').any(|c| c == class))
            || has_descendant(renderer, child, class)
    })
}

fn row(renderer: &PersistentStudioRenderer, label: &str) -> Option<NodeId> {
    with_class(renderer, "inspector-flat-row")
        .into_iter()
        .find(|id| {
            children(renderer, *id)
                .first()
                .is_some_and(|first| text(renderer, *first) == label)
        })
}

fn centre(renderer: &PersistentStudioRenderer, id: NodeId) -> Option<(f32, f32)> {
    let inner = renderer.doc.inner.borrow();
    let rect = inner.get_client_bounding_rect(id)?;
    Some((
        (rect.x + rect.width / 2.0) as f32,
        (rect.y + rect.height / 2.0) as f32,
    ))
}

fn on_top(renderer: &PersistentStudioRenderer, id: NodeId) -> bool {
    let Some((x, y)) = centre(renderer, id) else {
        return false;
    };
    let inner = renderer.doc.inner.borrow();
    let mut at = inner.hit(x, y).map(|hit| hit.node_id);
    while let Some(node) = at {
        if node == id {
            return true;
        }
        at = inner.get_node(node).and_then(|n| n.parent);
    }
    false
}

fn committed(state: &StudioState) -> BTreeSet<String> {
    if state.params.is_empty() {
        let rows = state.history.extract_param_rows();
        rows.into_iter().map(|p| p.name).collect()
    } else {
        state.params.iter().map(|p| p.name.clone()).collect()
    }
}

fn inspector(title: &str, fields: &[(&str, &str)]) -> StudioState {
    let mut state = default_launch_state();
    state.inspector = InspectorPanel::FeatureEdit {
        title: title.to_owned(),
        fields: fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        mode_chips: Vec::new(),
    };
    state
}

fn mixed() -> StudioState {
    inspector(
        "Mixed",
        &[
            ("flange_w", "64 mm"),
            ("Flange_w", "64 mm"),
            ("Findings", "3"),
            ("Empty", ""),
        ],
    )
}

fn row_problems(renderer: &PersistentStudioRenderer, state: &StudioState) -> Vec<String> {
    let InspectorPanel::FeatureEdit { title, fields, .. } = &state.inspector else {
        return Vec::new();
    };
    let names = committed(state);
    let mut problems = Vec::new();
    for (label, value) in fields {
        let Some(found) = row(renderer, label) else {
            problems.push(format!("{title}: no row {label}"));
            continue;
        };
        let input = has_descendant(renderer, found, "field-input");
        if input != names.contains(label) {
            problems.push(format!("{title}: {label} input={input}"));
        }
        if names.contains(label) {
            continue;
        }
        for class in ["unit-expr-wrap", "unit-badge", "unit-expr-caret"] {
            if has_descendant(renderer, found, class) {
                problems.push(format!("{title}: {label} has .{class}"));
            }
        }
        let shown = children(renderer, found)
            .get(1)
            .map(|id| text(renderer, *id))
            .unwrap_or_default();
        if !shown.starts_with(value.trim()) {
            problems.push(format!("{title}: {label} shows '{shown}' for '{value}'"));
        }
    }
    problems
}

#[test]
fn only_committed_parameters_are_inspector_inputs() -> Result<(), AppError> {
    let mut states: Vec<StudioState> = all_shots()?
        .into_iter()
        .map(|shot| shot.state)
        .filter(|state| matches!(state.inspector, InspectorPanel::FeatureEdit { .. }))
        .collect();
    assert!(states.len() >= 7, "only {} inspectors", states.len());
    let mut edit = default_launch_state();
    edit.open_feature_inspector();
    states.push(edit);
    states.push(mixed());
    let mut problems = Vec::new();
    for state in &states {
        problems.extend(row_problems(&mount(state)?, state));
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn adding_and_removing_a_parameter_changes_the_row_kind() -> Result<(), AppError> {
    let mut state = mixed();
    let mut renderer = mount(&state)?;
    assert_eq!(row_problems(&renderer, &state), Vec::<String>::new());
    state.add_param("Findings", "3")?;
    renderer.sync_mounted_from_state(&state);
    settle(&mut renderer);
    assert!(committed(&state).contains("Findings"));
    assert_eq!(row_problems(&renderer, &state), Vec::<String>::new());
    state.remove_param("Findings")?;
    renderer.sync_mounted_from_state(&state);
    settle(&mut renderer);
    assert!(!committed(&state).contains("Findings"));
    assert_eq!(row_problems(&renderer, &state), Vec::<String>::new());
    Ok(())
}

#[test]
fn a_result_row_takes_no_focus_typing_or_enter() -> Result<(), AppError> {
    let state = mixed();
    let mut renderer = mount(&state)?;
    let mut after = state.clone();
    for label in ["Findings", "Flange_w"] {
        let value = row(&renderer, label)
            .and_then(|id| children(&renderer, id).get(1).copied())
            .ok_or_else(|| AppError::Render(format!("no value for {label}")))?;
        let (x, y) =
            centre(&renderer, value).ok_or_else(|| AppError::Render("hidden".to_owned()))?;
        renderer
            .ui_click_at_logical(x, y, &mut after)
            .map_err(AppError::Render)?;
        assert!(!after.text_input_focused, "{label} took focus");
        renderer
            .doc
            .handle_ui_event(UiEvent::Ime(BlitzImeEvent::Commit("7".to_owned())));
        settle(&mut renderer);
        renderer
            .ui_key_press("Enter", &mut after)
            .map_err(AppError::Render)?;
    }
    assert_eq!(
        after.history.doc.to_canonical_text(),
        state.history.doc.to_canonical_text()
    );
    assert_eq!(committed(&after), committed(&state));
    assert_eq!(
        after.history.undo_stack.undo_len(),
        state.history.undo_stack.undo_len()
    );
    assert_eq!(after.inspector, state.inspector);
    assert_eq!(after.toast, state.toast);
    Ok(())
}

#[test]
fn apply_writes_only_committed_parameters() -> Result<(), AppError> {
    let mut state = mixed();
    if let InspectorPanel::FeatureEdit { ref mut fields, .. } = state.inspector
        && let Some(first) = fields.first_mut()
    {
        first.1 = "70 mm".to_owned();
    }
    let mut renderer = mount(&state)?;
    let apply = with_class(&renderer, "primary-btn")
        .into_iter()
        .find(|id| text(&renderer, *id) == "Apply")
        .ok_or_else(|| AppError::Render("no Apply".to_owned()))?;
    let (x, y) = centre(&renderer, apply).ok_or_else(|| AppError::Render("hidden".to_owned()))?;
    let mut after = state.clone();
    renderer
        .ui_click_at_logical(x, y, &mut after)
        .map_err(AppError::Render)?;
    let params: Vec<(String, String)> = after
        .history
        .doc
        .params()
        .iter()
        .map(|p| (p.name.clone(), p.expr.clone()))
        .collect();
    assert!(
        params.iter().any(|(n, v)| n == "flange_w" && v == "70 mm"),
        "{params:?}"
    );
    assert!(
        params
            .iter()
            .all(|(n, _)| !["Flange_w", "Findings", "Empty"].contains(&n.as_str())),
        "{params:?}"
    );
    assert!(
        after.toast.as_ref().is_some_and(|(error, _)| !error),
        "{:?}",
        after.toast
    );
    Ok(())
}

/// Replaces the text of the input in the `label` row by a real click, select all and typing.
fn retype(
    renderer: &mut PersistentStudioRenderer,
    state: &mut StudioState,
    label: &str,
    value: &str,
) -> Result<(), AppError> {
    let input = row(renderer, label)
        .and_then(|id| children(renderer, id).get(1).copied())
        .ok_or_else(|| AppError::Render(format!("no input for {label}")))?;
    let (x, y) = centre(renderer, input).ok_or_else(|| AppError::Render("hidden".to_owned()))?;
    renderer
        .ui_click_at_logical(x, y, state)
        .map_err(AppError::Render)?;
    renderer
        .doc
        .handle_ui_event(UiEvent::KeyDown(BlitzKeyEvent {
            key: Key::Character("a".into()),
            code: Code::KeyA,
            modifiers: if cfg!(target_os = "macos") {
                Modifiers::META
            } else {
                Modifiers::CONTROL
            },
            location: Location::Standard,
            is_auto_repeating: false,
            is_composing: false,
            state: KeyState::Pressed,
            text: None,
        }));
    renderer
        .doc
        .handle_ui_event(UiEvent::Ime(BlitzImeEvent::Commit(value.to_owned())));
    settle(renderer);
    renderer.sync_state_from_mounted(state);
    Ok(())
}

fn press(
    renderer: &mut PersistentStudioRenderer,
    state: &mut StudioState,
    button: &str,
) -> Result<(), AppError> {
    let found = ["primary-btn", "secondary-btn"]
        .iter()
        .flat_map(|class| with_class(renderer, class))
        .find(|id| text(renderer, *id) == button)
        .ok_or_else(|| AppError::Render(format!("no {button}")))?;
    let (x, y) = centre(renderer, found).ok_or_else(|| AppError::Render("hidden".to_owned()))?;
    renderer
        .ui_click_at_logical(x, y, state)
        .map_err(AppError::Render)?;
    Ok(())
}

fn expr(state: &StudioState, name: &str) -> Option<String> {
    state
        .history
        .doc
        .params()
        .iter()
        .find(|p| p.name == name)
        .map(|p| p.expr.clone())
}

#[test]
fn a_parameter_row_still_edits_cancels_applies_and_undoes() -> Result<(), AppError> {
    let mut state = mixed();
    state.ensure_history_seeded();
    let mut renderer = mount(&state)?;

    retype(&mut renderer, &mut state, "flange_w", "70 mm")?;
    renderer
        .ui_key_press("Enter", &mut state)
        .map_err(AppError::Render)?;
    assert_eq!(expr(&state, "flange_w").as_deref(), Some("70 mm"));
    state.undo()?;
    assert_eq!(expr(&state, "flange_w").as_deref(), Some("64 mm"));
    renderer.sync_mounted_from_state(&state);
    settle(&mut renderer);

    retype(&mut renderer, &mut state, "flange_w", "((")?;
    renderer
        .ui_key_press("Enter", &mut state)
        .map_err(AppError::Render)?;
    assert!(state.toast.as_ref().is_some_and(|(error, _)| *error));
    assert_eq!(expr(&state, "flange_w").as_deref(), Some("64 mm"));

    press(&mut renderer, &mut state, "Cancel")?;
    let InspectorPanel::FeatureEdit { ref fields, .. } = state.inspector else {
        return Err(AppError::Render("inspector closed".to_owned()));
    };
    assert_eq!(fields.first().map(|f| f.1.as_str()), Some("64 mm"));

    retype(&mut renderer, &mut state, "flange_w", "80 mm")?;
    press(&mut renderer, &mut state, "Apply")?;
    assert_eq!(expr(&state, "flange_w").as_deref(), Some("80 mm"));
    assert_eq!(expr(&state, "Findings"), None);
    Ok(())
}

fn move_to(renderer: &mut PersistentStudioRenderer, x: f32, y: f32) {
    let event = BlitzPointerEvent {
        id: BlitzPointerId::mouse(),
        is_primary: true,
        coords: PointerCoords {
            page_x: x,
            page_y: y,
            screen_x: x,
            screen_y: y,
            client_x: x,
            client_y: y,
        },
        button: MouseEventButton::Main,
        buttons: MouseEventButtons::None,
        mods: Modifiers::empty(),
        details: PointerDetails::default(),
        element: Point { x, y },
        active_pointers: Default::default(),
    };
    renderer.doc.handle_ui_event(UiEvent::PointerMove(event));
    settle(renderer);
}

#[derive(PartialEq, Debug)]
struct Look {
    fill: String,
    edge: String,
    text: String,
    inset: usize,
}

fn look(renderer: &PersistentStudioRenderer, id: NodeId) -> Option<Look> {
    let inner = renderer.doc.inner.borrow();
    let styles = inner.get_node(id)?.primary_styles()?;
    Some(Look {
        fill: format!("{:?}", styles.get_background().background_color),
        edge: format!("{:?}", styles.get_border().border_top_color),
        text: format!("{:?}", styles.get_inherited_text().color),
        inset: styles
            .get_effects()
            .box_shadow
            .0
            .iter()
            .filter(|shadow| shadow.inset)
            .count(),
    })
}

fn row_states() -> Result<Vec<(&'static str, &'static str, StudioState)>, AppError> {
    let shot = |id: &str| {
        all_shots()?
            .into_iter()
            .find(|shot| shot.id == id)
            .map(|shot| shot.state)
            .ok_or_else(|| AppError::Render(format!("no shot {id}")))
    };
    let mut hud = default_launch_state();
    hud.open_dim_hud();
    let mut table = shot("A07_light_configs")?;
    table.design_table_modal.open = true;
    table.design_table_modal.selected_config_id = Some(1);
    let mut explode = shot("A10_dark_assembly")?;
    explode.open_explode_panel();
    let body = explode.active_body_id().0;
    explode.add_or_update_explode_step(body, [0.0, 0.0, 1.0], 25.0);
    explode.add_or_update_explode_step(body + 1, [1.0, 0.0, 0.0], 10.0);
    Ok(vec![
        ("dim-hud-row", "active", hud),
        ("virtual-grid-row", "selected", table),
        ("explode-step-row", "selected", explode),
    ])
}

#[test]
fn clickable_rows_show_hover_and_a_marked_selection() -> Result<(), AppError> {
    let mut problems = Vec::new();
    for (class, chosen, base) in row_states()? {
        for theme in [
            calibr::view::ThemeMode::Dark,
            calibr::view::ThemeMode::Light,
        ] {
            let mut state = base.clone();
            crate::screenshots::apply_theme(&mut state, theme);
            let mut renderer = mount(&state)?;
            move_to(&mut renderer, 1.0, 1.0);
            let mut rows = with_class(&renderer, class);
            rows.retain(|id| on_top(&renderer, *id));
            let is_chosen = |r: &PersistentStudioRenderer, id: NodeId| {
                attribute(r, id, "class").is_some_and(|c| c.split(' ').any(|c| c == chosen))
            };
            let selected = rows.iter().find(|id| is_chosen(&renderer, **id));
            let plain = rows.iter().find(|id| !is_chosen(&renderer, **id));
            let (Some(&selected), Some(&plain)) = (selected, plain) else {
                problems.push(format!("{class} {theme:?}: {} rows", rows.len()));
                continue;
            };
            if look(&renderer, selected).is_none_or(|l| l.inset == 0) {
                problems.push(format!("{class} {theme:?}: selection has no indicator"));
            }
            let rest = look(&renderer, plain);
            let Some((x, y)) = centre(&renderer, plain) else {
                continue;
            };
            move_to(&mut renderer, x, y);
            let hovered = look(&renderer, plain);
            if hovered == rest {
                problems.push(format!("{class} {theme:?}: no hover"));
            }
            if hovered == look(&renderer, selected) {
                problems.push(format!("{class} {theme:?}: hover looks selected"));
            }
            move_to(&mut renderer, 1.0, 1.0);
            if look(&renderer, plain) != rest {
                problems.push(format!("{class} {theme:?}: does not return to rest"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

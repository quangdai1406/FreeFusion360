//! The Quick Dimensions HUD, opened from the command palette and driven by real clicks and keys.

use blitz_dom::{Document as _, NodeId};
use blitz_traits::events::{BlitzImeEvent, BlitzKeyEvent, KeyState, UiEvent};
use dioxus_native::prelude::dioxus_html::input_data::keyboard_types::{
    Code, Key, Location, Modifiers, NamedKey,
};

use super::PersistentStudioRenderer;
use crate::error::AppError;
use crate::scenes::{all_shots, default_launch_state};
use crate::state::{InspectorPanel, StudioState};

/// A mounted studio and the state read back from it after each click or key.
struct Ui {
    renderer: PersistentStudioRenderer,
    state: StudioState,
}

impl Ui {
    fn open(state: StudioState) -> Result<Self, AppError> {
        let renderer = PersistentStudioRenderer::new(&state, 1440, 1800, 1.0).map_err(render)?;
        Ok(Self { renderer, state })
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.renderer.poll_and_settle();
        }
        self.renderer.sync_state_from_mounted(&mut self.state);
    }

    fn click_id(&mut self, id: &str) -> Result<(), AppError> {
        self.renderer
            .ui_click_id(id, &mut self.state)
            .map_err(render)?;
        self.settle();
        Ok(())
    }

    fn nodes(&self, class: &str) -> Vec<NodeId> {
        let mut found = Vec::new();
        self.renderer
            .doc
            .inner
            .borrow()
            .visit(|id, _| found.push(id));
        found.retain(|id| {
            self.attribute(*id, "class")
                .is_some_and(|c| c.split(' ').any(|c| c == class))
        });
        found
    }

    fn attribute(&self, id: NodeId, name: &str) -> Option<String> {
        let inner = self.renderer.doc.inner.borrow();
        let element = inner.get_node(id)?.element_data()?;
        element
            .attrs()
            .iter()
            .find(|a| &*a.name.local == name)
            .map(|a| a.value.to_string())
    }

    fn text(&self, id: NodeId) -> String {
        let inner = self.renderer.doc.inner.borrow();
        inner
            .get_node(id)
            .map(|node| node.text_content().trim().to_owned())
            .unwrap_or_default()
    }

    /// Clicks a point where `id` is on top, since a toast can cover the middle of a HUD button.
    fn click_node(&mut self, id: NodeId) -> Result<(), AppError> {
        let point = {
            let inner = self.renderer.doc.inner.borrow();
            let rect = inner
                .get_client_bounding_rect(id)
                .ok_or_else(|| AppError::Render("no rectangle".to_owned()))?;
            [0.5, 0.15, 0.85]
                .into_iter()
                .flat_map(|fy| [0.5, 0.1, 0.9].map(|fx| (fx, fy)))
                .map(|(fx, fy)| {
                    (
                        (rect.x + rect.width * fx) as f32,
                        (rect.y + rect.height * fy) as f32,
                    )
                })
                .find(|(x, y)| {
                    inner
                        .hit(*x, *y)
                        .is_some_and(|hit| inner.node_chain(hit.node_id).contains(&id))
                })
        };
        let (x, y) = point.ok_or_else(|| AppError::Render("control is covered".to_owned()))?;
        self.renderer
            .ui_click_at_logical(x, y, &mut self.state)
            .map_err(render)?;
        self.settle();
        Ok(())
    }

    fn click_text(&mut self, class: &str, label: &str) -> Result<(), AppError> {
        let id = self
            .nodes(class)
            .into_iter()
            .find(|id| self.text(*id).starts_with(label))
            .ok_or_else(|| AppError::Render(format!("no .{class} '{label}'")))?;
        self.click_node(id)
    }

    fn key(&mut self, key: &str) -> Result<(), AppError> {
        self.renderer
            .ui_key_press(key, &mut self.state)
            .map_err(render)?;
        self.settle();
        Ok(())
    }

    /// Sends a key to the focused input; `key` would move focus to the popover layer on Escape.
    fn raw_key(&mut self, key: NamedKey, code: Code, modifiers: Modifiers) {
        self.renderer
            .doc
            .handle_ui_event(UiEvent::KeyDown(BlitzKeyEvent {
                key: Key::Named(key),
                code,
                modifiers,
                location: Location::Standard,
                is_auto_repeating: false,
                is_composing: false,
                state: KeyState::Pressed,
                text: None,
            }));
        self.settle();
    }

    /// Replaces the text of the focused input by select all and typing.
    fn replace(&mut self, value: &str) {
        let select_all = BlitzKeyEvent {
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
        };
        self.renderer
            .doc
            .handle_ui_event(UiEvent::KeyDown(select_all.clone()));
        if value.is_empty() {
            self.renderer
                .doc
                .handle_ui_event(UiEvent::KeyDown(BlitzKeyEvent {
                    key: Key::Named(NamedKey::Backspace),
                    code: Code::Backspace,
                    modifiers: Modifiers::empty(),
                    ..select_all
                }));
        } else {
            self.renderer
                .doc
                .handle_ui_event(UiEvent::Ime(BlitzImeEvent::Commit(value.to_owned())));
        }
        self.settle();
    }

    /// Opens the HUD from the command palette, which lists it in the Maker profile.
    fn open_hud(&mut self) -> Result<(), AppError> {
        self.state
            .dispatch_human_action(&calibr_axp::StudioAction::ProfileSet {
                profile: "maker".to_owned(),
            })?;
        self.renderer.sync_mounted_from_state(&self.state);
        self.settle();
        self.click_id("topbar.search")?;
        self.click_text("palette-query", "")?;
        self.replace("quick dim");
        self.click_text("palette-item", "Quick Dimensions")
    }

    fn offered(&self) -> Vec<String> {
        self.state
            .dim_hud
            .as_ref()
            .map(|hud| hud.fields.iter().map(|f| f.0.clone()).collect())
            .unwrap_or_default()
    }

    fn type_in_hud(&mut self, name: &str, value: &str) -> Result<(), AppError> {
        let row = self
            .nodes("dim-hud-row")
            .into_iter()
            .find(|id| self.text(*id).starts_with(name))
            .ok_or_else(|| AppError::Render(format!("no HUD row {name}")))?;
        let input = self
            .nodes("field-input")
            .into_iter()
            .find(|input| self.is_inside(*input, row))
            .ok_or_else(|| AppError::Render(format!("no HUD input {name}")))?;
        self.click_node(input)?;
        self.replace(value);
        Ok(())
    }

    fn is_inside(&self, mut node: NodeId, outer: NodeId) -> bool {
        let inner = self.renderer.doc.inner.borrow();
        while let Some(parent) = inner.get_node(node).and_then(|n| n.parent) {
            if parent == outer {
                return true;
            }
            node = parent;
        }
        false
    }

    fn hud_button(&mut self, label: &str) -> Result<(), AppError> {
        let hud = self
            .nodes("dim-hud")
            .first()
            .copied()
            .ok_or_else(|| AppError::Render("no HUD".to_owned()))?;
        let id = self
            .nodes("primary-btn")
            .into_iter()
            .chain(self.nodes("secondary-btn"))
            .find(|id| self.is_inside(*id, hud) && self.text(*id) == label)
            .ok_or_else(|| AppError::Render(format!("no HUD {label}")))?;
        self.click_node(id)
    }

    fn commit_button(&mut self) -> Result<(), AppError> {
        self.hud_button("Commit")
    }

    fn cancel_button(&mut self) -> Result<(), AppError> {
        self.hud_button("Cancel")
    }

    /// Adds a parameter through the browser's parameter form.
    fn add_parameter(&mut self, name: &str, expr: &str) -> Result<(), AppError> {
        let header = self
            .nodes("browser-row")
            .into_iter()
            .find(|id| self.attribute(*id, "id").as_deref() == Some("model.node.parameters"))
            .ok_or_else(|| AppError::Render("no Parameters row".to_owned()))?;
        let add = self
            .nodes("add")
            .into_iter()
            .find(|id| self.is_inside(*id, header))
            .ok_or_else(|| AppError::Render("no add button".to_owned()))?;
        self.click_node(add)?;
        for (id, value) in [
            ("sidebar.params.new_name", name),
            ("sidebar.params.new_expr", expr),
        ] {
            self.renderer
                .ui_type_into_id(id, value, false, &mut self.state)
                .map_err(render)?;
            self.settle();
        }
        self.click_id("sidebar.params.confirm")?;
        assert!(
            written(&self.state).parameters.iter().any(|p| p.0 == name),
            "{name} not added: {:?}",
            self.state.toast
        );
        Ok(())
    }

    /// Adds and activates a configuration through the design table.
    fn add_configuration(&mut self, name: &str) -> Result<(), AppError> {
        self.click_id("sidebar.design_table.open")?;
        self.renderer
            .ui_type_into_id("design_table.new_name", name, false, &mut self.state)
            .map_err(render)?;
        self.settle();
        self.click_id("design_table.add_config")?;
        if self.state.active_config != name {
            self.click_id("design_table.activate")?;
        }
        self.click_id("design_table.close_x")?;
        assert_eq!(self.state.active_config, name, "{:?}", self.state.toast);
        Ok(())
    }

    /// Removes the parameter that was added last, which the browser keeps selected.
    fn remove_added_parameter(&mut self) -> Result<(), AppError> {
        self.click_id("sidebar.params.delete")
    }

    /// Opens the inspector from the feature tree's own "Edit Feature" action.
    fn edit_feature(&mut self) -> Result<(), AppError> {
        let actions = self
            .nodes("browser-icon-btn")
            .into_iter()
            .find(|id| self.attribute(*id, "title").as_deref() == Some("Feature actions"))
            .ok_or_else(|| AppError::Render("no feature actions".to_owned()))?;
        self.click_node(actions)?;
        self.click_text("shell-overlay-item", "Edit Feature")
    }

    fn type_in_inspector(&mut self, label: &str, value: &str) -> Result<(), AppError> {
        let row = self
            .nodes("inspector-flat-row")
            .into_iter()
            .find(|id| self.text(*id).starts_with(label))
            .ok_or_else(|| AppError::Render(format!("no inspector row {label}")))?;
        let input = self
            .nodes("field-input")
            .into_iter()
            .find(|input| self.is_inside(*input, row))
            .ok_or_else(|| AppError::Render(format!("no inspector input {label}")))?;
        self.click_node(input)?;
        self.replace(value);
        Ok(())
    }
}

fn render(error: String) -> AppError {
    AppError::Render(error)
}

/// Everything a commit could write.
#[derive(Debug, PartialEq)]
struct Written {
    document: String,
    parameters: Vec<(String, String)>,
    undo: usize,
    redo: usize,
    dirty: bool,
}

fn written(state: &StudioState) -> Written {
    Written {
        document: state.history.doc.to_canonical_text(),
        parameters: state
            .history
            .doc
            .params()
            .iter()
            .map(|p| (p.name.clone(), p.expr.clone()))
            .collect(),
        undo: state.history.undo_stack.undo_len(),
        redo: state.history.undo_stack.redo_len(),
        dirty: state.history.dirty,
    }
}

fn lint_report() -> Result<Ui, AppError> {
    let mut ui = Ui::open(default_launch_state())?;
    ui.click_id("rail.inspect")?;
    ui.click_id("tool.dfm")?;
    let InspectorPanel::FeatureEdit { ref title, .. } = ui.state.inspector else {
        return Err(AppError::Render("no lint report".to_owned()));
    };
    assert!(title.starts_with("DFM Lint"), "{title}");
    Ok(ui)
}

#[test]
fn a_commit_over_a_lint_report_writes_no_result_row() -> Result<(), AppError> {
    for by_button in [false, true] {
        let mut ui = lint_report()?;
        ui.open_hud()?;
        assert!(ui.state.dim_hud.is_some(), "the HUD did not open");
        let before = written(&ui.state);
        let inspector = ui.state.inspector.clone();
        if by_button {
            ui.commit_button()?;
        } else {
            let first = ui.offered().first().cloned().unwrap_or_default();
            let row = ui
                .nodes("dim-hud-row")
                .into_iter()
                .find(|id| ui.text(*id).starts_with(&first))
                .ok_or_else(|| AppError::Render("no HUD row".to_owned()))?;
            let input = ui
                .nodes("field-input")
                .into_iter()
                .find(|input| ui.is_inside(*input, row))
                .ok_or_else(|| AppError::Render("no HUD input".to_owned()))?;
            ui.click_node(input)?;
            ui.key("Enter")?;
        }
        assert!(ui.state.dim_hud.is_none(), "the HUD stayed open");
        assert_eq!(written(&ui.state), before, "by button: {by_button}");
        assert_eq!(ui.state.inspector, inspector);
    }
    Ok(())
}

fn scene(id: &str) -> Result<StudioState, AppError> {
    all_shots()?
        .into_iter()
        .find(|shot| shot.id == id)
        .map(|shot| shot.state)
        .ok_or_else(|| AppError::Render(format!("no shot {id}")))
}

fn parameter(state: &StudioState, name: &str) -> Option<String> {
    written(state)
        .parameters
        .into_iter()
        .find(|p| p.0 == name)
        .map(|p| p.1)
}

fn first_four(state: &StudioState) -> Vec<String> {
    if state.params.is_empty() {
        let parameters = written(state).parameters.into_iter();
        parameters.take(4).map(|p| p.0).collect()
    } else {
        state
            .params
            .iter()
            .take(4)
            .map(|p| p.name.clone())
            .collect()
    }
}

fn inspector_labels(state: &StudioState) -> Vec<String> {
    match &state.inspector {
        InspectorPanel::FeatureEdit { fields, .. } => fields.iter().map(|f| f.0.clone()).collect(),
        _ => Vec::new(),
    }
}

/// The launch part with its feature inspector open and a fifth and sixth parameter.
fn editing() -> Result<Ui, AppError> {
    let mut ui = Ui::open(default_launch_state())?;
    ui.add_parameter("half", "flange_w / 2")?;
    ui.add_parameter("tilt", "30 deg")?;
    ui.edit_feature()?;
    assert!(inspector_labels(&ui.state).len() > 4);
    Ok(ui)
}

#[test]
fn an_inspector_with_a_removed_parameter_offers_the_rest_only() -> Result<(), AppError> {
    let mut ui = Ui::open(default_launch_state())?;
    ui.add_parameter("Flange_w", "5 mm")?;
    ui.add_parameter("extra", "1 mm")?;
    ui.edit_feature()?;
    ui.remove_added_parameter()?;
    assert_eq!(parameter(&ui.state, "extra"), None);
    let labels = inspector_labels(&ui.state);
    assert!(labels.iter().any(|l| l == "extra"), "{labels:?}");
    ui.open_hud()?;
    let expected: Vec<String> = labels.into_iter().filter(|l| l != "extra").collect();
    assert_eq!(ui.offered(), expected);
    assert!(expected.iter().any(|l| l == "Flange_w"));
    Ok(())
}

#[test]
fn every_scene_inspector_offers_its_parameters_or_what_an_empty_one_offers() -> Result<(), AppError>
{
    let mut results = 0;
    for shot in all_shots()? {
        let InspectorPanel::FeatureEdit {
            ref title,
            ref fields,
            ..
        } = shot.state.inspector
        else {
            continue;
        };
        let (title, rows) = (title.clone(), fields.clone());
        let mut ui = Ui::open(shot.state)?;
        ui.open_hud()?;
        let Some(hud) = ui.state.dim_hud.clone() else {
            return Err(AppError::Render(format!("no HUD over {title}")));
        };
        let names: Vec<String> = if ui.state.params.is_empty() {
            let parameters = written(&ui.state).parameters.into_iter();
            parameters.map(|p| p.0).collect()
        } else {
            ui.state.params.iter().map(|p| p.name.clone()).collect()
        };
        let expected: Vec<_> = rows.into_iter().filter(|r| names.contains(&r.0)).collect();
        if expected.is_empty() {
            assert_eq!(hud.title, "Quick Dimensions", "{title}");
            assert_eq!(ui.offered(), first_four(&ui.state), "{title}");
            results += 1;
        } else {
            assert_eq!(hud.title, title);
            assert_eq!(hud.fields, expected, "{title}");
        }
        let before = written(&ui.state);
        ui.commit_button()?;
        assert_eq!(written(&ui.state), before, "{title}");
    }
    assert!(results >= 7, "only {results}");
    Ok(())
}

#[test]
fn a_document_without_parameters_opens_no_hud() -> Result<(), AppError> {
    let mut ui = Ui::open(scene("C05_empty_document")?)?;
    let before = written(&ui.state);
    ui.open_hud()?;
    assert_eq!(ui.state.dim_hud, None);
    assert_eq!(written(&ui.state).parameters, before.parameters);
    Ok(())
}

#[test]
fn edit_feature_offers_every_parameter_and_tab_cycles_them() -> Result<(), AppError> {
    let mut ui = editing()?;
    let labels = inspector_labels(&ui.state);
    let InspectorPanel::FeatureEdit { ref title, .. } = ui.state.inspector else {
        return Err(AppError::Render("no inspector".to_owned()));
    };
    let title = title.clone();
    ui.open_hud()?;
    assert_eq!(ui.offered(), labels);
    let active = |ui: &Ui| ui.state.dim_hud.as_ref().map(|h| h.active_idx);
    assert_eq!(
        ui.state.dim_hud.as_ref().map(|h| h.title.clone()),
        Some(title)
    );
    assert_eq!(active(&ui), Some(0));
    ui.type_in_hud("flange_w", "64 mm")?;
    ui.raw_key(NamedKey::Tab, Code::Tab, Modifiers::empty());
    assert_eq!(active(&ui), Some(1));
    ui.type_in_hud("flange_w", "64 mm")?;
    ui.raw_key(NamedKey::Tab, Code::Tab, Modifiers::SHIFT);
    assert_eq!(active(&ui), Some(labels.len() - 1));
    Ok(())
}

#[test]
fn an_unchanged_commit_writes_nothing() -> Result<(), AppError> {
    for configuration in [None, Some("Variant")] {
        let mut ui = Ui::open(default_launch_state())?;
        ui.add_parameter("half", "flange_w / 2")?;
        if let Some(name) = configuration {
            ui.add_configuration(name)?;
        }
        ui.click_id("topbar.undo")?;
        ui.click_id("topbar.redo")?;
        ui.edit_feature()?;
        ui.open_hud()?;
        assert!(
            ui.offered().iter().any(|l| l == "half"),
            "{:?}",
            ui.offered()
        );
        if configuration.is_some() {
            ui.click_text("browser-row", "Production")?;
            assert_eq!(ui.state.active_config, "Production");
        }
        let before = written(&ui.state);
        let toast = ui.state.toast.clone();
        ui.commit_button()?;
        assert_eq!(written(&ui.state), before, "{configuration:?}");
        assert_eq!(ui.state.toast, toast, "{configuration:?}");
    }
    Ok(())
}

#[test]
fn an_untouched_field_is_not_written_back_over_a_later_change() -> Result<(), AppError> {
    let mut ui = editing()?;
    ui.type_in_inspector("flange_w", "70 mm")?;
    ui.key("Enter")?;
    ui.open_hud()?;
    ui.click_id("topbar.undo")?;
    assert_eq!(parameter(&ui.state, "flange_w").as_deref(), Some("64 mm"));
    assert!(ui.state.dim_hud.is_some(), "undo closed the HUD");
    let before = written(&ui.state);
    ui.commit_button()?;
    assert_eq!(written(&ui.state), before);

    ui.click_id("topbar.redo")?;
    ui.open_hud()?;
    ui.click_id("topbar.undo")?;
    ui.click_id("topbar.redo")?;
    let before = written(&ui.state);
    ui.commit_button()?;
    assert_eq!(written(&ui.state), before);

    let mut ui = Ui::open(default_launch_state())?;
    ui.add_parameter("extra", "1 mm")?;
    ui.edit_feature()?;
    ui.open_hud()?;
    ui.type_in_hud("extra", "2 mm")?;
    ui.remove_added_parameter()?;
    assert!(ui.state.dim_hud.is_some(), "delete closed the HUD");
    let before = written(&ui.state);
    ui.commit_button()?;
    assert_eq!(written(&ui.state), before);
    Ok(())
}

#[test]
fn one_changed_field_is_one_write_and_one_undo_step() -> Result<(), AppError> {
    let mut ui = editing()?;
    ui.open_hud()?;
    let before = written(&ui.state);
    ui.type_in_hud("tilt", "45 deg")?;
    ui.commit_button()?;
    let after = written(&ui.state);
    assert_eq!(after.undo, before.undo + 1);
    let changed: Vec<_> = after
        .parameters
        .iter()
        .filter(|p| !before.parameters.contains(p))
        .collect();
    assert_eq!(changed, [&("tilt".to_owned(), "45 deg".to_owned())]);
    assert_eq!(
        ui.state.toast,
        Some((false, "Applied 1 dimension edits".to_owned()))
    );
    ui.click_id("topbar.undo")?;
    assert_eq!(written(&ui.state).parameters, before.parameters);
    Ok(())
}

#[test]
fn typed_values_are_stored_with_their_units_and_references() -> Result<(), AppError> {
    for (name, typed, stored) in [
        ("flange_w", "70", "70 mm"),
        ("tilt", "45", "45 deg"),
        ("flange_w", "1in + 4.6mm", "1in + 4.6mm"),
        ("span_y", "flange_w / 2", "flange_w / 2"),
        ("flange_w", "flange_w + 1mm", "65 mm"),
    ] {
        let mut ui = editing()?;
        ui.open_hud()?;
        ui.type_in_hud(name, typed)?;
        ui.commit_button()?;
        assert_eq!(
            parameter(&ui.state, name).as_deref(),
            Some(stored),
            "{typed}: {:?}",
            ui.state.toast
        );
    }
    Ok(())
}

#[test]
fn a_value_typed_in_the_inspector_is_written_by_the_hud() -> Result<(), AppError> {
    let mut ui = editing()?;
    ui.type_in_inspector("flange_w", "70")?;
    assert_eq!(parameter(&ui.state, "flange_w").as_deref(), Some("64 mm"));
    ui.open_hud()?;
    ui.commit_button()?;
    assert_eq!(parameter(&ui.state, "flange_w").as_deref(), Some("70 mm"));
    Ok(())
}

#[test]
fn a_bad_field_shows_its_error_and_leaves_good_fields_written() -> Result<(), AppError> {
    for bad in ["((", "", "span_y + half", "10 deg"] {
        let mut ui = editing()?;
        ui.open_hud()?;
        let before = written(&ui.state);
        let name = if bad == "span_y + half" {
            "flange_w"
        } else {
            "span_y"
        };
        ui.type_in_hud(name, bad)?;
        ui.commit_button()?;
        assert_eq!(written(&ui.state), before, "'{bad}'");
        assert!(
            ui.state.toast.as_ref().is_some_and(|t| t.0),
            "'{bad}': {:?}",
            ui.state.toast
        );

        ui.open_hud()?;
        ui.type_in_hud(name, bad)?;
        ui.type_in_hud("web_h", "50 mm")?;
        ui.commit_button()?;
        assert_eq!(parameter(&ui.state, "web_h").as_deref(), Some("50 mm"));
        assert_eq!(
            written(&ui.state).undo,
            before.undo + 1,
            "'{bad}': {:?}",
            written(&ui.state).parameters
        );
    }
    Ok(())
}

#[test]
fn cancel_and_escape_write_nothing() -> Result<(), AppError> {
    for escape in [false, true] {
        let mut ui = editing()?;
        ui.open_hud()?;
        let before = written(&ui.state);
        ui.type_in_hud("flange_w", "90 mm")?;
        if escape {
            ui.raw_key(NamedKey::Escape, Code::Escape, Modifiers::empty());
        } else {
            ui.cancel_button()?;
        }
        assert_eq!(ui.state.dim_hud, None, "escape: {escape}");
        assert_eq!(written(&ui.state), before, "escape: {escape}");
    }
    Ok(())
}

/// The launch document with a second configuration, "Wide", that overrides `flange_w`.
fn two_configurations() -> Result<StudioState, AppError> {
    let mut state = default_launch_state();
    let text = state.history.doc.to_canonical_text()
        + "config 2 \"Wide\" {\n    param flange_w = 100 mm\n}\n";
    state.set_cst_document(calibr::model::CstDocument::parse(&text)?);
    Ok(state)
}

fn inspector_value(state: &StudioState, label: &str) -> Option<String> {
    match &state.inspector {
        InspectorPanel::FeatureEdit { fields, .. } => {
            fields.iter().find(|f| f.0 == label).map(|f| f.1.clone())
        }
        _ => None,
    }
}

#[test]
fn a_configuration_switch_leaves_no_stale_inspector_value_to_write() -> Result<(), AppError> {
    let mut ui = Ui::open(two_configurations()?)?;
    ui.click_text("browser-row", "Wide")?;
    ui.edit_feature()?;
    assert_eq!(
        inspector_value(&ui.state, "flange_w").as_deref(),
        Some("100 mm")
    );
    ui.click_text("browser-row", "Production")?;
    assert_eq!(ui.state.active_config, "Production");
    assert_eq!(parameter(&ui.state, "flange_w").as_deref(), Some("64 mm"));
    assert!(
        ui.click_text("primary-btn", "Apply").is_err(),
        "the inspector offers to apply a value nobody typed"
    );
    ui.open_hud()?;
    let before = written(&ui.state);
    let toast = ui.state.toast.clone();
    ui.commit_button()?;
    assert_eq!(written(&ui.state), before);
    assert_eq!(ui.state.toast, toast);
    Ok(())
}

#[test]
fn a_rejected_assistant_document_leaves_the_inspector_values() -> Result<(), AppError> {
    let mut ui = Ui::open(default_launch_state())?;
    ui.edit_feature()?;
    let rejected = ui
        .state
        .history
        .doc
        .to_canonical_text()
        .replace("param flange_w = 64 mm", "param flange_w = 100 mm")
        .replace("radius = 4 mm", "radius = 400 mm");
    let inspector = ui.state.inspector.clone();
    assert!(
        ui.state
            .sync_document_from_assistant_cst(&rejected)
            .is_err()
    );
    assert_eq!(ui.state.inspector, inspector);
    Ok(())
}

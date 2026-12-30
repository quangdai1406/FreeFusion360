use crate::commands::{self, KeyAction};
use crate::components::icons::CadIcon;
use crate::error::AppError;
use crate::settings::{UserSettings, settings_file_path};
use crate::state::{StudioState, WorkspaceMode, WorkspaceProfile};

fn keys_state() -> StudioState {
    StudioState {
        automation_enabled: true,
        ..StudioState::default()
    }
}

fn temp_settings_path(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("calibr-keys-{}-{tag}.json", std::process::id()))
}

fn missing(what: &str) -> AppError {
    AppError::Cli(what.to_owned())
}

fn assert_no_shared_keys(state: &StudioState) -> Result<(), AppError> {
    let bindings = state.key_bindings();
    for profile in WorkspaceProfile::ALL {
        let mut seen: std::collections::BTreeMap<String, &str> = std::collections::BTreeMap::new();
        for cmd in commands::all()
            .iter()
            .filter(|cmd| commands::valid_in(cmd, profile))
        {
            for key in bindings.get(cmd.id).into_iter().flatten() {
                if let Some(other) = seen.insert(key.clone(), cmd.id) {
                    return Err(AppError::Cli(format!(
                        "{key} is bound to {other} and {} in {profile:?}",
                        cmd.id
                    )));
                }
            }
        }
    }
    Ok(())
}

#[test]
fn s_opens_search_and_query_stays_empty() -> Result<(), AppError> {
    let mut state = keys_state();
    let search = state
        .command_for_key("S", false, false)
        .ok_or_else(|| missing("S is unbound"))?;
    assert_eq!(search.id, "search");
    state.run_key_command(search)?;
    let Some((query, items)) = state.command_palette.as_ref() else {
        return Err(missing("palette did not open"));
    };
    assert!(query.is_empty());
    assert!(!items.is_empty());
    assert!(state.command_for_key("S", true, false).is_none());
    assert!(state.command_for_key("S", false, true).is_none());
    let toggle = state
        .command_for_key("Ctrl+K", false, true)
        .ok_or_else(|| missing("Ctrl+K is unbound while the palette is open"))?;
    assert_eq!(toggle.id, "search");
    state.run_key_command(toggle)?;
    assert!(state.command_palette.is_none());
    Ok(())
}

#[test]
fn assign_f_to_fit_view_moves_key_from_fillet() -> Result<(), AppError> {
    let mut state = keys_state();
    state.toggle_command_palette();
    assert_eq!(state.key_hint("fillet_edges"), "F");
    state.begin_key_capture("fit_view");
    state.capture_key("F");
    let conflict = state
        .key_conflict
        .clone()
        .ok_or_else(|| missing("no conflict question"))?;
    assert_eq!(conflict.other, "fillet_edges");
    let other_label = commands::find_by_id(&conflict.other).map_or("", |cmd| cmd.label);
    assert_eq!(other_label, "Fillet Edges");
    assert_eq!(state.key_hint("fillet_edges"), "F");
    state.move_key_conflict();
    assert_eq!(state.key_hint("fit_view"), "F");
    assert_eq!(state.key_hint("fillet_edges"), "");
    assert!(
        state
            .palette_items()
            .iter()
            .any(|(label, keys, _)| label == "Fillet Edges" && keys.is_empty())
    );
    let fit = state
        .command_for_key("F", false, false)
        .ok_or_else(|| missing("F is unbound after the move"))?;
    assert_eq!(fit.id, "fit_view");
    state.run_key_command(fit)?;
    Ok(())
}

#[test]
fn cancel_or_escape_in_capture_keeps_both_keys() -> Result<(), AppError> {
    let mut state = keys_state();
    state.toggle_command_palette();
    state.begin_key_capture("fit_view");
    state.capture_key("F");
    assert!(state.key_conflict.is_some());
    state.cancel_key_capture();
    assert_eq!(state.key_hint("fillet_edges"), "F");
    assert_eq!(state.key_hint("fit_view"), "");
    assert!(state.command_palette.is_some());

    state.begin_key_capture("fit_view");
    state.capture_key("F");
    state.capture_key("Esc");
    assert!(state.key_capture.is_none());
    assert!(state.key_conflict.is_none());
    assert_eq!(state.key_hint("fillet_edges"), "F");
    assert!(state.command_palette.is_some());

    state.begin_key_capture("fillet_edges");
    state.capture_key("Delete");
    assert_eq!(state.key_hint("fillet_edges"), "");
    assert_eq!(
        state
            .copilot
            .settings
            .studio
            .command_keys
            .get("fillet_edges"),
        Some(&Vec::new())
    );
    Ok(())
}

#[test]
fn reserved_keys_are_refused() -> Result<(), AppError> {
    let mut state = keys_state();
    state.toggle_command_palette();
    for name in [
        "Enter",
        "Tab",
        "Backspace",
        "Ctrl+Z",
        "Ctrl+Y",
        "Ctrl+Shift+Z",
    ] {
        state.begin_key_capture("fit_view");
        state.toast = None;
        state.capture_key(name);
        assert!(
            matches!(state.toast, Some((true, _))),
            "{name} must be refused with a message"
        );
        assert_eq!(state.key_hint("fit_view"), "", "{name} must not be stored");
        assert!(
            !state
                .copilot
                .settings
                .studio
                .command_keys
                .contains_key("fit_view")
        );
        assert_eq!(state.key_hint("fillet_edges"), "F");
    }
    Ok(())
}

#[test]
fn capture_runs_nothing() -> Result<(), AppError> {
    let mut state = keys_state();
    state.toggle_command_palette();
    for name in ["F", "Enter", "3", "Ctrl+S", "Ctrl+W"] {
        state.begin_key_capture("fit_view");
        state.capture_key(name);
        assert_eq!(
            state.workspace,
            WorkspaceMode::Part,
            "{name} switched workspace"
        );
        assert!(
            state
                .command_palette
                .as_ref()
                .is_some_and(|(query, _)| query.is_empty()),
            "{name} edited the query"
        );
        assert!(state.key_capture_pending() || state.key_conflict.is_some() || name == "Enter");
    }
    state.toggle_command_palette();
    assert!(!state.key_capture_pending());
    state.capture_key("F");
    assert!(state.key_capture.is_none());
    state.begin_key_capture("fit_view");
    state.toggle_command_palette();
    state.toggle_command_palette();
    assert!(!state.key_capture_pending());
    state.capture_key("F");
    assert_eq!(state.key_hint("fit_view"), "");
    assert_eq!(state.key_hint("fillet_edges"), "F");
    Ok(())
}

#[test]
fn keys_survive_save_load_and_reset_all_restores_defaults() -> Result<(), AppError> {
    let path = temp_settings_path("c6");
    let mut state = keys_state();
    state.toggle_command_palette();
    state.begin_key_capture("fillet_edges");
    state.capture_key("Delete");
    state.begin_key_capture("toggle_osnap");
    state.capture_key("F3");
    state.begin_key_capture("toggle_ortho");
    state.capture_key("F8");
    state.begin_key_capture("fit_view");
    state.capture_key("G");
    let saved = state.copilot.settings.clone();
    saved.save_to_path(&path).map_err(AppError::Cli)?;
    let loaded = UserSettings::load_from_path(&path);
    assert_eq!(loaded.studio.command_keys, saved.studio.command_keys);
    let mut restored = keys_state();
    restored.copilot.settings = loaded;
    assert_eq!(restored.key_hint("fillet_edges"), "");
    assert_eq!(restored.key_hint("fit_view"), "G");
    assert_eq!(restored.key_hint("toggle_osnap"), "F3");
    assert_eq!(restored.key_hint("toggle_ortho"), "F8");
    assert_eq!(restored.key_hint("preferences"), "Ctrl+,");

    state.reset_command_keys();
    assert!(state.copilot.settings.studio.command_keys.is_empty());
    assert_eq!(state.key_hint("fillet_edges"), "F");
    assert_eq!(state.key_hint("fit_view"), "");
    state
        .copilot
        .settings
        .save_to_path(&path)
        .map_err(AppError::Cli)?;
    let reloaded = UserSettings::load_from_path(&path);
    let _ = std::fs::remove_file(&path);
    assert!(reloaded.studio.command_keys.is_empty());
    let mut defaults = keys_state();
    defaults.copilot.settings = reloaded;
    assert_eq!(defaults.key_hint("fillet_edges"), "F");
    assert_eq!(defaults.key_hint("fit_view"), "");
    Ok(())
}

#[test]
fn damaged_key_entries_fall_back_without_losing_settings() -> Result<(), AppError> {
    let mut value = serde_json::to_value(UserSettings::default())
        .map_err(|err| AppError::Cli(err.to_string()))?;
    value["studio"]["recent_files"] = serde_json::json!(["a.calibr"]);
    value["studio"]["ui_zoom_percent"] = serde_json::json!(110);
    value["studio"]["command_keys"] = serde_json::json!({
        "no_such_command": ["Q"],
        "undo": 5,
        "toggle_osnap": ["%%"],
        "fit_view": ["F"],
    });
    let path = temp_settings_path("c7");
    std::fs::write(&path, value.to_string()).map_err(|err| AppError::Cli(err.to_string()))?;
    let loaded = UserSettings::load_from_path(&path);
    let _ = std::fs::remove_file(&path);
    assert_eq!(loaded.studio.recent_files, vec!["a.calibr".to_owned()]);
    assert_eq!(loaded.studio.ui_zoom_percent, 110);
    assert_eq!(
        loaded.profiles.len(),
        UserSettings::default().profiles.len()
    );
    assert!(!loaded.studio.command_keys.contains_key("no_such_command"));
    assert!(!loaded.studio.command_keys.contains_key("undo"));
    assert!(!loaded.studio.command_keys.contains_key("toggle_osnap"));
    let mut state = keys_state();
    state.copilot.settings = loaded;
    assert_eq!(state.key_hint("undo"), "Ctrl+Z");
    assert_eq!(state.key_hint("toggle_osnap"), "F3");
    assert_eq!(state.key_hint("fillet_edges"), "F");
    assert_eq!(state.key_hint("fit_view"), "");
    Ok(())
}

#[test]
fn default_key_table_matches_old_handler() -> Result<(), AppError> {
    use WorkspaceProfile::{Direct, Drafting2d, Maker, Mcad, SimCam, Viz};
    let expected: &[(WorkspaceProfile, &str, &str)] = &[
        (Mcad, "E", "extrude_boss"),
        (Mcad, "F", "fillet_edges"),
        (Mcad, "C", "chamfer_edges"),
        (Mcad, "Z", "toggle_zen"),
        (Mcad, "D", "dimension_box"),
        (Mcad, "N", "quick_dimensions"),
        (Mcad, "H", ""),
        (Mcad, "O", ""),
        (Mcad, "B", ""),
        (Mcad, "F3", "toggle_osnap"),
        (Mcad, "F8", "toggle_ortho"),
        (Mcad, "1", "workspace_part"),
        (Mcad, "9", "workspace_render"),
        (Mcad, "S", "search"),
        (Mcad, "Ctrl+K", "search"),
        (Mcad, "Ctrl+Z", "undo"),
        (Mcad, "Ctrl+Y", "redo"),
        (Mcad, "Ctrl+Shift+Z", "redo"),
        (Mcad, "Ctrl+Shift+E", "export_step_mesh"),
        (Mcad, "Ctrl+S", "save"),
        (Mcad, "Ctrl+Shift+S", "save_as"),
        (Mcad, "Ctrl+O", "open"),
        (Mcad, "Ctrl+N", "new_document"),
        (Mcad, "Ctrl+I", "import"),
        (Mcad, "Ctrl+W", "close_tab"),
        (Mcad, "Ctrl+,", "preferences"),
        (Mcad, "Ctrl+J", "background_jobs"),
        (Mcad, "Ctrl+1", "feature_inspector"),
        (Mcad, "Ctrl+Shift+A", "toggle_assistant"),
        (Mcad, "Ctrl+G", "group_selection"),
        (Direct, "E", "extrude_direct"),
        (Direct, "B", "bevel_fillet"),
        (Direct, "C", "chamfer_direct"),
        (Direct, "O", "offset_face"),
        (Direct, "Q", "boolean"),
        (Direct, "K", "knife_imprint"),
        (Direct, "X", "delete_face_heal"),
        (Direct, "F", ""),
        (Direct, "H", ""),
        (Direct, "D", "dimension_box"),
        (Maker, "H", "toggle_hole"),
        (Maker, "D", "drop_to_workplane"),
        (Maker, "N", "quick_dimensions"),
        (Maker, "E", ""),
        (Maker, "F", ""),
        (Maker, "Ctrl+G", "group_selection"),
        (Drafting2d, "D", "dimension_box"),
        (Drafting2d, "F3", "toggle_osnap"),
        (Drafting2d, "F8", "toggle_ortho"),
        (Drafting2d, "Z", "toggle_zen"),
        (SimCam, "D", "dimension_box"),
        (SimCam, "Z", "toggle_zen"),
        (Viz, "D", "dimension_box"),
        (Viz, "Z", "toggle_zen"),
    ];
    let mut state = keys_state();
    for (profile, chord, id) in expected {
        state.set_profile(*profile);
        let got = state
            .command_for_key(chord, false, false)
            .map_or("", |cmd| cmd.id);
        assert_eq!(got, *id, "{profile:?} {chord}");
    }
    assert_eq!(
        commands::key_name(false, false, true, "E").as_deref(),
        Some("E")
    );
    assert_eq!(
        commands::key_name(true, false, false, "k").as_deref(),
        Some("Ctrl+K")
    );
    Ok(())
}

#[test]
fn typing_blocks_unmodified_keys_only() -> Result<(), AppError> {
    let state = keys_state();
    for chord in ["F", "E", "1", "Z", "S", "F3", "D", "N"] {
        assert!(
            state.command_for_key(chord, true, false).is_none(),
            "{chord} in a text box"
        );
        assert!(
            state.command_for_key(chord, false, true).is_none(),
            "{chord} in a modal"
        );
    }
    assert_eq!(
        state.command_for_key("Ctrl+S", true, false).map(|c| c.id),
        Some("save")
    );
    assert_eq!(
        state.command_for_key("Ctrl+O", true, false).map(|c| c.id),
        Some("open")
    );
    assert_eq!(
        state.command_for_key("Ctrl+N", true, false).map(|c| c.id),
        Some("new_document")
    );
    assert!(state.command_for_key("Ctrl+Z", true, false).is_none());
    Ok(())
}

#[test]
fn every_old_palette_label_and_alias_still_executes() -> Result<(), AppError> {
    let cases: &[(&str, &str)] = &[
        ("extrude", "Extrude Boss"),
        ("extrude boss", "Extrude Boss"),
        ("cut", "Cut Extrude"),
        ("cut extrude", "Cut Extrude"),
        ("fillet", "Fillet Edges"),
        ("bevel / fillet", "Fillet Edges"),
        ("bevel", "Fillet Edges"),
        ("chamfer", "Chamfer Edges"),
        ("offset_face", "Offset Face"),
        ("boolean", "Boolean"),
        ("knife", "Knife Imprint"),
        ("replace_face", "Replace Face"),
        ("delete_face", "Delete Face + Heal"),
        ("delete + heal", "Delete Face + Heal"),
        ("draft", "Move / Draft Face"),
        ("measure", "Measure Distance"),
        ("section", "Section Plane"),
        ("add_box", "Add Box Primitive"),
        ("toggle_hole", "Toggle Solid / Hole"),
        ("group", "Group Selection"),
        ("drop", "Drop to Workplane"),
        ("dim_hud", "Quick Dimensions HUD"),
        ("line", "2D Line"),
        ("circle", "2D Circle"),
        ("offset", "2D Offset"),
        ("trim", "2D Trim"),
        ("osnap", "Toggle OSNAP"),
        ("ortho", "Toggle ORTHO"),
        ("mesh", "Generate FEA Mesh"),
        ("fixture", "Simulation Supports"),
        ("load", "Apply Structural Load"),
        ("fea", "Simulation Run Study"),
        ("von mises", "Simulation Results"),
        ("design study", "Simulation Design Study"),
        ("ergonomics", "Inspect Ergonomics"),
        ("print check", "Manufacturing Additive Preflight"),
        ("sync mates", "Motion Sync Mates"),
        ("g-code", "Manufacturing NC Program"),
        ("zebra", "Zebra Stripes"),
        ("theme", "Toggle Theme"),
        ("zen", "Toggle Zen Mode"),
        ("ui zoom", "Interface Size"),
        ("ui zoom 90", "Interface Size: 90%"),
        ("interface size: 125%", "Interface Size: 125%"),
        ("export", "Export STEP / Mesh"),
    ];
    let mut state = keys_state();
    for (input, expected) in cases {
        match state.execute_palette_command(input) {
            Ok(label) => assert!(label.starts_with(expected), "{input} returned {label}"),
            Err(err) => assert!(
                !err.to_string().contains("unknown palette command"),
                "{input} is no longer accepted: {err}"
            ),
        }
    }
    Ok(())
}

#[test]
fn tests_never_write_real_settings() -> Result<(), AppError> {
    let path = settings_file_path();
    let before = std::fs::metadata(&path)
        .and_then(|meta| meta.modified())
        .ok();
    let mut state = keys_state();
    state.toggle_command_palette();
    state.begin_key_capture("fit_view");
    state.capture_key("G");
    state.begin_key_capture("fit_view");
    state.capture_key("F");
    state.move_key_conflict();
    state.reset_command_keys();
    let after = std::fs::metadata(&path)
        .and_then(|meta| meta.modified())
        .ok();
    assert_eq!(before, after);
    assert!(state.automation_enabled);
    Ok(())
}

#[test]
fn search_lists_every_command_in_every_profile() -> Result<(), AppError> {
    let mut ids: Vec<&str> = commands::all().iter().map(|cmd| cmd.id).collect();
    let count = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), count, "command ids must be unique");
    let mut labels: Vec<&str> = commands::all().iter().map(|cmd| cmd.label).collect();
    labels.sort_unstable();
    labels.dedup();
    assert_eq!(labels.len(), count, "command labels must be unique");
    for profile in WorkspaceProfile::ALL {
        let mut state = keys_state();
        state.set_profile(profile);
        state.toggle_command_palette();
        state.filter_command_palette("fit");
        let found = state
            .command_palette
            .as_ref()
            .is_some_and(|(_, items)| items.iter().any(|(label, _, _)| label == "Fit View"));
        assert!(found, "Fit View is not found in {profile:?}");
    }
    for id in [
        "fit_view",
        "toggle_projection",
        "save",
        "open",
        "new_document",
        "undo",
        "redo",
        "fillet_edges",
    ] {
        assert!(commands::find_by_id(id).is_some(), "{id} is missing");
    }
    assert!(
        commands::all()
            .iter()
            .any(|cmd| matches!(cmd.action, KeyAction::Toolbar(_)))
    );
    let digits: Vec<u8> = commands::all()
        .iter()
        .filter_map(|cmd| match cmd.action {
            KeyAction::Workspace(digit) => Some(digit),
            _ => None,
        })
        .collect();
    assert_eq!(digits, (1..=9).collect::<Vec<u8>>());
    Ok(())
}

#[test]
fn every_hint_equals_the_running_key() -> Result<(), AppError> {
    let mut state = keys_state();
    assert_eq!(state.command_title("fit_view", "Fit View"), "Fit View");
    state.toggle_command_palette();
    state.begin_key_capture("fit_view");
    state.capture_key("F");
    state.move_key_conflict();
    assert_eq!(state.command_title("fit_view", "Fit View"), "Fit View (F)");
    for profile in WorkspaceProfile::ALL {
        state.set_profile(profile);
        for (label, keys, _) in state.palette_items() {
            if keys.is_empty() {
                continue;
            }
            let cmd = commands::find_by_label(&label)
                .ok_or_else(|| missing("a palette chip has no command"))?;
            for key in keys.split(" / ") {
                let runs = state.command_for_key(key, false, false).map(|c| c.id);
                assert_eq!(runs, Some(cmd.id), "{label} shows {key} in {profile:?}");
            }
        }
    }
    state.reset_command_keys();
    assert_eq!(state.command_title("fit_view", "Fit View"), "Fit View");
    assert_eq!(
        state.command_title("fillet_edges", "Fillet Edges"),
        "Fillet Edges (F)"
    );
    Ok(())
}

#[test]
fn no_two_commands_share_a_key_in_a_profile() -> Result<(), AppError> {
    let mut state = keys_state();
    assert_no_shared_keys(&state)?;
    state.toggle_command_palette();
    state.begin_key_capture("fit_view");
    state.capture_key("F");
    assert_no_shared_keys(&state)?;
    state.move_key_conflict();
    assert_no_shared_keys(&state)?;
    state.begin_key_capture("toggle_zen");
    state.capture_key("D");
    state.move_key_conflict();
    assert_no_shared_keys(&state)?;
    state.reset_command_keys();
    assert_no_shared_keys(&state)?;
    Ok(())
}

#[test]
fn shifted_variants_of_old_shortcuts_run_again() -> Result<(), AppError> {
    let state = keys_state();
    for (chord, id) in [
        ("Ctrl+Shift+K", "search"),
        ("Ctrl+Shift+1", "feature_inspector"),
        ("Ctrl+Shift+O", "open"),
        ("Ctrl+Shift+S", "save_as"),
        ("Ctrl+Shift+E", "export_step_mesh"),
        ("Ctrl+Shift+A", "toggle_assistant"),
        ("Ctrl+Shift+Z", "redo"),
    ] {
        let cmd = state
            .command_for_key(chord, false, false)
            .ok_or_else(|| missing(chord))?;
        assert_eq!(cmd.id, id, "{chord}");
    }
    assert_eq!(
        commands::key_name(true, false, true, "!").as_deref(),
        Some("Ctrl+Shift+1")
    );
    assert_eq!(
        commands::key_name(true, false, true, "K").as_deref(),
        Some("Ctrl+Shift+K")
    );
    assert_eq!(
        commands::key_name(false, false, true, "E").as_deref(),
        Some("E")
    );
    Ok(())
}

#[test]
fn every_toolbar_button_has_a_search_entry() {
    for spec in crate::components::tool_strip::all_toolbar_specs() {
        let found = commands::all()
            .iter()
            .any(|cmd| matches!(cmd.action, KeyAction::Toolbar(label) if label == spec.label));
        assert!(found, "toolbar button {} has no command", spec.label);
    }
}

#[test]
fn every_file_menu_choice_has_a_command() -> Result<(), AppError> {
    let mut choices: Vec<&str> = commands::FILE_MENU.iter().map(|row| row.0).collect();
    choices.sort_unstable();
    choices.dedup();
    assert_eq!(choices.len(), commands::FILE_MENU.len());
    for (choice, _, command_id) in commands::FILE_MENU {
        assert!(
            commands::find_by_id(command_id).is_some(),
            "{choice} has no command {command_id}"
        );
    }
    Ok(())
}

#[test]
fn views_zoom_and_window_commands_run_from_search() -> Result<(), AppError> {
    let mut state = keys_state();
    for label in [
        "Front View",
        "Back View",
        "Left View",
        "Right View",
        "Top View",
        "Bottom View",
        "Isometric View",
        "Zoom In",
        "Zoom Out",
        "Start Hub",
        "Export Document",
    ] {
        state.execute_palette_command(label)?;
    }
    for cmd in commands::all()
        .iter()
        .filter(|cmd| matches!(cmd.action, KeyAction::Window(_)))
    {
        state.execute_palette_command(cmd.label)?;
        let KeyAction::Window(action) = cmd.action else {
            return Err(missing(cmd.label));
        };
        assert_eq!(state.take_window_action(), Some(action), "{}", cmd.label);
    }
    Ok(())
}

#[test]
fn toolbar_button_hidden_in_this_workspace_says_so() -> Result<(), AppError> {
    let mut state = keys_state();
    let visible = crate::components::tool_strip::visible_tool_labels_for_state(&state);
    let hidden = crate::components::tool_strip::all_toolbar_specs()
        .into_iter()
        .map(|spec| spec.label)
        .find(|label| !visible.contains(label))
        .ok_or_else(|| missing("every toolbar button is visible"))?;
    let message = match state.execute_palette_command(hidden) {
        Err(err) => err.to_string(),
        Ok(text) => return Err(missing(&format!("hidden button {hidden} ran as {text}"))),
    };
    assert!(message.contains("not available"), "{message}");
    assert!(message.contains(hidden), "{message}");
    Ok(())
}

#[test]
fn hints_follow_saved_bindings() -> Result<(), AppError> {
    let mut state = keys_state();
    assert_eq!(state.icon_shortcut(CadIcon::Fillet), "F");
    state.toggle_command_palette();
    state.begin_key_capture("fillet_edges");
    state.capture_key("G");
    assert_eq!(state.key_hint("fillet_edges"), "G");
    assert_eq!(state.icon_shortcut(CadIcon::Fillet), "G");
    state.begin_key_capture("search");
    state.capture_key("Ctrl+Alt+J");
    assert_eq!(commands::chip_text(&state.key_hint("search")), "Ctrl Alt J");
    state.begin_key_capture("new_document");
    state.capture_key("Ctrl+Alt+N");
    assert_eq!(state.key_hint("new_document"), "Ctrl+Alt+N");
    let (_, hint_choice, command_id) = commands::FILE_MENU
        .iter()
        .find(|row| row.0 == "new")
        .ok_or_else(|| missing("new menu row"))?;
    assert_eq!(*hint_choice, "New Document");
    assert_eq!(state.key_hint(command_id), "Ctrl+Alt+N");
    Ok(())
}

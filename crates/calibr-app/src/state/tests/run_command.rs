//! One run path for keys, search rows, menus and automation, and the refusals it gives.

use crate::commands::{self, KeyAction};
use crate::components::icons::CadIcon;
use crate::error::AppError;
use crate::state::keys::is_main_name;
use crate::state::{SearchRun, StudioState, WorkspaceMode, WorkspaceProfile};

fn fresh(profile: WorkspaceProfile, workspace: WorkspaceMode) -> StudioState {
    let mut app = StudioState::default();
    app.set_profile(profile);
    app.set_workspace(workspace);
    app.toast = None;
    app
}

fn doc_fingerprint(app: &StudioState) -> (u64, u64, usize, usize) {
    (
        app.geometry_revision,
        app.sketch_revision,
        app.features.len(),
        app.mesh_bodies.len(),
    )
}

fn outcome(result: Result<SearchRun, AppError>) -> String {
    match result {
        Ok(SearchRun::Done(message)) => format!("ok: {message}"),
        Ok(SearchRun::Window(action)) => format!("window: {action:?}"),
        Err(err) => format!("err: {err}"),
    }
}

fn is_run_path_command(cmd: &commands::Command) -> bool {
    matches!(
        cmd.action,
        KeyAction::Palette
            | KeyAction::Toolbar(_)
            | KeyAction::Standard(_)
            | KeyAction::Workspace(_)
            | KeyAction::DeleteFeature
            | KeyAction::DeleteAllFeatures
    )
}

#[test]
fn search_key_and_automation_give_same_result() -> Result<(), AppError> {
    for profile in WorkspaceProfile::ALL {
        for cmd in commands::all() {
            if !commands::valid_in(cmd, profile) || !is_run_path_command(cmd) {
                continue;
            }
            if matches!(cmd.action, KeyAction::Toolbar(_)) && is_main_name(cmd.label) {
                continue;
            }
            for workspace in WorkspaceMode::ALL {
                for sketch in [false, true] {
                    let context = |app: &mut StudioState| {
                        if sketch {
                            app.enter_sketch_session();
                        }
                    };
                    let mut by_id = fresh(profile, workspace);
                    let mut by_search = fresh(profile, workspace);
                    context(&mut by_id);
                    context(&mut by_search);
                    let id_result = outcome(by_id.run_command(cmd.id));
                    let search_result = outcome(by_search.run_search_entry(cmd.label));
                    if id_result != search_result {
                        return Err(AppError::Cli(format!(
                            "{} in {profile:?}/{workspace:?} sketch={sketch}: id {id_result}, search {search_result}",
                            cmd.id
                        )));
                    }
                    if by_id.active_tool != by_search.active_tool
                        || doc_fingerprint(&by_id) != doc_fingerprint(&by_search)
                    {
                        return Err(AppError::Cli(format!(
                            "{} in {profile:?}/{workspace:?} sketch={sketch} left different state",
                            cmd.id
                        )));
                    }
                    if matches!(cmd.action, KeyAction::Toolbar(_)) {
                        continue;
                    }
                    let mut by_key = fresh(profile, workspace);
                    context(&mut by_key);
                    let key_result = outcome(by_key.run_key_command(cmd));
                    if key_result != search_result {
                        return Err(AppError::Cli(format!(
                            "{} in {profile:?}/{workspace:?} sketch={sketch}: key {key_result}, search {search_result}",
                            cmd.id
                        )));
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn toolbar_rows_run_their_own_id() -> Result<(), AppError> {
    for profile in WorkspaceProfile::ALL {
        for cmd in commands::all() {
            let KeyAction::Toolbar(_) = cmd.action else {
                continue;
            };
            let Some(row) = commands::find_by_label_in(cmd.label, profile) else {
                continue;
            };
            if row.id != cmd.id || is_main_name(cmd.label) {
                continue;
            }
            let mut by_row = fresh(profile, WorkspaceMode::Part);
            let mut by_id = fresh(profile, WorkspaceMode::Part);
            let row_result = outcome(by_row.run_search_entry(cmd.label));
            let id_result = outcome(by_id.run_command(cmd.id));
            if row_result != id_result {
                return Err(AppError::Cli(format!(
                    "{} in {profile:?}: row {row_result}, id {id_result}",
                    cmd.id
                )));
            }
        }
    }
    Ok(())
}

#[test]
fn commands_from_main_skip_visibility() -> Result<(), AppError> {
    for profile in WorkspaceProfile::ALL {
        let listed = crate::state::palette_items_for_profile(profile);
        for (label, _, _, _) in listed {
            if !crate::state::keys::is_main_name(&label) {
                continue;
            }
            for workspace in WorkspaceMode::ALL {
                let mut app = fresh(profile, workspace);
                if let Err(err) = app.run_search_entry(&label) {
                    let text = err.to_string();
                    if text.contains("is not shown in the") || text.contains(" needs ") {
                        return Err(AppError::Cli(format!(
                            "{label} in {profile:?}/{workspace:?} refused for visibility: {text}"
                        )));
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn hidden_toolbar_only_command_is_refused() -> Result<(), AppError> {
    let cmd = commands::all()
        .iter()
        .find(|cmd| {
            matches!(cmd.action, KeyAction::Toolbar(_))
                && commands::valid_in(cmd, WorkspaceProfile::Mcad)
                && !crate::components::tool_strip::toolbar_label_visible(
                    WorkspaceProfile::Mcad,
                    WorkspaceMode::Sim,
                    false,
                    cmd.label,
                )
                && !is_main_name(cmd.label)
        })
        .ok_or_else(|| AppError::Cli("no hidden toolbar-only command".to_owned()))?;
    let mut app = fresh(WorkspaceProfile::Mcad, WorkspaceMode::Sim);
    let before = doc_fingerprint(&app);
    let result = app.run_command(cmd.id);
    if result.is_ok() {
        return Err(AppError::Cli(format!("{} ran where hidden", cmd.id)));
    }
    if doc_fingerprint(&app) != before {
        return Err(AppError::Cli(format!("{} changed the document", cmd.id)));
    }
    Ok(())
}

#[test]
fn window_commands_return_to_window() -> Result<(), AppError> {
    let mut count = 0;
    for cmd in commands::all() {
        let KeyAction::Window(action) = cmd.action else {
            continue;
        };
        count += 1;
        let mut app = fresh(WorkspaceProfile::Mcad, WorkspaceMode::Part);
        let palette_before = app.command_palette.is_some();
        match app.run_command(cmd.id) {
            Ok(SearchRun::Window(got)) if got == action => {}
            other => {
                return Err(AppError::Cli(format!(
                    "{} returned {other:?}, expected Window({action:?})",
                    cmd.id
                )));
            }
        }
        if app.command_palette.is_some() != palette_before {
            return Err(AppError::Cli(format!("{} changed the palette", cmd.id)));
        }
        let before = doc_fingerprint(&app);
        if app
            .dispatch_human_action(&calibr_axp::StudioAction::PaletteExecute {
                label: cmd.label.to_owned(),
            })
            .is_ok()
        {
            return Err(AppError::Cli(format!("PaletteExecute ran {}", cmd.id)));
        }
        if doc_fingerprint(&app) != before {
            return Err(AppError::Cli(format!("PaletteExecute changed {}", cmd.id)));
        }
    }
    if count == 0 {
        return Err(AppError::Cli("no window commands found".to_owned()));
    }
    Ok(())
}

#[test]
fn no_run_path_bypasses_run_command() -> Result<(), AppError> {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![src];
    let mut offenders = Vec::new();
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|e| AppError::Cli(e.to_string()))?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let name = path.to_string_lossy().replace('\\', "/");
            if path.extension().is_none_or(|ext| ext != "rs")
                || name.contains("/tests/")
                || name.ends_with("tests.rs")
                || name.ends_with("_test.rs")
                || name.ends_with("_tests.rs")
                || name.contains("/cam/")
                || name.ends_with("state/keys.rs")
                || name.ends_with("state/palette.rs")
            {
                continue;
            }
            let text = std::fs::read_to_string(&path).map_err(|e| AppError::Cli(e.to_string()))?;
            for needle in ["execute_toolbar_action(", "execute_palette_command("] {
                if text.lines().any(|line| {
                    line.contains(needle)
                        && !line.trim_start().starts_with("//")
                        && !line.contains(&format!("fn {needle}"))
                }) {
                    offenders.push(format!("{name}: {needle}"));
                }
            }
        }
    }
    if offenders.is_empty() {
        Ok(())
    } else {
        Err(AppError::Cli(format!(
            "run paths outside run_command: {offenders:?}"
        )))
    }
}

#[test]
fn refused_row_names_where_it_runs() -> Result<(), AppError> {
    let mut checked = 0;
    for cmd in commands::all() {
        if !matches!(cmd.action, KeyAction::Toolbar(_))
            || !commands::valid_in(cmd, WorkspaceProfile::Mcad)
        {
            continue;
        }
        let mut app = fresh(WorkspaceProfile::Mcad, WorkspaceMode::Sim);
        let Err(err) = app.run_command(cmd.id) else {
            continue;
        };
        checked += 1;
        let message = err.to_string();
        let names_a_place = WorkspaceMode::ALL
            .iter()
            .any(|ws| message.contains(ws.label()))
            || WorkspaceProfile::ALL
                .iter()
                .any(|profile| message.contains(profile.label()));
        if !names_a_place {
            return Err(AppError::Cli(format!(
                "refusal for {} does not name a workspace: {message}",
                cmd.id
            )));
        }
    }
    if checked == 0 {
        return Err(AppError::Cli("no refused rows to check".to_owned()));
    }
    Ok(())
}

#[test]
fn feature_action_without_selection_is_refused() -> Result<(), AppError> {
    let mut app = fresh(WorkspaceProfile::Mcad, WorkspaceMode::Part);
    let before = doc_fingerprint(&app);
    match app.run_command("delete_feature") {
        Ok(_) => Err(AppError::Cli(
            "delete with no selection reported success".to_owned(),
        )),
        Err(err) if err.to_string().is_empty() => {
            Err(AppError::Cli("refusal has an empty message".to_owned()))
        }
        Err(_) => {
            if doc_fingerprint(&app) == before {
                Ok(())
            } else {
                Err(AppError::Cli(
                    "delete with no selection changed the document".to_owned(),
                ))
            }
        }
    }
}

#[test]
fn keys_blocked_with_modal_or_drag() -> Result<(), AppError> {
    let app = fresh(WorkspaceProfile::Mcad, WorkspaceMode::Part);
    if app.command_for_key("F", false, true).is_some() {
        return Err(AppError::Cli("F ran with a modal open".to_owned()));
    }
    if app.command_for_key("Ctrl+F", false, true).is_some() {
        return Err(AppError::Cli("Ctrl+F ran with a modal open".to_owned()));
    }
    Ok(())
}

/// Test states for the listed-row check: 0 plain, 1 a 3D body, 2 a body selected, 3 a mesh body,
/// 4 a sketch session, 5 a sketch with an active tool, 6 a 3D body with a fixed support and load,
/// 7 a document with one selected feature.
fn precondition_state(
    profile: WorkspaceProfile,
    workspace: WorkspaceMode,
    context: u8,
) -> Result<StudioState, AppError> {
    if context == 7 {
        return selected_feature_state(profile, workspace);
    }
    let mut app = if context == 0 || context == 3 || context == 4 {
        fresh(profile, workspace)
    } else {
        super::support::sample_box_state()?
    };
    app.set_profile(profile);
    app.set_workspace(workspace);
    app.toast = None;
    match context {
        2 => {
            if let Some(body) = app.scene.bodies.keys().next().copied() {
                app.select_body(body.0, false)?;
            }
        }
        3 => {
            let tri = cadr::mesh::HalfEdgeMesh::from_indexed_triangles(
                &[[0.0, 0.0, 0.0], [9.0, 0.0, 0.0], [0.0, 9.0, 0.0]],
                &[[0, 1, 2]],
            )
            .map_err(|err| AppError::Cli(format!("mesh fixture: {err:?}")))?;
            app.mesh_bodies.insert(calibr::model::BodyId(9), tri);
        }
        4 => app.enter_sketch_session(),
        5 => {
            app.enter_sketch_session();
            app.enter_sketch_tool(CadIcon::Line);
        }
        6 => {
            app.sim_set_fixed_support(Some("X-min"), None)?;
            app.sim_set_load(Some([0.0, 0.0, -1000.0]), Some("X-max"), None)?;
        }
        _ => {}
    }
    Ok(app)
}

/// A document with one box feature, its row selected.
fn selected_feature_state(
    profile: WorkspaceProfile,
    workspace: WorkspaceMode,
) -> Result<StudioState, AppError> {
    let src = concat!(
        "calibr 1\n",
        "units mm\n",
        "lifecycle in_work\n",
        "param w = 5 mm\n",
        "body 1 \"Main\"\n",
        "feature 1 box \"Block\" body=1 {\n",
        "    dx = 40 mm\n",
        "    dy = 20 mm\n",
        "    dz = 5 mm\n",
        "}\n",
    );
    let doc = calibr::model::CstDocument::parse(src)?;
    let mut app = StudioState::blank();
    app.history = crate::document::CommandHistory::new(doc, crate::document::DEFAULT_UNDO_CAPACITY);
    app.sync_params_from_history();
    let _ = app.evaluate_and_sync_scene()?;
    for row in &mut app.features {
        row.is_selected = row.id == 1;
    }
    app.set_profile(profile);
    app.set_workspace(workspace);
    app.toast = None;
    Ok(app)
}

#[test]
fn every_listed_row_runs_somewhere() -> Result<(), AppError> {
    let mut stuck = Vec::new();
    for cmd in commands::all() {
        if !is_run_path_command(cmd) {
            continue;
        }
        let mut ran = false;
        'search: for profile in WorkspaceProfile::ALL {
            if !commands::valid_in(cmd, profile) {
                continue;
            }
            for workspace in WorkspaceMode::ALL {
                for context in [0, 1, 2, 3, 4, 5, 6, 7] {
                    let mut app = precondition_state(profile, workspace, context)?;
                    if app.run_search_entry(cmd.label).is_ok() {
                        ran = true;
                        break 'search;
                    }
                }
            }
        }
        if !ran {
            stuck.push(cmd.label);
        }
    }
    if stuck.is_empty() {
        Ok(())
    } else {
        Err(AppError::Cli(format!("rows that run nowhere: {stuck:?}")))
    }
}

#[test]
fn saved_keys_from_7cb40a6_load() -> Result<(), AppError> {
    let saved = serde_json::json!({
        "fit_view": ["F11"],
        "fillet_edges": [],
        "removed_command": ["F5"],
        "toggle_osnap": ["F3"]
    });
    let bindings = commands::resolve_bindings(&commands::parse_saved_bindings(&saved));
    let expect = |id: &str, keys: &[&str]| -> Result<(), AppError> {
        let got = bindings.get(id).cloned().unwrap_or_default();
        if got == keys {
            Ok(())
        } else {
            Err(AppError::Cli(format!(
                "{id} loads {got:?}, expected {keys:?}"
            )))
        }
    };
    expect("fit_view", &["F11"])?;
    expect("fillet_edges", &[])?;
    expect("toggle_osnap", &["F3"])?;
    if bindings.contains_key("removed_command") {
        return Err(AppError::Cli("unknown id was kept".to_owned()));
    }
    Ok(())
}

#[test]
fn missing_sketch_precondition_is_named() -> Result<(), AppError> {
    let mut app = fresh(WorkspaceProfile::Mcad, WorkspaceMode::Sketch);
    match app.run_search_entry("Spline") {
        Err(err) if err.to_string().contains("needs an open sketch") => Ok(()),
        other => Err(AppError::Cli(format!(
            "Spline without a sketch returned {other:?}, expected the open-sketch precondition"
        ))),
    }
}

/// Every command the search offered in each profile at cce27cd (all valid rows), except the ones in
/// `UNLISTED_ROW_IDS`. Each must have one row carrying its id, and no two rows may share a label.
#[test]
fn search_offers_every_command_it_offered_before() -> Result<(), AppError> {
    let mut missing = Vec::new();
    for profile in WorkspaceProfile::ALL {
        let rows = crate::state::palette_items_for_profile(profile);
        for cmd in commands::all()
            .iter()
            .filter(|cmd| commands::valid_in(cmd, profile))
        {
            if crate::state::palette::UNLISTED_ROW_IDS.contains(&cmd.id) {
                continue;
            }
            let listed = rows.iter().any(|row| row.3 == Some(cmd.id));
            if !listed {
                missing.push(format!("{profile:?}: {} ({})", cmd.label, cmd.id));
            }
        }
        let mut labels: Vec<&str> = rows.iter().map(|row| row.0.as_str()).collect();
        labels.sort_unstable();
        labels.dedup();
        if labels.len() != rows.len() {
            missing.push(format!("{profile:?}: duplicate search row labels"));
        }
    }
    assert!(
        missing.is_empty(),
        "commands with no search row: {missing:?}"
    );
    Ok(())
}

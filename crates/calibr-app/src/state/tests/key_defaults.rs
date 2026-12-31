//! Default key owners after the F and Ctrl+F swap, Shift+digit workspaces and text-box chords.

use crate::commands;
use crate::error::AppError;
use crate::state::{StudioState, WorkspaceProfile};

fn command_id(app: &StudioState, chord: &str, text_focused: bool) -> Option<&'static str> {
    app.command_for_key(chord, text_focused, false)
        .map(|cmd| cmd.id)
}

#[test]
fn f_runs_fit_view_in_every_profile() -> Result<(), AppError> {
    for profile in [
        WorkspaceProfile::Mcad,
        WorkspaceProfile::Direct,
        WorkspaceProfile::Maker,
        WorkspaceProfile::Drafting2d,
        WorkspaceProfile::SimCam,
        WorkspaceProfile::Viz,
    ] {
        let mut app = StudioState::default();
        app.set_profile(profile);
        let id = command_id(&app, "F", false);
        if id != Some("fit_view") {
            return Err(AppError::Cli(format!(
                "F in {profile:?} runs {id:?}, expected fit_view"
            )));
        }
    }
    Ok(())
}

#[test]
fn ctrl_f_runs_the_old_f_fillet() -> Result<(), AppError> {
    let mut mcad = StudioState::default();
    mcad.set_profile(WorkspaceProfile::Mcad);
    if command_id(&mcad, "Ctrl+F", false) != Some("fillet_edges") {
        return Err(AppError::Cli(
            "Ctrl+F in Mcad is not fillet_edges".to_owned(),
        ));
    }
    let mut sketch = StudioState::default();
    sketch.set_profile(WorkspaceProfile::Drafting2d);
    if command_id(&sketch, "Ctrl+F", false) != Some("fillet_2d") {
        return Err(AppError::Cli(
            "Ctrl+F in Drafting2d is not fillet_2d".to_owned(),
        ));
    }
    Ok(())
}

#[test]
fn ctrl_f_does_not_run_while_typing() -> Result<(), AppError> {
    let mut app = StudioState::default();
    app.set_profile(WorkspaceProfile::Mcad);
    if command_id(&app, "Ctrl+F", true).is_some() {
        return Err(AppError::Cli(
            "Ctrl+F ran while a text box had focus".to_owned(),
        ));
    }
    Ok(())
}

#[test]
fn ctrl_shift_a_runs_while_typing() -> Result<(), AppError> {
    let app = StudioState::default();
    if command_id(&app, "Ctrl+Shift+A", true) != Some("toggle_assistant") {
        return Err(AppError::Cli(
            "Ctrl+Shift+A did not toggle the assistant while typing".to_owned(),
        ));
    }
    for chord in ["Ctrl+C", "Ctrl+V", "Ctrl+A", "Ctrl+X"] {
        if command_id(&app, chord, true).is_some() {
            return Err(AppError::Cli(format!("{chord} ran while typing")));
        }
    }
    Ok(())
}

#[test]
fn shift_digit_switches_workspace() -> Result<(), AppError> {
    let app = StudioState::default();
    for (chord, id) in [
        ("Shift+1", "workspace_part"),
        ("Shift+2", "workspace_surface"),
    ] {
        if command_id(&app, chord, false) != Some(id) {
            return Err(AppError::Cli(format!("{chord} is not {id}")));
        }
    }
    Ok(())
}

fn assign_key(app: &mut StudioState, id: &str, key: &str) {
    app.toggle_command_palette();
    app.begin_key_capture(id);
    app.capture_key(key);
}

#[test]
fn every_surface_hint_follows_reassign() -> Result<(), AppError> {
    for (id, label, old) in [
        ("group_selection", "Group Selection", "Ctrl+G"),
        ("toggle_osnap", "OSNAP", "F3"),
        ("toggle_ortho", "ORTHO", "F8"),
    ] {
        let mut app = StudioState::default();
        if app.key_hint(id) != old {
            return Err(AppError::Cli(format!(
                "{id} default key is {:?}, expected {old}",
                app.key_hint(id)
            )));
        }
        assign_key(&mut app, id, "F11");
        if app.key_conflict.is_some() {
            return Err(AppError::Cli(format!("F11 conflicts for {id}")));
        }
        let chip = commands::chip_text("F11");
        if app.key_label(id, label) != format!("{chip} {label}") {
            return Err(AppError::Cli(format!(
                "status text for {id} is {:?}",
                app.key_label(id, label)
            )));
        }
        if app.command_title(id, label) != format!("{label} (F11)") {
            return Err(AppError::Cli(format!("title for {id} is stale")));
        }
        let toast = app.toast.clone().map(|(_, text)| text).unwrap_or_default();
        if !toast.contains(&format!("Replaced: {old}")) {
            return Err(AppError::Cli(format!("toast for {id} is {toast:?}")));
        }
        app.begin_key_capture(id);
        app.capture_key("Delete");
        if app.key_label(id, label) != label || app.command_title(id, label) != label {
            return Err(AppError::Cli(format!(
                "{id} still shows a key after clearing it"
            )));
        }
    }
    Ok(())
}

#[test]
fn assign_names_replaced_keys() -> Result<(), AppError> {
    let mut one = StudioState::default();
    assign_key(&mut one, "fit_view", "F11");
    let toast = one.toast.clone().map(|(_, text)| text).unwrap_or_default();
    if toast != "F11 now runs Fit View. Replaced: F" {
        return Err(AppError::Cli(format!("one replaced key: {toast:?}")));
    }
    let unbound = commands::all()
        .iter()
        .find(|cmd| {
            cmd.keys.is_empty()
                && matches!(cmd.action, commands::KeyAction::Palette)
                && commands::valid_in(cmd, WorkspaceProfile::Mcad)
        })
        .ok_or_else(|| AppError::Cli("no unbound palette command".to_owned()))?;
    let mut none = StudioState::default();
    assign_key(&mut none, unbound.id, "F11");
    let toast = none.toast.clone().map(|(_, text)| text).unwrap_or_default();
    if !toast.ends_with("Replaced: none") {
        return Err(AppError::Cli(format!("no replaced key: {toast:?}")));
    }
    Ok(())
}

#[test]
fn fillet_2d_is_assignable_and_clearable() -> Result<(), AppError> {
    let mut app = StudioState::default();
    app.set_profile(WorkspaceProfile::Drafting2d);
    let row_keys = |app: &StudioState| {
        app.palette_items()
            .into_iter()
            .find(|row| row.3 == Some("fillet_2d"))
            .map(|row| row.1)
    };
    if row_keys(&app).is_none() {
        return Err(AppError::Cli(
            "no search row for fillet_2d in Drafting2d".to_owned(),
        ));
    }
    assign_key(&mut app, "fillet_2d", "F9");
    if app.key_hint("fillet_2d") != "F9" || row_keys(&app).as_deref() != Some("F9") {
        return Err(AppError::Cli(format!(
            "fillet_2d did not take F9: hint {:?}, row {:?}",
            app.key_hint("fillet_2d"),
            row_keys(&app)
        )));
    }
    app.begin_key_capture("fillet_2d");
    app.capture_key("Delete");
    let cleared = app
        .key_bindings()
        .get("fillet_2d")
        .is_none_or(Vec::is_empty);
    if !cleared || row_keys(&app).as_deref() != Some("") {
        return Err(AppError::Cli("fillet_2d key was not cleared".to_owned()));
    }
    Ok(())
}

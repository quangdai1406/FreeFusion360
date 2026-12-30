//! Window keyboard shortcuts: key-to-command mapping and their `StudioState` effects.

use dioxus_native::winit::keyboard::{Key, ModifiersState, NamedKey};

use crate::components::icons::CadIcon;
use crate::components::tool_strip::execute_toolbar_action;
use crate::state::{StudioState, WorkspaceMode, WorkspaceProfile};

/// Focus and modal state that decides which window shortcuts are live.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KeyFocus {
    pub(crate) input_focused: bool,
    pub(crate) blocking_modal: bool,
    pub(crate) palette_open: bool,
}

/// One window shortcut, resolved from a key press before any state changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shortcut {
    Undo,
    Redo,
    FeatureInspector,
    OpenFile,
    Preferences,
    NewTab,
    Save { save_as: bool },
    Import,
    CloseTab,
    ExportModal,
    Osnap,
    Ortho,
    GroupSelection,
    Copilot,
    CommandPalette,
    LowerPanel,
    DirectOffset,
    Toolbar(char),
    HoleRole,
    DropOrDimHud,
    DimHud,
    Zen,
    Workspace(u8),
}

/// What the caller must still do after a shortcut ran on `StudioState`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyEffect {
    None,
    Sync,
    SyncLive,
    Shell(Shortcut),
}

/// Maps a key press to the window shortcut it triggers, if any.
#[must_use]
pub(crate) fn shortcut_for(key: &Key, mods: ModifiersState, focus: KeyFocus) -> Option<Shortcut> {
    let ctrl = mods.control_key() || mods.meta_key();
    let alt = mods.alt_key();
    let shift = mods.shift_key();
    let KeyFocus {
        input_focused,
        blocking_modal,
        palette_open,
    } = focus;
    let free = !input_focused && !blocking_modal;
    match key {
        Key::Named(NamedKey::F3) if free => Some(Shortcut::Osnap),
        Key::Named(NamedKey::F8) if free => Some(Shortcut::Ortho),
        Key::Character(ch) => {
            let lower = ch.to_ascii_lowercase();
            let letter = lower.as_str();
            if free && ctrl && !shift && letter == "z" {
                Some(Shortcut::Undo)
            } else if free && ((ctrl && letter == "y") || (ctrl && shift && letter == "z")) {
                Some(Shortcut::Redo)
            } else if !blocking_modal && ctrl && ch == "1" {
                Some(Shortcut::FeatureInspector)
            } else if !blocking_modal && ctrl && letter == "o" {
                Some(Shortcut::OpenFile)
            } else if !blocking_modal && ctrl && !shift && !alt && ch == "," {
                Some(Shortcut::Preferences)
            } else if !blocking_modal && ctrl && !shift && !alt && letter == "n" {
                Some(Shortcut::NewTab)
            } else if !blocking_modal && ctrl && !shift && !alt && letter == "s" {
                Some(Shortcut::Save { save_as: false })
            } else if !blocking_modal && ctrl && shift && !alt && letter == "s" {
                Some(Shortcut::Save { save_as: true })
            } else if !blocking_modal && ctrl && !shift && !alt && letter == "i" {
                Some(Shortcut::Import)
            } else if !blocking_modal && ctrl && !shift && !alt && letter == "w" {
                Some(Shortcut::CloseTab)
            } else if !blocking_modal && ctrl && shift && letter == "e" {
                Some(Shortcut::ExportModal)
            } else if !blocking_modal && ctrl && !shift && letter == "g" {
                Some(Shortcut::GroupSelection)
            } else if !blocking_modal && ctrl && shift && letter == "a" {
                Some(Shortcut::Copilot)
            } else if (!blocking_modal || palette_open) && ctrl && letter == "k" {
                Some(Shortcut::CommandPalette)
            } else if !blocking_modal && ctrl && !shift && letter == "j" {
                Some(Shortcut::LowerPanel)
            } else if !ctrl && !alt && free && letter == "o" {
                Some(Shortcut::DirectOffset)
            } else if !ctrl
                && !alt
                && free
                && matches!(letter, "e" | "b" | "f" | "c" | "q" | "x" | "k")
            {
                letter.chars().next().map(Shortcut::Toolbar)
            } else if !ctrl && free && letter == "h" {
                Some(Shortcut::HoleRole)
            } else if !ctrl && free && letter == "d" {
                Some(Shortcut::DropOrDimHud)
            } else if !ctrl && free && letter == "n" {
                Some(Shortcut::DimHud)
            } else if !ctrl && free && letter == "z" {
                Some(Shortcut::Zen)
            } else if !ctrl && free && ch.len() == 1 {
                ch.bytes()
                    .next()
                    .filter(|byte| (b'1'..=b'9').contains(byte))
                    .map(|byte| Shortcut::Workspace(byte - b'0'))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Applies `shortcut` to `app` and reports the caller-side work it still needs.
pub(crate) fn run_shortcut(app: &mut StudioState, shortcut: Shortcut) -> KeyEffect {
    match shortcut {
        Shortcut::Undo => {
            if let Err(err) = app.undo() {
                app.toast = Some((true, format!("Undo failed: {err}")));
            }
            KeyEffect::SyncLive
        }
        Shortcut::Redo => {
            if let Err(err) = app.redo() {
                app.toast = Some((true, format!("Redo failed: {err}")));
            }
            KeyEffect::SyncLive
        }
        Shortcut::FeatureInspector => {
            app.toggle_feature_inspector();
            KeyEffect::Sync
        }
        Shortcut::ExportModal => {
            app.open_export_modal();
            KeyEffect::None
        }
        Shortcut::Osnap => {
            app.toggle_osnap();
            KeyEffect::None
        }
        Shortcut::Ortho => {
            app.toggle_ortho();
            KeyEffect::None
        }
        Shortcut::GroupSelection => {
            if let Err(err) = app.group_maker_selection() {
                app.toast = Some((true, format!("Group failed: {err}")));
            }
            KeyEffect::Sync
        }
        Shortcut::Copilot => {
            app.toggle_copilot();
            app.assistant_save_popup_geometry();
            KeyEffect::None
        }
        Shortcut::CommandPalette => {
            app.toggle_command_palette();
            KeyEffect::None
        }
        Shortcut::DirectOffset => {
            if app.active_profile == WorkspaceProfile::Direct {
                app.active_tool = Some(CadIcon::OffsetFace);
                app.start_direct_edit();
                KeyEffect::Sync
            } else {
                KeyEffect::None
            }
        }
        Shortcut::Toolbar(ch) => match match_toolbar_shortcut(ch, app.active_profile) {
            Some((label, icon)) => {
                if let Err(err) = execute_toolbar_action(app, label, icon) {
                    app.toast = Some((true, format!("{err}")));
                }
                KeyEffect::Sync
            }
            None => KeyEffect::None,
        },
        Shortcut::HoleRole => {
            if app.active_profile == WorkspaceProfile::Maker {
                if let Err(err) = app.toggle_active_body_hole_role() {
                    app.toast = Some((true, format!("Role toggle failed: {err}")));
                }
                KeyEffect::Sync
            } else {
                KeyEffect::None
            }
        }
        Shortcut::DropOrDimHud => {
            if app.active_profile == WorkspaceProfile::Maker {
                if let Err(err) = app.drop_to_workplane() {
                    app.toast = Some((true, format!("Drop failed: {err}")));
                }
                KeyEffect::Sync
            } else {
                app.open_dim_hud();
                KeyEffect::None
            }
        }
        Shortcut::DimHud => {
            app.open_dim_hud();
            KeyEffect::None
        }
        Shortcut::Zen => {
            app.toggle_zen_mode();
            KeyEffect::SyncLive
        }
        Shortcut::Workspace(digit) => match WorkspaceMode::from_digit(digit) {
            Some(mode) => {
                app.set_workspace(mode);
                KeyEffect::SyncLive
            }
            None => KeyEffect::None,
        },
        Shortcut::OpenFile
        | Shortcut::Preferences
        | Shortcut::NewTab
        | Shortcut::Save { .. }
        | Shortcut::Import
        | Shortcut::CloseTab
        | Shortcut::LowerPanel => KeyEffect::Shell(shortcut),
    }
}

/// Maps and applies one key press in a single step.
#[cfg(test)]
#[must_use]
pub(crate) fn dispatch_key(
    app: &mut StudioState,
    key: &Key,
    mods: ModifiersState,
    focus: KeyFocus,
) -> KeyEffect {
    shortcut_for(key, mods, focus).map_or(KeyEffect::None, |shortcut| run_shortcut(app, shortcut))
}

fn match_toolbar_shortcut(ch: char, profile: WorkspaceProfile) -> Option<(&'static str, CadIcon)> {
    match (ch.to_ascii_lowercase(), profile) {
        ('e', WorkspaceProfile::Direct | WorkspaceProfile::Mcad) => {
            Some(("Extrude", CadIcon::Extrude))
        }
        ('b', WorkspaceProfile::Direct) => Some(("Bevel", CadIcon::Fillet)),
        ('f', WorkspaceProfile::Mcad) => Some(("Fillet", CadIcon::Fillet)),
        ('c', WorkspaceProfile::Direct | WorkspaceProfile::Mcad) => {
            Some(("Chamfer", CadIcon::Chamfer))
        }
        ('q', WorkspaceProfile::Direct) => Some(("Boolean", CadIcon::CutExtrude)),
        ('x', WorkspaceProfile::Direct) => Some(("Delete + Heal", CadIcon::DeleteFace)),
        ('k', WorkspaceProfile::Direct) => Some(("Knife", CadIcon::Trim)),
        _ => None,
    }
}

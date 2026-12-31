//! Branch key driver for claude/command-keys: window keys resolve through the command table.

use dioxus_native::winit::keyboard::{Key, ModifiersState, NamedKey};

use crate::commands::{self, KeyAction, WindowAction};
use crate::state::StudioState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KeyFocus {
    pub(crate) input_focused: bool,
    pub(crate) blocking_modal: bool,
    pub(crate) palette_open: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shortcut {
    OpenFile,
    Preferences,
    NewTab,
    Save { save_as: bool },
    Import,
    CloseTab,
    LowerPanel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) enum KeyEffect {
    None,
    Sync,
    Shell(Shortcut),
}

#[must_use]
pub(crate) fn dispatch_key(
    app: &mut StudioState,
    key: &Key,
    mods: ModifiersState,
    focus: KeyFocus,
) -> KeyEffect {
    let ctrl = mods.control_key() || mods.meta_key();
    let Some(token) = key_token(key) else {
        return KeyEffect::None;
    };
    let Some(name) = commands::key_name(ctrl, mods.alt_key(), mods.shift_key(), &token) else {
        return KeyEffect::None;
    };
    let Some(cmd) = app.command_for_key(&name, focus.input_focused, focus.blocking_modal) else {
        return KeyEffect::None;
    };
    match cmd.action {
        KeyAction::Window(window) => KeyEffect::Shell(window_shortcut(window)),
        _ => {
            if let Err(err) = app.run_key_command(cmd) {
                app.toast = Some((true, format!("{err}")));
            }
            KeyEffect::Sync
        }
    }
}

fn key_token(key: &Key) -> Option<String> {
    match key {
        Key::Character(ch) => Some(ch.to_string()),
        Key::Named(NamedKey::F3) => Some("F3".to_owned()),
        Key::Named(NamedKey::F8) => Some("F8".to_owned()),
        _ => None,
    }
}

fn window_shortcut(window: WindowAction) -> Shortcut {
    match window {
        WindowAction::Save => Shortcut::Save { save_as: false },
        WindowAction::SaveAs => Shortcut::Save { save_as: true },
        WindowAction::Open => Shortcut::OpenFile,
        WindowAction::New => Shortcut::NewTab,
        WindowAction::Import => Shortcut::Import,
        WindowAction::CloseTab => Shortcut::CloseTab,
        WindowAction::Preferences => Shortcut::Preferences,
        WindowAction::Jobs => Shortcut::LowerPanel,
    }
}

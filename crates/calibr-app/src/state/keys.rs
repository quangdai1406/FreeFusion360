//! Keyboard command dispatch, key capture and saved key assignments.

use std::collections::BTreeMap;

use crate::commands::{self, Command, KeyAction};
use crate::components::icons::CadIcon;
use crate::error::AppError;

use super::{StudioState, WorkspaceMode};

/// A captured key that another command already uses in the same profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyConflict {
    /// Id of the command being assigned.
    pub command: String,
    /// Chord being assigned.
    pub chord: String,
    /// Id of the command that uses the chord now.
    pub other: String,
}

impl StudioState {
    /// Resolved key bindings for every command, from defaults and saved overrides.
    #[must_use]
    pub fn key_bindings(&self) -> BTreeMap<&'static str, Vec<String>> {
        commands::resolve_bindings(&self.copilot.settings.studio.command_keys)
    }

    /// Shortcut text for the first command with this icon, or an empty string when it has none.
    #[must_use]
    pub fn icon_shortcut(&self, icon: CadIcon) -> String {
        let bindings = self.key_bindings();
        commands::all()
            .iter()
            .filter(|cmd| cmd.icon == icon && commands::valid_in(cmd, self.active_profile))
            .find_map(|cmd| bindings.get(cmd.id).and_then(|keys| keys.first().cloned()))
            .unwrap_or_default()
    }

    /// Keys bound to a command joined for display, or an empty string when it has none.
    #[must_use]
    pub fn key_hint(&self, id: &str) -> String {
        self.key_bindings()
            .get(id)
            .map(|keys| keys.join(" / "))
            .unwrap_or_default()
    }

    /// Title for a command with its key in parentheses when the command has one.
    #[must_use]
    pub fn command_title(&self, id: &str, title: &str) -> String {
        let hint = self.key_hint(id);
        if hint.is_empty() {
            title.to_owned()
        } else {
            format!("{title} ({hint})")
        }
    }

    /// Returns the command that a pressed chord runs now, or `None` when the key does nothing.
    #[must_use]
    pub fn command_for_key(
        &self,
        chord: &str,
        text_focused: bool,
        modal: bool,
    ) -> Option<&'static Command> {
        let allowed = match chord {
            "Ctrl+K" => !modal || self.command_palette.is_some(),
            "Ctrl+Z" | "Ctrl+Y" | "Ctrl+Shift+Z" => !text_focused && !modal,
            _ if chord.starts_with("Ctrl+") || chord.starts_with("Alt+") => !modal,
            _ => !text_focused && !modal,
        };
        if !allowed {
            return None;
        }
        commands::command_for_chord(&self.key_bindings(), self.active_profile, chord)
    }

    /// Runs a command the way its key does; window-layer commands are queued for the window.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] when the underlying action fails or the button is hidden here.
    pub fn run_key_command(&mut self, cmd: &'static Command) -> Result<(), AppError> {
        match cmd.action {
            KeyAction::Palette => self.execute_palette_command(cmd.label).map(|_| ()),
            KeyAction::Toolbar(label) => self.run_toolbar_entry(label, cmd.icon),
            KeyAction::Standard(view) => self
                .dispatch_human_action(&calibr_axp::StudioAction::ViewStandard {
                    view: view.to_owned(),
                })
                .map(|_| ()),
            KeyAction::Search => {
                self.toggle_command_palette();
                Ok(())
            }
            KeyAction::Workspace(digit) => {
                if let Some(mode) = WorkspaceMode::from_digit(digit) {
                    self.set_workspace(mode);
                }
                Ok(())
            }
            KeyAction::DirectOffsetFace => {
                self.active_tool = Some(CadIcon::OffsetFace);
                self.start_direct_edit();
                Ok(())
            }
            KeyAction::Group => self.group_maker_selection().map(|_| ()),
            KeyAction::Window(action) => {
                self.pending_window = Some(action);
                Ok(())
            }
        }
    }

    /// Returns `true` while the next key press is taken as a new shortcut.
    #[must_use]
    pub fn key_capture_pending(&self) -> bool {
        self.command_palette.is_some() && self.key_capture.is_some()
    }

    /// Starts capturing the next key press as the new shortcut for a command.
    pub fn begin_key_capture(&mut self, id: &str) {
        if commands::find_by_id(id).is_some() {
            self.key_capture = Some(id.to_owned());
            self.key_conflict = None;
        }
    }

    /// Ends key capture and any open conflict question without changing keys.
    pub fn cancel_key_capture(&mut self) {
        self.key_capture = None;
        self.key_conflict = None;
    }

    /// Handles one key press during capture: assigns it, asks about a conflict, or refuses it.
    pub fn capture_key(&mut self, name: &str) {
        let Some(id) = self.key_capture.clone() else {
            return;
        };
        if self.command_palette.is_none() {
            self.cancel_key_capture();
            return;
        }
        if name == "Esc" {
            self.cancel_key_capture();
            return;
        }
        if self.key_conflict.is_some() {
            return;
        }
        if name == "Delete" {
            self.set_command_keys(&id, Vec::new());
            self.key_capture = None;
            return;
        }
        let Some(cmd) = commands::find_by_id(&id) else {
            self.key_capture = None;
            return;
        };
        let chord = match commands::assignable_chord(name) {
            Ok(chord) => chord,
            Err(message) => {
                self.toast = Some((true, message));
                return;
            }
        };
        let bindings = self.key_bindings();
        if let Some(other) = commands::conflict_for(&bindings, cmd, &chord) {
            self.key_conflict = Some(KeyConflict {
                command: id,
                chord,
                other: other.id.to_owned(),
            });
            return;
        }
        self.set_command_keys(&id, vec![chord.clone()]);
        self.key_capture = None;
        self.toast = Some((false, format!("{} now runs {}", chord, cmd.label)));
    }

    /// Moves the conflicting key from the other command to the command being assigned.
    pub fn move_key_conflict(&mut self) {
        let Some(conflict) = self.key_conflict.take() else {
            return;
        };
        self.key_capture = None;
        let bindings = self.key_bindings();
        let other_keys: Vec<String> = bindings
            .get(conflict.other.as_str())
            .map(|keys| {
                keys.iter()
                    .filter(|key| **key != conflict.chord)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let label = commands::find_by_id(&conflict.command).map_or("", |cmd| cmd.label);
        let mut overrides = self.copilot.settings.studio.command_keys.clone();
        overrides.insert(conflict.other.clone(), other_keys);
        overrides.insert(conflict.command.clone(), vec![conflict.chord.clone()]);
        self.store_overrides(overrides);
        self.toast = Some((false, format!("{} now runs {}", conflict.chord, label)));
    }

    /// Restores every default key and saves the change.
    pub fn reset_command_keys(&mut self) {
        self.key_capture = None;
        self.key_conflict = None;
        self.store_overrides(BTreeMap::new());
        self.toast = Some((false, "Keys reset to defaults".to_owned()));
    }

    fn set_command_keys(&mut self, id: &str, keys: Vec<String>) {
        let mut overrides = self.copilot.settings.studio.command_keys.clone();
        overrides.insert(id.to_owned(), keys);
        self.store_overrides(overrides);
    }

    fn store_overrides(&mut self, overrides: BTreeMap<String, Vec<String>>) {
        self.copilot.settings.studio.command_keys = overrides;
        self.save_settings_if_interactive();
        if let Some((query, _)) = self.command_palette.clone() {
            self.filter_command_palette(&query);
        }
    }
}

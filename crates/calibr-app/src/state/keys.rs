//! Keyboard command dispatch, key capture and saved key assignments.

use std::collections::BTreeMap;

use crate::commands::{self, Command, KeyAction, WindowAction};
use crate::components::icons::CadIcon;
use crate::components::tool_strip::execute_toolbar_action;
use crate::error::AppError;

use super::{StudioState, WorkspaceMode};

/// A captured key that other commands already use in an overlapping profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyConflict {
    /// Id of the command being assigned.
    pub command: String,
    /// Chord being assigned.
    pub chord: String,
    /// Ids of every command that uses the chord now.
    pub others: Vec<String>,
}

/// Result of running a search entry: either done here, or a window command for the window to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchRun {
    /// The command ran; holds its result label.
    Done(String),
    /// The command needs the native window (save, open, dialogs).
    Window(WindowAction),
}

/// Keys a legacy handler accepted with extra modifiers, mapped to the bare key they stand for.
fn legacy_base(chord: &str) -> Option<String> {
    let key = chord.rsplit('+').next()?;
    if key == "F3" || key == "F8" {
        return Some(key.to_owned());
    }
    let alt_only = chord.strip_prefix("Alt+")?;
    let plain_digit = alt_only.len() == 1 && alt_only.bytes().all(|b| (b'1'..=b'9').contains(&b));
    let plain_letter = matches!(alt_only, "H" | "D" | "N" | "Z");
    (plain_digit || plain_letter).then(|| alt_only.to_owned())
}

/// Ctrl or Alt with a text-editing letter, which must not run while a text box has focus.
fn is_text_editing_chord(chord: &str) -> bool {
    let editing_key = chord
        .rsplit('+')
        .next()
        .is_some_and(|key| matches!(key, "C" | "V" | "A" | "X"));
    (chord.starts_with("Ctrl+") || chord.starts_with("Alt+")) && editing_key
}

impl StudioState {
    /// Resolved key bindings for every command, from defaults and saved overrides.
    #[must_use]
    pub fn key_bindings(&self) -> BTreeMap<&'static str, Vec<String>> {
        commands::resolve_bindings(&self.copilot.settings.studio.command_keys)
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

    /// Returns the command that a pressed chord runs now, or `None` when the key does nothing.
    #[must_use]
    pub fn command_for_key(
        &self,
        chord: &str,
        text_focused: bool,
        modal: bool,
    ) -> Option<&'static Command> {
        let bindings = self.key_bindings();
        let direct_allowed = !(text_focused && is_text_editing_chord(chord))
            && self.chord_allowed(chord, text_focused, modal);
        if let Some(cmd) = direct_allowed
            .then(|| commands::command_for_chord(&bindings, self.active_profile, chord))
            .flatten()
        {
            return Some(cmd);
        }
        let base = legacy_base(chord)?;
        if text_focused || modal {
            return None;
        }
        commands::command_for_chord(&bindings, self.active_profile, &base)
    }

    fn chord_allowed(&self, chord: &str, text_focused: bool, modal: bool) -> bool {
        match chord {
            "Ctrl+K" | "Ctrl+Shift+K" => !modal || self.command_palette.is_some(),
            "Ctrl+Z" | "Ctrl+Y" | "Ctrl+Shift+Y" | "Ctrl+Shift+Z" => !text_focused && !modal,
            _ if chord.starts_with("Ctrl+") || chord.starts_with("Alt+") => !modal,
            _ => !text_focused && !modal,
        }
    }

    /// Runs a command the way its key does; window-layer commands are refused here.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] when the underlying action fails or the command needs the window.
    pub fn run_key_command(&mut self, cmd: &'static Command) -> Result<(), AppError> {
        match cmd.action {
            KeyAction::Palette => self.execute_palette_command(cmd.label).map(|_| ()),
            KeyAction::Toolbar(label) => {
                let icon = self.toolbar_icon(label, cmd.icon);
                execute_toolbar_action(self, label, icon)
            }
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
            KeyAction::DeleteFeature => self.delete_selected_feature_command(),
            KeyAction::DeleteAllFeatures => self.request_delete_all_features(),
            KeyAction::Standard(view) => self
                .dispatch_human_action(&calibr_axp::StudioAction::ViewStandard {
                    view: view.to_owned(),
                })
                .map(|_| ()),
            KeyAction::Window(_) => Err(AppError::Cli(format!(
                "'{}' runs from the window",
                cmd.label
            ))),
        }
    }

    /// Runs a search row by label. Window commands are returned for the window to run.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] when the label is unknown or the command fails.
    pub fn run_search_entry(&mut self, label: &str) -> Result<SearchRun, AppError> {
        if let Some(cmd) = commands::find_by_label_in(label, self.active_profile)
            && let KeyAction::Window(action) = cmd.action
        {
            self.command_palette = None;
            return Ok(SearchRun::Window(action));
        }
        self.execute_palette_command(label).map(SearchRun::Done)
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
        let others = commands::conflicts_for(&bindings, cmd, &chord);
        if !others.is_empty() {
            self.key_conflict = Some(KeyConflict {
                command: id,
                chord,
                others,
            });
            return;
        }
        self.set_command_keys(&id, vec![chord.clone()]);
        self.key_capture = None;
        self.toast = Some((false, format!("{} now runs {}", chord, cmd.label)));
    }

    /// Moves the conflicting key from every other command to the command being assigned.
    pub fn move_key_conflict(&mut self) {
        let Some(conflict) = self.key_conflict.take() else {
            return;
        };
        self.key_capture = None;
        let bindings = self.key_bindings();
        let mut overrides = self.copilot.settings.studio.command_keys.clone();
        for other in &conflict.others {
            let kept: Vec<String> = bindings
                .get(other.as_str())
                .map(|keys| {
                    keys.iter()
                        .filter(|key| **key != conflict.chord)
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            overrides.insert(other.clone(), kept);
        }
        overrides.insert(conflict.command.clone(), vec![conflict.chord.clone()]);
        let label = commands::find_by_id(&conflict.command).map_or("", |cmd| cmd.label);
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

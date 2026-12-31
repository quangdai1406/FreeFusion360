//! Keyboard command dispatch, key capture and saved key assignments.

use std::collections::BTreeMap;

use crate::commands::{self, Command, KeyAction, WindowAction};
use crate::components::icons::CadIcon;
use crate::components::tool_strip::execute_toolbar_action;
use crate::error::AppError;

use super::{StudioState, WorkspaceMode, WorkspaceProfile};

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

/// Whether some profile and workspace shows a toolbar button with this label.
fn toolbar_label_anywhere(label: &str) -> bool {
    WorkspaceProfile::ALL.iter().any(|profile| {
        WorkspaceMode::ALL.iter().any(|ws| {
            [false, true].into_iter().any(|mesh| {
                crate::components::tool_strip::toolbar_label_visible(*profile, *ws, mesh, label)
            })
        })
    })
}

/// Toast after a key is assigned: the new chord, its command and each key it replaced.
fn assigned_message(chord: &str, label: &str, replaced: &[String]) -> String {
    let listed = if replaced.is_empty() {
        "none".to_owned()
    } else {
        replaced.join(", ")
    };
    format!("{chord} now runs {label}. Replaced: {listed}")
}

/// Names main's `execute_palette_command` accepts: its old aliases and its palette labels, lower case.
pub(crate) const MAIN_NAMES: &[&str] = &[
    "extrude boss",
    "extrude",
    "cut extrude",
    "cut",
    "fillet edges",
    "fillet",
    "bevel / fillet",
    "bevel",
    "chamfer edges",
    "chamfer",
    "offset face",
    "offset_face",
    "boolean",
    "knife imprint",
    "knife",
    "replace face",
    "replace_face",
    "delete face + heal",
    "delete_face",
    "delete + heal",
    "move / draft face",
    "draft",
    "measure distance",
    "measure",
    "section plane",
    "section",
    "add box primitive",
    "add_box",
    "toggle solid / hole",
    "toggle_hole",
    "group selection",
    "group",
    "drop to workplane",
    "drop",
    "quick dimensions hud",
    "dim_hud",
    "2d line",
    "line",
    "2d circle",
    "circle",
    "2d offset",
    "offset",
    "2d trim",
    "trim",
    "toggle osnap",
    "osnap",
    "toggle ortho",
    "ortho",
    "generate fea mesh",
    "mesh",
    "simulation supports",
    "supports",
    "apply fixture",
    "fixture",
    "apply structural load",
    "load",
    "simulation run study",
    "run study",
    "solve",
    "fea",
    "run fea",
    "simulation results",
    "von mises stress",
    "von mises",
    "results",
    "simulation design study",
    "design study",
    "inspect ergonomics",
    "ergonomics",
    "manufacturing additive preflight",
    "additive preflight",
    "print check",
    "motion sync mates",
    "sync mates",
    "manufacturing nc program",
    "nc program",
    "g-code",
    "gcode",
    "post g-code",
    "zebra stripes",
    "zebra",
    "toggle theme",
    "theme",
    "toggle zen mode",
    "zen",
    "cycle interface size",
    "interface size",
    "ui zoom",
    "interface size: 90%",
    "ui zoom 90",
    "interface size: 100%",
    "ui zoom 100",
    "interface size: 110%",
    "ui zoom 110",
    "interface size: 125%",
    "ui zoom 125",
    "export step / mesh",
    "export",
];

/// Whether main accepted this search name, so the row runs main's outcome.
#[must_use]
pub(crate) fn is_main_name(label: &str) -> bool {
    let lower = label.trim().to_ascii_lowercase();
    MAIN_NAMES.contains(&lower.as_str())
}

/// Whether a command's action can change the model, so a gizmo drag in progress blocks it.
fn changes_model(action: KeyAction) -> bool {
    matches!(
        action,
        KeyAction::Palette
            | KeyAction::Toolbar(_)
            | KeyAction::Group
            | KeyAction::DeleteFeature
            | KeyAction::DeleteAllFeatures
            | KeyAction::DirectOffsetFace
    )
}

/// Keys a legacy handler accepted with extra modifiers, mapped to the bare key they stand for.
fn legacy_base(chord: &str) -> Option<String> {
    let key = chord.rsplit('+').next()?;
    if key == "F3" || key == "F8" {
        return Some(key.to_owned());
    }
    if let Some(digit) = chord.strip_prefix("Shift+") {
        let plain_digit = digit.len() == 1 && digit.bytes().all(|b| (b'1'..=b'9').contains(&b));
        return plain_digit.then(|| digit.to_owned());
    }
    let alt_only = chord.strip_prefix("Alt+")?;
    let plain_digit = alt_only.len() == 1 && alt_only.bytes().all(|b| (b'1'..=b'9').contains(&b));
    let plain_letter = matches!(alt_only, "H" | "D" | "N" | "Z");
    (plain_digit || plain_letter).then(|| alt_only.to_owned())
}

/// Ctrl or Alt with a text-editing letter, which must not run while a text box has focus.
fn is_text_editing_chord(chord: &str) -> bool {
    let alt_editing = chord.starts_with("Alt+")
        && chord
            .rsplit('+')
            .next()
            .is_some_and(|key| matches!(key, "C" | "V" | "A" | "X"));
    matches!(chord, "Ctrl+C" | "Ctrl+V" | "Ctrl+A" | "Ctrl+X" | "Ctrl+F") || alt_editing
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

    /// Label with the command's first key in front, such as `F3 OSNAP`, or the label alone.
    #[must_use]
    pub fn key_label(&self, id: &str, label: &str) -> String {
        let hint = self.key_hint(id);
        if hint.is_empty() {
            label.to_owned()
        } else {
            format!("{} {label}", commands::chip_text(&hint))
        }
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
        let found = if let Some(cmd) = direct_allowed
            .then(|| commands::command_for_chord(&bindings, self.active_profile, chord))
            .flatten()
        {
            Some(cmd)
        } else {
            let base = legacy_base(chord)?;
            if text_focused || modal {
                return None;
            }
            commands::command_for_chord(&bindings, self.active_profile, &base)
        };
        let undo_chord = matches!(chord, "Ctrl+Z" | "Ctrl+Y" | "Ctrl+Shift+Z" | "Ctrl+Shift+Y");
        if self.active_gizmo_drag.is_some()
            && (undo_chord || found.is_some_and(|cmd| changes_model(cmd.action)))
        {
            return None;
        }
        found
    }

    fn chord_allowed(&self, chord: &str, text_focused: bool, modal: bool) -> bool {
        match chord {
            "Ctrl+K" | "Ctrl+Shift+K" => !modal || self.command_palette.is_some(),
            "Ctrl+Z" | "Ctrl+Y" | "Ctrl+Shift+Y" | "Ctrl+Shift+Z" => !text_focused && !modal,
            _ if chord.starts_with("Ctrl+") || chord.starts_with("Alt+") => !modal,
            _ => !text_focused && !modal,
        }
    }

    /// Runs a command by id or search label. Search and automation use this path; a toolbar
    /// row that main never listed in search is refused when its button is hidden here.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] when the command is refused, unknown or fails.
    pub fn run_command(&mut self, input: &str) -> Result<SearchRun, AppError> {
        let by_id =
            commands::find_by_id(input).filter(|cmd| commands::valid_in(cmd, self.active_profile));
        if let Some(cmd) = by_id
            && !crate::state::palette::main_lists(self.active_profile, cmd.label)
        {
            return self.run_listed_command(cmd);
        }
        let found = by_id.or_else(|| commands::find_by_label_in(input, self.active_profile));
        let Some(cmd) = found else {
            return self.execute_palette_command(input).map(SearchRun::Done);
        };
        if let KeyAction::Window(action) = cmd.action {
            return Ok(SearchRun::Window(action));
        }
        if is_main_name(cmd.label) {
            return self.execute_palette_command(cmd.label).map(SearchRun::Done);
        }
        if let KeyAction::Toolbar(label) = cmd.action {
            if !toolbar_label_anywhere(label) {
                return self.execute_palette_command(input).map(SearchRun::Done);
            }
            if !self.toolbar_label_shown(label) {
                return Err(AppError::Cli(self.toolbar_refusal(cmd.label, label)));
            }
        }
        self.run_command_entry(cmd)
    }

    /// Runs a search row that main never listed: its own command, with the button check a row needs.
    fn run_listed_command(&mut self, cmd: &'static Command) -> Result<SearchRun, AppError> {
        if let KeyAction::Toolbar(label) = cmd.action
            && !self.toolbar_label_shown(label)
        {
            return Err(AppError::Cli(self.toolbar_refusal(cmd.label, label)));
        }
        self.run_command_entry(cmd)
    }

    /// Runs a command the way its key does; window-layer commands return to the window.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] when the underlying action fails.
    pub fn run_key_command(&mut self, cmd: &'static Command) -> Result<SearchRun, AppError> {
        self.run_command_entry(cmd)
    }

    /// Runs one resolved command. Every path into a command ends here.
    fn run_command_entry(&mut self, cmd: &'static Command) -> Result<SearchRun, AppError> {
        match cmd.action {
            KeyAction::Window(action) => Ok(SearchRun::Window(action)),
            KeyAction::Palette => self.execute_palette_command(cmd.label).map(SearchRun::Done),
            KeyAction::Toolbar(label) => {
                let icon = self.toolbar_icon(label, cmd.icon);
                execute_toolbar_action(self, label, icon)?;
                Ok(SearchRun::Done(cmd.label.to_owned()))
            }
            KeyAction::Search => {
                self.toggle_command_palette();
                Ok(SearchRun::Done(cmd.label.to_owned()))
            }
            KeyAction::Workspace(digit) => {
                if let Some(mode) = WorkspaceMode::from_digit(digit) {
                    self.set_workspace(mode);
                }
                Ok(SearchRun::Done(cmd.label.to_owned()))
            }
            KeyAction::DirectOffsetFace => {
                self.active_tool = Some(CadIcon::OffsetFace);
                self.start_direct_edit();
                Ok(SearchRun::Done(cmd.label.to_owned()))
            }
            KeyAction::Group => self
                .group_maker_selection()
                .map(|_| SearchRun::Done(cmd.label.to_owned())),
            KeyAction::DeleteFeature => self
                .delete_selected_feature_command()
                .map(|()| SearchRun::Done(cmd.label.to_owned())),
            KeyAction::DeleteAllFeatures => self
                .request_delete_all_features()
                .map(|()| SearchRun::Done(cmd.label.to_owned())),
            KeyAction::Standard(view) => self
                .dispatch_human_action(&calibr_axp::StudioAction::ViewStandard {
                    view: view.to_owned(),
                })
                .map(|_| SearchRun::Done(cmd.label.to_owned())),
        }
    }

    /// Whether a toolbar button with this label is shown in the current profile and workspace.
    #[must_use]
    pub(crate) fn toolbar_label_shown(&self, label: &str) -> bool {
        crate::components::tool_strip::visible_tool_labels_for_state(self).contains(&label)
    }

    /// Refusal for a command whose button is hidden here, naming the workspaces where it runs.
    #[must_use]
    pub(crate) fn toolbar_refusal(&self, shown_as: &str, label: &str) -> String {
        let mesh = !self.mesh_bodies.is_empty();
        if crate::components::tool_strip::toolbar_label_visible(
            self.active_profile,
            self.workspace,
            mesh,
            label,
        ) {
            let needs = match self.workspace {
                WorkspaceMode::Sketch => "an open sketch",
                WorkspaceMode::Sim => "a fixed support or load",
                _ => "a selection or a 3D body",
            };
            return format!("'{shown_as}' needs {needs} first");
        }
        let mut places: Vec<String> = Vec::new();
        for profile in WorkspaceProfile::ALL {
            for ws in WorkspaceMode::ALL {
                let shown = [false, true].into_iter().any(|mesh| {
                    crate::components::tool_strip::toolbar_label_visible(profile, ws, mesh, label)
                });
                if !shown {
                    continue;
                }
                let place = if profile == self.active_profile {
                    ws.label().to_owned()
                } else {
                    format!("{} ({})", ws.label(), profile.label())
                };
                if !places.contains(&place) {
                    places.push(place);
                }
            }
        }
        if places.is_empty() {
            return format!("'{shown_as}' has no button in any workspace");
        }
        format!(
            "'{shown_as}' is not shown in the {} workspace; it runs in the {} workspace",
            self.workspace.label(),
            places.join(", ")
        )
    }

    /// Runs a search row by label or id through the single run path.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] when the label is unknown or the command fails.
    pub fn run_search_entry(&mut self, label: &str) -> Result<SearchRun, AppError> {
        let run = self.run_command(label)?;
        if matches!(run, SearchRun::Done(_)) {
            self.command_palette = None;
        }
        Ok(run)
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
        let replaced = bindings.get(id.as_str()).cloned().unwrap_or_default();
        self.set_command_keys(&id, vec![chord.clone()]);
        self.key_capture = None;
        self.toast = Some((false, assigned_message(&chord, cmd.label, &replaced)));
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
        let replaced = bindings
            .get(conflict.command.as_str())
            .cloned()
            .unwrap_or_default();
        self.store_overrides(overrides);
        self.toast = Some((false, assigned_message(&conflict.chord, label, &replaced)));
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

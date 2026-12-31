//! One command list for search, buttons, menus and keyboard shortcuts.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use crate::commands_toolbar::TOOLBAR_COMMANDS;
use crate::components::icons::CadIcon;
use crate::state::WorkspaceProfile;

/// Window-layer commands that need the native window, dialogs or docks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowAction {
    /// Saves the active document.
    Save,
    /// Saves the active document under a new name.
    SaveAs,
    /// Opens a document file.
    Open,
    /// Opens a new document tab.
    New,
    /// Imports a file into the active document.
    Import,
    /// Closes the active document tab.
    CloseTab,
    /// Shows or hides the preferences dialog.
    Preferences,
    /// Shows or hides the background jobs panel.
    Jobs,
}

/// What a command does when its key is pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    /// Runs the command label through `StudioState::execute_palette_command`.
    Palette,
    /// Runs the toolbar action with this label and the command icon.
    Toolbar(&'static str),
    /// Opens or closes the command search.
    Search,
    /// Switches to the workspace with this digit.
    Workspace(u8),
    /// Runs in the window layer.
    Window(WindowAction),
    /// Sets the offset-face tool and starts a direct edit.
    DirectOffsetFace,
    /// Groups the selected maker bodies.
    Group,
    /// Deletes the selected feature, listing its dependents first.
    DeleteFeature,
    /// Asks to delete every feature.
    DeleteAllFeatures,
    /// Sets the standard camera view with this name.
    Standard(&'static str),
}

/// One command shown in search and bound to zero or more keys.
#[derive(Debug, Clone, Copy)]
pub struct Command {
    /// Stable identifier used in saved settings.
    pub id: &'static str,
    /// Search label; also accepted by `execute_palette_command`.
    pub label: &'static str,
    /// Icon shown next to the label.
    pub icon: CadIcon,
    /// Profiles where the command is listed and its key works; empty means every profile.
    pub profiles: &'static [WorkspaceProfile],
    /// Default keys in canonical form such as `F` or `Ctrl+Shift+E`.
    pub keys: &'static [&'static str],
    /// Extra search words in lower case.
    pub words: &'static [&'static str],
    /// What the key does.
    pub action: KeyAction,
}

/// Keys that can never be assigned because the app or the OS needs them.
pub const RESERVED_KEYS: &[&str] = &[
    "Esc",
    "Enter",
    "Tab",
    "Delete",
    "Backspace",
    "Ctrl+Z",
    "Ctrl+Y",
    "Ctrl+Shift+Z",
];

const SPECIAL_KEYS: &[&str] = &["Esc", "Enter", "Tab", "Delete", "Backspace"];

const MCAD: &[WorkspaceProfile] = &[WorkspaceProfile::Mcad];
const DIRECT: &[WorkspaceProfile] = &[WorkspaceProfile::Direct];
const MAKER: &[WorkspaceProfile] = &[WorkspaceProfile::Maker];
const DRAFTING: &[WorkspaceProfile] = &[WorkspaceProfile::Drafting2d];
const SIM_CAM: &[WorkspaceProfile] = &[WorkspaceProfile::SimCam];
const MCAD_VIZ: &[WorkspaceProfile] = &[WorkspaceProfile::Mcad, WorkspaceProfile::Viz];
const NOT_MAKER: &[WorkspaceProfile] = &[
    WorkspaceProfile::Mcad,
    WorkspaceProfile::Direct,
    WorkspaceProfile::Drafting2d,
    WorkspaceProfile::SimCam,
    WorkspaceProfile::Viz,
];
const VIZ: &[WorkspaceProfile] = &[WorkspaceProfile::Viz];
const ALL: &[WorkspaceProfile] = &[];

/// Every command: the hand-written table followed by the generated toolbar buttons.
#[must_use]
pub fn all() -> &'static [Command] {
    static ALL: LazyLock<Vec<Command>> =
        LazyLock::new(|| COMMANDS.iter().chain(TOOLBAR_COMMANDS).copied().collect());
    ALL.as_slice()
}

/// File menu rows as `(choice id, menu text, command id)`; the menu hint comes from the command's keys.
pub const FILE_MENU: &[(&str, &str, &str)] = &[
    ("home", "Home / Start Hub", "start_hub"),
    ("new", "New Document", "new_document"),
    ("open", "Open...", "open"),
    ("save", "Save", "save"),
    ("save_as", "Save As...", "save_as"),
    ("import", "Import...", "import"),
    ("export", "Export...", "export_document"),
    ("close", "Close", "close_tab"),
    ("preferences", "Preferences...", "preferences"),
];

/// Text of a key chip for the first binding of `hint`, such as `Ctrl Shift K`.
#[must_use]
pub fn chip_text(hint: &str) -> String {
    hint.split(" / ")
        .next()
        .unwrap_or_default()
        .replace('+', " ")
}

/// Every command, in the order search lists them.
pub const COMMANDS: &[Command] = &[
    Command {
        id: "extrude_boss",
        label: "Extrude Boss",
        icon: CadIcon::Extrude,
        profiles: MCAD,
        keys: &["E"],
        words: &["extrude", "boss"],
        action: KeyAction::Toolbar("Extrude"),
    },
    Command {
        id: "cut_extrude",
        label: "Cut Extrude",
        icon: CadIcon::CutExtrude,
        profiles: MCAD,
        keys: &[],
        words: &["cut", "pocket"],
        action: KeyAction::Toolbar("Cut"),
    },
    Command {
        id: "fillet_edges",
        label: "Fillet Edges",
        icon: CadIcon::Fillet,
        profiles: MCAD,
        keys: &["Ctrl+F"],
        words: &["fillet", "round", "bevel"],
        action: KeyAction::Toolbar("Fillet"),
    },
    Command {
        id: "chamfer_edges",
        label: "Chamfer Edges",
        icon: CadIcon::Chamfer,
        profiles: MCAD,
        keys: &["C"],
        words: &["chamfer", "bevel"],
        action: KeyAction::Toolbar("Chamfer"),
    },
    Command {
        id: "measure_distance",
        label: "Measure Distance",
        icon: CadIcon::Measure,
        profiles: MCAD,
        keys: &[],
        words: &["measure", "distance", "gap"],
        action: KeyAction::Palette,
    },
    Command {
        id: "section_plane",
        label: "Section Plane",
        icon: CadIcon::Section,
        profiles: MCAD_VIZ,
        keys: &[],
        words: &["section", "clip", "slice"],
        action: KeyAction::Palette,
    },
    Command {
        id: "extrude_direct",
        label: "Extrude",
        icon: CadIcon::Extrude,
        profiles: DIRECT,
        keys: &["E"],
        words: &["extrude", "boss"],
        action: KeyAction::Toolbar("Extrude"),
    },
    Command {
        id: "bevel_fillet",
        label: "Bevel / Fillet",
        icon: CadIcon::Fillet,
        profiles: DIRECT,
        keys: &["B"],
        words: &["bevel", "fillet", "round"],
        action: KeyAction::Toolbar("Bevel"),
    },
    Command {
        id: "chamfer_direct",
        label: "Chamfer",
        icon: CadIcon::Chamfer,
        profiles: DIRECT,
        keys: &["C"],
        words: &["chamfer", "bevel"],
        action: KeyAction::Toolbar("Chamfer"),
    },
    Command {
        id: "offset_face",
        label: "Offset Face",
        icon: CadIcon::OffsetFace,
        profiles: DIRECT,
        keys: &["O"],
        words: &["offset", "push", "face"],
        action: KeyAction::DirectOffsetFace,
    },
    Command {
        id: "boolean",
        label: "Boolean",
        icon: CadIcon::CutExtrude,
        profiles: DIRECT,
        keys: &["Q"],
        words: &["union", "subtract", "combine"],
        action: KeyAction::Toolbar("Boolean"),
    },
    Command {
        id: "knife_imprint",
        label: "Knife Imprint",
        icon: CadIcon::Trim,
        profiles: DIRECT,
        keys: &["K"],
        words: &["knife", "imprint", "split"],
        action: KeyAction::Toolbar("Knife"),
    },
    Command {
        id: "replace_face",
        label: "Replace Face",
        icon: CadIcon::MoveFace,
        profiles: DIRECT,
        keys: &[],
        words: &["replace"],
        action: KeyAction::Toolbar("Replace Face"),
    },
    Command {
        id: "delete_face_heal",
        label: "Delete Face + Heal",
        icon: CadIcon::DeleteFace,
        profiles: DIRECT,
        keys: &["X"],
        words: &["delete face", "heal"],
        action: KeyAction::Toolbar("Delete + Heal"),
    },
    Command {
        id: "move_draft_face",
        label: "Move / Draft Face",
        icon: CadIcon::MoveFace,
        profiles: DIRECT,
        keys: &[],
        words: &["draft", "move face"],
        action: KeyAction::Palette,
    },
    Command {
        id: "add_box",
        label: "Add Box Primitive",
        icon: CadIcon::Cube,
        profiles: MAKER,
        keys: &[],
        words: &["box", "primitive"],
        action: KeyAction::Palette,
    },
    Command {
        id: "toggle_hole",
        label: "Toggle Solid / Hole",
        icon: CadIcon::CutExtrude,
        profiles: MAKER,
        keys: &["H"],
        words: &["hole", "solid", "role"],
        action: KeyAction::Palette,
    },
    Command {
        id: "drop_to_workplane",
        label: "Drop to Workplane",
        icon: CadIcon::MoveFace,
        profiles: MAKER,
        keys: &["D"],
        words: &["drop", "workplane"],
        action: KeyAction::Palette,
    },
    Command {
        id: "group_selection",
        label: "Group Selection",
        icon: CadIcon::Layers,
        profiles: ALL,
        keys: &["Ctrl+G"],
        words: &["group"],
        action: KeyAction::Group,
    },
    Command {
        id: "quick_dimensions",
        label: "Quick Dimensions HUD",
        icon: CadIcon::Measure,
        profiles: ALL,
        keys: &["N"],
        words: &["dimension", "dimensions", "dims", "hud"],
        action: KeyAction::Palette,
    },
    Command {
        id: "dimension_box",
        label: "Dimension Box",
        icon: CadIcon::Measure,
        profiles: NOT_MAKER,
        keys: &["D"],
        words: &["dimension", "box", "hud"],
        action: KeyAction::Palette,
    },
    Command {
        id: "line_2d",
        label: "2D Line",
        icon: CadIcon::Line,
        profiles: DRAFTING,
        keys: &[],
        words: &["line", "draw"],
        action: KeyAction::Palette,
    },
    Command {
        id: "circle_2d",
        label: "2D Circle",
        icon: CadIcon::Circle,
        profiles: DRAFTING,
        keys: &[],
        words: &["circle"],
        action: KeyAction::Palette,
    },
    Command {
        id: "offset_2d",
        label: "2D Offset",
        icon: CadIcon::Offset2d,
        profiles: DRAFTING,
        keys: &[],
        words: &["offset", "parallel"],
        action: KeyAction::Palette,
    },
    Command {
        id: "trim_2d",
        label: "2D Trim",
        icon: CadIcon::Trim,
        profiles: DRAFTING,
        keys: &[],
        words: &["trim"],
        action: KeyAction::Palette,
    },
    Command {
        id: "generate_fea_mesh",
        label: "Generate FEA Mesh",
        icon: CadIcon::Sim,
        profiles: SIM_CAM,
        keys: &[],
        words: &["mesh", "fea"],
        action: KeyAction::Palette,
    },
    Command {
        id: "apply_load",
        label: "Apply Structural Load",
        icon: CadIcon::Load,
        profiles: SIM_CAM,
        keys: &[],
        words: &["load", "force"],
        action: KeyAction::Palette,
    },
    Command {
        id: "zebra_stripes",
        label: "Zebra Stripes",
        icon: CadIcon::Inspect,
        profiles: VIZ,
        keys: &[],
        words: &["zebra", "shading"],
        action: KeyAction::Palette,
    },
    Command {
        id: "toggle_theme",
        label: "Toggle Theme",
        icon: CadIcon::Sun,
        profiles: VIZ,
        keys: &[],
        words: &["theme", "dark", "light"],
        action: KeyAction::Palette,
    },
    Command {
        id: "sim_supports",
        label: "Simulation Supports",
        icon: CadIcon::Support,
        profiles: ALL,
        keys: &[],
        words: &["fixture", "supports", "fixed support"],
        action: KeyAction::Palette,
    },
    Command {
        id: "sim_run_study",
        label: "Simulation Run Study",
        icon: CadIcon::Play,
        profiles: ALL,
        keys: &[],
        words: &["solve", "run study", "run fea", "fea"],
        action: KeyAction::Palette,
    },
    Command {
        id: "sim_results",
        label: "Simulation Results",
        icon: CadIcon::Chart,
        profiles: ALL,
        keys: &[],
        words: &["von mises", "results", "factor of safety"],
        action: KeyAction::Palette,
    },
    Command {
        id: "sim_design_study",
        label: "Simulation Design Study",
        icon: CadIcon::Sim,
        profiles: ALL,
        keys: &[],
        words: &["design study", "optimization", "doe"],
        action: KeyAction::Palette,
    },
    Command {
        id: "inspect_ergonomics",
        label: "Inspect Ergonomics",
        icon: CadIcon::Inspect,
        profiles: ALL,
        keys: &[],
        words: &["ergonomics", "manikin", "rula", "reba"],
        action: KeyAction::Palette,
    },
    Command {
        id: "additive_preflight",
        label: "Manufacturing Additive Preflight",
        icon: CadIcon::Manufacturing,
        profiles: ALL,
        keys: &[],
        words: &["print check", "3d print", "preflight"],
        action: KeyAction::Palette,
    },
    Command {
        id: "motion_sync_mates",
        label: "Motion Sync Mates",
        icon: CadIcon::Motion,
        profiles: ALL,
        keys: &[],
        words: &["sync mates", "mates", "mbd"],
        action: KeyAction::Palette,
    },
    Command {
        id: "nc_program",
        label: "Manufacturing NC Program",
        icon: CadIcon::Code,
        profiles: ALL,
        keys: &[],
        words: &["g-code", "gcode", "nc program", "post processor"],
        action: KeyAction::Palette,
    },
    Command {
        id: "toggle_osnap",
        label: "Toggle OSNAP",
        icon: CadIcon::Constraint,
        profiles: ALL,
        keys: &["F3"],
        words: &["snap", "osnap"],
        action: KeyAction::Palette,
    },
    Command {
        id: "toggle_ortho",
        label: "Toggle ORTHO",
        icon: CadIcon::Measure,
        profiles: ALL,
        keys: &["F8"],
        words: &["ortho"],
        action: KeyAction::Palette,
    },
    Command {
        id: "toggle_zen",
        label: "Toggle Zen Mode",
        icon: CadIcon::Zen,
        profiles: ALL,
        keys: &["Z"],
        words: &["zen", "focus"],
        action: KeyAction::Palette,
    },
    Command {
        id: "export_step_mesh",
        label: "Export STEP / Mesh",
        icon: CadIcon::Export,
        profiles: ALL,
        keys: &["Ctrl+Shift+E"],
        words: &["export", "step", "mesh"],
        action: KeyAction::Palette,
    },
    Command {
        id: "cycle_interface_size",
        label: "Cycle Interface Size",
        icon: CadIcon::Zen,
        profiles: ALL,
        keys: &[],
        words: &["interface size", "ui zoom"],
        action: KeyAction::Palette,
    },
    Command {
        id: "interface_size_90",
        label: "Interface Size: 90%",
        icon: CadIcon::Zen,
        profiles: ALL,
        keys: &[],
        words: &["interface size", "ui zoom 90"],
        action: KeyAction::Palette,
    },
    Command {
        id: "interface_size_100",
        label: "Interface Size: 100%",
        icon: CadIcon::Zen,
        profiles: ALL,
        keys: &[],
        words: &["interface size", "ui zoom 100"],
        action: KeyAction::Palette,
    },
    Command {
        id: "interface_size_110",
        label: "Interface Size: 110%",
        icon: CadIcon::Zen,
        profiles: ALL,
        keys: &[],
        words: &["interface size", "ui zoom 110"],
        action: KeyAction::Palette,
    },
    Command {
        id: "interface_size_125",
        label: "Interface Size: 125%",
        icon: CadIcon::Zen,
        profiles: ALL,
        keys: &[],
        words: &["interface size", "ui zoom 125"],
        action: KeyAction::Palette,
    },
    Command {
        id: "fit_view",
        label: "Fit View",
        icon: CadIcon::Fit,
        profiles: ALL,
        keys: &["F"],
        words: &["fit", "zoom all", "view all", "frame"],
        action: KeyAction::Palette,
    },
    Command {
        id: "toggle_projection",
        label: "Toggle Projection",
        icon: CadIcon::Layers,
        profiles: ALL,
        keys: &[],
        words: &["perspective", "orthographic", "ortho"],
        action: KeyAction::Palette,
    },
    Command {
        id: "delete_feature",
        label: "Delete Selected Feature",
        icon: CadIcon::DeleteFace,
        profiles: ALL,
        keys: &[],
        words: &["delete", "remove", "feature"],
        action: KeyAction::DeleteFeature,
    },
    Command {
        id: "delete_all_features",
        label: "Delete All Features",
        icon: CadIcon::DeleteFace,
        profiles: ALL,
        keys: &[],
        words: &["delete", "remove", "feature"],
        action: KeyAction::DeleteAllFeatures,
    },
    Command {
        id: "undo",
        label: "Undo",
        icon: CadIcon::Undo,
        profiles: ALL,
        keys: &["Ctrl+Z"],
        words: &["revert", "back"],
        action: KeyAction::Palette,
    },
    Command {
        id: "redo",
        label: "Redo",
        icon: CadIcon::Redo,
        profiles: ALL,
        keys: &["Ctrl+Y", "Ctrl+Shift+Y", "Ctrl+Shift+Z"],
        words: &["again", "forward"],
        action: KeyAction::Palette,
    },
    Command {
        id: "search",
        label: "Command Search",
        icon: CadIcon::Search,
        profiles: ALL,
        keys: &["Ctrl+K", "Ctrl+Shift+K", "S"],
        words: &["search", "find", "command"],
        action: KeyAction::Search,
    },
    Command {
        id: "feature_inspector",
        label: "Toggle Feature Inspector",
        icon: CadIcon::Layers,
        profiles: ALL,
        keys: &["Ctrl+1", "Ctrl+Shift+1"],
        words: &["inspector", "properties"],
        action: KeyAction::Palette,
    },
    Command {
        id: "toggle_assistant",
        label: "Toggle Assistant",
        icon: CadIcon::Assistant,
        profiles: ALL,
        keys: &["Ctrl+Shift+A"],
        words: &["assistant", "chat", "ai"],
        action: KeyAction::Palette,
    },
    Command {
        id: "save",
        label: "Save",
        icon: CadIcon::Export,
        profiles: ALL,
        keys: &["Ctrl+S"],
        words: &["file", "write"],
        action: KeyAction::Window(WindowAction::Save),
    },
    Command {
        id: "save_as",
        label: "Save As",
        icon: CadIcon::Export,
        profiles: ALL,
        keys: &["Ctrl+Shift+S"],
        words: &["file", "copy"],
        action: KeyAction::Window(WindowAction::SaveAs),
    },
    Command {
        id: "open",
        label: "Open",
        icon: CadIcon::Export,
        profiles: ALL,
        keys: &["Ctrl+O", "Ctrl+Shift+O"],
        words: &["file", "load"],
        action: KeyAction::Window(WindowAction::Open),
    },
    Command {
        id: "new_document",
        label: "New Document",
        icon: CadIcon::Export,
        profiles: ALL,
        keys: &["Ctrl+N"],
        words: &["file", "tab"],
        action: KeyAction::Window(WindowAction::New),
    },
    Command {
        id: "import",
        label: "Import",
        icon: CadIcon::Export,
        profiles: ALL,
        keys: &["Ctrl+I"],
        words: &["file", "step"],
        action: KeyAction::Window(WindowAction::Import),
    },
    Command {
        id: "close_tab",
        label: "Close Tab",
        icon: CadIcon::Export,
        profiles: ALL,
        keys: &["Ctrl+W"],
        words: &["file", "document"],
        action: KeyAction::Window(WindowAction::CloseTab),
    },
    Command {
        id: "preferences",
        label: "Preferences",
        icon: CadIcon::Settings,
        profiles: ALL,
        keys: &["Ctrl+,"],
        words: &["settings", "options"],
        action: KeyAction::Window(WindowAction::Preferences),
    },
    Command {
        id: "background_jobs",
        label: "Background Jobs",
        icon: CadIcon::Layers,
        profiles: ALL,
        keys: &["Ctrl+J"],
        words: &["jobs", "progress"],
        action: KeyAction::Window(WindowAction::Jobs),
    },
    Command {
        id: "fillet_2d",
        label: "Fillet",
        icon: CadIcon::Fillet2d,
        profiles: DRAFTING,
        keys: &["Ctrl+F"],
        words: &["fillet", "round", "2d"],
        action: KeyAction::Toolbar("Fillet"),
    },
    Command {
        id: "start_hub",
        label: "Start Hub",
        icon: CadIcon::Folder,
        profiles: ALL,
        keys: &[],
        words: &["home", "hub", "start", "open page"],
        action: KeyAction::Palette,
    },
    Command {
        id: "export_document",
        label: "Export Document",
        icon: CadIcon::Export,
        profiles: ALL,
        keys: &[],
        words: &["export", "save as file"],
        action: KeyAction::Palette,
    },
    Command {
        id: "view_front",
        label: "Front View",
        icon: CadIcon::Cube,
        profiles: ALL,
        keys: &[],
        words: &["standard", "camera", "front"],
        action: KeyAction::Standard("front"),
    },
    Command {
        id: "view_back",
        label: "Back View",
        icon: CadIcon::Cube,
        profiles: ALL,
        keys: &[],
        words: &["standard", "camera", "back", "rear"],
        action: KeyAction::Standard("back"),
    },
    Command {
        id: "view_left",
        label: "Left View",
        icon: CadIcon::Cube,
        profiles: ALL,
        keys: &[],
        words: &["standard", "camera", "left"],
        action: KeyAction::Standard("left"),
    },
    Command {
        id: "view_right",
        label: "Right View",
        icon: CadIcon::Cube,
        profiles: ALL,
        keys: &[],
        words: &["standard", "camera", "right"],
        action: KeyAction::Standard("right"),
    },
    Command {
        id: "view_top",
        label: "Top View",
        icon: CadIcon::Cube,
        profiles: ALL,
        keys: &[],
        words: &["standard", "camera", "top", "plan"],
        action: KeyAction::Standard("top"),
    },
    Command {
        id: "view_bottom",
        label: "Bottom View",
        icon: CadIcon::Cube,
        profiles: ALL,
        keys: &[],
        words: &["standard", "camera", "bottom"],
        action: KeyAction::Standard("bottom"),
    },
    Command {
        id: "view_iso",
        label: "Isometric View",
        icon: CadIcon::Cube,
        profiles: ALL,
        keys: &[],
        words: &["standard", "camera", "iso", "isometric", "3d"],
        action: KeyAction::Standard("iso"),
    },
    Command {
        id: "zoom_in",
        label: "Zoom In",
        icon: CadIcon::Fit,
        profiles: ALL,
        keys: &[],
        words: &["zoom", "closer", "magnify"],
        action: KeyAction::Palette,
    },
    Command {
        id: "zoom_out",
        label: "Zoom Out",
        icon: CadIcon::Fit,
        profiles: ALL,
        keys: &[],
        words: &["zoom", "farther", "smaller"],
        action: KeyAction::Palette,
    },
    Command {
        id: "workspace_part",
        label: "Workspace: Part",
        icon: CadIcon::Part,
        profiles: ALL,
        keys: &["1"],
        words: &["workspace", "part"],
        action: KeyAction::Workspace(1),
    },
    Command {
        id: "workspace_surface",
        label: "Workspace: Surface",
        icon: CadIcon::Surface,
        profiles: ALL,
        keys: &["2"],
        words: &["workspace", "surface"],
        action: KeyAction::Workspace(2),
    },
    Command {
        id: "workspace_sketch",
        label: "Workspace: Sketch",
        icon: CadIcon::Sketch,
        profiles: ALL,
        keys: &["3"],
        words: &["workspace", "sketch"],
        action: KeyAction::Workspace(3),
    },
    Command {
        id: "workspace_assembly",
        label: "Workspace: Assembly",
        icon: CadIcon::Layers,
        profiles: ALL,
        keys: &["4"],
        words: &["workspace", "assembly"],
        action: KeyAction::Workspace(4),
    },
    Command {
        id: "workspace_drawing",
        label: "Workspace: Drawing",
        icon: CadIcon::Layers,
        profiles: ALL,
        keys: &["5"],
        words: &["workspace", "drawing", "sheet"],
        action: KeyAction::Workspace(5),
    },
    Command {
        id: "workspace_sheet_metal",
        label: "Workspace: Sheet Metal",
        icon: CadIcon::Layers,
        profiles: ALL,
        keys: &["6"],
        words: &["workspace", "sheet metal"],
        action: KeyAction::Workspace(6),
    },
    Command {
        id: "workspace_simulation",
        label: "Workspace: Simulation",
        icon: CadIcon::Sim,
        profiles: ALL,
        keys: &["7"],
        words: &["workspace", "simulation", "fea"],
        action: KeyAction::Workspace(7),
    },
    Command {
        id: "workspace_inspect",
        label: "Workspace: Inspect",
        icon: CadIcon::Inspect,
        profiles: ALL,
        keys: &["8"],
        words: &["workspace", "inspect"],
        action: KeyAction::Workspace(8),
    },
    Command {
        id: "workspace_render",
        label: "Workspace: Render",
        icon: CadIcon::Render,
        profiles: ALL,
        keys: &["9"],
        words: &["workspace", "render"],
        action: KeyAction::Workspace(9),
    },
];

/// Returns `true` when `cmd` is listed and bound in `profile`.
#[must_use]
pub fn valid_in(cmd: &Command, profile: WorkspaceProfile) -> bool {
    cmd.profiles.is_empty() || cmd.profiles.contains(&profile)
}

/// Returns `true` when two commands can be used in the same profile.
#[must_use]
pub fn overlaps(a: &Command, b: &Command) -> bool {
    a.profiles.is_empty()
        || b.profiles.is_empty()
        || a.profiles.iter().any(|p| b.profiles.contains(p))
}

/// Builds the canonical name of a pressed key, or `None` when it cannot be bound.
#[must_use]
pub fn key_name(ctrl: bool, alt: bool, shift: bool, key: &str) -> Option<String> {
    if SPECIAL_KEYS.contains(&key) {
        return Some(key.to_owned());
    }
    let token = canonical_token(key)?;
    let letter = token.len() == 1 && token.as_bytes()[0].is_ascii_uppercase();
    let shift = shift && (ctrl || alt || !letter);
    let mut out = String::new();
    if ctrl {
        out.push_str("Ctrl+");
    }
    if alt {
        out.push_str("Alt+");
    }
    if shift {
        out.push_str("Shift+");
    }
    out.push_str(&token);
    Some(out)
}

fn canonical_token(key: &str) -> Option<String> {
    let mut chars = key.chars();
    let first = chars.next()?;
    if chars.next().is_none() {
        let first = if first == '!' { '1' } else { first };
        return if first.is_ascii_alphabetic() {
            Some(first.to_ascii_uppercase().to_string())
        } else if first.is_ascii_digit() || first == ',' {
            Some(first.to_string())
        } else {
            None
        };
    }
    let number = key.strip_prefix('F')?.parse::<u8>().ok()?;
    (1..=12).contains(&number).then(|| format!("F{number}"))
}

/// Parses a chord such as `Ctrl+Shift+e` into canonical form.
#[must_use]
pub fn normalize_chord(raw: &str) -> Option<String> {
    let (mut ctrl, mut alt, mut shift) = (false, false, false);
    let mut key: Option<&str> = None;
    for part in raw.split('+') {
        let part = part.trim();
        match part.to_ascii_lowercase().as_str() {
            "ctrl" => ctrl = true,
            "alt" => alt = true,
            "shift" => shift = true,
            _ => {
                if key.is_some() || part.is_empty() {
                    return None;
                }
                key = Some(part);
            }
        }
    }
    key_name(ctrl, alt, shift, key?)
}

/// Returns the chord to store for a key typed during capture, or the reason it is refused.
///
/// # Errors
///
/// Returns a message when the key is not bindable or is reserved.
pub fn assignable_chord(raw: &str) -> Result<String, String> {
    let chord = normalize_chord(raw).ok_or_else(|| format!("'{raw}' cannot be a shortcut key"))?;
    if RESERVED_KEYS.contains(&chord.as_str()) {
        return Err(format!("{chord} is reserved and cannot be assigned"));
    }
    Ok(chord)
}

/// Reads saved key overrides, skipping damaged entries and dropping overrides that clash.
#[must_use]
pub fn parse_saved_bindings(value: &serde_json::Value) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    let Some(map) = value.as_object() else {
        return out;
    };
    for (id, entry) in map {
        if find_by_id(id).is_none() {
            continue;
        }
        let Some(items) = entry.as_array() else {
            continue;
        };
        let mut keys: Vec<String> = Vec::new();
        let mut usable = true;
        for item in items {
            match item.as_str().and_then(|raw| assignable_chord(raw).ok()) {
                Some(chord) => {
                    if !keys.contains(&chord) {
                        keys.push(chord);
                    }
                }
                None => {
                    usable = false;
                    break;
                }
            }
        }
        if usable {
            out.insert(id.clone(), keys);
        }
    }
    drop_clashing_overrides(out)
}

fn drop_clashing_overrides(
    mut overrides: BTreeMap<String, Vec<String>>,
) -> BTreeMap<String, Vec<String>> {
    loop {
        let clashing: Vec<String> = overrides
            .iter()
            .filter(|(id, keys)| {
                let Some(cmd) = find_by_id(id) else {
                    return false;
                };
                keys.iter().any(|key| {
                    COMMANDS.iter().any(|other| {
                        other.id != cmd.id
                            && overlaps(other, cmd)
                            && effective_keys(other, &overrides).contains(key)
                    })
                })
            })
            .map(|(id, _)| id.clone())
            .collect();
        if clashing.is_empty() {
            return overrides;
        }
        for id in clashing {
            overrides.remove(&id);
        }
    }
}

fn effective_keys(cmd: &Command, overrides: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    match overrides.get(cmd.id) {
        Some(keys) => keys.clone(),
        None => cmd.keys.iter().map(|k| (*k).to_owned()).collect(),
    }
}

/// Resolves every command's keys from its defaults and saved overrides, with no clashes per profile.
#[must_use]
pub fn resolve_bindings(
    overrides: &BTreeMap<String, Vec<String>>,
) -> BTreeMap<&'static str, Vec<String>> {
    let mut taken: Vec<(&'static Command, String)> = Vec::new();
    let mut out = BTreeMap::new();
    for cmd in all() {
        let Some(wanted) = overrides.get(cmd.id) else {
            continue;
        };
        let picked = if wanted.iter().any(|key| is_taken(cmd, key, &taken)) {
            free_default_keys(cmd, &taken)
        } else {
            wanted.clone()
        };
        for key in &picked {
            taken.push((cmd, key.clone()));
        }
        out.insert(cmd.id, picked);
    }
    for cmd in all() {
        if overrides.contains_key(cmd.id) {
            continue;
        }
        let picked = free_default_keys(cmd, &taken);
        for key in &picked {
            taken.push((cmd, key.clone()));
        }
        out.insert(cmd.id, picked);
    }
    out
}

fn is_taken(cmd: &Command, key: &str, taken: &[(&'static Command, String)]) -> bool {
    taken
        .iter()
        .any(|(other, k)| k == key && overlaps(other, cmd))
}

fn free_default_keys(cmd: &Command, taken: &[(&'static Command, String)]) -> Vec<String> {
    cmd.keys
        .iter()
        .filter(|key| !is_taken(cmd, key, taken))
        .map(|key| (*key).to_owned())
        .collect()
}

/// Finds the command that runs `chord` in `profile`.
#[must_use]
pub fn command_for_chord(
    bindings: &BTreeMap<&'static str, Vec<String>>,
    profile: WorkspaceProfile,
    chord: &str,
) -> Option<&'static Command> {
    all().iter().find(|cmd| {
        valid_in(cmd, profile)
            && bindings
                .get(cmd.id)
                .is_some_and(|keys| keys.iter().any(|key| key == chord))
    })
}

/// Ids of every other command that uses `chord` in a profile that `cmd` also uses.
#[must_use]
pub fn conflicts_for(
    bindings: &BTreeMap<&'static str, Vec<String>>,
    cmd: &Command,
    chord: &str,
) -> Vec<String> {
    all()
        .iter()
        .filter(|other| {
            other.id != cmd.id
                && overlaps(other, cmd)
                && bindings
                    .get(other.id)
                    .is_some_and(|keys| keys.iter().any(|key| key == chord))
        })
        .map(|other| other.id.to_owned())
        .collect()
}

/// Finds a command by its stable id.
#[must_use]
pub fn find_by_id(id: &str) -> Option<&'static Command> {
    all().iter().find(|cmd| cmd.id == id)
}

/// Finds a command by its search label that is listed in `profile`, ignoring ASCII case.
#[must_use]
pub fn find_by_label_in(label: &str, profile: WorkspaceProfile) -> Option<&'static Command> {
    let wanted = label.trim();
    all()
        .iter()
        .find(|cmd| valid_in(cmd, profile) && cmd.label.eq_ignore_ascii_case(wanted))
}

/// Finds a command by its search label, ignoring ASCII case.
#[must_use]
pub fn find_by_label(label: &str) -> Option<&'static Command> {
    let wanted = label.trim();
    all()
        .iter()
        .find(|cmd| cmd.label.eq_ignore_ascii_case(wanted))
}

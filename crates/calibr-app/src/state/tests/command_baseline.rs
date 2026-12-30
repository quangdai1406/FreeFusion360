//! Baseline of old palette names and window key rows, checked against `command_baseline.txt`.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::OnceLock;

use cadr::mesh::HalfEdgeMesh;
use dioxus_native::winit::keyboard::{Key, ModifiersState, NamedKey};

use crate::components::icons::CadIcon;
use crate::components::key_dispatch::{KeyEffect, KeyFocus, dispatch_key};
use crate::error::AppError;
use crate::settings::settings_file_path;
use crate::state::{StudioState, WorkspaceMode, WorkspaceProfile};

const PROFILES: [WorkspaceProfile; 6] = [
    WorkspaceProfile::Mcad,
    WorkspaceProfile::Direct,
    WorkspaceProfile::Maker,
    WorkspaceProfile::Drafting2d,
    WorkspaceProfile::SimCam,
    WorkspaceProfile::Viz,
];

const WORKSPACES: [WorkspaceMode; 11] = [
    WorkspaceMode::Part,
    WorkspaceMode::Surface,
    WorkspaceMode::Sketch,
    WorkspaceMode::Assembly,
    WorkspaceMode::Drawing,
    WorkspaceMode::SheetMetal,
    WorkspaceMode::Sim,
    WorkspaceMode::Cam,
    WorkspaceMode::Motion,
    WorkspaceMode::Inspect,
    WorkspaceMode::Render,
];

const FOCUSES: [(&str, KeyFocus); 3] = [
    (
        "free",
        KeyFocus {
            input_focused: false,
            blocking_modal: false,
            palette_open: false,
        },
    ),
    (
        "text",
        KeyFocus {
            input_focused: true,
            blocking_modal: false,
            palette_open: false,
        },
    ),
    (
        "palette",
        KeyFocus {
            input_focused: false,
            blocking_modal: true,
            palette_open: true,
        },
    ),
];

const OLD_NAMES: &[&str] = &[
    "extrude boss",
    "extrude",
    "Extrude Boss",
    "cut extrude",
    "cut",
    "Cut Extrude",
    "fillet edges",
    "fillet",
    "bevel / fillet",
    "bevel",
    "Fillet Edges",
    "Bevel / Fillet",
    "chamfer edges",
    "chamfer",
    "Chamfer Edges",
    "Chamfer",
    "offset face",
    "offset_face",
    "Offset Face",
    "boolean",
    "Boolean",
    "knife imprint",
    "knife",
    "Knife Imprint",
    "replace face",
    "replace_face",
    "Replace Face",
    "delete face + heal",
    "delete_face",
    "delete + heal",
    "Delete Face + Heal",
    "move / draft face",
    "draft",
    "Move / Draft Face",
    "measure distance",
    "measure",
    "Measure Distance",
    "section plane",
    "section",
    "Section Plane",
    "add box primitive",
    "add_box",
    "Add Box Primitive",
    "toggle solid / hole",
    "toggle_hole",
    "Toggle Solid / Hole",
    "group selection",
    "group",
    "Group Selection",
    "drop to workplane",
    "drop",
    "Drop to Workplane",
    "quick dimensions hud",
    "dim_hud",
    "Quick Dimensions HUD",
    "2d line",
    "line",
    "2D Line",
    "2d circle",
    "circle",
    "2D Circle",
    "2d offset",
    "offset",
    "2D Offset",
    "2d trim",
    "trim",
    "2D Trim",
    "toggle osnap",
    "osnap",
    "Toggle OSNAP",
    "toggle ortho",
    "ortho",
    "Toggle ORTHO",
    "generate fea mesh",
    "mesh",
    "Generate FEA Mesh",
    "simulation supports",
    "supports",
    "apply fixture",
    "fixture",
    "fixed support",
    "Simulation Supports",
    "apply structural load",
    "load",
    "Apply Structural Load",
    "simulation run study",
    "run study",
    "solve",
    "fea",
    "run fea",
    "Simulation Run Study",
    "simulation results",
    "von mises stress",
    "von mises",
    "results",
    "factor of safety",
    "Simulation Results",
    "simulation design study",
    "design study",
    "optimization",
    "doe",
    "Simulation Design Study",
    "inspect ergonomics",
    "ergonomics",
    "ergonomic analysis",
    "manikin",
    "rula",
    "reba",
    "Inspect Ergonomics",
    "manufacturing additive preflight",
    "additive preflight",
    "print check",
    "3d print",
    "preflight",
    "Manufacturing Additive Preflight",
    "motion sync mates",
    "sync mates",
    "mates",
    "mbd",
    "Motion Sync Mates",
    "manufacturing nc program",
    "nc program",
    "g-code",
    "gcode",
    "post g-code",
    "post processor",
    "Manufacturing NC Program",
    "zebra stripes",
    "zebra",
    "Zebra Stripes",
    "toggle theme",
    "theme",
    "Toggle Theme",
    "toggle zen mode",
    "zen",
    "Toggle Zen Mode",
    "cycle interface size",
    "interface size",
    "ui zoom",
    "Cycle Interface Size",
    "interface size: 90%",
    "ui zoom 90",
    "interface size: 100%",
    "ui zoom 100",
    "interface size: 110%",
    "ui zoom 110",
    "interface size: 125%",
    "ui zoom 125",
    "Interface Size: 90%",
    "Interface Size: 100%",
    "Interface Size: 110%",
    "Interface Size: 125%",
    "export step / mesh",
    "export",
    "Export STEP / Mesh",
    "SIMULATION RUN STUDY",
    "  zen  ",
];

const KEY_LETTERS: &[char] = &[
    'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j', 'k', 'n', 'o', 'q', 's', 'w', 'x', 'y', 'z',
];

const WANTED_DIFFERENCES: &[(&str, &str, &str)] = &[];

const BASELINE_DIR: &str = "src/state/tests/command_baseline";

const PALETTE_HEADER: &str =
    "# palette: name | profile | workspace | body | outcome | message | toast | tool | panel | doc";

const KEY_HEADER: &str = "# keys: key | mods | workspace | free | text | palette (each: effect; tool; panel; workspace_after; doc; toast)";

fn baseline_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(BASELINE_DIR)
}

fn profile_slug(profile: WorkspaceProfile) -> String {
    format!("{profile:?}").to_ascii_lowercase()
}

fn context_state(profile: WorkspaceProfile, workspace: WorkspaceMode, mesh: bool) -> StudioState {
    let mut app = StudioState::default();
    app.set_profile(profile);
    app.set_workspace(workspace);
    if mesh
        && let Ok(tri) = HalfEdgeMesh::from_indexed_triangles(
            &[[0.0, 0.0, 0.0], [9.0, 0.0, 0.0], [0.0, 9.0, 0.0]],
            &[[0, 1, 2]],
        )
    {
        app.mesh_bodies.insert(calibr::model::BodyId(9), tri);
    }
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

fn doc_label(before: (u64, u64, usize, usize), app: &StudioState) -> &'static str {
    if doc_fingerprint(app) == before {
        "same"
    } else {
        "changed"
    }
}

fn panel_label(app: &StudioState) -> String {
    let debug = format!("{:?}", app.inspector);
    debug
        .split(['(', ' '])
        .next()
        .unwrap_or_default()
        .to_owned()
}

fn mods_label(mods: ModifiersState) -> &'static str {
    match (mods.control_key(), mods.shift_key(), mods.alt_key()) {
        (false, false, false) => "none",
        (false, true, false) => "shift",
        (false, false, true) => "alt",
        (true, false, false) => "ctrl",
        (true, true, false) => "ctrl+shift",
        _ => "other",
    }
}

fn key_cases() -> Vec<(String, Key, ModifiersState)> {
    let mut cases = Vec::new();
    let combos = [
        (ModifiersState::empty(), false),
        (ModifiersState::SHIFT, true),
        (ModifiersState::ALT, false),
        (ModifiersState::CONTROL, false),
        (ModifiersState::CONTROL | ModifiersState::SHIFT, true),
    ];
    for letter in KEY_LETTERS.iter().copied().chain('1'..='9').chain([',']) {
        for (mods, upper) in combos {
            let ch = if upper {
                letter.to_ascii_uppercase()
            } else {
                letter
            };
            cases.push((
                format!("{ch:?}"),
                Key::Character(ch.to_string().into()),
                mods,
            ));
        }
    }
    for named in [NamedKey::F3, NamedKey::F8] {
        for mods in [
            ModifiersState::empty(),
            ModifiersState::SHIFT,
            ModifiersState::CONTROL,
        ] {
            cases.push((format!("{named:?}"), Key::Named(named), mods));
        }
    }
    cases
}

fn palette_lines(profile: WorkspaceProfile, mesh: bool) -> Vec<String> {
    let mut lines = Vec::new();
    for workspace in WORKSPACES {
        let base = context_state(profile, workspace, mesh);
        for name in OLD_NAMES {
            let mut app = base.clone();
            let before = doc_fingerprint(&app);
            let (outcome, message) = match app.execute_palette_command(name) {
                Ok(message) => ("ran", message),
                Err(err) => ("refused", err.to_string()),
            };
            lines.push(format!(
                "{name:?} | {profile:?} | {workspace:?} | {} | {outcome} | {message:?} | toast={:?} | tool={:?} | panel={} | doc={}",
                if mesh { "mesh" } else { "nomesh" },
                app.toast,
                app.active_tool,
                panel_label(&app),
                doc_label(before, &app),
            ));
        }
    }
    lines
}

fn key_lines(profile: WorkspaceProfile) -> Vec<String> {
    let cases = key_cases();
    let mut lines = Vec::new();
    for workspace in WORKSPACES {
        let base = context_state(profile, workspace, false);
        for (label, key, mods) in &cases {
            let mut segments = Vec::new();
            for (focus_name, focus) in FOCUSES {
                let mut app = base.clone();
                let before = doc_fingerprint(&app);
                let effect = dispatch_key(&mut app, key, *mods, focus);
                segments.push(format!(
                    "{focus_name}: {effect:?}; tool={:?}; panel={}; ws_after={:?}; doc={}; toast={:?}",
                    app.active_tool,
                    panel_label(&app),
                    app.workspace,
                    doc_label(before, &app),
                    app.toast,
                ));
            }
            lines.push(format!(
                "{label} | {} | {workspace:?} | {}",
                mods_label(*mods),
                segments.join(" || ")
            ));
        }
    }
    lines
}

fn with_header(header: &str, lines: Vec<String>) -> String {
    let mut text = String::from(header);
    text.push('\n');
    for line in lines {
        let _ = writeln!(text, "{line}");
    }
    text
}

fn generate() -> Vec<(String, String)> {
    let mut files = Vec::new();
    for profile in PROFILES {
        let slug = profile_slug(profile);
        for mesh in [false, true] {
            let body = if mesh { "mesh" } else { "nomesh" };
            files.push((
                format!("{slug}-palette-{body}.txt"),
                with_header(PALETTE_HEADER, palette_lines(profile, mesh)),
            ));
        }
        files.push((
            format!("{slug}-keys.txt"),
            with_header(KEY_HEADER, key_lines(profile)),
        ));
    }
    files
}

fn generated() -> &'static [(String, String)] {
    static FILES: OnceLock<Vec<(String, String)>> = OnceLock::new();
    FILES.get_or_init(generate)
}

fn stored(name: &str) -> Result<String, AppError> {
    std::fs::read_to_string(baseline_dir().join(name))
        .map_err(|err| AppError::Cli(format!("cannot read baseline {name}: {err}")))
}

fn compare_baseline(stored: &str, generated: &str) -> Result<(), String> {
    let stored = stored.replace("\r\n", "\n");
    let generated = generated.replace("\r\n", "\n");
    if stored == generated {
        return Ok(());
    }
    for (index, (left, right)) in stored.lines().zip(generated.lines()).enumerate() {
        if left != right {
            return Err(format!(
                "row {} differs: stored {left:?} generated {right:?}",
                index + 1
            ));
        }
    }
    Err(format!(
        "line count differs: stored {} generated {}",
        stored.lines().count(),
        generated.lines().count()
    ))
}

fn largest_file_lines() -> usize {
    generated()
        .iter()
        .map(|(_, text)| text.lines().count())
        .max()
        .unwrap_or_default()
}

#[test]
fn baseline_matches_main_file() -> Result<(), AppError> {
    let files = generated();
    if std::env::var_os("CALIBR_REWRITE_COMMAND_BASELINE").is_some() {
        std::fs::create_dir_all(baseline_dir())
            .map_err(|err| AppError::Cli(format!("cannot create baseline dir: {err}")))?;
        for (name, text) in files {
            std::fs::write(baseline_dir().join(name), text)
                .map_err(|err| AppError::Cli(format!("cannot write baseline {name}: {err}")))?;
        }
    }
    for (name, text) in files {
        compare_baseline(&stored(name)?, text)
            .map_err(|err| AppError::Cli(format!("{name}: {err}")))?;
    }
    let again = generate();
    if again.as_slice() != files {
        return Err(AppError::Cli("two generations differ".to_owned()));
    }
    Ok(())
}

#[test]
fn baseline_covers_every_old_name() -> Result<(), AppError> {
    let per_name = PROFILES.len() * WORKSPACES.len() * 2;
    let text: String = generated()
        .iter()
        .filter(|(name, _)| name.contains("-palette-"))
        .map(|(_, text)| text.as_str())
        .collect();
    for name in OLD_NAMES {
        let needle = format!("{name:?} | ");
        let count = text
            .lines()
            .filter(|line| line.starts_with(&needle))
            .count();
        if count != per_name {
            return Err(AppError::Cli(format!(
                "name {name:?} has {count} rows, expected {per_name}"
            )));
        }
    }
    for profile in PROFILES {
        for (label, _, _) in crate::state::palette_items_for_profile(profile) {
            if !OLD_NAMES
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&label))
            {
                return Err(AppError::Cli(format!(
                    "palette label {label:?} has no baseline name"
                )));
            }
        }
    }
    Ok(())
}

#[test]
fn baseline_covers_every_default_key() -> Result<(), AppError> {
    let cases = key_cases();
    let expected = PROFILES.len() * WORKSPACES.len() * cases.len();
    let mut rows = 0;
    let mut text = String::new();
    for (name, body) in generated()
        .iter()
        .filter(|(name, _)| name.ends_with("-keys.txt"))
    {
        rows += body.lines().count() - 1;
        text.push_str(name);
        text.push('\n');
        text.push_str(body);
    }
    if rows != expected {
        return Err(AppError::Cli(format!(
            "{rows} key rows, expected {expected}"
        )));
    }
    for (label, _, _) in &cases {
        if !text
            .lines()
            .any(|line| line.starts_with(&format!("{label} | ")))
        {
            return Err(AppError::Cli(format!("key {label} has no row")));
        }
    }
    Ok(())
}

#[test]
fn baseline_row_records_effect() -> Result<(), AppError> {
    let row = palette_lines(WorkspaceProfile::Mcad, false)
        .into_iter()
        .next()
        .ok_or_else(|| AppError::Cli("no palette rows".to_owned()))?;
    let outcome = row.contains(" | ran | ") || row.contains(" | refused | ");
    if !outcome
        || !row.contains(" toast=")
        || !row.contains(" tool=")
        || !row.contains(" panel=")
        || !row.contains(" doc=")
    {
        return Err(AppError::Cli(format!("row lacks an effect field: {row}")));
    }
    Ok(())
}

#[test]
fn baseline_keys_use_production_dispatch() -> Result<(), AppError> {
    let mut app = context_state(WorkspaceProfile::Direct, WorkspaceMode::Part, false);
    let effect = dispatch_key(
        &mut app,
        &Key::Character("e".into()),
        ModifiersState::empty(),
        FOCUSES[0].1,
    );
    if app.active_tool != Some(CadIcon::Extrude) {
        return Err(AppError::Cli(format!(
            "E in Direct did not set the Extrude tool: {:?}",
            app.active_tool
        )));
    }
    if effect != KeyEffect::Sync {
        return Err(AppError::Cli(format!("E in Direct returned {effect:?}")));
    }
    Ok(())
}

#[test]
fn baseline_compare_ignores_crlf() -> Result<(), AppError> {
    let (name, text) = generated()
        .first()
        .ok_or_else(|| AppError::Cli("no baseline files".to_owned()))?;
    let crlf = text.replace('\n', "\r\n");
    compare_baseline(&crlf, text).map_err(AppError::Cli)?;
    let changed = text.replacen("\"Extrude Boss\" | ", "\"Extrude Boss X\" | ", 1);
    match compare_baseline(&crlf, &changed) {
        Err(message) if message.contains("row") => Ok(()),
        Err(message) => Err(AppError::Cli(format!(
            "{name}: unexpected message: {message}"
        ))),
        Ok(()) => Err(AppError::Cli("changed row was not detected".to_owned())),
    }
}

#[test]
fn baseline_never_touches_user_files() -> Result<(), AppError> {
    let path = settings_file_path();
    let before = std::fs::read(&path).ok();
    let mut app = context_state(WorkspaceProfile::Mcad, WorkspaceMode::Part, false);
    for name in ["toggle theme", "cycle interface size", "ui zoom 110"] {
        let _ = app.execute_palette_command(name);
    }
    if before != std::fs::read(&path).ok() {
        return Err(AppError::Cli(
            "settings file changed during baseline run".to_owned(),
        ));
    }
    for (name, text) in generated() {
        for forbidden in ["/home/", "/tmp/", "/root/", "C:\\"] {
            if text.contains(forbidden) {
                return Err(AppError::Cli(format!(
                    "{name} holds path fragment {forbidden}"
                )));
            }
        }
    }
    Ok(())
}

#[test]
fn baseline_differences_all_grouped() -> Result<(), AppError> {
    for (name, text) in generated() {
        let stored = stored(name)?;
        for (left, right) in stored.lines().zip(text.lines()) {
            if left != right
                && !WANTED_DIFFERENCES
                    .iter()
                    .any(|(row, _, _)| left.starts_with(row))
            {
                return Err(AppError::Cli(format!(
                    "{name}: ungrouped difference: {left}"
                )));
            }
        }
    }
    if largest_file_lines() > 3000 {
        return Err(AppError::Cli(
            "a baseline file exceeds 3000 lines".to_owned(),
        ));
    }
    Ok(())
}

//! Search rows, PaletteExecute and the first result per query, generated from main's code.
//! Branch copy of `sfrun/search_gen.rs`; only `run_entry` differs (it runs `run_search_entry`).

use crate::error::AppError;
use crate::state::{StudioState, WorkspaceMode, WorkspaceProfile};
use calibr_axp::StudioAction;

const PROFILES: [WorkspaceProfile; 6] = [
    WorkspaceProfile::Mcad,
    WorkspaceProfile::Direct,
    WorkspaceProfile::Maker,
    WorkspaceProfile::Drafting2d,
    WorkspaceProfile::SimCam,
    WorkspaceProfile::Viz,
];

const NAMES: &[&str] = &[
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

const QUERIES: &[&str] = &[
    "", "o", "2d", "fillet", "group", "mesh", "line", "extrude", "fea", "z", "x", "cut", "load",
    "offset", "trim", "measure", "section", "chamfer", "bevel", "knife", "replace", "delete",
    "zebra", "von", "export", "osnap", "ortho", "theme", "zen", "save", "spline", "sketch", "dim",
];

/// Labels main lists in its palette; rows the branch adds after them are outside this baseline.
const MAIN_LABELS: &[&str] = &[
    "Extrude Boss",
    "Cut Extrude",
    "Fillet Edges",
    "Chamfer Edges",
    "Measure Distance",
    "Section Plane",
    "Toggle Zen Mode",
    "Export STEP / Mesh",
    "Cycle Interface Size",
    "Interface Size: 90%",
    "Interface Size: 100%",
    "Interface Size: 110%",
    "Interface Size: 125%",
    "Simulation Supports",
    "Simulation Run Study",
    "Simulation Results",
    "Simulation Design Study",
    "Inspect Ergonomics",
    "Manufacturing Additive Preflight",
    "Motion Sync Mates",
    "Manufacturing NC Program",
    "Extrude",
    "Bevel / Fillet",
    "Chamfer",
    "Offset Face",
    "Boolean",
    "Knife Imprint",
    "Replace Face",
    "Delete Face + Heal",
    "Move / Draft Face",
    "Add Box Primitive",
    "Toggle Solid / Hole",
    "Group Selection",
    "Drop to Workplane",
    "Quick Dimensions HUD",
    "2D Line",
    "2D Circle",
    "2D Offset",
    "2D Trim",
    "Toggle OSNAP",
    "Toggle ORTHO",
    "Generate FEA Mesh",
    "Apply Structural Load",
    "Zebra Stripes",
    "Toggle Theme",
];

fn fresh(profile: WorkspaceProfile, workspace: WorkspaceMode, sketch: bool) -> StudioState {
    let mut app = StudioState::default();
    app.set_profile(profile);
    app.set_workspace(workspace);
    if sketch {
        app.enter_sketch_session();
    }
    app.toast = None;
    app
}

fn doc_key(app: &StudioState) -> (u64, u64, usize, usize) {
    (
        app.geometry_revision,
        app.sketch_revision,
        app.features.len(),
        app.mesh_bodies.len(),
    )
}

fn fields(app: &StudioState, before: (u64, u64, usize, usize)) -> String {
    let doc = if doc_key(app) == before {
        "same"
    } else {
        "changed"
    };
    let panel = format!("{:?}", app.inspector);
    let panel = panel.split(['(', ' ']).next().unwrap_or_default();
    format!(
        "toast={:?} | tool={:?} | panel={panel} | doc={doc}",
        app.toast, app.active_tool
    )
}

fn run_entry(app: &mut StudioState, label: &str) -> Result<String, AppError> {
    match app.run_search_entry(label)? {
        crate::state::SearchRun::Done(message) => Ok(format!("ran {message}")),
        crate::state::SearchRun::Window(action) => Ok(format!("window {action:?}")),
    }
}

fn outcome(
    profile: WorkspaceProfile,
    workspace: WorkspaceMode,
    sketch: bool,
    label: &str,
) -> String {
    let mut app = fresh(profile, workspace, sketch);
    let before = doc_key(&app);
    let result = match run_entry(&mut app, label) {
        Ok(text) => text,
        Err(err) => format!("refused {err}"),
    };
    format!("{result} | {}", fields(&app, before))
}

fn palette_execute(
    profile: WorkspaceProfile,
    workspace: WorkspaceMode,
    sketch: bool,
    label: &str,
) -> String {
    let mut app = fresh(profile, workspace, sketch);
    let before = doc_key(&app);
    let action = StudioAction::PaletteExecute {
        label: label.to_owned(),
    };
    let result = match app.dispatch_human_action(&action) {
        Ok(_) => "ran".to_owned(),
        Err(err) => format!("refused {err}"),
    };
    format!("{result} | {}", fields(&app, before))
}

fn first_result(
    profile: WorkspaceProfile,
    workspace: WorkspaceMode,
    sketch: bool,
    query: &str,
) -> String {
    let mut app = fresh(profile, workspace, sketch);
    app.filter_command_palette(query);
    let top = app
        .command_palette
        .as_ref()
        .and_then(|(_, list)| list.first().map(|(label, _, _, _)| label.clone()))
        .filter(|label| {
            MAIN_LABELS
                .iter()
                .any(|main| main.eq_ignore_ascii_case(label))
        });
    let Some(top) = top else {
        return "no row".to_owned();
    };
    let before = doc_key(&app);
    let result = match run_entry(&mut app, &top) {
        Ok(text) => text,
        Err(err) => format!("refused {err}"),
    };
    format!("{top:?} {result} | {}", fields(&app, before))
}

/// Outcome for one profile: workspaces grouped by identical text, sketch off then on.
fn profile_body(
    profile: WorkspaceProfile,
    run: &dyn Fn(WorkspaceProfile, WorkspaceMode, bool) -> String,
) -> String {
    let mut parts = Vec::new();
    for sketch in [false, true] {
        let mut groups: Vec<(String, Vec<String>)> = Vec::new();
        for workspace in WorkspaceMode::ALL {
            let text = run(profile, workspace, sketch);
            match groups.iter_mut().find(|(seen, _)| *seen == text) {
                Some((_, names)) => names.push(format!("{workspace:?}")),
                None => groups.push((text, vec![format!("{workspace:?}")])),
            }
        }
        let body: Vec<String> = groups
            .iter()
            .map(|(text, spaces)| format!("{} => {text}", spaces.join(",")))
            .collect();
        parts.push(format!(
            "sketch={}: {}",
            if sketch { "on" } else { "off" },
            body.join(" ;; ")
        ));
    }
    parts.join(" || ")
}

/// Lines `section | profiles | key | body`, with profiles that give the same body merged.
fn grouped(
    section: &str,
    key: &str,
    run: &dyn Fn(WorkspaceProfile, WorkspaceMode, bool) -> String,
) -> Vec<String> {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for profile in PROFILES {
        let body = profile_body(profile, run);
        match groups.iter_mut().find(|(seen, _)| *seen == body) {
            Some((_, names)) => names.push(format!("{profile:?}")),
            None => groups.push((body, vec![format!("{profile:?}")])),
        }
    }
    groups
        .into_iter()
        .map(|(body, profiles)| format!("{section} | {} | {key:?} | {body}", profiles.join(",")))
        .collect()
}

/// Lines of the search baseline: palette order, rows, PaletteExecute and first results.
pub fn search_baseline_lines() -> Result<Vec<String>, AppError> {
    let mut lines = Vec::new();
    for profile in PROFILES {
        let labels: Vec<String> = crate::state::palette_items_for_profile(profile)
            .into_iter()
            .map(|(label, _, _, _)| label)
            .collect();
        lines.push(format!("order | {profile:?} | - | {}", labels.join(" ; ")));
    }
    for name in NAMES {
        lines.extend(grouped("search", name, &|p, w, s| outcome(p, w, s, name)));
        lines.extend(grouped("palette_execute", name, &|p, w, s| {
            palette_execute(p, w, s, name)
        }));
    }
    for query in QUERIES {
        lines.extend(grouped("first", query, &|p, w, s| {
            first_result(p, w, s, query)
        }));
    }
    Ok(lines)
}

#[test]
#[ignore = "generator: writes the search baseline when CALIBR_SEARCH_OUT names a file"]
fn write_search_baseline() -> Result<(), AppError> {
    let Some(path) = std::env::var_os("CALIBR_SEARCH_OUT") else {
        return Ok(());
    };
    let text = search_baseline_lines()?.join("\n") + "\n";
    std::fs::write(path, text).map_err(|err| AppError::Cli(err.to_string()))
}

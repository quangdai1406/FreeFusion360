//! An export with no geometry fails, and the file already at the target keeps its bytes.

use std::path::{Path, PathBuf};

use calibr_axp::StudioAction;

use crate::state::{InspectorPanel, StudioState};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const BOX: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"A\"\n\
feature 1 box \"F1\" body=1 {\n    origin = [0 mm, 0 mm, 0 mm]\n    width = 20 mm\n    depth = 20 mm\n    height = 20 mm\n}\n";

const SKETCH: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"A\"\n\
feature 1 sketch \"S1\" body=1 {\n    plane = xy\n    width = 20 mm\n    height = 20 mm\n}\n";

const FORMATS: [(&str, &str); 9] = [
    ("stl", "stl"),
    ("obj", "obj"),
    ("3mf", "3mf"),
    ("glb", "glb"),
    ("step", "step"),
    ("iges", "igs"),
    ("dxf", "dxf"),
    ("svg", "svg"),
    ("pdf", "pdf"),
];

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Result<Self, std::io::Error> {
        let dir = std::env::temp_dir().join(format!("calibr_empty_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir.canonicalize()?))
    }

    fn files(&self) -> Result<Vec<String>, std::io::Error> {
        let mut names = Vec::new();
        for entry in std::fs::read_dir(&self.0)? {
            names.push(entry?.file_name().to_string_lossy().into_owned());
        }
        names.sort();
        Ok(names)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn state_with(cst: &str) -> Result<StudioState, Box<dyn std::error::Error>> {
    let mut state = StudioState::blank();
    state.dispatch_human_action(&StudioAction::DocApplyCst {
        cst_source: cst.to_owned(),
    })?;
    Ok(state)
}

fn suppressed() -> Result<StudioState, Box<dyn std::error::Error>> {
    let mut state = state_with(BOX)?;
    state.dispatch_human_action(&StudioAction::SidebarSetFeatureSuppressed {
        feature_id: 1,
        suppressed: true,
        cascade: false,
    })?;
    Ok(state)
}

fn export(format: &str, path: &Path) -> StudioAction {
    StudioAction::ExportExecute {
        format: format.to_owned(),
        path: path.display().to_string(),
        allow_volume_mismatch: true,
    }
}

fn judge(result: Result<String, String>, path: &Path) -> Option<String> {
    let kept = std::fs::read(path)
        .ok()
        .is_some_and(|bytes| bytes == b"old");
    match result {
        Err(message) if message.contains("no geometry") && kept => None,
        other => Some(format!("{}: kept={kept} {other:?}", path.display())),
    }
}

fn every_format_refuses(state: &mut StudioState, name: &str) -> TestResult {
    let dir = Scratch::new(name)?;
    let mut wrong = Vec::new();
    for (format, ext) in FORMATS {
        let path = dir.0.join(format!("part.{ext}"));
        std::fs::write(&path, "old")?;
        let result = state.dispatch_human_action(&export(format, &path));
        wrong.extend(judge(
            result.map(|r| r.summary).map_err(|e| e.to_string()),
            &path,
        ));
        let missing = dir.0.join("none").join(format!("part.{ext}"));
        if state.dispatch_action(&export(format, &missing)).is_ok() || missing.exists() {
            wrong.push(format!("{format}: missing target accepted"));
        }

        let over_step = dir.0.join(format!("over_{ext}.step"));
        std::fs::write(&over_step, "old")?;
        let result = state.dispatch_action(&export(format, &over_step));
        wrong.extend(judge(
            result.map(|r| r.summary).map_err(|e| e.to_string()),
            &over_step,
        ));

        state.open_export_modal();
        if let InspectorPanel::ExportModal { active_format, .. } = &mut state.inspector {
            format.to_ascii_uppercase().clone_into(active_format);
        }
        std::fs::write(&path, "old")?;
        let result = state.export_to_disk(&path);
        wrong.extend(judge(
            result.map(|n| n.to_string()).map_err(|e| e.to_string()),
            &path,
        ));
    }
    let extra: Vec<String> = dir
        .files()?
        .into_iter()
        .filter(|f| f.contains(".bak") || f == "none")
        .collect();
    assert!(wrong.is_empty() && extra.is_empty(), "{wrong:#?} {extra:?}");
    Ok(())
}

#[test]
fn a_blank_document_exports_nothing() -> TestResult {
    every_format_refuses(&mut StudioState::blank(), "blank")
}

#[test]
fn a_sketch_only_document_exports_nothing() -> TestResult {
    every_format_refuses(&mut state_with(SKETCH)?, "sketch")
}

#[test]
fn a_suppressed_document_exports_nothing() -> TestResult {
    every_format_refuses(&mut suppressed()?, "suppressed")
}

#[test]
fn a_rolled_back_document_exports_nothing() -> TestResult {
    let cst = format!(
        "{SKETCH}feature 2 box \"F2\" body=1 {{\n    width = 5 mm\n    depth = 5 mm\n    height = 5 mm\n}}\n"
    );
    let mut state = state_with(&cst)?;
    state.dispatch_human_action(&StudioAction::SidebarSetRollback {
        feature_id: Some(1),
    })?;
    every_format_refuses(&mut state, "rollback")
}

#[test]
fn an_undone_document_exports_nothing() -> TestResult {
    let mut state = state_with(BOX)?;
    let dir = Scratch::new("undo_before")?;
    state.dispatch_action(&export("stl", &dir.0.join("part.stl")))?;
    state.dispatch_human_action(&StudioAction::DocUndo)?;
    every_format_refuses(&mut state, "undone")
}

#[test]
fn a_cached_drawing_of_a_removed_body_is_not_exported() -> TestResult {
    let mut state = state_with(BOX)?;
    let generate = |path: Option<&Path>| StudioAction::DrawingGenerate {
        include_section: false,
        include_dims: None,
        show_title_block: None,
        export_format: None,
        export_path: path.map(|p| p.display().to_string()),
    };
    state.dispatch_human_action(&generate(None))?;
    state.dispatch_human_action(&StudioAction::SidebarSetFeatureSuppressed {
        feature_id: 1,
        suppressed: true,
        cascade: false,
    })?;
    let dir = Scratch::new("cached")?;
    let pdf = dir.0.join("part.pdf");
    std::fs::write(&pdf, "old")?;
    let result = state.dispatch_human_action(&export("pdf", &pdf));
    assert_eq!(
        judge(result.map(|r| r.summary).map_err(|e| e.to_string()), &pdf),
        None
    );
    for ext in ["svg", "dxf", "pdf"] {
        let path = dir.0.join(format!("drawing.{ext}"));
        std::fs::write(&path, "old")?;
        let result = state.dispatch_human_action(&generate(Some(&path)));
        assert_eq!(
            judge(result.map(|r| r.summary).map_err(|e| e.to_string()), &path),
            None
        );
    }
    let nested = dir.0.join("none").join("drawing.svg");
    assert!(state.dispatch_action(&generate(Some(&nested))).is_err());
    assert!(!dir.0.join("none").exists());
    Ok(())
}

#[test]
fn hidden_bodies_stop_mesh_formats_only() -> TestResult {
    let mut state = state_with(BOX)?;
    state.dispatch_human_action(&StudioAction::SidebarToggleBodyVisibility { body_id: 1 })?;
    let dir = Scratch::new("hidden")?;
    let mut wrong = Vec::new();
    for (format, ext) in FORMATS {
        let path = dir.0.join(format!("part.{ext}"));
        std::fs::write(&path, "old")?;
        let result = state
            .dispatch_action(&export(format, &path))
            .map(|r| r.summary)
            .map_err(|e| e.to_string());
        if matches!(format, "stl" | "obj" | "3mf" | "glb") {
            wrong.extend(judge(result, &path));
        } else if result.is_err() || std::fs::read(&path)? == b"old" {
            wrong.push(format!("{format} must still be written: {result:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    Ok(())
}

#[test]
fn send_to_slicer_refuses_before_it_changes_the_document() -> TestResult {
    let dir = Scratch::new("slicer")?;
    let mut hidden = state_with(BOX)?;
    hidden.dispatch_human_action(&StudioAction::SidebarToggleBodyVisibility { body_id: 1 })?;
    let mut wrong = Vec::new();
    for (name, mut state) in [
        ("blank", StudioState::blank()),
        ("suppressed", suppressed()?),
        ("hidden", hidden),
    ] {
        let path = dir.0.join(format!("{name}.3mf"));
        std::fs::write(&path, "old")?;
        let before = (state.history.doc.to_text(), state.history.can_undo());
        let result = state.send_to_slicer_3mf(&path);
        wrong.extend(judge(
            result.map(|n| n.to_string()).map_err(|e| e.to_string()),
            &path,
        ));
        if (state.history.doc.to_text(), state.history.can_undo()) != before {
            wrong.push(format!("{name}: the document changed"));
        }
    }
    let temp = std::env::temp_dir().join("calibr_slicer_export.3mf");
    std::fs::write(&temp, "old")?;
    let result = StudioState::blank()
        .dispatch_human_action(&StudioAction::AssistantRunPlaybook {
            playbook: "send_to_3d_printer".to_owned(),
        })
        .map(|r| r.summary)
        .map_err(|e| e.to_string());
    wrong.extend(judge(result, &temp));
    let _ = std::fs::remove_file(&temp);
    assert!(wrong.is_empty(), "{wrong:#?}");
    Ok(())
}

const QUAD: &str = "v 0 0 0\nv 10 0 0\nv 10 10 0\nv 0 10 0\nf 1 2 3 4\n";

const OPEN_CUBE: &str = "v 0 0 0\nv 10 0 0\nv 10 10 0\nv 0 10 0\nv 0 0 10\nv 10 0 10\nv 10 10 10\nv 0 10 10\n\
f 1 4 3 2\nf 1 2 6 5\nf 2 3 7 6\nf 3 4 8 7\nf 4 1 5 8\n";

const BENT_SHEET: &str = "v 0 0 0\nv 10 0 0\nv 20 0 0\nv 0 10 0\nv 10 10 0\nv 20 10 0\nv 0 10 10\nv 10 10 10\nv 20 10 10\n\
f 1 2 5 4\nf 2 3 6 5\nf 4 5 8 7\nf 5 6 9 8\n";

const TWO_QUADS: &str = "v 0 0 0\nv 10 0 0\nv 10 10 0\nv 0 10 0\nv 30 0 0\nv 40 0 0\nv 40 10 0\nv 30 10 0\n\
f 1 2 3 4\nf 5 6 7 8\n";

const TWO_CUBES: &str = "v 0 0 0\nv 10 0 0\nv 10 10 0\nv 0 10 0\nv 0 0 10\nv 10 0 10\nv 10 10 10\nv 0 10 10\nv 30 0 0\nv 40 0 0\nv 40 10 0\nv 30 10 0\nv 30 0 10\nv 40 0 10\nv 40 10 10\nv 30 10 10\nf 1 4 3 2\nf 5 6 7 8\nf 1 2 6 5\nf 2 3 7 6\nf 3 4 8 7\nf 4 1 5 8\nf 9 12 11 10\nf 13 14 15 16\nf 9 10 14 13\nf 10 11 15 14\nf 11 12 16 15\nf 12 9 13 16\n";

const CUBE_AND_QUAD: &str = "v 0 0 0\nv 10 0 0\nv 10 10 0\nv 0 10 0\nv 0 0 10\nv 10 0 10\nv 10 10 10\nv 0 10 10\nv 30 0 0\nv 40 0 0\nv 40 10 0\nv 30 10 0\nf 1 4 3 2\nf 5 6 7 8\nf 1 2 6 5\nf 2 3 7 6\nf 3 4 8 7\nf 4 1 5 8\nf 9 10 11 12\n";

#[test]
fn step_of_an_open_mesh_holds_every_face() -> TestResult {
    let dir = Scratch::new("open_mesh")?;
    let mut wrong = Vec::new();
    for (name, obj, faces) in [
        ("quad", QUAD, 1),
        ("open_cube", OPEN_CUBE, 5),
        ("bent_sheet", BENT_SHEET, 2),
        ("two_quads", TWO_QUADS, 2),
        ("two_cubes", TWO_CUBES, 12),
        ("cube_and_quad", CUBE_AND_QUAD, 7),
    ] {
        let source = dir.0.join(format!("{name}.obj"));
        std::fs::write(&source, obj)?;
        let mut state = StudioState::blank();
        state.open_file(&source)?;
        let path = dir.0.join(format!("{name}.step"));
        match state.dispatch_action(&export("step", &path)) {
            Ok(_) => {
                let found = std::fs::read_to_string(&path)?
                    .matches("ADVANCED_FACE")
                    .count();
                if found != faces {
                    wrong.push(format!("{name}: {found} of {faces} faces"));
                }
            }
            Err(err) => wrong.push(format!("{name}: {err}")),
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    Ok(())
}

const FAILING: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"A\"\n\
feature 1 cylinder \"F1\" body=1 {\n    radius = 0 mm\n    height = 0 mm\n}\n";

const MESH_FORMATS: [(&str, &str); 4] = [
    ("stl", "stl"),
    ("obj", "obj"),
    ("3mf", "3mf"),
    ("glb", "glb"),
];

fn imported(dir: &Scratch, obj: &str) -> Result<StudioState, Box<dyn std::error::Error>> {
    let source = dir.0.join("source.obj");
    std::fs::write(&source, obj)?;
    let mut state = StudioState::blank();
    state.open_file(&source)?;
    Ok(state)
}

fn every_format_writes(
    state: &mut StudioState,
    dir: &Scratch,
    formats: &[(&str, &str)],
) -> Vec<String> {
    let mut wrong = Vec::new();
    for (format, ext) in formats {
        let path = dir.0.join(format!("out.{ext}"));
        match state.dispatch_action(&export(format, &path)) {
            Ok(_) if std::fs::metadata(&path).is_ok_and(|m| m.len() > 100) => {}
            other => wrong.push(format!("{format}: {:?}", other.map(|r| r.summary))),
        }
    }
    wrong
}

#[test]
fn a_document_emptied_by_an_edit_exports_nothing() -> TestResult {
    let mut state = state_with(BOX)?;
    let dir = Scratch::new("emptied_before")?;
    state.dispatch_action(&export("stl", &dir.0.join("part.stl")))?;
    state.dispatch_human_action(&StudioAction::DocApplyCst {
        cst_source: "calibr 1\nunits mm\nlifecycle in_work\n".to_owned(),
    })?;
    every_format_refuses(&mut state, "emptied")
}

#[test]
fn a_document_whose_rebuild_fails_with_no_body_exports_nothing() -> TestResult {
    let mut state = StudioState::blank();
    let applied = state.dispatch_human_action(&StudioAction::DocApplyCst {
        cst_source: FAILING.to_owned(),
    });
    assert!(
        applied.is_err() || state.scene.bodies.is_empty(),
        "the fixture built a body"
    );
    every_format_refuses(&mut state, "failing")
}

#[test]
fn an_imported_mesh_survives_a_failing_rebuild() -> TestResult {
    let dir = Scratch::new("survivor")?;
    let mut state = imported(&dir, TWO_CUBES)?;
    let _ = state.dispatch_human_action(&StudioAction::DocApplyCst {
        cst_source: FAILING.to_owned(),
    });
    assert!(!state.scene.bodies.is_empty(), "the imported mesh is gone");
    let wrong = every_format_writes(&mut state, &dir, &MESH_FORMATS);
    assert!(wrong.is_empty(), "{wrong:#?}");
    Ok(())
}

#[test]
fn an_imported_mesh_exports_to_every_format() -> TestResult {
    for (name, obj) in [("quad", QUAD), ("cubes", TWO_CUBES)] {
        let dir = Scratch::new(name)?;
        let mut state = imported(&dir, obj)?;
        let mut formats = MESH_FORMATS.to_vec();
        formats.extend([
            ("step", "step"),
            ("iges", "igs"),
            ("dxf", "dxf"),
            ("svg", "svg"),
        ]);
        let wrong = every_format_writes(&mut state, &dir, &formats);
        assert!(wrong.is_empty(), "{name}: {wrong:#?}");
    }
    Ok(())
}

#[test]
fn a_hidden_imported_mesh_stops_mesh_formats() -> TestResult {
    let dir = Scratch::new("hidden_mesh")?;
    let mut state = imported(&dir, TWO_CUBES)?;
    let ids: Vec<u64> = state.scene.bodies.keys().map(|id| id.0).collect();
    for id in ids {
        state.dispatch_human_action(&StudioAction::SidebarToggleBodyVisibility { body_id: id })?;
    }
    let mut wrong = Vec::new();
    for (format, ext) in MESH_FORMATS {
        let path = dir.0.join(format!("part.{ext}"));
        std::fs::write(&path, "old")?;
        let result = state.dispatch_action(&export(format, &path));
        wrong.extend(judge(
            result.map(|r| r.summary).map_err(|e| e.to_string()),
            &path,
        ));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    Ok(())
}

#[test]
fn a_new_tab_does_not_export_the_previous_drawing() -> TestResult {
    let mut state = state_with(BOX)?;
    state.dispatch_human_action(&StudioAction::DrawingGenerate {
        include_section: false,
        include_dims: None,
        show_title_block: None,
        export_format: None,
        export_path: None,
    })?;
    state.new_document_tab();
    every_format_refuses(&mut state, "new_tab")
}

#[test]
fn inserted_components_alone_still_export() -> TestResult {
    let dir = Scratch::new("inserted")?;
    let mut state = StudioState::blank();
    state.dispatch_human_action(&StudioAction::AssemblyInsert)?;
    let wrong = every_format_writes(&mut state, &dir, &FORMATS);
    assert!(wrong.is_empty(), "{wrong:#?}");
    Ok(())
}

#[test]
fn saving_an_empty_or_failing_document_still_works() -> TestResult {
    let dir = Scratch::new("saves")?;
    let mut failing = StudioState::blank();
    let _ = failing.dispatch_human_action(&StudioAction::DocApplyCst {
        cst_source: FAILING.to_owned(),
    });
    let mut wrong = Vec::new();
    for (name, mut state) in [
        ("blank", StudioState::blank()),
        ("sketch", state_with(SKETCH)?),
        ("suppressed", suppressed()?),
        ("failing", failing),
    ] {
        for ext in ["calibr", "step", "stp"] {
            let path = dir.0.join(format!("{name}.{ext}"));
            match state.save_document(&path) {
                Ok(bytes) if bytes > 0 && StudioState::blank().open_file(&path).is_ok() => {}
                other => wrong.push(format!("{name}.{ext}: {other:?}")),
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    Ok(())
}

#[test]
fn a_view_only_step_still_exports() -> TestResult {
    let dir = Scratch::new("view_only")?;
    let source = dir.0.join("pair.step");
    std::fs::write(&source, super::step::two_solid_step_text()?)?;
    let mut state = StudioState::blank();
    state.open_file(&source)?;
    let mut formats = MESH_FORMATS.to_vec();
    formats.extend([
        ("step", "step"),
        ("iges", "igs"),
        ("dxf", "dxf"),
        ("svg", "svg"),
    ]);
    let wrong = every_format_writes(&mut state, &dir, &formats);
    assert!(wrong.is_empty(), "{wrong:#?}");
    Ok(())
}

#[test]
fn a_cached_drawing_of_a_present_body_still_exports() -> TestResult {
    let mut state = state_with(BOX)?;
    state.dispatch_human_action(&StudioAction::DrawingGenerate {
        include_section: false,
        include_dims: None,
        show_title_block: None,
        export_format: None,
        export_path: None,
    })?;
    let dir = Scratch::new("cached_present")?;
    let wrong = every_format_writes(&mut state, &dir, &[("pdf", "pdf"), ("svg", "svg")]);
    assert!(wrong.is_empty(), "{wrong:#?}");
    Ok(())
}

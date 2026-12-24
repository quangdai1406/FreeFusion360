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

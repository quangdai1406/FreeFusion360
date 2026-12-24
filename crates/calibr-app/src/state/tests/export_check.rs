use std::path::{Path, PathBuf};

use calibr_axp::StudioAction;

use crate::state::StudioState;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const BAD: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Good\"\nbody 2 \"Bad\"\n\
feature 1 box \"F1\" body=1 {\n    origin = [0 mm, 0 mm, 0 mm]\n    width = 200 mm\n    depth = 200 mm\n    height = 200 mm\n}\n\
feature 2 cylinder \"F2\" body=2 {\n    radius = 5 mm\n    height = 10 mm\n}\n\
feature 3 shell \"F3\" body=2 deps=2 {\n    thickness = 1 mm\n}\n";

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Result<Self, std::io::Error> {
        let dir = std::env::temp_dir().join(format!("calibr_volume_{}_{name}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir.canonicalize()?))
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

fn export(format: &str, path: &Path, allow: bool) -> StudioAction {
    StudioAction::ExportExecute {
        format: format.to_owned(),
        path: path.display().to_string(),
        allow_volume_mismatch: allow,
    }
}

#[test]
fn automation_stops_with_the_percent_and_leaves_the_target() -> TestResult {
    let mut state = state_with(BAD)?;
    let dir = Scratch::new("automation")?;
    for format in ["stl", "3mf", "obj", "glb"] {
        let path = dir.0.join(format!("part.{format}"));
        std::fs::write(&path, "old")?;
        let Err(err) = state.dispatch_action(&export(format, &path, false)) else {
            return Err(format!("{format} export of a bad body must stop").into());
        };
        let text = err.to_string();
        assert!(text.contains("Bad: volumes differ by "), "{text}");
        assert!(!text.contains("Good:"), "{text}");
        assert_eq!(std::fs::read(&path)?, b"old");
        let done = state.dispatch_action(&export(format, &path, true))?;
        assert!(done.summary.contains("Bad: volumes differ by "));
        assert_ne!(std::fs::read(&path)?, b"old");
    }
    let step = dir.0.join("part.step");
    state.dispatch_action(&export("step", &step, false))?;
    assert!(step.is_file());
    Ok(())
}

#[test]
fn a_person_is_asked_every_time_and_a_changed_export_is_asked_again() -> TestResult {
    let mut state = state_with(BAD)?;
    let dir = Scratch::new("person")?;
    let path = dir.0.join("part.stl");
    state.dispatch_human_action(&export("stl", &path, false))?;
    assert!(!path.exists());
    assert_eq!(
        state
            .export_prompt
            .as_ref()
            .map(|p| (p.rows.len(), p.rows.first().map(|r| r.body.clone()))),
        Some((1, Some("Bad".to_owned())))
    );
    state.cancel_export();
    state.confirm_export()?;
    assert!(!path.exists());

    state.dispatch_human_action(&export("stl", &path, false))?;
    let other = dir.0.join("other.stl");
    state.export_path = other.display().to_string();
    state.confirm_export()?;
    assert!(!path.exists() && !other.exists());
    assert!(state.export_prompt.is_some());

    if let Some(body) = state.scene.bodies.values_mut().find(|b| b.name == "Good") {
        body.visible = false;
    }
    state.confirm_export()?;
    assert!(!other.exists());
    state.confirm_export()?;
    assert!(other.is_file());

    state.dispatch_human_action(&export("stl", &path, false))?;
    assert!(!path.exists());
    assert!(state.export_prompt.is_some());
    Ok(())
}

#[test]
fn a_hidden_bad_body_and_a_good_part_export_without_a_prompt() -> TestResult {
    let mut state = state_with(BAD)?;
    if let Some(body) = state.scene.bodies.values_mut().find(|b| b.name == "Bad") {
        body.visible = false;
    }
    let dir = Scratch::new("hidden")?;
    let path = dir.0.join("part.stl");
    state.dispatch_action(&export("stl", &path, false))?;
    assert!(path.is_file());
    Ok(())
}

#[test]
fn slicer_and_direct_export_stop_without_changing_the_document() -> TestResult {
    let mut state = state_with(BAD)?;
    let dir = Scratch::new("slicer")?;
    let path = dir.0.join("slice.3mf");
    let before = state.history.doc.to_text();
    assert!(state.send_to_slicer_3mf(&path).is_err());
    assert_eq!(state.history.doc.to_text(), before);
    assert!(!path.exists());
    state.open_export_modal();
    if let crate::state::InspectorPanel::ExportModal { active_format, .. } = &mut state.inspector {
        *active_format = "STL".to_owned();
    }
    assert!(state.export_to_disk(&dir.0.join("direct.stl")).is_err());
    assert!(!dir.0.join("direct.stl").exists());
    Ok(())
}

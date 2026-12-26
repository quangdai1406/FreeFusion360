//! Automation CAM writes nothing unless every safety gate passes.

use std::path::{Path, PathBuf};

use calibr_axp::StudioAction;

use crate::error::AppError;
use crate::state::{PreparedLiveAction, StudioState, execute_compute_job};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const POCKET: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"P\"\nfeature 1 box \"b\" body=1 {\n    width = 60 mm\n    depth = 40 mm\n    height = 10 mm\n}\nfeature 2 cut \"c\" body=1 deps=1 {\n    plane = \"xy@5 mm\"\n    origin_uv = [10 mm, 10 mm]\n    width = 20 mm\n    height = 20 mm\n    distance = 5 mm\n}\n";
const OLD: &str = "(OLD PROGRAM)\n";

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Result<Self, std::io::Error> {
        let dir =
            std::env::temp_dir().join(format!("calibr_camgate_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir.canonicalize()?))
    }

    fn entries(&self) -> Result<usize, std::io::Error> {
        Ok(std::fs::read_dir(&self.0)?.count())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn pocket_state() -> Result<StudioState, AppError> {
    let mut state = StudioState::default();
    state.dispatch_action(&StudioAction::DocApplyCst {
        cst_source: POCKET.to_owned(),
    })?;
    Ok(state)
}

fn action(path: &Path) -> StudioAction {
    StudioAction::CamGenerate {
        tool_diameter_mm: None,
        stepdown_mm: None,
        feed_mm_min: None,
        output_path: Some(path.display().to_string()),
    }
}

fn direct(state: &mut StudioState, out: &Path) -> Result<String, Box<dyn std::error::Error>> {
    match state.dispatch_action(&action(out)) {
        Ok(_) => Err("direct generate wrote".into()),
        Err(err) => Ok(err.to_string()),
    }
}

fn live(state: &mut StudioState, out: &Path) -> Result<String, Box<dyn std::error::Error>> {
    let PreparedLiveAction::Offloaded(job) = state.prepare_live_action(&action(out)) else {
        return Err("expected a queued job".into());
    };
    match state.apply_compute_result(execute_compute_job(*job)) {
        Ok(_) => Err("live job committed".into()),
        Err(err) => Ok(err.to_string()),
    }
}

#[test]
fn both_routes_give_the_same_refusal_and_create_no_file() -> TestResult {
    let scratch = Scratch::new("new")?;
    let out = scratch.0.join("out.nc");
    let mut state = pocket_state()?;
    let first = direct(&mut state, &out)?;
    assert!(first.contains("safety gates failed"), "{first}");
    assert_eq!(live(&mut state, &out)?, first);
    assert_eq!(scratch.entries()?, 0);
    Ok(())
}

#[test]
fn both_routes_keep_an_existing_file_and_add_none_beside_it() -> TestResult {
    for name in ["out.nc", "out.step"] {
        let scratch = Scratch::new(name)?;
        let out = scratch.0.join(name);
        std::fs::write(&out, OLD)?;
        let mut state = pocket_state()?;
        let message = direct(&mut state, &out)?;
        assert!(message.contains("safety gates failed"), "{message}");
        let message = live(&mut state, &out)?;
        assert!(message.contains("safety gates failed"), "{message}");
        assert_eq!(std::fs::read_to_string(&out)?, OLD, "{name}");
        assert_eq!(scratch.entries()?, 1, "{name}");
    }
    Ok(())
}

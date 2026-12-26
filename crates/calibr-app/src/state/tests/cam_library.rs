//! Automation CAM generation against a tool library loaded in the app.

use std::path::{Path, PathBuf};
use std::task::{Context, Waker};

use axp_proto::EnforcementTier;
use calibr_axp::{CalibrAxpHost, StudioAction};
use serde_json::{Value, json};

use crate::error::AppError;
use crate::state::{PreparedLiveAction, StudioState, execute_compute_job};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const PLATE: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"P\"\nfeature 1 box \"b\" body=1 {\n    width = 60 mm\n    depth = 40 mm\n    height = 10 mm\n}\n";

fn open_plate(state: &mut StudioState) -> Result<(), AppError> {
    state.dispatch_action(&StudioAction::DocApplyCst {
        cst_source: PLATE.to_owned(),
    })?;
    Ok(())
}

fn plate_state() -> Result<StudioState, AppError> {
    let mut state = StudioState::default();
    open_plate(&mut state)?;
    Ok(state)
}

const LIBRARY: &str = "format_version = 1

[tool 7]
kind = FlatEndMill
diameter_mm = 8
flute_length_mm = 20
corner_radius_mm = 0
shank_diameter_mm = 8
stickout_mm = 30
holder_diameter_mm = 20
rpm = 9000
feed_mm_min = 700
plunge_mm_min = 250
";

const OLD: &str = "(OLD PROGRAM)\n";

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Result<Self, std::io::Error> {
        let dir = std::env::temp_dir().join(format!("calibr_camlib_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("tools.calibr-tools"), LIBRARY)?;
        Ok(Self(dir.canonicalize()?))
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn load(&self, state: &mut StudioState) -> Result<usize, AppError> {
        state.load_cam_tool_library(&self.file("tools.calibr-tools"))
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

fn action(diameter: Option<f64>, path: Option<&Path>) -> StudioAction {
    StudioAction::CamGenerate {
        tool_diameter_mm: diameter,
        stepdown_mm: None,
        feed_mm_min: None,
        output_path: path.map(|p| p.display().to_string()),
    }
}

fn assert_refusal(message: &str) {
    assert!(message.contains("a tool library is loaded"), "{message}");
    assert!(message.contains("CAM panel"), "{message}");
}

fn assert_untouched(scratch: &Scratch, out: &Path) -> TestResult {
    assert_eq!(std::fs::read_to_string(out)?, OLD);
    assert_eq!(scratch.entries()?, 2);
    Ok(())
}

async fn call(host: &CalibrAxpHost, root: &Path, params: Value) -> Result<String, AppError> {
    let fail = |e: calibr_axp::CalibrAxpError| AppError::Render(e.to_string());
    let (sid, _token) = host
        .open_ai_session(root.to_path_buf(), EnforcementTier::DevNone, None)
        .await
        .map_err(fail)?;
    let reply = host
        .run_tool(
            &sid,
            "calibr.cam.generate",
            params,
            false,
            None,
            Some(30_000),
        )
        .await;
    let text = match reply {
        Ok(job) => serde_json::to_string(&job).map_err(|e| AppError::Render(e.to_string()))?,
        Err(err) => err.to_string(),
    };
    let _ = host.close_session(&sid);
    Ok(text)
}

#[test]
fn dispatch_refuses_with_a_library_and_changes_nothing() -> TestResult {
    let scratch = Scratch::new("dispatch")?;
    let out = scratch.file("out.nc");
    std::fs::write(&out, OLD)?;
    let mut state = plate_state()?;
    state.generate_cam_workbench_program()?;
    scratch.load(&mut state)?;
    state.cam.gcode_text = "keep".to_owned();
    for diameter in [None, Some(8.0)] {
        for path in [None, Some(out.as_path())] {
            let Err(err) = state.dispatch_action(&action(diameter, path)) else {
                return Err("generated with a library loaded".into());
            };
            assert_refusal(&err.to_string());
        }
    }
    assert_eq!(state.cam.gcode_text, "keep");
    assert_untouched(&scratch, &out)
}

#[test]
fn live_action_refuses_at_prepare_with_a_library() -> TestResult {
    let scratch = Scratch::new("prepare")?;
    let out = scratch.file("out.nc");
    std::fs::write(&out, OLD)?;
    let mut state = plate_state()?;
    scratch.load(&mut state)?;
    state.last_eval = None;
    for diameter in [None, Some(8.0)] {
        match state.prepare_live_action(&action(diameter, Some(&out))) {
            PreparedLiveAction::Immediate(reply) => match *reply {
                Err(message) => assert_refusal(&message),
                Ok(_) => return Err("generated with a library loaded".into()),
            },
            PreparedLiveAction::Offloaded(_) => return Err("job queued".into()),
        }
    }
    assert!(state.last_eval.is_none());
    assert_untouched(&scratch, &out)
}

#[test]
fn library_loaded_after_queueing_stops_the_write() -> TestResult {
    for (case, after_worker, switch_tab) in [
        ("before_worker", false, false),
        ("after_worker", true, false),
        ("then_new_tab", true, true),
    ] {
        let scratch = Scratch::new(case)?;
        let out = scratch.file("out.nc");
        std::fs::write(&out, OLD)?;
        let mut state = plate_state()?;
        let PreparedLiveAction::Offloaded(job) =
            state.prepare_live_action(&action(None, Some(&out)))
        else {
            return Err("expected a queued job".into());
        };
        let outcome = if after_worker {
            let outcome = execute_compute_job(*job);
            assert_eq!(std::fs::read_to_string(&out)?, OLD);
            scratch.load(&mut state)?;
            outcome
        } else {
            scratch.load(&mut state)?;
            execute_compute_job(*job)
        };
        if switch_tab {
            state.new_document_tab();
        }
        let Err(err) = state.apply_compute_result(outcome) else {
            return Err(format!("{case}: job committed").into());
        };
        if !switch_tab {
            assert_refusal(&err.to_string());
        }
        assert_untouched(&scratch, &out)?;
    }
    Ok(())
}

#[test]
fn live_action_without_a_library_writes_when_applied() -> TestResult {
    let scratch = Scratch::new("apply")?;
    let out = scratch.file("out.nc");
    let mut state = plate_state()?;
    let PreparedLiveAction::Offloaded(job) = state.prepare_live_action(&action(None, Some(&out)))
    else {
        return Err("expected a queued job".into());
    };
    let outcome = execute_compute_job(*job);
    assert!(!out.exists());
    let result = state.apply_compute_result(outcome)?;
    let data = result.data;
    assert_eq!(data["path"], json!(out.display().to_string()));
    assert_eq!(data["byte_len"], json!(std::fs::read(&out)?.len()));
    Ok(())
}

#[tokio::test]
async fn hosted_engine_refuses_while_the_active_tab_has_a_library() -> TestResult {
    let scratch = Scratch::new("hosted")?;
    let out = scratch.file("out.nc");
    std::fs::write(&out, OLD)?;
    let mut state = plate_state()?;
    let host = state.ensure_axp_host()?;
    scratch.load(&mut state)?;
    for params in [
        json!({}),
        json!({ "path": "out.nc" }),
        json!({ "tool_diameter_mm": 8.0 }),
        json!({ "tool_diameter_mm": 8.0, "path": "out.nc" }),
    ] {
        assert_refusal(&call(&host, &scratch.0, params).await?);
    }
    assert_untouched(&scratch, &out)?;

    let named = json!({ "tool_library_path": "tools.calibr-tools", "tool_id": 7 });
    let reply = call(&host, &scratch.0, named).await?;
    assert!(reply.contains("gcode_line_count"), "{reply}");

    state.new_document_tab();
    let reply = call(&host, &scratch.0, json!({})).await?;
    assert!(!reply.contains("tool library is loaded"), "{reply}");
    assert!(state.switch_document_tab(0));
    assert_refusal(&call(&host, &scratch.0, json!({})).await?);
    assert!(state.close_document_tab_force(0));
    let reply = call(&host, &scratch.0, json!({})).await?;
    assert!(!reply.contains("tool library is loaded"), "{reply}");

    scratch.load(&mut state)?;
    state.create_new_document_for_mode(crate::state::WorkspaceMode::Cam);
    let reply = call(&host, &scratch.0, json!({})).await?;
    assert!(!reply.contains("tool library is loaded"), "{reply}");
    scratch.load(&mut state)?;
    state.open_sample("mounting-bracket")?;
    open_plate(&mut state)?;
    let reply = call(&host, &scratch.0, json!({})).await?;
    assert!(reply.contains("gcode_line_count"), "{reply}");
    Ok(())
}

#[test]
fn host_created_after_the_load_and_the_ui_thread_route_refuse() -> TestResult {
    let scratch = Scratch::new("late_host")?;
    let mut state = plate_state()?;
    scratch.load(&mut state)?;
    let (job, _) = state.run_axp_tool_and_read_state("calibr.cam.generate", json!({}), &[])?;
    assert_refusal(&job.to_string());
    Ok(())
}

#[test]
fn library_loaded_during_a_hosted_job_stops_the_write() -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(1)
        .build()?;
    for (case, new_tab, named) in [
        ("hosted_new_tab", true, false),
        ("hosted_new_document", false, false),
        ("hosted_named_tool", true, true),
    ] {
        let scratch = Scratch::new(case)?;
        let out = scratch.file("out.nc");
        std::fs::write(&out, OLD)?;
        let library = scratch.file("tools.calibr-tools");
        let mut state = plate_state()?;
        let host = state.ensure_axp_host()?;
        let reply = runtime.block_on(async {
            let (release, held) = std::sync::mpsc::channel::<()>();
            let blocker = tokio::task::spawn_blocking(move || held.recv());
            let tool = named.then_some((library.as_path(), 7));
            let mut job =
                Box::pin(
                    host.engine()
                        .generate_cam(None, None, None, Some(&out), tool, None),
                );
            let mut context = Context::from_waker(Waker::noop());
            assert!(job.as_mut().poll(&mut context).is_pending());
            scratch.load(&mut state)?;
            if new_tab {
                state.new_document_tab();
            } else {
                state.create_new_document_for_mode(crate::state::WorkspaceMode::Cam);
            }
            release.send(())?;
            blocker.await??;
            Ok::<_, Box<dyn std::error::Error>>(job.await)
        })?;
        if named {
            reply?;
            assert_ne!(std::fs::read_to_string(&out)?, OLD);
        } else {
            let Err(err) = reply else {
                return Err(format!("{case}: job committed").into());
            };
            assert_refusal(&err.to_string());
            assert_untouched(&scratch, &out)?;
        }
    }
    Ok(())
}

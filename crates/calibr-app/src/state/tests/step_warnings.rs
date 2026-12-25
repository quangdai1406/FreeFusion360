//! Import warnings and body counts shown by the app.

use std::path::PathBuf;
use std::sync::Arc;

use axp_proto::{EnforcementTier, JobStatusProto};
use calibr_axp::{CalibrAxpHost, LiveStudioController, StudioAction};
use serde_json::{Value, json};

use crate::document::blank_cst_document;
use crate::state::StudioState;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const OPEN_FACE: &str = include_str!("../../../../calibr-step/tests/fixtures/open_face.step");
const BOX_AND_FACE: &str =
    include_str!("../../../../calibr-step/tests/fixtures/box_and_open_face.step");
const CLEAN: &str =
    include_str!("../../../../calibr-step/tests/fixtures/seamless_rounded_puck.step");
const TWO_AND_FACE: &str =
    include_str!("../../../../calibr-step/tests/fixtures/two_boxes_and_open_face.step");
const WARNING: &str = "open/unclosed shell";

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> std::io::Result<Self> {
        let dir =
            std::env::temp_dir().join(format!("calibr-app-warn-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }

    fn file(&self, name: &str, text: &str) -> std::io::Result<PathBuf> {
        let path = self.0.join(name);
        std::fs::write(&path, text)?;
        Ok(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn toast(state: &StudioState) -> String {
    state
        .toast
        .as_ref()
        .map(|(_, text)| text.clone())
        .unwrap_or_default()
}

#[test]
fn opening_a_file_with_warnings_shows_them_and_stays_editable() -> TestResult {
    let dir = Scratch::new("open")?;
    let path = dir.file("open.step", OPEN_FACE)?;
    let mut state = StudioState::blank();
    state.open_file(&path)?;
    assert!(toast(&state).contains(WARNING), "{}", toast(&state));
    assert!(state.view_only_source.is_none());
    assert_eq!(state.history.doc.features().len(), 1);
    assert_eq!(state.bodies.len(), 1);
    Ok(())
}

#[test]
fn a_second_open_with_a_warm_cache_still_warns() -> TestResult {
    let dir = Scratch::new("warm")?;
    let path = dir.file("both.step", BOX_AND_FACE)?;
    let mut state = StudioState::blank();
    state.open_file(&path)?;
    state.open_file(&path)?;
    assert!(
        state
            .last_cache_stats
            .as_ref()
            .is_some_and(|s| s.cache_hits > 0)
    );
    assert!(toast(&state).contains(WARNING), "{}", toast(&state));
    Ok(())
}

#[test]
fn a_clean_file_shows_no_earlier_warning() -> TestResult {
    let dir = Scratch::new("clean")?;
    let warned = dir.file("both.step", BOX_AND_FACE)?;
    let clean = dir.file("puck.step", CLEAN)?;
    let mut state = StudioState::blank();
    state.open_file(&warned)?;
    assert!(toast(&state).contains(WARNING), "{}", toast(&state));
    state.open_file(&clean)?;
    assert!(!toast(&state).contains("arning"), "{}", toast(&state));
    Ok(())
}

#[test]
fn inserting_into_an_assembly_shows_the_warning() -> TestResult {
    let dir = Scratch::new("insert")?;
    let path = dir.file("both.step", BOX_AND_FACE)?;
    let mut state = StudioState::blank();
    state.assembly_insert_file(&path)?;
    assert!(toast(&state).contains(WARNING), "{}", toast(&state));
    Ok(())
}

async fn live_import(
    step: &str,
    name: &str,
) -> Result<(Value, String), Box<dyn std::error::Error>> {
    let dir = Scratch::new(name)?;
    dir.file("part.step", step)?;
    let (controller, mut rx) = LiveStudioController::channel();
    let mut state = StudioState::blank();
    state.live_controller = Some(controller.clone());
    let state = Arc::new(tokio::sync::Mutex::new(state));
    let pump_state = Arc::clone(&state);
    let pump = tokio::spawn(async move {
        while let Some(env) = rx.recv().await {
            let reply = pump_state
                .lock()
                .await
                .dispatch_action(&env.action)
                .map_err(|err| err.to_string());
            let _ = env.reply_tx.send(reply);
        }
    });
    let host = CalibrAxpHost::with_live_controller(blank_cst_document(), None, controller)?;
    let (sid, _) = host
        .open_ai_session(&dir.0, EnforcementTier::DevNone, None)
        .await?;
    let reply = host
        .run_tool(
            &sid,
            "calibr.io.import",
            json!({ "path": "part.step" }),
            false,
            None,
            Some(20_000),
        )
        .await?;
    assert_eq!(reply.status, Some(JobStatusProto::Exited { code: 0 }));
    pump.abort();
    let shown = toast(&*state.lock().await);
    Ok((reply.result.ok_or("no import result")?, shown))
}

#[tokio::test]
async fn live_import_returns_the_warning() -> TestResult {
    let (out, shown) = live_import(OPEN_FACE, "live-warn").await?;
    assert_eq!(out["live_synced"], json!(true));
    assert!(out["warnings"].to_string().contains(WARNING), "{out}");
    assert!(shown.contains(WARNING), "{shown}");
    Ok(())
}

#[tokio::test]
async fn live_import_counts_the_evaluated_bodies() -> TestResult {
    let (out, _) = live_import(BOX_AND_FACE, "live-count").await?;
    assert_eq!(out["imported_bodies"], json!(2), "{out}");
    Ok(())
}

#[test]
fn apply_cst_and_file_open_actions_return_the_warning() -> TestResult {
    let dir = Scratch::new("actions")?;
    let path = dir.file("open.step", OPEN_FACE)?;
    let mut state = StudioState::blank();
    let opened = state.dispatch_human_action(&StudioAction::DocOpen {
        path: path.display().to_string(),
    })?;
    assert!(opened.data["warnings"].to_string().contains(WARNING));
    let cst_source = state.history.doc.to_canonical_text();
    let mut other = StudioState::blank();
    let applied = other.dispatch_action(&StudioAction::DocApplyCst { cst_source })?;
    assert!(applied.data["warnings"].to_string().contains(WARNING));
    assert!(toast(&other).contains(WARNING), "{}", toast(&other));
    Ok(())
}

#[test]
fn a_view_only_open_returns_the_warning() -> TestResult {
    let dir = Scratch::new("view-only")?;
    let path = dir.file("view.step", TWO_AND_FACE)?;
    let clean = dir.file("clean.step", CLEAN)?;
    let mut state = StudioState::blank();
    let opened = state.dispatch_human_action(&StudioAction::DocOpen {
        path: path.display().to_string(),
    })?;
    assert!(state.view_only_source.is_some());
    assert!(
        opened.data["warnings"].to_string().contains(WARNING),
        "{}",
        opened.data
    );
    assert!(toast(&state).contains(WARNING), "{}", toast(&state));
    let again = state.dispatch_human_action(&StudioAction::DocOpen {
        path: clean.display().to_string(),
    })?;
    assert!(
        !again.data["warnings"].to_string().contains(WARNING),
        "{}",
        again.data
    );
    Ok(())
}

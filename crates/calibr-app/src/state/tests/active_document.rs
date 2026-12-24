//! App-hosted AXP tools must see the active document, or refuse.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use axp_proto::EnforcementTier;
use calibr::model::{BodyId, CstDocument, CstPatch, FeatureDecl, PatchOp};
use calibr_axp::{CalibrAxpHost, LiveStudioController, StudioAction};
use serde_json::{Value, json};

use crate::state::{PreparedLiveAction, StudioState, TurnOutcome, WorkspaceMode};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const OLD: &str = "(OLD PROGRAM)\n";

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Result<Self, std::io::Error> {
        let dir = std::env::temp_dir().join(format!("calibr_active_{}_{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir.canonicalize()?))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn block(side: f64, height: &str) -> Result<CstDocument, Box<dyn std::error::Error>> {
    let state = StudioState::blank();
    let points =
        format!("[[0 mm, 0 mm], [{side} mm, 0 mm], [{side} mm, {side} mm], [0 mm, {side} mm]]");
    let mut params = BTreeMap::new();
    params.insert("plane".to_string(), "xy".to_string());
    params.insert("points".to_string(), points);
    params.insert("distance".to_string(), height.to_string());
    let body = state.next_body_id();
    let mut feature = FeatureDecl::new(state.next_feature_id(), "extrude", "Block".to_string())
        .with_params(params);
    feature.body = Some(body);
    let mut doc = crate::document::blank_cst_document();
    doc.apply_patch(&CstPatch::new(vec![
        PatchOp::UpsertBody {
            id: body,
            name: "Block".into(),
        },
        PatchOp::InsertFeature {
            before: None,
            feature: Box::new(feature),
        },
    ]))?;
    Ok(doc)
}

fn big() -> Result<CstDocument, Box<dyn std::error::Error>> {
    block(200.0, "10 mm")
}

fn small() -> Result<CstDocument, Box<dyn std::error::Error>> {
    block(20.0, "10 mm")
}

fn failing() -> Result<CstDocument, Box<dyn std::error::Error>> {
    block(20.0, "0 mm")
}

fn hosted(doc: CstDocument) -> Result<(StudioState, Arc<CalibrAxpHost>), crate::error::AppError> {
    let mut state = StudioState::blank();
    state.set_cst_document(doc);
    let host = state.ensure_axp_host()?;
    Ok((state, host))
}

async fn run(
    host: &CalibrAxpHost,
    scratch: &Scratch,
    tool: &str,
    params: Value,
) -> Result<String, Box<dyn std::error::Error>> {
    let (session, _) = host
        .open_ai_session(scratch.0.clone(), EnforcementTier::DevNone, None)
        .await?;
    let reply = host
        .run_tool(&session, tool, params, false, None, Some(60_000))
        .await;
    let text = match reply {
        Ok(job) => serde_json::to_string(&job)?,
        Err(err) => format!("ERR {err}"),
    };
    host.close_session(&session)?;
    Ok(text)
}

/// Returns the width of the exported bounding box, or `None` when the export wrote nothing.
async fn width(
    host: &CalibrAxpHost,
    scratch: &Scratch,
) -> Result<Option<f64>, Box<dyn std::error::Error>> {
    let out = scratch.0.join("w.stl");
    let _ = std::fs::remove_file(&out);
    let params = json!({ "format": "stl", "path": "w.stl" });
    let reply = run(host, scratch, "calibr.io.export", params).await?;
    if !out.exists() {
        return Ok(None);
    }
    let value: Value = serde_json::from_str(&reply)?;
    Ok(find(&value, "bbox_mm").and_then(|bbox| bbox[0].as_f64()))
}

fn find<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => map
            .get(key)
            .or_else(|| map.values().find_map(|v| find(v, key))),
        Value::Array(items) => items.iter().find_map(|v| find(v, key)),
        _ => None,
    }
}

async fn assert_cam_refuses(host: &CalibrAxpHost, scratch: &Scratch) -> TestResult {
    let out = scratch.0.join("o.nc");
    std::fs::write(&out, OLD)?;
    let reply = run(
        host,
        scratch,
        "calibr.cam.generate",
        json!({ "path": "o.nc" }),
    )
    .await?;
    assert_eq!(std::fs::read_to_string(&out)?, OLD, "{reply}");
    assert_eq!(width(host, scratch).await?, None);
    Ok(())
}

async fn assert_sees(
    state: &StudioState,
    host: &CalibrAxpHost,
    scratch: &Scratch,
    side: f64,
) -> TestResult {
    assert_eq!(
        host.current_cst_source().await,
        state.history.doc.to_canonical_text()
    );
    assert_eq!(width(host, scratch).await?, Some(side));
    Ok(())
}

#[tokio::test]
async fn tools_follow_every_tab_operation() -> TestResult {
    let scratch = Scratch::new("tabs")?;
    let (mut state, host) = hosted(big()?)?;
    assert_sees(&state, &host, &scratch, 200.0).await?;
    state.new_document_tab();
    assert_cam_refuses(&host, &scratch).await?;
    state.set_cst_document(small()?);
    assert_sees(&state, &host, &scratch, 20.0).await?;
    assert!(state.switch_document_tab(0));
    assert_sees(&state, &host, &scratch, 200.0).await?;
    assert!(state.switch_document_tab(1));
    assert_sees(&state, &host, &scratch, 20.0).await?;
    assert!(state.switch_document_tab(0));
    assert!(state.close_document_tab_force(0));
    assert_sees(&state, &host, &scratch, 20.0).await?;
    state.new_document_tab();
    state.set_cst_document(big()?);
    assert!(state.close_document_tab_force(0));
    assert_sees(&state, &host, &scratch, 200.0).await?;
    Ok(())
}

#[tokio::test]
async fn tools_follow_replacement_in_the_same_tab() -> TestResult {
    let scratch = Scratch::new("replace")?;
    let path = scratch.0.join("small.calibr");
    std::fs::write(&path, small()?.to_canonical_text())?;
    let (mut state, host) = hosted(big()?)?;
    state.open_file(&path)?;
    assert_sees(&state, &host, &scratch, 20.0).await?;
    state.create_new_document_for_mode(WorkspaceMode::Cam);
    assert_cam_refuses(&host, &scratch).await?;
    state.set_cst_document(big()?);
    state.sync_document_from_assistant_cst(&small()?.to_canonical_text())?;
    assert_sees(&state, &host, &scratch, 20.0).await?;
    state.undo()?;
    assert_sees(&state, &host, &scratch, 200.0).await?;
    state.redo()?;
    assert_sees(&state, &host, &scratch, 20.0).await?;
    state.sync_document_from_assistant_cst(
        &crate::document::blank_cst_document().to_canonical_text(),
    )?;
    assert_cam_refuses(&host, &scratch).await?;
    state.open_file(&path)?;
    let renamed = small()?.to_canonical_text().replace("Block", "Brick");
    state.set_cst_document(CstDocument::parse(&renamed)?);
    assert_eq!(host.current_cst_source().await, renamed);
    Ok(())
}

#[tokio::test]
async fn empty_and_failed_documents_refuse() -> TestResult {
    let scratch = Scratch::new("failed")?;
    let (mut state, host) = hosted(big()?)?;
    state.set_cst_document(failing()?);
    assert_cam_refuses(&host, &scratch).await?;

    let path = scratch.0.join("failing.calibr");
    std::fs::write(&path, failing()?.to_canonical_text())?;
    state.set_cst_document(big()?);
    let _ = state.open_file(&path);
    assert_cam_refuses(&host, &scratch).await?;

    state.set_cst_document(big()?);
    let feature = state.history.doc.features()[0].id;
    state.apply_cst_patch(CstPatch::single(PatchOp::RemoveFeature(feature)), "Delete")?;
    assert_cam_refuses(&host, &scratch).await?;
    state.undo()?;
    assert_sees(&state, &host, &scratch, 200.0).await?;

    let mut zero = state.history.doc.features()[0].clone();
    zero.params.insert("distance".into(), "0 mm".into());
    let replace = CstPatch::new(vec![
        PatchOp::RemoveFeature(zero.id),
        PatchOp::InsertFeature {
            before: None,
            feature: Box::new(zero),
        },
    ]);
    assert!(state.apply_cst_patch(replace, "Break").is_err());
    assert_cam_refuses(&host, &scratch).await?;
    state.undo()?;
    assert_sees(&state, &host, &scratch, 200.0).await?;
    assert!(state.redo().is_err());
    assert_cam_refuses(&host, &scratch).await?;

    state.set_cst_document(big()?);
    assert!(
        state
            .sync_document_from_assistant_cst(&failing()?.to_canonical_text())
            .is_err()
    );
    assert_sees(&state, &host, &scratch, 200.0).await?;
    Ok(())
}

#[tokio::test]
async fn engine_state_of_one_document_does_not_reach_another() -> TestResult {
    let scratch = Scratch::new("engine_state")?;
    let (mut state, host) = hosted(big()?)?;
    let body = state.history.doc.features()[0].body.unwrap_or(BodyId(1));
    let assign = json!({ "preset": "aluminum", "body_id": body.0 });
    run(&host, &scratch, "calibr.material.assign", assign).await?;
    let param = json!({ "name": "leak", "value": "1 mm" });
    run(&host, &scratch, "calibr.param.set", param).await?;
    run(&host, &scratch, "calibr.drawing.generate", json!({})).await?;
    assert!(host.engine().current_cst_source().await.contains("leak"));

    state.new_document_tab();
    state.set_cst_document(small()?);
    let reply = run(&host, &scratch, "calibr.doc.undo", json!({})).await?;
    assert!(reply.contains("no committed edits"), "{reply}");
    assert_sees(&state, &host, &scratch, 20.0).await?;
    Ok(())
}

#[test]
fn a_turn_result_stays_with_its_document() -> TestResult {
    let edited = block(30.0, "10 mm")?.to_canonical_text();
    let (mut state, _host) = hosted(big()?)?;
    state.begin_assistant_turn();
    assert_eq!(
        state.finish_assistant_turn(Some(&edited))?,
        TurnOutcome::Applied(true)
    );

    state.set_cst_document(big()?);
    state.new_document_tab();
    state.set_cst_document(small()?);
    let second = state.history.doc.to_canonical_text();
    for round_trip in [false, true] {
        state.begin_assistant_turn();
        assert!(state.switch_document_tab(0));
        if round_trip {
            assert!(state.switch_document_tab(1));
        }
        let shown = state.history.doc.to_canonical_text();
        assert_eq!(
            state.finish_assistant_turn(Some(&edited))?,
            TurnOutcome::Dropped
        );
        assert_eq!(state.history.doc.to_canonical_text(), shown);
        if !round_trip {
            assert!(state.switch_document_tab(1));
        }
        assert_eq!(state.history.doc.to_canonical_text(), second);
    }

    state.begin_assistant_turn();
    state.open_sample("mounting-bracket")?;
    assert_eq!(
        state.finish_assistant_turn(Some(&edited))?,
        TurnOutcome::Dropped
    );

    state.set_cst_document(big()?);
    state.begin_assistant_turn();
    let by_hand = block(40.0, "10 mm")?;
    let feature = by_hand.features()[0].clone();
    state.apply_cst_patch(
        CstPatch::new(vec![
            PatchOp::RemoveFeature(state.history.doc.features()[0].id),
            PatchOp::InsertFeature {
                before: None,
                feature: Box::new(feature),
            },
        ]),
        "Hand edit",
    )?;
    assert_eq!(
        state.finish_assistant_turn(Some(&edited))?,
        TurnOutcome::Dropped
    );
    Ok(())
}

#[tokio::test]
async fn a_stale_turn_writes_nothing_and_reads_the_active_document() -> TestResult {
    let scratch = Scratch::new("stale_turn")?;
    let (mut state, host) = hosted(big()?)?;
    state.begin_assistant_turn();
    state.new_document_tab();
    state.set_cst_document(small()?);
    let shown = state.history.doc.to_canonical_text();
    let body = state.history.doc.features()[0].body.unwrap_or(BodyId(1));
    for (tool, params) in [
        (
            "calibr.param.set",
            json!({ "name": "leak", "value": "1 mm" }),
        ),
        (
            "calibr.io.export",
            json!({ "format": "stl", "path": "w.stl" }),
        ),
        ("calibr.cam.generate", json!({ "path": "o.nc" })),
        ("calibr.doc.undo", json!({})),
        (
            "calibr.material.assign",
            json!({ "preset": "aluminum", "body_id": body.0 }),
        ),
        ("calibr.review.tooling", json!({ "export_step": true })),
    ] {
        let reply = run(&host, &scratch, tool, params).await?;
        assert!(reply.contains("changed after this turn"), "{tool}: {reply}");
    }
    assert_eq!(std::fs::read_dir(&scratch.0)?.count(), 0);
    assert_eq!(host.current_cst_source().await, shown);
    let reply = run(&host, &scratch, "calibr.doc.history", json!({})).await?;
    assert!(!reply.contains("changed after this turn"), "{reply}");

    state.finish_assistant_turn(None)?;
    assert_sees(&state, &host, &scratch, 20.0).await?;
    Ok(())
}

#[tokio::test]
async fn a_live_action_queued_before_a_switch_is_refused() -> TestResult {
    let (controller, mut queue) = LiveStudioController::channel();
    let mut state = StudioState::blank();
    state.live_controller = Some(controller);
    state.set_cst_document(big()?);
    let host = state.ensure_axp_host()?;
    let engine_controller = host.engine().live_controller().ok_or("no controller")?;
    let call = tokio::spawn(async move { engine_controller.dispatch(StudioAction::DocUndo).await });
    let envelope = queue.recv().await.ok_or("no envelope")?;
    state.new_document_tab();
    state.set_cst_document(small()?);
    let prepared = state.prepare_live_envelope(envelope.started_on, &envelope.action);
    let PreparedLiveAction::Immediate(reply) = prepared else {
        return Err("offloaded".into());
    };
    assert!(reply.is_err_and(|e| e.contains("changed after this call")));
    call.abort();

    state.begin_assistant_turn();
    let turn = host.engine().live_controller().ok_or("no controller")?;
    let reset = tokio::spawn(async move { turn.dispatch(StudioAction::DocReset).await });
    let envelope = queue.recv().await.ok_or("no envelope")?;
    let _ = state.prepare_live_envelope(envelope.started_on, &envelope.action);
    assert!(!host.engine().turn_is_stale(), "the turn's own reset");
    state.new_document_tab();
    assert!(host.engine().turn_is_stale());
    reset.abort();
    Ok(())
}

#[test]
fn live_cam_refuses_after_a_failed_rebuild() -> TestResult {
    let mut state = StudioState::blank();
    state.set_cst_document(big()?);
    let mut zero = state.history.doc.features()[0].clone();
    zero.params.insert("distance".into(), "0 mm".into());
    let replace = CstPatch::new(vec![
        PatchOp::RemoveFeature(zero.id),
        PatchOp::InsertFeature {
            before: None,
            feature: Box::new(zero),
        },
    ]);
    assert!(state.apply_cst_patch(replace, "Break").is_err());
    let action = StudioAction::CamGenerate {
        tool_diameter_mm: None,
        stepdown_mm: None,
        feed_mm_min: None,
        output_path: None,
    };
    let PreparedLiveAction::Immediate(reply) = state.prepare_live_envelope(None, &action) else {
        return Err("queued a job for a failed document".into());
    };
    assert!(reply.is_err());
    Ok(())
}

fn export_stl(state: &mut StudioState, path: &std::path::Path) {
    let action = StudioAction::ExportExecute {
        format: "stl".into(),
        path: path.display().to_string(),
        allow_volume_mismatch: false,
    };
    let _ = state.dispatch_action(&action);
}

fn exported_width(
    state: &mut StudioState,
    scratch: &Scratch,
    name: &str,
) -> Result<Option<f32>, Box<dyn std::error::Error>> {
    let out = scratch.0.join(name);
    export_stl(state, &out);
    let Ok(bytes) = std::fs::read(&out) else {
        return Ok(None);
    };
    let _ = std::fs::remove_file(&out);
    let mut max: Option<f32> = None;
    for triangle in bytes.get(84..).unwrap_or_default().as_chunks::<50>().0 {
        for vertex in 0..3 {
            let at = 12 + vertex * 12;
            let x = f32::from_le_bytes([
                triangle[at],
                triangle[at + 1],
                triangle[at + 2],
                triangle[at + 3],
            ]);
            max = Some(max.map_or(x, |m| m.max(x)));
        }
    }
    Ok(max)
}

fn assert_no_geometry(state: &mut StudioState, scratch: &Scratch, case: &str) -> TestResult {
    assert!(state.scene.bodies.is_empty(), "{case}: scene bodies");
    assert!(state.bodies.is_empty(), "{case}: body rows");
    assert!(state.scene.drawing_sheet.is_none(), "{case}: drawing");
    assert!(
        state
            .paper_sheets
            .iter()
            .all(|s| s.resolved_sheet.is_none() && s.cached_render.is_none()),
        "{case}: cached sheets"
    );
    assert!(state.assembly_components.is_empty(), "{case}: components");
    assert_eq!(exported_width(state, scratch, "g.stl")?, None, "{case}");
    assert!(state.rebuild_active_drawing_sheet().is_err(), "{case}");
    Ok(())
}

#[test]
fn a_failed_or_empty_document_has_no_bodies_of_an_earlier_one() -> TestResult {
    let scratch = Scratch::new("bodies")?;
    let failing_path = scratch.0.join("failing.calibr");
    std::fs::write(&failing_path, failing()?.to_canonical_text())?;
    let blank_path = scratch.0.join("blank.calibr");
    std::fs::write(
        &blank_path,
        crate::document::blank_cst_document().to_canonical_text(),
    )?;
    let drawn = || -> Result<StudioState, Box<dyn std::error::Error>> {
        let mut state = StudioState::blank();
        state.set_cst_document(big()?);
        state.rebuild_active_drawing_sheet()?;
        Ok(state)
    };

    let mut state = drawn()?;
    assert_eq!(exported_width(&mut state, &scratch, "a.stl")?, Some(200.0));
    state.set_cst_document(failing()?);
    assert_no_geometry(&mut state, &scratch, "set failing")?;

    for path in [&failing_path, &blank_path] {
        let mut state = drawn()?;
        let _ = state.open_file(path);
        assert_no_geometry(&mut state, &scratch, "open")?;
    }

    let mut state = drawn()?;
    let mut zero = state.history.doc.features()[0].clone();
    zero.params.insert("distance".into(), "0 mm".into());
    let id = zero.id;
    let replace = CstPatch::new(vec![
        PatchOp::RemoveFeature(id),
        PatchOp::InsertFeature {
            before: None,
            feature: Box::new(zero),
        },
    ]);
    assert!(state.apply_cst_patch(replace, "Break").is_err());
    assert_no_geometry(&mut state, &scratch, "failed patch")?;
    state.apply_cst_patch(CstPatch::single(PatchOp::RemoveFeature(id)), "Delete")?;
    assert!(state.features.is_empty());
    assert_no_geometry(&mut state, &scratch, "delete after failure")?;
    Ok(())
}

#[test]
fn a_replacement_drops_the_previous_components_and_meshes() -> TestResult {
    let scratch = Scratch::new("parts")?;
    let mesh_path = scratch.0.join("m.stl");
    let mut source = StudioState::blank();
    source.set_cst_document(big()?);
    export_stl(&mut source, &mesh_path);

    let mut state = StudioState::blank();
    state.open_file(&mesh_path)?;
    assert!(!state.mesh_bodies.is_empty());
    state.set_cst_document(failing()?);
    assert!(state.mesh_bodies.is_empty());
    assert_no_geometry(&mut state, &scratch, "mesh then failing")?;

    state.set_cst_document(big()?);
    state.insert_hardware_fastener("ISO 4762 SHCS", "M8", 20.0)?;
    assert!(!state.assembly_components.is_empty());
    state.set_cst_document(failing()?);
    assert_no_geometry(&mut state, &scratch, "component then failing")?;
    Ok(())
}

#[test]
fn a_rejected_assistant_edit_keeps_the_active_bodies() -> TestResult {
    let scratch = Scratch::new("rollback")?;
    let mut state = StudioState::blank();
    state.set_cst_document(big()?);
    assert!(
        state
            .sync_document_from_assistant_cst(&failing()?.to_canonical_text())
            .is_err()
    );
    assert_eq!(state.bodies.len(), 1);
    assert_eq!(exported_width(&mut state, &scratch, "r.stl")?, Some(200.0));
    Ok(())
}

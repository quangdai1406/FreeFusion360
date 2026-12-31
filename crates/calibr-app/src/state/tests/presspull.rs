//! Push/pull drag preview: deferred rebuilds, one job in flight, and stale-result discard.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use cadr::brep::TessellationLod;
use calibr::features::{EvaluatorConfig, evaluate_document_with_store};
use calibr::model::{BodyId, ModelStore};
use calibr::view::{CadScene, DisplayMaterial, GizmoKind, SceneBody};

use crate::error::AppError;
use crate::scenes::default_launch_state;
use crate::state::gizmo::build_gizmo_patch_with;
use crate::state::gizmo_preview::{
    PREVIEW_STORE_CONFIG, PreviewRequest, PreviewStep, open_preview_store, rebuild_drag_preview,
    rebuilds_on_current_thread,
};
use crate::state::{FeatureBuilderKind, GizmoMove, StudioState, ViewportLiveSlice};

type Bodies = BTreeMap<BodyId, SceneBody>;

fn push_pull_live(state: &mut StudioState) -> Result<ViewportLiveSlice, AppError> {
    let _ = state.evaluate_and_sync_scene()?;
    state.start_gizmo_drag_for_handle(1, GizmoKind::PushPullArrow, [400.0, 400.0]);
    let live = ViewportLiveSlice::new(state);
    live.reset_from_state(state);
    live.seed_gizmo_context_from_state(state);
    Ok(live)
}

fn request_move(live: &ViewportLiveSlice, screen_y: f64) -> Result<PreviewRequest, AppError> {
    match live.move_gizmo_drag_live(400.0, screen_y) {
        GizmoMove::Rebuild(request) => Ok(*request),
        _ => Err(AppError::Render(
            "push/pull move must hand back a preview rebuild".to_owned(),
        )),
    }
}

fn rebuilt(request: &PreviewRequest, store: Option<&ModelStore>) -> Result<Bodies, AppError> {
    rebuild_drag_preview(&request.drag, &request.ctx, store)
        .ok_or_else(|| AppError::Render("push/pull preview rebuild failed".to_owned()))
}

fn mesh_signature(body: &SceneBody) -> (usize, f64, f64) {
    (
        body.mesh.welded_triangles.len(),
        body.mesh.signed_volume(),
        body.mesh.surface_area(),
    )
}

fn assert_same_mesh(a: &SceneBody, b: &SceneBody) -> Result<(), AppError> {
    let (ta, va, aa) = mesh_signature(a);
    let (tb, vb, ab) = mesh_signature(b);
    assert_eq!(ta, tb, "triangle count");
    assert!((va - vb).abs() < 1e-6, "volume {va} vs {vb}");
    assert!((aa - ab).abs() < 1e-6, "area {aa} vs {ab}");
    Ok(())
}

fn preview_count(live: &ViewportLiveSlice) -> usize {
    live.snapshot_delta_for_bridge()
        .and_then(|delta| delta.preview_bodies)
        .map_or(0, |bodies| bodies.len())
}

#[test]
fn press_pull_move_defers_rebuild_and_updates_delta_and_label_now() -> Result<(), AppError> {
    let mut state = StudioState::default();
    let live = push_pull_live(&mut state)?;
    let before = rebuilds_on_current_thread();
    let request = request_move(&live, 320.0)?;
    assert_eq!(
        rebuilds_on_current_thread(),
        before,
        "a pointer move must not rebuild the document on the UI thread"
    );
    assert!(request.drag.current_delta_mm > 1.0);
    assert!(
        live.gizmo_dim_label()
            .is_some_and(|label| label.ends_with(" mm"))
    );
    live.flush_to_state(&mut state);
    let live_delta = state
        .active_gizmo_drag
        .as_ref()
        .map(|drag| drag.current_delta_mm);
    assert_eq!(live_delta, Some(request.drag.current_delta_mm));
    Ok(())
}

#[test]
fn press_pull_held_job_skips_intermediate_distances_and_runs_one_follow_up() -> Result<(), AppError>
{
    let mut state = StudioState::default();
    let live = push_pull_live(&mut state)?;
    let first = request_move(&live, 320.0)?;
    let job = live
        .request_preview_job(first)
        .ok_or_else(|| AppError::Render("first job must start".to_owned()))?;
    let mut newest = 0.0;
    for i in 1..=30_u32 {
        let request = request_move(&live, 320.0 - f64::from(i) * 0.5)?;
        newest = request.drag.current_delta_mm;
        assert!(
            live.request_preview_job(request).is_none(),
            "no second job may start while one is in flight"
        );
    }
    let PreviewStep::Next(follow) = live.finish_preview_job(job.id, job.request.token, None, None)
    else {
        return Err(AppError::Render("expected one follow-up job".to_owned()));
    };
    assert!((follow.request.drag.current_delta_mm - newest).abs() < 1e-9);
    assert!(matches!(
        live.finish_preview_job(follow.id, follow.request.token, None, None),
        PreviewStep::Idle
    ));
    Ok(())
}

#[test]
fn press_pull_results_of_an_ended_or_replaced_drag_are_discarded() -> Result<(), AppError> {
    let mut state = StudioState::default();
    let live = push_pull_live(&mut state)?;
    let request_a = request_move(&live, 320.0)?;
    let job_a = live
        .request_preview_job(request_a.clone())
        .ok_or_else(|| AppError::Render("drag A job must start".to_owned()))?;
    let bodies_a = rebuilt(&request_a, None)?;
    assert!(state.cancel_gizmo_drag());
    live.reset_from_state(&state);
    assert!(matches!(
        live.finish_preview_job(job_a.id, job_a.request.token, None, Some(bodies_a.clone())),
        PreviewStep::Idle
    ));
    assert_eq!(
        preview_count(&live),
        0,
        "an Esc-ended drag keeps no preview"
    );

    state.start_gizmo_drag_for_handle(1, GizmoKind::PushPullArrow, [400.0, 400.0]);
    live.reset_from_state(&state);
    live.seed_gizmo_context_from_state(&state);
    let request_b = request_move(&live, 360.0)?;
    let job_b = live
        .request_preview_job(request_b.clone())
        .ok_or_else(|| AppError::Render("drag B must get its own job".to_owned()))?;
    assert!(matches!(
        live.finish_preview_job(job_a.id, job_a.request.token, None, Some(bodies_a)),
        PreviewStep::Idle
    ));
    assert_eq!(preview_count(&live), 0, "drag A must not show in drag B");

    state.bump_scene_revision();
    live.sync_from_state_if_needed(&state);
    let bodies_b = rebuilt(&request_b, None)?;
    assert!(matches!(
        live.finish_preview_job(job_b.id, job_b.request.token, None, Some(bodies_b)),
        PreviewStep::Idle
    ));
    assert_eq!(
        preview_count(&live),
        0,
        "a model change mid-drag discards the result"
    );
    Ok(())
}

#[test]
fn press_pull_failed_job_keeps_the_slot_free_for_the_next_good_distance() -> Result<(), AppError> {
    let mut state = StudioState::default();
    let live = push_pull_live(&mut state)?;
    let first = request_move(&live, 320.0)?;
    let job = live
        .request_preview_job(first)
        .ok_or_else(|| AppError::Render("first job must start".to_owned()))?;
    assert!(matches!(
        live.finish_preview_job(job.id, job.request.token, None, None),
        PreviewStep::Idle
    ));
    let second = request_move(&live, 300.0)?;
    let job2 = live
        .request_preview_job(second.clone())
        .ok_or_else(|| AppError::Render("next distance must get a job".to_owned()))?;
    let bodies = rebuilt(&second, None)?;
    assert!(matches!(
        live.finish_preview_job(job2.id, job2.request.token, None, Some(bodies)),
        PreviewStep::Published
    ));
    assert!(preview_count(&live) > 0, "the good distance must preview");
    Ok(())
}

#[test]
fn press_pull_abandoned_job_frees_the_slot() -> Result<(), AppError> {
    let mut state = StudioState::default();
    let live = push_pull_live(&mut state)?;
    let job = live
        .request_preview_job(request_move(&live, 320.0)?)
        .ok_or_else(|| AppError::Render("first job must start".to_owned()))?;
    live.abandon_preview_job(job.id);
    assert!(
        live.request_preview_job(request_move(&live, 300.0)?)
            .is_some(),
        "a dropped worker must not leave the slot busy"
    );
    Ok(())
}

#[test]
fn press_pull_published_preview_matches_a_plain_rebuild_of_the_last_distance()
-> Result<(), AppError> {
    let mut state = StudioState::default();
    let live = push_pull_live(&mut state)?;
    let revision_before = live.revision();
    let request = request_move(&live, 300.0)?;
    let job = live
        .request_preview_job(request.clone())
        .ok_or_else(|| AppError::Render("job must start".to_owned()))?;
    let published = rebuilt(&request, None)?;
    assert!(matches!(
        live.finish_preview_job(job.id, job.request.token, None, Some(published)),
        PreviewStep::Published
    ));
    assert!(
        live.revision() > revision_before,
        "publish must bump the revision"
    );
    let sync = push_pull_live(&mut StudioState::default())?;
    let _ = sync.update_gizmo_drag_live(400.0, 300.0);
    let delta = live
        .snapshot_delta_for_bridge()
        .and_then(|d| d.preview_bodies)
        .ok_or_else(|| AppError::Render("preview must be staged".to_owned()))?;
    let plain = sync
        .snapshot_delta_for_bridge()
        .and_then(|d| d.preview_bodies)
        .ok_or_else(|| AppError::Render("sync preview must be staged".to_owned()))?;
    assert_eq!(delta.len(), plain.len());
    for (bid, body) in &delta {
        let other = plain
            .get(bid)
            .ok_or_else(|| AppError::Render("body set differs".to_owned()))?;
        assert_same_mesh(body, other)?;
    }
    Ok(())
}

#[test]
fn press_pull_cached_preview_equals_uncached_at_each_distance() -> Result<(), AppError> {
    let mut state = StudioState::default();
    let live = push_pull_live(&mut state)?;
    let preview = open_preview_store()
        .ok_or_else(|| AppError::Render("preview store must open".to_owned()))?;
    let model = Arc::clone(&preview.model);
    for y in [320.0, 300.0, 320.0] {
        let request = request_move(&live, y)?;
        let cached = rebuilt(&request, Some(&model))?;
        let plain = rebuilt(&request, None)?;
        assert_eq!(cached.len(), plain.len());
        for (bid, body) in &cached {
            let other = plain
                .get(bid)
                .ok_or_else(|| AppError::Render("body set differs".to_owned()))?;
            assert_same_mesh(body, other)?;
            assert_eq!(body.material.base_rgb, other.material.base_rgb);
        }
    }
    Ok(())
}

#[test]
fn press_pull_preview_store_stays_within_its_bounds() -> Result<(), AppError> {
    let mut state = StudioState::default();
    let live = push_pull_live(&mut state)?;
    let preview = open_preview_store()
        .ok_or_else(|| AppError::Render("preview store must open".to_owned()))?;
    let model = Arc::clone(&preview.model);
    let session_before = state
        .ensure_cache_store()
        .and_then(|store| store.checkpoint_count().ok());
    for i in 0..300_u32 {
        let request = request_move(&live, 320.0 - f64::from(i) * 0.37)?;
        let _ = rebuilt(&request, Some(&model))?;
    }
    let count = model
        .checkpoint_count()
        .map_err(|e| AppError::Render(e.to_string()))?;
    let bytes = model
        .checkpoint_total_bytes()
        .map_err(|e| AppError::Render(e.to_string()))?;
    assert!(count <= PREVIEW_STORE_CONFIG.max_checkpoint_entries);
    assert!(bytes <= PREVIEW_STORE_CONFIG.max_checkpoint_bytes);
    let session_after = state
        .ensure_cache_store()
        .and_then(|store| store.checkpoint_count().ok());
    assert_eq!(session_before, session_after, "session cache must not grow");
    Ok(())
}

/// Times the evaluation and the mesh and tessellation steps of one rebuild, in milliseconds.
fn split_rebuild(
    request: &PreviewRequest,
    store: Option<&ModelStore>,
) -> Result<(f64, f64), AppError> {
    let ctx = &request.ctx;
    let t0 = Instant::now();
    let (patch, _) = build_gizmo_patch_with(
        &request.drag,
        &request.drag.base_cst,
        ctx.next_fid,
        ctx.deps.clone(),
        ctx.before,
        ctx.resolved_face_anchor.as_deref(),
        ctx.resolved_edge_midpoint,
        ctx.pull_direction,
    )
    .ok_or_else(|| AppError::Render("no gizmo patch".to_owned()))?;
    let mut doc = request.drag.base_cst.clone();
    doc.apply_patch(&patch)
        .map_err(|e| AppError::Render(e.to_string()))?;
    let cfg = EvaluatorConfig::default();
    let eval = match store {
        Some(store) => {
            evaluate_document_with_store(
                &doc,
                ctx.active_config_id,
                &ctx.active_sketches,
                store,
                &cfg,
            )
            .map_err(|e| AppError::Render(e.to_string()))?
            .0
        }
        None => calibr::features::evaluate_document(
            &doc,
            ctx.active_config_id,
            &ctx.active_sketches,
            &cfg,
        )
        .map_err(|e| AppError::Render(e.to_string()))?,
    };
    let eval_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let t1 = Instant::now();
    let mut scene = CadScene::default();
    for (&bid, body) in &eval.bodies {
        let mat = ctx
            .base_materials
            .get(&bid)
            .copied()
            .unwrap_or_else(DisplayMaterial::aluminum);
        let _ = scene.add_solid(
            bid,
            body.name.clone(),
            &body.solid.model,
            body.solid.solid,
            TessellationLod::Drag,
            mat,
        );
    }
    Ok((eval_ms, t1.elapsed().as_secs_f64() * 1000.0))
}

#[test]
#[ignore = "measurement only: run with --ignored --nocapture"]
fn press_pull_measure_one_move_on_the_demo_bracket() -> Result<(), AppError> {
    let mut state = default_launch_state();
    let _ = state.evaluate_and_sync_scene()?;
    let body = state
        .scene
        .bodies
        .keys()
        .next()
        .copied()
        .ok_or_else(|| AppError::Render("bracket has no body".to_owned()))?;
    state.select_body(body.0, false)?;
    state.refresh_gizmo_handles();
    let handle = state
        .active_gizmo_handles
        .iter()
        .find(|h| h.kind == GizmoKind::PushPullArrow)
        .copied()
        .ok_or_else(|| {
            AppError::Render(format!(
                "bracket shows no Push/Pull handle; kinds: {:?}",
                state
                    .active_gizmo_handles
                    .iter()
                    .map(|h| h.kind)
                    .collect::<Vec<_>>()
            ))
        })?;
    state.start_gizmo_drag_for_handle(handle.id, GizmoKind::PushPullArrow, [400.0, 400.0]);
    let live = ViewportLiveSlice::new(&state);
    live.reset_from_state(&state);
    live.seed_gizmo_context_from_state(&state);
    let preview = open_preview_store().ok_or_else(|| AppError::Render("no store".to_owned()))?;
    let mut first = None;
    for i in 0..6_u32 {
        let y = 340.0 - f64::from(i) * 4.0;
        let request = request_move(&live, y)?;
        let (eval_u, mesh_u) = split_rebuild(&request, None)?;
        let t = Instant::now();
        let _ = rebuilt(&request, Some(&preview.model))?;
        let cold_total = t.elapsed().as_secs_f64() * 1000.0;
        eprintln!(
            "MEASURE_BRACKET y={y} uncached_eval_ms={eval_u:.2} uncached_mesh_ms={mesh_u:.2} store_cold_total_ms={cold_total:.2}"
        );
        first.get_or_insert(request);
    }
    if let Some(back) = first {
        for _ in 0..2 {
            let t = Instant::now();
            let _ = rebuilt(&back, Some(&preview.model))?;
            eprintln!(
                "MEASURE_BRACKET return_to_first store_warm_total_ms={:.2}",
                t.elapsed().as_secs_f64() * 1000.0
            );
        }
    }
    Ok(())
}

#[test]
fn press_pull_feature_builder_move_applies_at_once_without_a_job() -> Result<(), AppError> {
    let mut state = StudioState::default();
    let _ = state.evaluate_and_sync_scene()?;
    state.open_feature_builder(FeatureBuilderKind::Chamfer);
    let handle = *state
        .active_gizmo_handles
        .first()
        .ok_or_else(|| AppError::Render("missing Chamfer handle".to_owned()))?;
    state.start_gizmo_drag_for_handle(handle.id, handle.kind, [400.0, 400.0]);
    let live = ViewportLiveSlice::new(&state);
    live.reset_from_state(&state);
    live.seed_gizmo_context_from_state(&state);
    let revision = live.revision();
    assert!(
        matches!(live.move_gizmo_drag_live(400.0, 340.0), GizmoMove::Applied),
        "a Feature Builder move is applied on the calling thread"
    );
    assert!(
        live.revision() > revision,
        "the move must publish its label"
    );
    assert!(live.gizmo_dim_label().is_some());
    assert!(
        !live.preview_job_in_flight(),
        "no preview job for a Feature Builder move"
    );
    Ok(())
}

#[test]
fn press_pull_explode_move_applies_at_once_without_a_job() -> Result<(), AppError> {
    let shot = crate::scenes::all_shots()?
        .into_iter()
        .find(|s| s.id == "A10_dark_assembly")
        .ok_or_else(|| AppError::Render("missing A10_dark_assembly".to_owned()))?;
    let mut state = shot.state;
    state.open_explode_panel();
    let handle = *state
        .active_gizmo_handles
        .first()
        .ok_or_else(|| AppError::Render("missing explode handle".to_owned()))?;
    state.start_gizmo_drag_for_handle(handle.id, handle.kind, [400.0, 400.0]);
    let live = ViewportLiveSlice::new(&state);
    live.reset_from_state(&state);
    live.seed_gizmo_context_from_state(&state);
    assert!(
        matches!(live.move_gizmo_drag_live(400.0, 340.0), GizmoMove::Applied),
        "an explode move moves one body on the calling thread"
    );
    assert!(
        !live.preview_job_in_flight(),
        "no preview job for an explode move"
    );
    assert!(
        preview_count(&live) > 0,
        "the moved body is staged for the bridge at once"
    );
    Ok(())
}

#[test]
fn press_pull_layout_change_drops_the_result() -> Result<(), AppError> {
    let mut state = StudioState::default();
    let live = push_pull_live(&mut state)?;
    let request = request_move(&live, 320.0)?;
    let bodies = rebuilt(&request, None)?;
    let job = live
        .request_preview_job(request)
        .ok_or_else(|| AppError::Render("job must start".to_owned()))?;
    state.bump_layout_revision();
    live.sync_from_state_if_needed(&state);
    assert!(matches!(
        live.finish_preview_job(job.id, job.request.token, None, Some(bodies)),
        PreviewStep::Idle
    ));
    assert_eq!(
        preview_count(&live),
        0,
        "a workspace or tab change keeps no preview"
    );
    Ok(())
}

#[test]
fn press_pull_finished_result_publishes_while_a_newer_distance_waits() -> Result<(), AppError> {
    let mut state = StudioState::default();
    let live = push_pull_live(&mut state)?;
    let first = request_move(&live, 320.0)?;
    let job = live
        .request_preview_job(first.clone())
        .ok_or_else(|| AppError::Render("first job must start".to_owned()))?;
    let finished = rebuilt(&first, None)?;
    let newer = request_move(&live, 300.0)?;
    let newer_delta = newer.drag.current_delta_mm;
    assert!(
        live.request_preview_job(newer).is_none(),
        "a newer distance waits behind the job in flight"
    );
    let PreviewStep::Next(follow) =
        live.finish_preview_job(job.id, job.request.token, None, Some(finished))
    else {
        return Err(AppError::Render("expected a follow-up job".to_owned()));
    };
    assert!(
        preview_count(&live) > 0,
        "the finished distance must show while the newer one waits"
    );
    assert!((follow.request.drag.current_delta_mm - newer_delta).abs() < 1e-9);
    Ok(())
}

#[test]
fn press_pull_undo_during_a_held_job_drops_its_result() -> Result<(), AppError> {
    let mut state = StudioState::default();
    let live = push_pull_live(&mut state)?;
    live.move_gizmo_drag_live(400.0, 300.0);
    live.flush_to_state(&mut state);
    state.commit_gizmo_drag()?;
    let live = push_pull_live(&mut state)?;
    let request = request_move(&live, 320.0)?;
    let bodies = rebuilt(&request, None)?;
    let job = live
        .request_preview_job(request)
        .ok_or_else(|| AppError::Render("job must start".to_owned()))?;
    assert!(state.undo()?, "the committed drag must be undoable");
    live.reset_from_state(&state);
    assert!(
        state.active_gizmo_drag.is_some(),
        "undo keeps the drag open, so only the revision check can drop the job"
    );
    assert!(matches!(
        live.finish_preview_job(job.id, job.request.token, None, Some(bodies)),
        PreviewStep::Idle
    ));
    assert_eq!(
        preview_count(&live),
        0,
        "a job started before undo must not publish over the undone model"
    );
    Ok(())
}

fn bracket_push_pull_drag() -> Result<StudioState, AppError> {
    let mut state = default_launch_state();
    let _ = state.evaluate_and_sync_scene()?;
    let body = state
        .scene
        .bodies
        .keys()
        .next()
        .copied()
        .ok_or_else(|| AppError::Render("bracket has no body".to_owned()))?;
    state.select_body(body.0, false)?;
    state.refresh_gizmo_handles();
    let handle = state
        .active_gizmo_handles
        .iter()
        .find(|h| h.kind == GizmoKind::PushPullArrow)
        .copied()
        .ok_or_else(|| AppError::Render("bracket shows no Push/Pull handle".to_owned()))?;
    state.start_gizmo_drag_for_handle(handle.id, GizmoKind::PushPullArrow, [400.0, 400.0]);
    Ok(state)
}

#[test]
#[ignore = "measurement only: run with --ignored --nocapture"]
fn press_pull_measure_release_on_the_demo_bracket() -> Result<(), AppError> {
    for run in 0..2 {
        let mut base = bracket_push_pull_drag()?;
        let drag = base
            .active_gizmo_drag
            .as_mut()
            .ok_or_else(|| AppError::Render("no drag".to_owned()))?;
        drag.current_delta_mm = 5.0;
        let drag = drag.clone();
        base.history.doc = drag.base_cst.clone();
        let (patch, label) = base
            .build_gizmo_patch(&drag)
            .ok_or_else(|| AppError::Render("no patch".to_owned()))?;
        let t = Instant::now();
        base.apply_cst_patch(patch, label)?;
        let base_ms = t.elapsed().as_secs_f64() * 1000.0;

        let mut cur = bracket_push_pull_drag()?;
        if let Some(drag) = cur.active_gizmo_drag.as_mut() {
            drag.current_delta_mm = 5.0;
        }
        let t = Instant::now();
        cur.commit_gizmo_drag()?;
        let commit_ms = t.elapsed().as_secs_f64() * 1000.0;
        eprintln!(
            "MEASURE_RELEASE run={run} base_apply_only_ms={base_ms:.1} commit_gizmo_drag_ms={commit_ms:.1}"
        );
    }
    Ok(())
}

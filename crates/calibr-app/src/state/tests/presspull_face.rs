//! Face drag preview: planar and curved face moves, kernel agreement, and the offset preview unit.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use cadr::brep::FaceId;
use calibr::model::{BodyId, CstDocument};
use calibr::view::{GizmoKind, SceneBody};

use crate::error::AppError;
use crate::scenes::default_launch_state;
use crate::state::face_preview::offset_face_preview;
use crate::state::gizmo_release::{GizmoRelease, GizmoReleaseJob, RELEASE_EVAL_THREADS};
use crate::state::{GizmoMove, StudioState, ViewportLiveSlice};
use crate::viewport_bridge::ViewportSnapshot;

const CURVED_SRC: &str = concat!(
    "calibr 1\n",
    "units mm\n",
    "lifecycle in_work\n",
    "body 1 \"Main Body\"\n",
    "feature 1 box \"Base Block\" body=1 {\n",
    "    origin = [0 mm, 0 mm, 0 mm]\n",
    "    width = 80 mm\n",
    "    depth = 40 mm\n",
    "    height = 16 mm\n",
    "}\n",
    "feature 2 hole \"Bore\" body=1 deps=1 {\n",
    "    entry_point = [60 mm, 20 mm, 16 mm]\n",
    "    direction = -z\n",
    "    diameter = 6 mm\n",
    "    depth = 16 mm\n",
    "}\n",
    "feature 3 cylinder \"Boss\" body=1 deps=2 {\n",
    "    origin = [20 mm, 20 mm, 16 mm]\n",
    "    radius = 4 mm\n",
    "    height = 6 mm\n",
    "}\n",
);

fn evaluated(state: &mut StudioState) -> Result<BodyId, AppError> {
    if let Some(bid) = state.scene.bodies.keys().next().copied() {
        return Ok(bid);
    }
    let _ = state.evaluate_and_sync_scene()?;
    state
        .scene
        .bodies
        .keys()
        .next()
        .copied()
        .ok_or_else(|| AppError::Render("no body in the scene".to_owned()))
}

fn box_state() -> Result<StudioState, AppError> {
    let mut state = StudioState::default();
    let _ = evaluated(&mut state)?;
    Ok(state)
}

const PLATE_TOWER_SRC: &str = concat!(
    "calibr 1\n",
    "units mm\n",
    "lifecycle in_work\n",
    "body 1 \"Main Body\"\n",
    "feature 1 box \"Plate\" body=1 {\n",
    "    origin = [0 mm, 0 mm, 0 mm]\n",
    "    width = 80 mm\n",
    "    depth = 40 mm\n",
    "    height = 2 mm\n",
    "}\n",
    "feature 2 box \"Tower\" body=1 deps=1 {\n",
    "    origin = [0 mm, 0 mm, 2 mm]\n",
    "    width = 10 mm\n",
    "    depth = 40 mm\n",
    "    height = 14 mm\n",
    "}\n",
);

fn state_from_source(src: &str) -> Result<StudioState, AppError> {
    let mut state = StudioState::default();
    let doc = CstDocument::parse(src).map_err(|err| AppError::Render(format!("fixture: {err}")))?;
    state.history.doc = doc;
    state.active_config_id = None;
    let _ = evaluated(&mut state)?;
    Ok(state)
}

fn curved_state() -> Result<StudioState, AppError> {
    state_from_source(CURVED_SRC)
}

fn plate_tower_state() -> Result<StudioState, AppError> {
    state_from_source(PLATE_TOWER_SRC)
}

fn body_of(state: &StudioState) -> Result<&SceneBody, AppError> {
    state
        .scene
        .bodies
        .values()
        .next()
        .ok_or_else(|| AppError::Render("no body in the scene".to_owned()))
}

fn point(body: &SceneBody, vi: usize) -> Result<[f64; 3], AppError> {
    body.mesh
        .welded_positions
        .get(vi)
        .copied()
        .ok_or_else(|| AppError::Render(format!("vertex {vi} missing")))
}

fn top_face(body: &SceneBody, z: f64) -> Option<FaceId> {
    body.mesh
        .welded_triangles
        .iter()
        .enumerate()
        .find(|(t, tri)| {
            body.mesh.triangle_faces.get(*t).is_some()
                && tri.iter().all(|&vi| {
                    body.mesh
                        .welded_positions
                        .get(vi)
                        .is_some_and(|p| (p[2] - z).abs() < 1e-9)
                })
        })
        .and_then(|(t, _)| body.mesh.triangle_faces.get(t).copied())
}

fn wall_face(body: &SceneBody, centre: [f64; 2], radius: f64) -> Option<FaceId> {
    body.mesh
        .welded_triangles
        .iter()
        .enumerate()
        .find(|(t, tri)| {
            body.mesh.triangle_faces.get(*t).is_some()
                && tri.iter().all(|&vi| {
                    body.mesh.welded_positions.get(vi).is_some_and(|p| {
                        ((p[0] - centre[0]).hypot(p[1] - centre[1]) - radius).abs() < 1e-6
                    })
                })
                && tri
                    .iter()
                    .map(|&vi| body.mesh.welded_positions[vi][2])
                    .fold(f64::MIN, f64::max)
                    - tri
                        .iter()
                        .map(|&vi| body.mesh.welded_positions[vi][2])
                        .fold(f64::MAX, f64::min)
                    > 1.0
        })
        .and_then(|(t, _)| body.mesh.triangle_faces.get(t).copied())
}

fn face_points(body: &SceneBody, face: FaceId) -> BTreeSet<usize> {
    body.mesh
        .welded_triangles
        .iter()
        .enumerate()
        .filter(|(t, _)| body.mesh.triangle_faces.get(*t) == Some(&face))
        .flat_map(|(_, tri)| tri.iter().copied())
        .collect()
}

fn select_face_and_drag(
    state: &mut StudioState,
    bid: BodyId,
    face: FaceId,
) -> Result<ViewportLiveSlice, AppError> {
    state.scene.selection.selected_faces.clear();
    state.scene.selection.selected_faces.insert((bid, face));
    state.refresh_gizmo_handles();
    let handle = state
        .active_gizmo_handles
        .iter()
        .find(|h| h.kind == GizmoKind::PushPullArrow)
        .copied()
        .ok_or_else(|| AppError::Render("selected face shows no Push/Pull handle".to_owned()))?;
    state.start_gizmo_drag_for_handle(handle.id, GizmoKind::PushPullArrow, [400.0, 400.0]);
    let live = ViewportLiveSlice::new(state);
    live.reset_from_state(state);
    live.seed_gizmo_context_from_state(state);
    Ok(live)
}

/// Moves the live drag to `mm` on screen and returns the move result; the state drag takes `mm`.
/// Runs one live move; a kernel rebuild request is answered on this thread, as its job would.
fn run_move(live: &ViewportLiveSlice, x: f64, y: f64) -> GizmoMove {
    match live.move_gizmo_drag_live(x, y) {
        GizmoMove::Rebuild(request) => {
            live.rebuild_preview_sync(*request);
            GizmoMove::Applied
        }
        other => other,
    }
}

fn move_to_mm(
    live: &ViewportLiveSlice,
    state: &mut StudioState,
    mm: f64,
) -> Result<GizmoMove, AppError> {
    let _ = run_move(live, 400.0, 390.0);
    live.flush_to_state(state);
    let per_px = state
        .active_gizmo_drag
        .as_ref()
        .map(|d| d.current_delta_mm / 10.0)
        .filter(|p| p.abs() > 1e-12)
        .ok_or_else(|| AppError::Render("no drag delta to scale by".to_owned()))?;
    let moved = run_move(live, 400.0, 400.0 - mm / per_px);
    if let Some(drag) = state.active_gizmo_drag.as_mut() {
        drag.current_delta_mm = mm;
    }
    Ok(moved)
}

fn face_where(body: &SceneBody, pred: impl Fn([f64; 3]) -> bool) -> Option<FaceId> {
    body.mesh
        .welded_triangles
        .iter()
        .enumerate()
        .find(|(_, tri)| {
            tri.iter()
                .all(|&vi| body.mesh.welded_positions.get(vi).is_some_and(|p| pred(*p)))
        })
        .and_then(|(t, _)| body.mesh.triangle_faces.get(t).copied())
}

fn step_face(body: &SceneBody) -> Option<FaceId> {
    face_where(body, |p| (p[2] - 2.0).abs() < 1e-9 && p[0] >= 10.0 - 1e-9)
}

fn dragged_state(
    fixture: fn() -> Result<StudioState, AppError>,
    pick: fn(&SceneBody) -> Option<FaceId>,
    mm: f64,
) -> Result<StudioState, AppError> {
    let mut state = fixture()?;
    let bid = state
        .scene
        .bodies
        .keys()
        .next()
        .copied()
        .ok_or_else(|| AppError::Render("no body in the scene".to_owned()))?;
    let base = body_of(&state)?.clone();
    let face = pick(&base).ok_or_else(|| AppError::Render("no face to drag".to_owned()))?;
    let live = select_face_and_drag(&mut state, bid, face)?;
    let _ = move_to_mm(&live, &mut state, mm)?;
    Ok(state)
}

fn preview_body(live: &ViewportLiveSlice) -> Result<SceneBody, AppError> {
    live.snapshot_delta_for_bridge()
        .and_then(|delta| delta.preview_bodies)
        .and_then(|bodies| bodies.values().next().cloned())
        .ok_or_else(|| AppError::Render("face drag published no preview body".to_owned()))
}

fn radius_about(p: [f64; 3], centre: [f64; 2]) -> f64 {
    (p[0] - centre[0]).hypot(p[1] - centre[1])
}

#[test]
fn face_drag_moves_face_without_job() -> Result<(), AppError> {
    let mut state = box_state()?;
    let bid = evaluated(&mut state)?;
    let base = body_of(&state)?.clone();
    let top = top_face(&base, 16.0).ok_or_else(|| AppError::Render("no top face".to_owned()))?;
    let live = select_face_and_drag(&mut state, bid, top)?;
    let undo_before = state.history.undo_stack.undo_len();
    let doc_before = state.history.doc.clone();

    let moved = move_to_mm(&live, &mut state, 5.0)?;
    assert!(
        matches!(moved, GizmoMove::Applied),
        "face move must apply at once"
    );
    assert!(
        !live.preview_job_in_flight(),
        "a face move must start no preview job"
    );

    let delta = 5.0;
    let preview = preview_body(&live)?;
    let top_points = face_points(&base, top);
    for vi in 0..base.mesh.welded_positions.len() {
        let before = point(&base, vi)?;
        let after = point(&preview, vi)?;
        if top_points.contains(&vi) {
            assert!(
                (after[2] - (before[2] + delta)).abs() < 1e-9,
                "top point {vi} moved {}",
                after[2] - before[2]
            );
            assert!((after[0] - before[0]).abs() < 1e-9 && (after[1] - before[1]).abs() < 1e-9);
        } else {
            assert_eq!(after, before, "point {vi} off the face must stay");
        }
    }
    assert_eq!(
        state.history.doc, doc_before,
        "a preview must not change the document"
    );
    assert_eq!(
        state.history.undo_stack.undo_len(),
        undo_before,
        "a preview must not add an undo step"
    );
    Ok(())
}

#[test]
fn offset_face_preview_moves_only_face_points() -> Result<(), AppError> {
    let mut state = box_state()?;
    let _ = evaluated(&mut state)?;
    let base = body_of(&state)?.clone();
    let top = top_face(&base, 16.0).ok_or_else(|| AppError::Render("no top face".to_owned()))?;
    let snapshot = base.clone();
    let moved = offset_face_preview(&base, top, 2.5, [0.0, 0.0, 0.0])
        .ok_or_else(|| AppError::Render("planar offset returned None".to_owned()))?;
    assert_eq!(
        base.mesh.welded_positions, snapshot.mesh.welded_positions,
        "input body must stay unchanged"
    );
    let top_points = face_points(&base, top);
    for &vi in &top_points {
        let p = point(&moved, vi)?;
        assert!((p[2] - 18.5).abs() < 1e-9, "top point {vi} at z {}", p[2]);
    }
    assert!(
        moved.geometry_revision > base.geometry_revision,
        "geometry revision must rise"
    );
    assert_eq!(
        moved.local_aabb.map(|b| b.1[2]),
        Some(18.5),
        "AABB follows the moved face"
    );
    let mut curved = curved_state()?;
    let _ = evaluated(&mut curved)?;
    let box_faces: BTreeSet<FaceId> = base.mesh.triangle_faces.iter().copied().collect();
    let other = body_of(&curved)?
        .mesh
        .triangle_faces
        .iter()
        .copied()
        .find(|f| !box_faces.contains(f))
        .ok_or_else(|| AppError::Render("no face outside the box".to_owned()))?;
    assert!(
        offset_face_preview(&base, other, 1.0, [0.0; 3]).is_none(),
        "unknown face returns None"
    );
    Ok(())
}

#[test]
fn face_drag_tiny_delta_publishes_base() -> Result<(), AppError> {
    let mut state = box_state()?;
    let bid = evaluated(&mut state)?;
    let base = body_of(&state)?.clone();
    let top = top_face(&base, 16.0).ok_or_else(|| AppError::Render("no top face".to_owned()))?;
    let live = select_face_and_drag(&mut state, bid, top)?;
    let _ = move_to_mm(&live, &mut state, 0.0005)?;
    let preview = preview_body(&live)?;
    assert_eq!(
        preview.mesh.welded_positions, base.mesh.welded_positions,
        "tiny delta publishes the base mesh"
    );
    let features_before = state.history.doc.features().len();
    let outcome = state.begin_gizmo_release()?;
    assert!(
        matches!(outcome, GizmoRelease::Done),
        "tiny release finishes at once"
    );
    assert_eq!(
        state.history.doc.features().len(),
        features_before,
        "tiny release adds no feature"
    );
    assert!(
        !state.gizmo_release_blocks(),
        "tiny release leaves no pending job"
    );
    Ok(())
}

#[test]
fn face_drag_cylinder_radius_matches_kernel() -> Result<(), AppError> {
    for (centre, radius) in [([20.0, 20.0], 4.0), ([60.0, 20.0], 3.0)] {
        let mut state = curved_state()?;
        let bid = evaluated(&mut state)?;
        let base = body_of(&state)?.clone();
        let face = wall_face(&base, centre, radius)
            .ok_or_else(|| AppError::Render("no curved wall face found".to_owned()))?;
        let live = select_face_and_drag(&mut state, bid, face)?;
        let _ = move_to_mm(&live, &mut state, 1.0)?;
        let delta = 1.0;
        let want = radius + delta;
        let preview = preview_body(&live)?;
        let mut moved_points = 0usize;
        for vi in face_points(&base, face) {
            let r = radius_about(point(&preview, vi)?, centre);
            assert!((r - want).abs() < 1e-6, "preview radius {r} want {want}");
            moved_points += 1;
        }
        assert!(moved_points > 0, "no wall points moved");

        let _ = state.commit_gizmo_drag()?;
        let committed = body_of(&state)?.clone();
        let kernel_face = wall_face(&committed, centre, want).ok_or_else(|| {
            AppError::Render("the rebuilt model has no wall at the new radius".to_owned())
        })?;
        for vi in face_points(&committed, kernel_face) {
            let r = radius_about(point(&committed, vi)?, centre);
            assert!((r - want).abs() < 1e-6, "kernel radius {r} want {want}");
        }
    }
    Ok(())
}

fn top_drag(state: &mut StudioState, z: f64, mm: f64) -> Result<BodyId, AppError> {
    let bid = evaluated(state)?;
    let base = body_of(state)?.clone();
    let face =
        top_face(&base, z).ok_or_else(|| AppError::Render("no face at that height".to_owned()))?;
    let live = select_face_and_drag(state, bid, face)?;
    let _ = move_to_mm(&live, state, mm)?;
    Ok(bid)
}

fn begin_pending(state: &mut StudioState) -> Result<Box<GizmoReleaseJob>, AppError> {
    match state.begin_gizmo_release()? {
        GizmoRelease::Pending(job) => Ok(job),
        GizmoRelease::Done => Err(AppError::Render(
            "face release did not start a job".to_owned(),
        )),
    }
}

fn volume(state: &StudioState) -> Result<f64, AppError> {
    Ok(body_of(state)?.mesh.signed_volume())
}

#[test]
fn face_release_good_is_one_undo_step() -> Result<(), AppError> {
    let mut state = box_state()?;
    let _ = top_drag(&mut state, 16.0, 5.0)?;
    let base_volume = volume(&state)?;
    let features_before = state.history.doc.features().len();
    let undo_before = state.history.undo_stack.undo_len();
    let job = begin_pending(&mut state)?;
    let result = job.evaluate();
    assert!(
        state.finish_gizmo_release(*job, result)?,
        "good release must commit"
    );
    assert_eq!(
        state.history.doc.features().len(),
        features_before + 1,
        "one offset feature"
    );
    assert_eq!(
        state.history.undo_stack.undo_len(),
        undo_before + 1,
        "one undo step"
    );
    assert!(state.undo()?, "undo must run");
    assert_eq!(
        state.history.doc.features().len(),
        features_before,
        "undo restores the base features"
    );
    assert_eq!(
        state.history.undo_stack.undo_len(),
        undo_before,
        "undo consumes exactly the one step"
    );
    assert!(
        (volume(&state)? - base_volume).abs() < 1e-3,
        "undo restores the base volume"
    );
    Ok(())
}

#[test]
fn face_drag_inside_out_release_is_refused() -> Result<(), AppError> {
    let mut state = box_state()?;
    let bid = evaluated(&mut state)?;
    let base = body_of(&state)?.clone();
    let top = top_face(&base, 16.0).ok_or_else(|| AppError::Render("no top face".to_owned()))?;
    let live = select_face_and_drag(&mut state, bid, top)?;
    let _ = move_to_mm(&live, &mut state, -20.0)?;
    assert_eq!(
        preview_body(&live)?.mesh.welded_triangles.len(),
        base.mesh.welded_triangles.len()
    );
    let doc_before = state.history.doc.clone();
    let features_before = state.history.doc.features().len();
    let undo_before = state.history.undo_stack.undo_len();
    let volume_before = volume(&state)?;
    let job = begin_pending(&mut state)?;
    let result = job.evaluate();
    assert!(
        result.is_err(),
        "an inside-out 16 mm face must fail to evaluate"
    );
    assert!(
        !state.finish_gizmo_release(*job, result)?,
        "a refused release commits nothing"
    );
    assert!(
        state.toast.as_ref().is_some_and(|t| t.0),
        "refused release shows an error toast"
    );
    assert!(
        !state.gizmo_release_blocks(),
        "refused release clears pending"
    );
    assert!(
        ViewportSnapshot::from_state(&state)
            .preview_bodies
            .is_empty(),
        "refused release clears the preview"
    );
    assert_eq!(state.history.doc, doc_before, "document unchanged");
    assert_eq!(state.history.doc.features().len(), features_before);
    assert_eq!(
        state.history.undo_stack.undo_len(),
        undo_before,
        "undo unchanged"
    );
    assert!(
        (volume(&state)? - volume_before).abs() < 1e-9,
        "scene unchanged"
    );
    Ok(())
}

#[test]
fn face_release_does_not_evaluate_on_ui_thread() -> Result<(), AppError> {
    let mut state = box_state()?;
    let _ = top_drag(&mut state, 16.0, 5.0)?;
    let ui = std::thread::current().id();
    let eval_before = state.last_eval.is_some();
    let features_before = state.history.doc.features().len();
    let job = begin_pending(&mut state)?;
    assert_eq!(
        state.last_eval.is_some(),
        eval_before,
        "begin must not touch last_eval"
    );
    assert_eq!(
        state.history.doc.features().len(),
        features_before,
        "begin must not add a feature"
    );
    assert!(
        RELEASE_EVAL_THREADS.lock().is_ok_and(|t| !t.contains(&ui)),
        "begin must not evaluate on the UI thread"
    );
    let worker = std::thread::spawn(move || {
        let result = job.evaluate();
        (std::thread::current().id(), result, job)
    });
    let (worker_id, result, job) = worker
        .join()
        .map_err(|_| AppError::Render("release worker panicked".to_owned()))?;
    assert_ne!(worker_id, ui, "evaluation runs on a worker thread");
    assert!(
        RELEASE_EVAL_THREADS
            .lock()
            .is_ok_and(|t| t.contains(&worker_id))
    );
    assert!(
        state.finish_gizmo_release(*job, result)?,
        "good release commits"
    );
    assert!(
        RELEASE_EVAL_THREADS.lock().is_ok_and(|t| !t.contains(&ui)),
        "finish must not evaluate on the UI thread"
    );
    assert_eq!(state.history.doc.features().len(), features_before + 1);
    Ok(())
}

#[test]
fn face_preview_stays_while_pending() -> Result<(), AppError> {
    let mut state = box_state()?;
    let bid = evaluated(&mut state)?;
    let base = body_of(&state)?.clone();
    let top = top_face(&base, 16.0).ok_or_else(|| AppError::Render("no top face".to_owned()))?;
    let live = select_face_and_drag(&mut state, bid, top)?;
    let _ = move_to_mm(&live, &mut state, 5.0)?;
    let shown = BTreeMap::from([(bid, preview_body(&live)?)]);
    let job = match state.begin_gizmo_release_keeping(Some(shown))? {
        GizmoRelease::Pending(job) => job,
        GizmoRelease::Done => return Err(AppError::Render("no release job".to_owned())),
    };
    let snap = ViewportSnapshot::from_state(&state);
    let moved = snap
        .preview_bodies
        .get(&bid)
        .ok_or_else(|| AppError::Render("pending release keeps no preview".to_owned()))?;
    let top_z = moved
        .mesh
        .welded_positions
        .iter()
        .map(|p| p[2])
        .fold(f64::MIN, f64::max);
    assert!(
        (top_z - 21.0).abs() < 1e-9,
        "the moved face stays in the snapshot: top {top_z}"
    );
    let again = ViewportSnapshot::from_state(&state);
    assert!(
        again.preview_bodies.contains_key(&bid),
        "a second snapshot keeps the preview"
    );
    drop(job);
    Ok(())
}

#[test]
fn face_release_stale_result_dropped_after_undo() -> Result<(), AppError> {
    let mut state = box_state()?;
    state.add_param("spare", "1 mm")?;
    let _ = top_drag(&mut state, 16.0, 5.0)?;
    let job = begin_pending(&mut state)?;
    assert!(state.undo()?, "undo the parameter so the document moves on");
    let features_after_undo = state.history.doc.features().len();
    let result = job.evaluate();
    assert!(
        !state.finish_gizmo_release(*job, result)?,
        "a stale result adds nothing"
    );
    assert_eq!(
        state.history.doc.features().len(),
        features_after_undo,
        "no feature from the stale result"
    );
    assert!(!state.gizmo_release_blocks(), "stale result clears pending");
    assert!(
        ViewportSnapshot::from_state(&state)
            .preview_bodies
            .is_empty(),
        "moved body is gone at once"
    );
    Ok(())
}

#[test]
fn face_release_stale_result_dropped_after_tab_change() -> Result<(), AppError> {
    let mut state = box_state()?;
    let _ = top_drag(&mut state, 16.0, 5.0)?;
    let job = begin_pending(&mut state)?;
    let _ = state.new_document_tab();
    let result = job.evaluate();
    assert!(
        !state.finish_gizmo_release(*job, result)?,
        "a result from another tab is dropped"
    );
    assert_eq!(
        state.history.doc.features().len(),
        0,
        "the new tab gets no feature"
    );
    assert!(!state.gizmo_release_blocks());
    Ok(())
}

#[test]
fn face_release_stale_result_dropped_after_file_open() -> Result<(), AppError> {
    let mut state = box_state()?;
    let _ = top_drag(&mut state, 16.0, 5.0)?;
    let job = begin_pending(&mut state)?;
    let path = std::env::temp_dir().join(format!("calibr-c7-{}.calibr", std::process::id()));
    std::fs::write(&path, CURVED_SRC).map_err(|err| AppError::Render(err.to_string()))?;
    let opened = state.open_file(&path);
    let _ = std::fs::remove_file(&path);
    opened?;
    let opened_doc = state.history.doc.clone();
    let result = job.evaluate();
    assert!(
        !state.finish_gizmo_release(*job, result)?,
        "a result computed before a file open is dropped"
    );
    assert_eq!(
        state.history.doc, opened_doc,
        "the opened document stays as it is"
    );
    assert!(!state.gizmo_release_blocks());
    Ok(())
}

#[test]
fn face_release_pending_refuses_second_edit() -> Result<(), AppError> {
    let mut state = box_state()?;
    let _ = top_drag(&mut state, 16.0, 5.0)?;
    let _job = begin_pending(&mut state)?;
    let features_before = state.history.doc.features().len();
    assert!(
        state.gizmo_release_blocks(),
        "a pending release blocks new edits"
    );
    assert!(
        state.apply_pending_direct_edit().is_err(),
        "Direct Edit Apply is refused while computing"
    );
    assert_eq!(
        state.history.doc.features().len(),
        features_before,
        "no second offset is inserted"
    );
    let mut hit = false;
    'scan: for y in (0..1200).step_by(10) {
        for x in (0..1200).step_by(10) {
            if state.begin_gizmo_drag(f64::from(x), f64::from(y)) {
                hit = true;
                break 'scan;
            }
        }
    }
    assert!(hit, "the scan must find a handle to press");
    assert!(
        state.active_gizmo_drag.is_none(),
        "a refused press starts no drag"
    );
    assert!(
        state
            .toast
            .as_ref()
            .is_some_and(|t| t.1.contains("Computing")),
        "Computing toast shows"
    );
    Ok(())
}

#[test]
fn face_release_lost_worker_clears_pending() -> Result<(), AppError> {
    let mut state = box_state()?;
    let _ = top_drag(&mut state, 16.0, 5.0)?;
    let job = begin_pending(&mut state)?;
    drop(job);
    assert!(
        !state.gizmo_release_blocks(),
        "a dropped job clears pending"
    );
    assert!(
        ViewportSnapshot::from_state(&state)
            .preview_bodies
            .is_empty(),
        "a dropped job clears the preview"
    );
    let bid = evaluated(&mut state)?;
    let base = body_of(&state)?.clone();
    let top = top_face(&base, 16.0).ok_or_else(|| AppError::Render("no top face".to_owned()))?;
    let _live = select_face_and_drag(&mut state, bid, top)?;
    assert!(state.active_gizmo_drag.is_some(), "the next drag starts");
    Ok(())
}

#[test]
fn face_release_aborted_worker_clears_pending() -> Result<(), AppError> {
    let mut state = box_state()?;
    let _ = top_drag(&mut state, 16.0, 5.0)?;
    let job = begin_pending(&mut state)?;
    let id = job.id();
    state.abort_gizmo_release(id);
    assert!(
        !state.gizmo_release_blocks(),
        "an aborted worker clears pending"
    );
    assert!(
        state.toast.as_ref().is_some_and(|(err, _)| *err),
        "a lost release tells the user"
    );
    assert!(
        ViewportSnapshot::from_state(&state)
            .preview_bodies
            .is_empty()
    );
    drop(job);
    Ok(())
}

#[test]
fn explode_and_triad_releases_finish_synchronously() -> Result<(), AppError> {
    let mut state = box_state()?;
    let _ = evaluated(&mut state)?;
    state.start_gizmo_drag_for_handle(1, GizmoKind::TranslateAxisX, [400.0, 400.0]);
    match state.begin_gizmo_release()? {
        GizmoRelease::Done => {}
        GizmoRelease::Pending(_) => {
            return Err(AppError::Render(
                "triad release must not start a job".to_owned(),
            ));
        }
    }
    assert!(
        !state.gizmo_release_blocks(),
        "triad release leaves no pending flag"
    );
    Ok(())
}

#[test]
fn face_preview_keeps_hidden_body_hidden() -> Result<(), AppError> {
    let mut state = box_state()?;
    let bid = evaluated(&mut state)?;
    if let Some(body) = state.scene.bodies.get_mut(&bid) {
        body.visible = false;
    }
    let base = body_of(&state)?.clone();
    let top = top_face(&base, 16.0).ok_or_else(|| AppError::Render("no top face".to_owned()))?;
    let live = select_face_and_drag(&mut state, bid, top)?;
    let _ = move_to_mm(&live, &mut state, 5.0)?;
    assert!(
        !preview_body(&live)?.visible,
        "a hidden body stays hidden in the face preview"
    );
    Ok(())
}

#[test]
#[ignore = "measurement only: run with --ignored --nocapture"]
fn face_move_measure_on_the_demo_bracket() -> Result<(), AppError> {
    let mut state = default_launch_state();
    let bid = evaluated(&mut state)?;
    let body = body_of(&state)?.clone();
    let top_z = body
        .mesh
        .welded_positions
        .iter()
        .map(|p| p[2])
        .fold(f64::MIN, f64::max);
    let face = top_face(&body, top_z)
        .ok_or_else(|| AppError::Render("bracket has no top face".to_owned()))?;
    let live = select_face_and_drag(&mut state, bid, face)?;
    let _ = live.move_gizmo_drag_live(400.0, 395.0);
    let started = Instant::now();
    let moved = live.move_gizmo_drag_live(400.0, 390.0);
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    assert!(
        matches!(moved, GizmoMove::Applied),
        "face move must apply at once"
    );
    eprintln!("MEASURE_FACE_MOVE bracket_face_move_ms={ms:.3}");
    Ok(())
}

fn top_of_16(body: &SceneBody) -> Option<FaceId> {
    top_face(body, 16.0)
}

fn extent(body: &SceneBody) -> Option<([f64; 3], [f64; 3])> {
    body.local_aabb
}

#[test]
fn face_release_agrees_with_commit_on_the_kernel_result() -> Result<(), AppError> {
    let cases: [(&str, fn() -> Result<StudioState, AppError>, f64); 5] = [
        ("box top -20", box_state, -20.0),
        ("box top -15", box_state, -15.0),
        ("box top +5", box_state, 5.0),
        ("tower top -20", plate_tower_state, -20.0),
        ("tower top -30", plate_tower_state, -30.0),
    ];
    for (label, fixture, mm) in cases {
        let mut committed = dragged_state(fixture, top_of_16, mm)?;
        let commit = committed.commit_gizmo_drag();
        let mut released = dragged_state(fixture, top_of_16, mm)?;
        let job = begin_pending(&mut released)?;
        let result = job.evaluate();
        let release_ok = result.is_ok();
        let release_msg = result.as_ref().err().map(|e| e.to_string());
        let landed = released.finish_gizmo_release(*job, result)?;
        assert_eq!(
            commit.is_ok(),
            release_ok,
            "{label}: release {release_msg:?} but commit {:?}",
            commit.as_ref().err().map(|e| e.to_string())
        );
        if commit.is_ok() {
            assert!(landed, "{label}: a valid release must commit");
            assert_eq!(
                extent(body_of(&released)?),
                extent(body_of(&committed)?),
                "{label}: release and commit must give the same shape"
            );
        }
    }
    Ok(())
}

#[test]
fn fast_preview_matches_the_committed_shape() -> Result<(), AppError> {
    let mut state = plate_tower_state()?;
    let bid = evaluated(&mut state)?;
    let base = body_of(&state)?.clone();
    let step = step_face(&base).ok_or_else(|| AppError::Render("no step face".to_owned()))?;
    let live = select_face_and_drag(&mut state, bid, step)?;
    let _ = move_to_mm(&live, &mut state, -1.0)?;
    let preview = preview_body(&live)?;
    let _ = state.commit_gizmo_drag()?;
    let committed = body_of(&state)?;
    assert_eq!(
        extent(&preview),
        extent(committed),
        "the drag preview must show the shape that the release commits"
    );
    let (pv, cv) = (preview.mesh.signed_volume(), committed.mesh.signed_volume());
    assert!(
        (pv - cv).abs() <= 1e-6 * cv.abs().max(1.0),
        "preview volume {pv} vs committed {cv}"
    );
    Ok(())
}

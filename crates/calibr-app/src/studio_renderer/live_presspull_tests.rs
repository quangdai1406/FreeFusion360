//! Push/pull drags rebuild their preview off the UI thread and show it when it arrives.

use std::sync::atomic::Ordering;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use blitz_traits::events::{MouseEventButton, MouseEventButtons};
use dioxus_native::prelude::dioxus_html::input_data::keyboard_types::Modifiers;

use super::PersistentStudioRenderer;
use super::live_redraw_sketch_tests::gizmo_screen_points;
use super::live_redraw_tests::{counting_hook, viewport_center};
use crate::document::compute_scene_mass_props;
use crate::scenes::default_launch_state;
use crate::state::StudioState;
use crate::state::gizmo_preview::{HOLD_PREVIEW_JOBS, rebuilds_on_current_thread};
use crate::viewport_bridge::sync_bridge;

const WIN_W: u32 = 1440;
const WIN_H: u32 = 1800;
const STEPS: [[f32; 2]; 4] = [[0.0, -6.0], [0.0, -12.0], [0.0, -18.0], [0.0, -24.0]];
static SERIAL: Mutex<()> = Mutex::new(());

/// Holds preview jobs open while alive, so a test can act before a result arrives.
struct HoldJobs;

impl HoldJobs {
    fn engage() -> Self {
        HOLD_PREVIEW_JOBS.store(true, Ordering::Release);
        Self
    }
}

impl Drop for HoldJobs {
    fn drop(&mut self) {
        HOLD_PREVIEW_JOBS.store(false, Ordering::Release);
    }
}

fn serial() -> MutexGuard<'static, ()> {
    SERIAL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn settle_for(renderer: &mut PersistentStudioRenderer, span: Duration) {
    let started = Instant::now();
    while started.elapsed() < span {
        renderer.poll_and_settle();
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn settle_until(
    renderer: &mut PersistentStudioRenderer,
    done: impl Fn(&PersistentStudioRenderer) -> bool,
) -> Result<(), String> {
    let started = Instant::now();
    loop {
        renderer.poll_and_settle();
        if done(renderer) {
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(20) {
            return Err("the preview did not arrive".to_owned());
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Settles until a preview is staged and its volume stops changing for `quiet`.
fn settle_until_quiet(
    renderer: &mut PersistentStudioRenderer,
    quiet: Duration,
) -> Result<(), String> {
    let started = Instant::now();
    let mut seen = None;
    let mut unchanged_since = Instant::now();
    loop {
        renderer.poll_and_settle();
        let now = preview_volume(renderer)?;
        if now != seen {
            seen = now;
            unchanged_since = Instant::now();
        }
        if seen.is_some() && unchanged_since.elapsed() >= quiet {
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(20) {
            return Err("the preview did not settle".to_owned());
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Settles until the committed volume moves off `base`: a face release commits off the UI thread.
fn settle_until_committed(
    renderer: &mut PersistentStudioRenderer,
    base: f64,
) -> Result<(), String> {
    settle_until(renderer, |r| {
        committed_volume(r).is_ok_and(|v| (v - base).abs() > 1e-9)
    })
}

/// Volume of the preview on screen: the live drag override, else the release preview of the snapshot.
fn preview_volume(renderer: &PersistentStudioRenderer) -> Result<Option<f64>, String> {
    let bridge = renderer.bridge.lock().map_err(|e| e.to_string())?;
    let live = bridge.live_overrides.preview_bodies.as_ref();
    let shown = live.or_else(|| {
        (!bridge.latest.preview_bodies.is_empty()).then_some(&bridge.latest.preview_bodies)
    });
    Ok(shown.map(|bodies| bodies.values().map(|b| b.mesh.signed_volume()).sum()))
}

/// Committed volume in cm3, as `compute_scene_mass_props` reports it.
fn committed_volume(renderer: &PersistentStudioRenderer) -> Result<f64, String> {
    let bridge = renderer.bridge.lock().map_err(|e| e.to_string())?;
    Ok(compute_scene_mass_props(&bridge.latest.scene).0)
}

fn grab_handle(
    renderer: &mut PersistentStudioRenderer,
    state: &mut StudioState,
) -> Result<[f32; 2], String> {
    let [cx, cy] = viewport_center(renderer)?;
    renderer.ui_click_at_logical(cx, cy, state)?;
    renderer.poll_and_settle();
    gizmo_screen_points(renderer)?
        .first()
        .copied()
        .ok_or_else(|| "no gizmo handle after selecting the body".to_owned())
}

fn drag_to(renderer: &mut PersistentStudioRenderer, handle: [f32; 2]) -> [f32; 2] {
    renderer.send_mouse_down(
        handle[0],
        handle[1],
        MouseEventButton::Main,
        Modifiers::empty(),
    );
    renderer.poll_and_settle();
    let mut at = handle;
    for [dx, dy] in STEPS {
        at = [handle[0] + dx, handle[1] + dy];
        renderer.send_mouse_move(at[0], at[1], MouseEventButtons::Primary);
        renderer.poll_and_settle();
    }
    at
}

#[test]
fn presspull_preview_arrives_after_moves_stop_and_asks_once_more() -> Result<(), String> {
    let _serial = serial();
    let mut state = default_launch_state();
    let (hook, count) = counting_hook();
    let mut renderer =
        PersistentStudioRenderer::new_with_redraw_hook(&state, WIN_W, WIN_H, 1.0, Some(hook))?;
    let handle = grab_handle(&mut renderer, &mut state)?;
    let asks_before = count.load(Ordering::SeqCst);
    let rebuilds_before = rebuilds_on_current_thread();
    let base_volume = committed_volume(&renderer)?;
    let last = drag_to(&mut renderer, handle);
    assert_eq!(
        rebuilds_on_current_thread(),
        rebuilds_before,
        "no pointer move may rebuild on the UI thread"
    );
    settle_until_quiet(&mut renderer, Duration::from_secs(1))?;
    assert!(
        count.load(Ordering::SeqCst) > asks_before,
        "the arriving preview must ask for a redraw with no pointer event"
    );
    let preview_mm3 = preview_volume(&renderer)?.ok_or("no preview after the moves")?;
    let preview = preview_mm3 / 1000.0;
    renderer.send_mouse_up(last[0], last[1], MouseEventButton::Main);
    settle_until_committed(&mut renderer, base_volume)?;
    let committed = committed_volume(&renderer)?;
    assert!(
        (committed - preview).abs() <= 0.02 * preview.abs().max(1.0),
        "preview {preview} cm3 must match the committed last distance {committed} cm3"
    );
    Ok(())
}

#[test]
fn face_release_preview_stays_while_the_release_computes() -> Result<(), String> {
    let _serial = serial();
    let mut state = default_launch_state();
    let (hook, _count) = counting_hook();
    let mut renderer =
        PersistentStudioRenderer::new_with_redraw_hook(&state, WIN_W, WIN_H, 1.0, Some(hook))?;
    let handle = grab_handle(&mut renderer, &mut state)?;
    let base_volume = committed_volume(&renderer)?;
    renderer.send_mouse_down(
        handle[0],
        handle[1],
        MouseEventButton::Main,
        Modifiers::empty(),
    );
    renderer.poll_and_settle();
    renderer.send_mouse_move(handle[0], handle[1] + GOOD_PX, MouseEventButtons::Primary);
    settle_until(&mut renderer, |r| {
        preview_volume(r).is_ok_and(|v| v.is_some())
    })?;
    let hold = HoldJobs::engage();
    renderer.send_mouse_up(handle[0], handle[1] + GOOD_PX, MouseEventButton::Main);
    settle_for(&mut renderer, Duration::from_millis(300));
    assert!(
        preview_volume(&renderer)?.is_some(),
        "the preview must stay on screen while the release computes"
    );
    assert!(
        (committed_volume(&renderer)? - base_volume).abs() <= 1e-9 * base_volume.abs().max(1.0),
        "nothing commits while the release computes"
    );
    drop(hold);
    settle_until_committed(&mut renderer, base_volume)?;
    assert!(
        preview_volume(&renderer)?.is_none(),
        "the committed release drops the preview"
    );
    Ok(())
}

#[test]
fn presspull_result_after_escape_is_dropped() -> Result<(), String> {
    let _serial = serial();
    let mut state = default_launch_state();
    let (hook, count) = counting_hook();
    let mut renderer =
        PersistentStudioRenderer::new_with_redraw_hook(&state, WIN_W, WIN_H, 1.0, Some(hook))?;
    let handle = grab_handle(&mut renderer, &mut state)?;
    let hold = HoldJobs::engage();
    renderer.send_mouse_down(
        handle[0],
        handle[1],
        MouseEventButton::Main,
        Modifiers::empty(),
    );
    renderer.poll_and_settle();
    renderer.send_mouse_move(handle[0], handle[1] - 8.0, MouseEventButtons::Primary);
    renderer.poll_and_settle();
    renderer.sync_state_from_mounted(&mut state);
    let _ = state.cancel_gizmo_drag();
    renderer.sync_mounted_from_state(&state);
    renderer.poll_and_settle();
    let asks = count.load(Ordering::SeqCst);
    drop(hold);
    settle_for(&mut renderer, Duration::from_millis(300));
    assert!(
        preview_volume(&renderer)?.is_none(),
        "a result that arrives after Escape must not reach the bridge"
    );
    assert_eq!(
        count.load(Ordering::SeqCst),
        asks,
        "a dropped result asks nothing"
    );
    Ok(())
}

/// One drag run: committed volume, whether a preview is still staged, and the volumes around undo.
struct Committed {
    volume: f64,
    stray_preview: bool,
    base_volume: f64,
    undone_volume: f64,
}

fn committed_after_drag(hold_until_release: bool) -> Result<Committed, String> {
    let mut state = default_launch_state();
    let (hook, _count) = counting_hook();
    let mut renderer =
        PersistentStudioRenderer::new_with_redraw_hook(&state, WIN_W, WIN_H, 1.0, Some(hook))?;
    let handle = grab_handle(&mut renderer, &mut state)?;
    let base_volume = committed_volume(&renderer)?;
    let hold = hold_until_release.then(HoldJobs::engage);
    let last = drag_to(&mut renderer, handle);
    renderer.send_mouse_up(last[0], last[1], MouseEventButton::Main);
    renderer.poll_and_settle();
    drop(hold);
    settle_until_committed(&mut renderer, base_volume)?;
    let stray_preview = preview_volume(&renderer)?.is_some();
    let volume = committed_volume(&renderer)?;
    renderer.sync_state_from_mounted(&mut state);
    if !state.undo().map_err(|e| e.to_string())? {
        return Err("the release must leave one undo step".to_owned());
    }
    renderer.sync_mounted_from_state(&state);
    settle_for(&mut renderer, Duration::from_millis(50));
    let undone_volume = committed_volume(&renderer)?;
    Ok(Committed {
        volume,
        stray_preview,
        base_volume,
        undone_volume,
    })
}

#[test]
fn presspull_release_while_a_job_is_held_commits_the_final_distance() -> Result<(), String> {
    let _serial = serial();
    let sync = committed_after_drag(false)?;
    let held = committed_after_drag(true)?;
    assert!(
        (held.volume - sync.volume).abs() <= 1e-9 * sync.volume.abs().max(1.0),
        "release with a job in flight must commit the same as a sync drag: {} vs {}",
        held.volume,
        sync.volume
    );
    assert!(
        !held.stray_preview,
        "a late result must not stay in the bridge after release"
    );
    assert!(
        (held.undone_volume - held.base_volume).abs() <= 1e-9 * held.base_volume.abs().max(1.0),
        "one undo must restore the base: {} vs {}",
        held.undone_volume,
        held.base_volume
    );
    Ok(())
}

#[test]
fn presspull_failed_commit_leaves_the_base_on_screen() -> Result<(), String> {
    let _serial = serial();
    let mut tried = Vec::new();
    for dy in [-400.0_f32, -4000.0, -20000.0] {
        let mut state = default_launch_state();
        let (hook, _count) = counting_hook();
        let mut renderer =
            PersistentStudioRenderer::new_with_redraw_hook(&state, WIN_W, WIN_H, 1.0, Some(hook))?;
        let handle = grab_handle(&mut renderer, &mut state)?;
        let base = committed_volume(&renderer)?;
        renderer.send_mouse_down(
            handle[0],
            handle[1],
            MouseEventButton::Main,
            Modifiers::empty(),
        );
        renderer.poll_and_settle();
        renderer.send_mouse_move(handle[0], handle[1] + dy, MouseEventButtons::Primary);
        settle_for(&mut renderer, Duration::from_millis(100));
        let during = preview_volume(&renderer)?.is_some();
        renderer.send_mouse_up(handle[0], handle[1] + dy, MouseEventButton::Main);
        settle_for(&mut renderer, Duration::from_millis(300));
        renderer.sync_state_from_mounted(&mut state);
        let failed = state.toast.as_ref().is_some_and(|(error, _)| *error);
        let after_preview = preview_volume(&renderer)?.is_some();
        let volume = committed_volume(&renderer)?;
        tried.push(format!(
            "dy={dy} failed={failed} preview_during_drag={during} volume={volume:.3} base={base:.3}"
        ));
        if failed {
            assert!(
                !after_preview,
                "a failed release must not leave a preview in the bridge"
            );
            assert!(
                (volume - base).abs() <= 1e-9 * base.abs().max(1.0),
                "a failed release must leave the base shape: {volume} vs {base}"
            );
            return Ok(());
        }
    }
    Err(format!(
        "no tried distance failed the commit: {}",
        tried.join("; ")
    ))
}

#[test]
fn presspull_failed_release_clears_the_last_good_preview() -> Result<(), String> {
    let _serial = serial();
    let mut tried = Vec::new();
    for dy in [-400.0_f32, -4000.0, -20000.0] {
        let mut state = default_launch_state();
        let (hook, _count) = counting_hook();
        let mut renderer =
            PersistentStudioRenderer::new_with_redraw_hook(&state, WIN_W, WIN_H, 1.0, Some(hook))?;
        let handle = grab_handle(&mut renderer, &mut state)?;
        renderer.send_mouse_down(
            handle[0],
            handle[1],
            MouseEventButton::Main,
            Modifiers::empty(),
        );
        renderer.poll_and_settle();
        renderer.send_mouse_move(handle[0], handle[1] - 6.0, MouseEventButtons::Primary);
        settle_until(&mut renderer, |r| {
            preview_volume(r).is_ok_and(|v| v.is_some())
        })?;
        renderer.send_mouse_move(handle[0], handle[1] + dy, MouseEventButtons::Primary);
        settle_for(&mut renderer, Duration::from_millis(100));
        renderer.send_mouse_up(handle[0], handle[1] + dy, MouseEventButton::Main);
        settle_for(&mut renderer, Duration::from_millis(300));
        renderer.sync_state_from_mounted(&mut state);
        let failed = state.toast.as_ref().is_some_and(|(error, _)| *error);
        tried.push(format!("dy={dy} failed={failed}"));
        if !failed {
            continue;
        }
        let after = preview_volume(&renderer)?;
        assert!(
            after.is_none(),
            "a failed release must clear the last good preview from the bridge, still {after:?}"
        );
        return Ok(());
    }
    Err(format!(
        "no tried distance failed the commit: {}",
        tried.join("; ")
    ))
}

/// Preview distance (px, up from the handle) that builds, and the failing distances tried after it.
const GOOD_PX: f32 = -30.0;
const FAILING_PX: [f32; 3] = [-400.0, -4000.0, -20000.0];

/// Physical crop of the middle of the viewport: clear of the toast along the bottom edge.
fn view_crop(renderer: &PersistentStudioRenderer) -> Result<[u32; 4], String> {
    let [x, y, w, h] = renderer
        .element_rect_physical("viewport.surface")
        .ok_or("viewport.surface is not laid out")?;
    Ok([
        (x + w * 0.2) as u32,
        (y + h * 0.2) as u32,
        (w * 0.6) as u32,
        (h * 0.5) as u32,
    ])
}

fn crop_of(frame: &[u8], frame_width: u32, rect: [u32; 4]) -> Vec<u8> {
    let [x, y, w, h] = rect;
    let stride = frame_width as usize * 4;
    let mut out = Vec::with_capacity(w as usize * h as usize * 4);
    for row in y..y + h {
        let start = row as usize * stride + x as usize * 4;
        if let Some(bytes) = frame.get(start..start + w as usize * 4) {
            out.extend_from_slice(bytes);
        }
    }
    out
}

/// What the viewport shows: a fresh paint of the whole document, cropped.
fn painted_crop(renderer: &mut PersistentStudioRenderer, rect: [u32; 4]) -> Vec<u8> {
    let (width, _) = renderer.physical_dimensions();
    crop_of(&renderer.paint_now(), width, rect)
}

fn centre_of(renderer: &PersistentStudioRenderer, id: &str) -> Result<[f32; 2], String> {
    let [x, y, w, h] = renderer
        .element_rect_logical(id)
        .ok_or_else(|| format!("{id} is not laid out"))?;
    Ok([x + w * 0.5, y + h * 0.5])
}

#[derive(Clone, Copy)]
enum Ending {
    /// Release over the viewport at the failing distance.
    Viewport,
    /// Release over a side panel, outside the viewport.
    Panel,
    /// Pointer cancel at the failing distance, then release over the top bar.
    CancelThenTopBar,
}

struct Release {
    dy: f32,
    failed: bool,
    base: Vec<u8>,
    shown: Vec<u8>,
    after: Vec<u8>,
    stray_preview: bool,
}

/// Selects the body, paints the base, previews a buildable drag, then ends at `dy` as `ending`.
fn release_after_preview(ending: Ending, dy: f32) -> Result<Release, String> {
    let mut state = default_launch_state();
    let (hook, _count) = counting_hook();
    let mut renderer =
        PersistentStudioRenderer::new_with_redraw_hook(&state, WIN_W, WIN_H, 1.0, Some(hook))?;
    let handle = grab_handle(&mut renderer, &mut state)?;
    let crop = view_crop(&renderer)?;
    let base = painted_crop(&mut renderer, crop);
    renderer.send_mouse_down(
        handle[0],
        handle[1],
        MouseEventButton::Main,
        Modifiers::empty(),
    );
    renderer.poll_and_settle();
    renderer.send_mouse_move(handle[0], handle[1] + GOOD_PX, MouseEventButtons::Primary);
    settle_until(&mut renderer, |r| {
        preview_volume(r).is_ok_and(|v| v.is_some())
    })?;
    settle_for(&mut renderer, Duration::from_millis(100));
    let shown = painted_crop(&mut renderer, crop);
    let [fx, fy] = [handle[0], handle[1] + dy];
    renderer.send_mouse_move(fx, fy, MouseEventButtons::Primary);
    settle_for(&mut renderer, Duration::from_millis(100));
    match ending {
        Ending::Viewport => renderer.send_mouse_up(fx, fy, MouseEventButton::Main),
        Ending::Panel => {
            let [px, py] = centre_of(&renderer, "rail.workspaces")?;
            renderer.send_mouse_up(px, py, MouseEventButton::Main);
        }
        Ending::CancelThenTopBar => {
            renderer.send_pointer_cancel(fx, fy);
            let [tx, ty] = centre_of(&renderer, "topbar.doc-tabs")?;
            renderer.send_mouse_up(tx, ty, MouseEventButton::Main);
        }
    }
    settle_for(&mut renderer, Duration::from_millis(300));
    renderer.sync_state_from_mounted(&mut state);
    let failed = state.toast.as_ref().is_some_and(|(error, _)| *error);
    let after = painted_crop(&mut renderer, crop);
    let stray_preview = preview_volume(&renderer)?.is_some();
    Ok(Release {
        dy,
        failed,
        base,
        shown,
        after,
        stray_preview,
    })
}

/// The first tried failing distance whose release fails the commit.
fn failed_release(ending: Ending) -> Result<Release, String> {
    let mut tried = Vec::new();
    for dy in FAILING_PX {
        let run = release_after_preview(ending, dy)?;
        if run.failed {
            return Ok(run);
        }
        tried.push(format!("dy={dy} failed={}", run.failed));
    }
    Err(format!(
        "no tried distance failed the commit: {}",
        tried.join("; ")
    ))
}

fn assert_failed_release_shows_base(run: &Release, ending: &str) {
    assert!(
        run.shown != run.base,
        "{ending}: the good preview must change the picture (dy={})",
        run.dy
    );
    assert!(
        !run.stray_preview,
        "{ending}: a failed release must leave no preview in the bridge (dy={})",
        run.dy
    );
    assert!(
        run.after == run.base,
        "{ending}: a failed release must paint the base shape with no other action (dy={})",
        run.dy
    );
}

#[test]
fn presspull_failed_release_repaints_the_base_frame() -> Result<(), String> {
    let _serial = serial();
    let run = failed_release(Ending::Viewport)?;
    assert_failed_release_shows_base(&run, "release over the viewport");
    Ok(())
}

#[test]
fn presspull_failed_release_over_a_panel_repaints_the_base_frame() -> Result<(), String> {
    let _serial = serial();
    let run = failed_release(Ending::Panel)?;
    assert_failed_release_shows_base(&run, "release over a panel");
    Ok(())
}

#[test]
fn presspull_cancel_then_top_bar_release_repaints_the_base_frame() -> Result<(), String> {
    let _serial = serial();
    let run = failed_release(Ending::CancelThenTopBar)?;
    assert_failed_release_shows_base(&run, "pointer cancel then top bar release");
    Ok(())
}

#[test]
fn presspull_release_back_at_the_press_point_adds_nothing() -> Result<(), String> {
    let _serial = serial();
    let mut state = default_launch_state();
    let (hook, _count) = counting_hook();
    let mut renderer =
        PersistentStudioRenderer::new_with_redraw_hook(&state, WIN_W, WIN_H, 1.0, Some(hook))?;
    let handle = grab_handle(&mut renderer, &mut state)?;
    let crop = view_crop(&renderer)?;
    let base = painted_crop(&mut renderer, crop);
    let base_volume = committed_volume(&renderer)?;
    let undo_before = state.history.undo_stack.undo_len();
    renderer.send_mouse_down(
        handle[0],
        handle[1],
        MouseEventButton::Main,
        Modifiers::empty(),
    );
    renderer.poll_and_settle();
    renderer.send_mouse_move(handle[0], handle[1] + GOOD_PX, MouseEventButtons::Primary);
    settle_until(&mut renderer, |r| {
        preview_volume(r).is_ok_and(|v| v.is_some())
    })?;
    renderer.send_mouse_move(handle[0], handle[1], MouseEventButtons::Primary);
    settle_for(&mut renderer, Duration::from_millis(100));
    renderer.send_mouse_up(handle[0], handle[1], MouseEventButton::Main);
    settle_for(&mut renderer, Duration::from_millis(300));
    renderer.sync_state_from_mounted(&mut state);
    assert!(
        preview_volume(&renderer)?.is_none(),
        "a release at the press point must leave no preview"
    );
    assert_eq!(
        state.history.undo_stack.undo_len(),
        undo_before,
        "a release at the press point must add no undo step"
    );
    assert!(
        (committed_volume(&renderer)? - base_volume).abs() <= 1e-9 * base_volume.abs().max(1.0),
        "a release at the press point must not change the shape"
    );
    assert!(
        painted_crop(&mut renderer, crop) == base,
        "a release at the press point must paint the base shape"
    );
    Ok(())
}

#[test]
fn presspull_good_release_commits_the_preview_and_one_undo_restores_the_shape() -> Result<(), String>
{
    let _serial = serial();
    let mut state = default_launch_state();
    let (hook, _count) = counting_hook();
    let mut renderer =
        PersistentStudioRenderer::new_with_redraw_hook(&state, WIN_W, WIN_H, 1.0, Some(hook))?;
    let handle = grab_handle(&mut renderer, &mut state)?;
    let crop = view_crop(&renderer)?;
    let base = painted_crop(&mut renderer, crop);
    let base_volume = committed_volume(&renderer)?;
    renderer.send_mouse_down(
        handle[0],
        handle[1],
        MouseEventButton::Main,
        Modifiers::empty(),
    );
    renderer.poll_and_settle();
    renderer.send_mouse_move(handle[0], handle[1] + GOOD_PX, MouseEventButtons::Primary);
    settle_until(&mut renderer, |r| {
        preview_volume(r).is_ok_and(|v| v.is_some())
    })?;
    settle_for(&mut renderer, Duration::from_millis(100));
    let preview = preview_volume(&renderer)?.ok_or("no preview before the release")? / 1000.0;
    let shown = painted_crop(&mut renderer, crop);
    assert!(shown != base, "the good preview must change the picture");
    renderer.send_mouse_up(handle[0], handle[1] + GOOD_PX, MouseEventButton::Main);
    settle_until_committed(&mut renderer, base_volume)?;
    renderer.sync_state_from_mounted(&mut state);
    assert!(
        preview_volume(&renderer)?.is_none(),
        "a committed release must drop the preview"
    );
    let committed = committed_volume(&renderer)?;
    assert!(
        (committed - preview).abs() <= 0.02 * preview.abs().max(1.0),
        "preview {preview} cm3 must match the committed shape {committed} cm3"
    );
    let committed_frame = painted_crop(&mut renderer, crop);
    assert!(
        committed_frame != base,
        "the committed shape must be painted"
    );
    if !state.undo().map_err(|e| e.to_string())? {
        return Err("the release must leave one undo step".to_owned());
    }
    renderer.sync_mounted_from_state(&state);
    settle_for(&mut renderer, Duration::from_millis(50));
    assert!(
        (committed_volume(&renderer)? - base_volume).abs() <= 1e-9 * base_volume.abs().max(1.0),
        "one undo must restore the base volume"
    );
    assert!(
        painted_crop(&mut renderer, crop) != committed_frame,
        "the undo frame must differ from the committed frame"
    );
    Ok(())
}

#[test]
fn presspull_cancel_after_a_preview_paints_the_base_and_a_later_release_changes_nothing()
-> Result<(), String> {
    let _serial = serial();
    let mut state = default_launch_state();
    let (hook, _count) = counting_hook();
    let mut renderer =
        PersistentStudioRenderer::new_with_redraw_hook(&state, WIN_W, WIN_H, 1.0, Some(hook))?;
    let handle = grab_handle(&mut renderer, &mut state)?;
    let crop = view_crop(&renderer)?;
    let base = painted_crop(&mut renderer, crop);
    let base_volume = committed_volume(&renderer)?;
    let undo_before = state.history.undo_stack.undo_len();
    renderer.send_mouse_down(
        handle[0],
        handle[1],
        MouseEventButton::Main,
        Modifiers::empty(),
    );
    renderer.poll_and_settle();
    renderer.send_mouse_move(handle[0], handle[1] + GOOD_PX, MouseEventButtons::Primary);
    settle_until(&mut renderer, |r| {
        preview_volume(r).is_ok_and(|v| v.is_some())
    })?;
    renderer.sync_state_from_mounted(&mut state);
    state.dismiss_overlays();
    sync_bridge(&renderer.bridge, &state);
    settle_for(&mut renderer, Duration::from_millis(300));
    assert!(
        preview_volume(&renderer)?.is_none(),
        "the Escape handler's cancel must drop the preview"
    );
    assert!(
        painted_crop(&mut renderer, crop) == base,
        "the cancel must paint the base shape"
    );
    renderer.send_mouse_up(handle[0], handle[1] + GOOD_PX, MouseEventButton::Main);
    settle_for(&mut renderer, Duration::from_millis(300));
    renderer.sync_state_from_mounted(&mut state);
    assert!(
        (committed_volume(&renderer)? - base_volume).abs() <= 1e-9 * base_volume.abs().max(1.0),
        "a release after the cancel must not change the document"
    );
    assert_eq!(
        state.history.undo_stack.undo_len(),
        undo_before,
        "a release after the cancel must add no undo step"
    );
    assert!(
        painted_crop(&mut renderer, crop) == base,
        "a release after the cancel must not change the frame"
    );
    Ok(())
}

#[test]
fn presspull_failed_commit_raises_the_revision_and_clears_the_preview() -> Result<(), String> {
    let _serial = serial();
    let mut tried = Vec::new();
    for dy in FAILING_PX {
        let mut state = default_launch_state();
        let (hook, _count) = counting_hook();
        let mut renderer =
            PersistentStudioRenderer::new_with_redraw_hook(&state, WIN_W, WIN_H, 1.0, Some(hook))?;
        let handle = grab_handle(&mut renderer, &mut state)?;
        let mut widget = crate::viewport_bridge::CalibrViewportWidget::new(std::sync::Arc::clone(
            &renderer.bridge,
        ));
        renderer.send_mouse_down(
            handle[0],
            handle[1],
            MouseEventButton::Main,
            Modifiers::empty(),
        );
        renderer.poll_and_settle();
        renderer.send_mouse_move(handle[0], handle[1] + GOOD_PX, MouseEventButtons::Primary);
        settle_until(&mut renderer, |r| {
            preview_volume(r).is_ok_and(|v| v.is_some())
        })?;
        settle_for(&mut renderer, Duration::from_millis(100));
        renderer.sync_state_from_mounted(&mut state);
        let revision_before = state.scene_revision;
        let features_before = state.history.doc.features().len();
        let undo_before = state.history.undo_stack.undo_len();
        assert!(widget.paint_cpu_for_test(160, 120, 1.0), "earlier paint");
        let [fx, fy] = [handle[0], handle[1] + dy];
        renderer.send_mouse_move(fx, fy, MouseEventButtons::Primary);
        settle_for(&mut renderer, Duration::from_millis(100));
        renderer.send_mouse_up(fx, fy, MouseEventButton::Main);
        settle_for(&mut renderer, Duration::from_millis(300));
        renderer.sync_state_from_mounted(&mut state);
        let failed = state.toast.as_ref().is_some_and(|(error, _)| *error);
        tried.push(format!("dy={dy} failed={failed}"));
        if !failed {
            continue;
        }
        assert!(
            state.scene_revision > revision_before,
            "a failed commit must raise the scene revision"
        );
        assert_eq!(state.history.doc.features().len(), features_before);
        assert_eq!(state.history.undo_stack.undo_len(), undo_before);
        crate::viewport_bridge::sync_bridge(&renderer.bridge, &state);
        assert!(
            preview_volume(&renderer)?.is_none(),
            "the bridge must hold no preview after a failed commit"
        );
        assert!(
            dioxus_native::Widget::requires_redraw(&widget),
            "the widget must ask for a repaint after a failed commit"
        );
        return Ok(());
    }
    Err(format!(
        "no tried distance failed the commit: {}",
        tried.join("; ")
    ))
}

/// A default box with its top face selected, so the Push/Pull handle moves that face.
fn face_drag_fixture() -> Result<StudioState, String> {
    let mut state = StudioState::default();
    let _ = state
        .evaluate_and_sync_scene()
        .map_err(|err| err.to_string())?;
    let (bid, body) = state
        .scene
        .bodies
        .iter()
        .next()
        .map(|(bid, body)| (*bid, body.clone()))
        .ok_or("the box has no body")?;
    let face = body
        .mesh
        .welded_triangles
        .iter()
        .enumerate()
        .find(|(_, tri)| {
            tri.iter()
                .all(|&vi| body.mesh.welded_positions[vi][2] > 15.9)
        })
        .and_then(|(t, _)| body.mesh.triangle_faces.get(t).copied())
        .ok_or("the box has no top face")?;
    state.scene.selection.selected_faces.insert((bid, face));
    state.refresh_gizmo_handles();
    Ok(state)
}

#[test]
fn face_drag_changes_frame_on_screen() -> Result<(), String> {
    let _serial = serial();
    let state = face_drag_fixture()?;
    let (hook, _count) = counting_hook();
    let mut renderer =
        PersistentStudioRenderer::new_with_redraw_hook(&state, WIN_W, WIN_H, 1.0, Some(hook))?;
    let handle = gizmo_screen_points(&renderer)?
        .first()
        .copied()
        .ok_or("no Push/Pull handle on the selected face")?;
    let crop = view_crop(&renderer)?;
    let before = painted_crop(&mut renderer, crop);
    let last = drag_to(&mut renderer, handle);
    settle_for(&mut renderer, Duration::from_millis(100));
    let near = painted_crop(&mut renderer, crop);
    assert!(
        near != before,
        "the face drag must change the frame on screen"
    );
    let further = [last[0], last[1] - 60.0];
    renderer.send_mouse_move(further[0], further[1], MouseEventButtons::Primary);
    settle_for(&mut renderer, Duration::from_millis(100));
    let far = painted_crop(&mut renderer, crop);
    assert!(
        far != near,
        "two different distances must give two different frames"
    );
    renderer.send_mouse_up(further[0], further[1], MouseEventButton::Main);
    Ok(())
}

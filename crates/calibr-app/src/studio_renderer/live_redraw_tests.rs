//! Live viewport moves ask the window for one repaint per changed move, driven by real pointer events.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use blitz_traits::events::{MouseEventButton, MouseEventButtons};
use blitz_traits::shell::ShellProvider;
use dioxus_native::prelude::dioxus_html::input_data::keyboard_types::Modifiers;

use super::PersistentStudioRenderer;
use crate::scenes::default_launch_state;
use crate::viewport_bridge::SharedViewportBridge;

type Slot = Arc<Mutex<Option<SharedViewportBridge>>>;

struct Handle<F>(F);

impl<F: Fn() + Send + Sync + 'static> ShellProvider for Handle<F> {
    fn request_redraw(&self) {
        (self.0)();
    }
}

pub(super) fn counting_hook() -> (Arc<dyn ShellProvider>, Arc<AtomicUsize>) {
    let count = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&count);
    let hook: Arc<dyn ShellProvider> = Arc::new(Handle(move || {
        seen.fetch_add(1, Ordering::SeqCst);
    }));
    (hook, count)
}

pub(super) fn live_revision(renderer: &PersistentStudioRenderer) -> Result<u64, String> {
    let bridge = renderer.bridge.lock().map_err(|e| e.to_string())?;
    Ok(bridge.live_overrides.live_revision)
}

pub(super) fn viewcube_hovered(
    renderer: &PersistentStudioRenderer,
) -> Result<Option<bool>, String> {
    let bridge = renderer.bridge.lock().map_err(|e| e.to_string())?;
    Ok(bridge.live_overrides.viewcube_hovered)
}

pub(super) fn viewport_center(renderer: &PersistentStudioRenderer) -> Result<[f32; 2], String> {
    let [x, y, w, h] = renderer
        .element_rect_logical("viewport.surface")
        .ok_or_else(|| "viewport.surface is not laid out".to_string())?;
    Ok([x + w * 0.5, y + h * 0.5])
}

/// Presses `button` at `start`, moves through `steps` (offsets from `start`), and releases.
///
/// Each move is read after it settles. A move that changes the bridge must ask exactly once and a
/// move that does not must ask nothing. Returns `(changed moves, requests)`.
pub(super) fn drag_and_count(
    renderer: &mut PersistentStudioRenderer,
    count: &AtomicUsize,
    start: [f32; 2],
    press: (MouseEventButton, Modifiers),
    steps: &[[f32; 2]],
) -> Result<(usize, usize), String> {
    let [cx, cy] = start;
    let (button, mods) = press;
    let held = match button {
        MouseEventButton::Secondary => MouseEventButtons::Secondary,
        MouseEventButton::Auxiliary => MouseEventButtons::Auxiliary,
        _ => MouseEventButtons::Primary,
    };
    renderer.send_mouse_down(cx, cy, button, mods);
    renderer.poll_and_settle();
    let mut changed_moves = 0;
    let mut requests = 0;
    for [dx, dy] in steps {
        let before_rev = live_revision(renderer)?;
        let before_count = count.load(Ordering::SeqCst);
        renderer.send_mouse_move(cx + dx, cy + dy, held);
        renderer.poll_and_settle();
        let delta = count.load(Ordering::SeqCst) - before_count;
        if live_revision(renderer)? != before_rev {
            changed_moves += 1;
            if delta != 1 {
                return Err(format!("changed move asked {delta} redraws, want 1"));
            }
        } else if delta != 0 {
            return Err(format!("unchanged move asked {delta} redraws, want 0"));
        }
        requests += delta;
    }
    renderer.send_mouse_up(cx, cy, button);
    renderer.poll_and_settle();
    Ok((changed_moves, requests))
}

fn orbit_steps(n: usize) -> Vec<[f32; 2]> {
    (1..=n).map(|i| [6.0 * i as f32, 3.0 * i as f32]).collect()
}

/// Scans the top-right ViewCube area with real moves and returns the first point that hovers it.
fn find_viewcube_point(
    renderer: &mut PersistentStudioRenderer,
) -> Result<Option<[f32; 2]>, String> {
    let [x, y, w, _] = renderer
        .element_rect_logical("viewport.surface")
        .ok_or_else(|| "viewport.surface is not laid out".to_string())?;
    for row in 0..27 {
        for col in 0..27 {
            let px = x + w - 4.0 - 6.0 * col as f32;
            let py = y + 4.0 + 6.0 * row as f32;
            renderer.send_mouse_move(px, py, MouseEventButtons::None);
            renderer.poll_and_settle();
            if viewcube_hovered(renderer)? == Some(true) {
                return Ok(Some([px, py]));
            }
        }
    }
    Ok(None)
}

#[test]
fn orbit_drag_asks_one_redraw_per_changed_move() -> Result<(), String> {
    let state = default_launch_state();
    let (hook, count) = counting_hook();
    let mut renderer =
        PersistentStudioRenderer::new_with_redraw_hook(&state, 1440, 1800, 1.0, Some(hook))?;
    let start = viewport_center(&renderer)?;
    let before = renderer.paint_now();
    let (changed, requests) = drag_and_count(
        &mut renderer,
        &count,
        start,
        (MouseEventButton::Secondary, Modifiers::empty()),
        &orbit_steps(8),
    )?;
    assert!(
        before != renderer.paint_now(),
        "the orbit must change the picture"
    );
    assert_eq!(changed, 8, "every orbit move must change the bridge");
    assert_eq!(requests, 8, "one request per changed orbit move");
    let pan_start = viewport_center(&renderer)?;
    let (changed, requests) = drag_and_count(
        &mut renderer,
        &count,
        pan_start,
        (MouseEventButton::Auxiliary, Modifiers::empty()),
        &orbit_steps(4),
    )?;
    assert_eq!(changed, 4, "every pan move must change the bridge");
    assert_eq!(requests, 4, "one request per changed pan move");
    let zoom_steps: Vec<[f32; 2]> = (1..=4).map(|i| [0.0, 5.0 * i as f32]).collect();
    let (changed, requests) = drag_and_count(
        &mut renderer,
        &count,
        pan_start,
        (MouseEventButton::Auxiliary, Modifiers::CONTROL),
        &zoom_steps,
    )?;
    assert_eq!(changed, 4, "every zoom move must change the bridge");
    assert_eq!(requests, 4, "one request per changed zoom move");
    let settled = count.load(Ordering::SeqCst);
    for _ in 0..5 {
        renderer.poll_and_settle();
    }
    assert_eq!(
        count.load(Ordering::SeqCst),
        settled,
        "idle frames must not ask again"
    );
    Ok(())
}

#[test]
fn viewcube_drag_stays_quiet_in_deadzone_then_asks_once_per_move() -> Result<(), String> {
    let state = default_launch_state();
    let (hook, count) = counting_hook();
    let mut renderer =
        PersistentStudioRenderer::new_with_redraw_hook(&state, 1440, 1800, 1.0, Some(hook))?;
    let start = find_viewcube_point(&mut renderer)?.ok_or("ViewCube not found")?;
    let steps = [[1.0, 1.0], [40.0, 0.0], [46.0, 2.0], [52.0, 4.0]];
    let (changed, requests) = drag_and_count(
        &mut renderer,
        &count,
        start,
        (MouseEventButton::Main, Modifiers::empty()),
        &steps,
    )?;
    assert_eq!(changed, 3, "moves past the deadzone must orbit");
    assert_eq!(requests, 3, "one request per changed ViewCube-drag move");
    Ok(())
}

#[test]
fn viewcube_hover_and_leave_each_ask_once() -> Result<(), String> {
    let state = default_launch_state();
    let (hook, count) = counting_hook();
    let mut renderer =
        PersistentStudioRenderer::new_with_redraw_hook(&state, 1440, 1800, 1.0, Some(hook))?;
    let [hx, hy] = find_viewcube_point(&mut renderer)?.ok_or("ViewCube not found")?;
    renderer.send_mouse_move(hx - 200.0, hy + 200.0, MouseEventButtons::None);
    renderer.poll_and_settle();
    assert_eq!(
        viewcube_hovered(&renderer)?,
        Some(false),
        "moved off the cube"
    );
    let off = count.load(Ordering::SeqCst);
    renderer.send_mouse_move(hx, hy, MouseEventButtons::None);
    renderer.poll_and_settle();
    assert_eq!(viewcube_hovered(&renderer)?, Some(true), "back on the cube");
    assert_eq!(count.load(Ordering::SeqCst), off + 1, "hover-on asks once");
    let at_hover = count.load(Ordering::SeqCst);
    renderer.send_mouse_move(hx - 1.0, hy, MouseEventButtons::None);
    renderer.poll_and_settle();
    assert_eq!(
        count.load(Ordering::SeqCst),
        at_hover,
        "a move inside the highlighted cube must not ask again"
    );
    let before_leave = count.load(Ordering::SeqCst);
    renderer.send_mouse_leave(hx, hy);
    renderer.poll_and_settle();
    assert_eq!(
        viewcube_hovered(&renderer)?,
        Some(false),
        "leave clears the highlight"
    );
    assert_eq!(
        count.load(Ordering::SeqCst),
        before_leave + 1,
        "leave asks once"
    );
    Ok(())
}

#[test]
fn live_moves_without_a_change_ask_nothing() -> Result<(), String> {
    let state = default_launch_state();
    let (hook, count) = counting_hook();
    let mut renderer =
        PersistentStudioRenderer::new_with_redraw_hook(&state, 1440, 1800, 1.0, Some(hook))?;
    let [cx, cy] = viewport_center(&renderer)?;
    renderer.send_mouse_move(cx, cy, MouseEventButtons::None);
    renderer.poll_and_settle();
    let settled = count.load(Ordering::SeqCst);
    renderer.send_mouse_move(cx, cy, MouseEventButtons::None);
    renderer.poll_and_settle();
    assert_eq!(
        count.load(Ordering::SeqCst),
        settled,
        "repeated identical move"
    );
    for _ in 0..5 {
        renderer.poll_and_settle();
    }
    assert_eq!(
        count.load(Ordering::SeqCst),
        settled,
        "idle frames must not loop"
    );
    Ok(())
}

#[test]
fn hover_moves_ask_once_per_hover_change() -> Result<(), String> {
    let state = default_launch_state();
    let (hook, count) = counting_hook();
    let mut renderer =
        PersistentStudioRenderer::new_with_redraw_hook(&state, 1440, 1800, 1.0, Some(hook))?;
    let [cx, cy] = viewport_center(&renderer)?;
    let mut changed_moves = 0;
    for i in 0..40 {
        let before_rev = live_revision(&renderer)?;
        let before_count = count.load(Ordering::SeqCst);
        let x = cx + (i as f32 - 20.0) * 8.0;
        renderer.send_mouse_move(x, cy, MouseEventButtons::None);
        renderer.poll_and_settle();
        let delta = count.load(Ordering::SeqCst) - before_count;
        if live_revision(&renderer)? != before_rev {
            changed_moves += 1;
            assert_eq!(delta, 1, "hover change at step {i} must ask once");
        } else {
            assert_eq!(delta, 0, "unchanged hover at step {i} must not ask");
        }
    }
    assert!(
        changed_moves > 0,
        "hover sweep must change hover at least once"
    );
    Ok(())
}

#[test]
fn redraw_is_asked_after_bridge_lock_is_released() -> Result<(), String> {
    let slot: Slot = Arc::new(Mutex::new(None));
    let results: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let count = Arc::new(AtomicUsize::new(0));
    let hook_slot = Arc::clone(&slot);
    let hook_results = Arc::clone(&results);
    let hook_count = Arc::clone(&count);
    let hook: Arc<dyn ShellProvider> = Arc::new(Handle(move || {
        hook_count.fetch_add(1, Ordering::SeqCst);
        let bridge = hook_slot.lock().ok().and_then(|guard| guard.clone());
        if let Some(bridge) = bridge {
            let free = bridge.try_lock().is_ok();
            if let Ok(mut out) = hook_results.lock() {
                out.push(free);
            }
        }
    }));
    let state = default_launch_state();
    let mut renderer =
        PersistentStudioRenderer::new_with_redraw_hook(&state, 1440, 1800, 1.0, Some(hook))?;
    if let Ok(mut guard) = slot.lock() {
        *guard = Some(Arc::clone(&renderer.bridge));
    }
    let start = viewport_center(&renderer)?;
    drag_and_count(
        &mut renderer,
        &count,
        start,
        (MouseEventButton::Secondary, Modifiers::empty()),
        &orbit_steps(3),
    )?;
    let out = results.lock().map_err(|e| e.to_string())?;
    assert!(!out.is_empty(), "hook must have been asked");
    assert!(out.iter().all(|free| *free), "bridge lock held during ask");
    Ok(())
}

#[test]
fn live_drag_without_window_or_hook_still_syncs_bridge() -> Result<(), String> {
    let state = default_launch_state();
    let mut renderer = PersistentStudioRenderer::new(&state, 1440, 1800, 1.0)?;
    let [cx, cy] = viewport_center(&renderer)?;
    renderer.send_mouse_down(cx, cy, MouseEventButton::Secondary, Modifiers::empty());
    renderer.poll_and_settle();
    let mut revisions = vec![live_revision(&renderer)?];
    for [dx, dy] in orbit_steps(4) {
        renderer.send_mouse_move(cx + dx, cy + dy, MouseEventButtons::Secondary);
        renderer.poll_and_settle();
        revisions.push(live_revision(&renderer)?);
    }
    renderer.send_mouse_up(cx, cy, MouseEventButton::Secondary);
    renderer.poll_and_settle();
    assert!(
        revisions.windows(2).any(|w| w[0] != w[1]),
        "drag must still sync the bridge, revisions {revisions:?}"
    );
    Ok(())
}

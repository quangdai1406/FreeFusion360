//! Sketch, gizmo and widget redraw checks, driven by real pointer events on the headless studio.

use blitz_traits::events::{MouseEventButton, MouseEventButtons};
use calibr_axp::StudioAction;
use dioxus_native::Widget;
use dioxus_native::prelude::dioxus_html::input_data::keyboard_types::Modifiers;

use super::PersistentStudioRenderer;
use super::live_redraw_tests::{counting_hook, drag_and_count, live_revision, viewport_center};
use crate::scenes::default_launch_state;
use crate::state::{StudioState, compute_layout};
use crate::viewport_bridge::CalibrViewportWidget;

pub(super) const WIN_W: u32 = 1440;
pub(super) const WIN_H: u32 = 1800;

/// A blank studio with an xy sketch started through the action layer, and a 20 x 20 rectangle at
/// (20, 10) to (40, 30) mm, which sits on the viewport centre in the top view
/// committed through the action layer when `with_rect` is set.
pub(super) fn sketch_state(with_rect: bool) -> Result<StudioState, String> {
    let mut state = StudioState::blank();
    state
        .dispatch_action(&StudioAction::SketchStart {
            plane: Some("xy".to_owned()),
            offset_mm: Some(0.0),
            body_id: None,
            face_index: None,
        })
        .map_err(|err| format!("sketch_start failed: {err}"))?;
    state
        .dispatch_action(&StudioAction::ViewStandard {
            view: "top".to_owned(),
        })
        .map_err(|err| format!("view_standard failed: {err}"))?;
    if with_rect {
        state
            .dispatch_action(&StudioAction::SketchDrawRect {
                min: [20.0, 10.0],
                max: [40.0, 30.0],
            })
            .map_err(|err| format!("sketch_draw_rect failed: {err}"))?;
    }
    let metrics = compute_layout(&state, WIN_W, WIN_H);
    state.set_viewport_size(metrics.viewport_rect[2], metrics.viewport_rect[3]);
    Ok(state)
}

/// Window logical coordinates of sketch point `uv` (mm), projected with the live bridge camera
/// that the renderer draws with.
pub(super) fn sketch_point(
    renderer: &PersistentStudioRenderer,
    state: &StudioState,
    uv: [f64; 2],
) -> Result<[f32; 2], String> {
    let [sx, sy, w, h] = renderer
        .element_rect_logical("viewport.surface")
        .ok_or("viewport.surface is not laid out")?;
    let (sketch, _) = state.active_sketch.as_ref().ok_or("no active sketch")?;
    let world = sketch.plane.lift_point(uv);
    let bridge = renderer.bridge.lock().map_err(|e| e.to_string())?;
    let camera = bridge
        .live_overrides
        .camera
        .as_ref()
        .unwrap_or(&bridge.latest.scene.camera);
    let p = camera
        .project_point(world, w as u32, h as u32)
        .ok_or_else(|| format!("sketch point {uv:?} does not project"))?;
    Ok([sx + p[0], sy + p[1]])
}

fn offsets_to(from: [f32; 2], targets: &[[f32; 2]]) -> Vec<[f32; 2]> {
    targets
        .iter()
        .map(|t| [t[0] - from[0], t[1] - from[1]])
        .collect()
}

#[test]
fn sketch_rubber_band_asks_once_per_changed_move() -> Result<(), String> {
    let mut state = sketch_state(false)?;
    let (hook, count) = counting_hook();
    let mut renderer =
        PersistentStudioRenderer::new_with_redraw_hook(&state, WIN_W, WIN_H, 1.0, Some(hook))?;
    renderer.ui_click_id("tool.rect", &mut state)?;
    let start = sketch_point(&renderer, &state, [22.0, 12.0])?;
    let targets = [
        sketch_point(&renderer, &state, [26.0, 16.0])?,
        sketch_point(&renderer, &state, [30.0, 20.0])?,
        sketch_point(&renderer, &state, [34.0, 24.0])?,
        sketch_point(&renderer, &state, [38.0, 28.0])?,
    ];
    let steps = offsets_to(start, &targets);
    let before = renderer.paint_now();
    let (changed, requests) = drag_and_count(
        &mut renderer,
        &count,
        start,
        (MouseEventButton::Main, Modifiers::empty()),
        &steps,
    )?;
    assert!(
        changed >= 3,
        "rubber band must change on the moves, got {changed}"
    );
    assert_eq!(
        requests, changed,
        "one request per changed rubber-band move"
    );
    assert!(
        before != renderer.paint_now(),
        "the moves must change the picture"
    );
    Ok(())
}

#[test]
fn sketch_point_drag_asks_once_per_changed_move() -> Result<(), String> {
    let state = sketch_state(true)?;
    let (hook, count) = counting_hook();
    let mut renderer =
        PersistentStudioRenderer::new_with_redraw_hook(&state, WIN_W, WIN_H, 1.0, Some(hook))?;
    let start = sketch_point(&renderer, &state, [40.0, 30.0])?;
    let targets = [
        sketch_point(&renderer, &state, [39.0, 29.0])?,
        sketch_point(&renderer, &state, [38.0, 28.0])?,
        sketch_point(&renderer, &state, [37.0, 27.0])?,
        sketch_point(&renderer, &state, [35.0, 25.0])?,
        sketch_point(&renderer, &state, [33.0, 23.0])?,
    ];
    let steps = offsets_to(start, &targets);
    let (changed, requests) = drag_and_count(
        &mut renderer,
        &count,
        start,
        (MouseEventButton::Main, Modifiers::empty()),
        &steps,
    )?;
    assert!(changed >= 1, "sketch point drag never changed the sketch");
    assert_eq!(requests, changed, "one request per changed point-drag move");
    Ok(())
}

#[test]
fn sketch_constraint_hover_and_repeat_and_leave_ask_correctly() -> Result<(), String> {
    let mut state = sketch_state(true)?;
    let seg = state
        .active_sketch
        .as_ref()
        .and_then(|(sk, _)| sk.segments.keys().next().copied())
        .ok_or("sketch has no segment")?;
    state
        .dispatch_action(&StudioAction::SketchAddConstraint {
            kind: "horizontal".to_owned(),
            segment_a: Some(seg.0),
            segment_b: None,
            point_a: None,
            point_b: None,
            value_mm: None,
        })
        .map_err(|err| format!("add constraint failed: {err}"))?;
    let (glyph_id, glyph) = *state
        .sketch_constraint_glyph_hits()
        .first()
        .ok_or("no constraint glyph")?;
    let (hook, count) = counting_hook();
    let mut renderer =
        PersistentStudioRenderer::new_with_redraw_hook(&state, WIN_W, WIN_H, 1.0, Some(hook))?;
    let [sx, sy, _, _] = renderer
        .element_rect_logical("viewport.surface")
        .ok_or("viewport.surface is not laid out")?;
    let on = [sx + glyph[0] as f32, sy + glyph[1] as f32];
    let [_, _, vw, vh] = renderer
        .element_rect_logical("viewport.surface")
        .ok_or("viewport.surface is not laid out")?;
    let off = [sx + vw * 0.9, sy + vh * 0.5];

    let before = count.load(std::sync::atomic::Ordering::SeqCst);
    renderer.send_mouse_move(on[0], on[1], MouseEventButtons::None);
    renderer.poll_and_settle();
    assert_eq!(
        hovered_constraint(&renderer)?,
        Some(glyph_id),
        "glyph hover must register"
    );
    assert_eq!(
        count_since(&count, before),
        1,
        "hover on the glyph asks once"
    );

    let before = count.load(std::sync::atomic::Ordering::SeqCst);
    renderer.send_mouse_move(on[0], on[1], MouseEventButtons::None);
    renderer.poll_and_settle();
    assert_eq!(
        count_since(&count, before),
        0,
        "repeated identical sketch point asks nothing"
    );

    let before = count.load(std::sync::atomic::Ordering::SeqCst);
    renderer.send_mouse_move(off[0], off[1], MouseEventButtons::None);
    renderer.poll_and_settle();
    assert_eq!(
        hovered_constraint(&renderer)?,
        None,
        "moving away clears the hover"
    );
    assert_eq!(count_since(&count, before), 1, "hover off asks once");

    let before = count.load(std::sync::atomic::Ordering::SeqCst);
    renderer.send_mouse_leave(off[0], off[1]);
    renderer.poll_and_settle();
    assert_eq!(
        count_since(&count, before),
        0,
        "mouseleave with no ViewCube highlight asks nothing"
    );
    Ok(())
}

fn count_since(count: &std::sync::atomic::AtomicUsize, before: usize) -> usize {
    count
        .load(std::sync::atomic::Ordering::SeqCst)
        .saturating_sub(before)
}

fn hovered_constraint(
    renderer: &PersistentStudioRenderer,
) -> Result<Option<calibr::sketch::SketchConstraintId>, String> {
    let bridge = renderer.bridge.lock().map_err(|e| e.to_string())?;
    Ok(bridge.latest.hovered_sketch_constraint)
}

#[test]
fn gizmo_drag_asks_once_per_changed_move() -> Result<(), String> {
    let mut state = default_launch_state();
    let (hook, count) = counting_hook();
    let mut renderer =
        PersistentStudioRenderer::new_with_redraw_hook(&state, WIN_W, WIN_H, 1.0, Some(hook))?;
    let [cx, cy] = viewport_center(&renderer)?;
    renderer.ui_click_at_logical(cx, cy, &mut state)?;
    renderer.poll_and_settle();
    let handles = gizmo_screen_points(&renderer)?;
    let handle = *handles
        .first()
        .ok_or("no gizmo handle after selecting the body")?;
    let steps: Vec<[f32; 2]> = (1..=5).map(|i| [4.0 * i as f32, 0.0]).collect();
    let (changed, requests) = drag_and_count(
        &mut renderer,
        &count,
        handle,
        (MouseEventButton::Main, Modifiers::empty()),
        &steps,
    )?;
    assert!(changed >= 1, "gizmo drag never changed the bridge");
    assert_eq!(requests, changed, "one request per changed gizmo move");
    Ok(())
}

/// Logical window coordinates of each gizmo handle origin in the live viewport.
fn gizmo_screen_points(renderer: &PersistentStudioRenderer) -> Result<Vec<[f32; 2]>, String> {
    let [sx, sy, _, _] = renderer
        .element_rect_logical("viewport.surface")
        .ok_or("viewport.surface is not laid out")?;
    let bridge = renderer.bridge.lock().map_err(|e| e.to_string())?;
    let camera = bridge
        .live_overrides
        .camera
        .as_ref()
        .unwrap_or(&bridge.latest.scene.camera);
    let handles = bridge
        .live_overrides
        .gizmo_handles
        .as_deref()
        .unwrap_or(&bridge.latest.gizmo_handles);
    let (w, h) = bridge.last_size;
    Ok(handles
        .iter()
        .filter_map(|hd| camera.project_point(hd.origin, w, h))
        .map(|p| [sx + p[0], sy + p[1]])
        .collect())
}

#[test]
fn widget_needs_no_redraw_after_one_change_and_one_paint() -> Result<(), String> {
    let state = default_launch_state();
    let (hook, count) = counting_hook();
    let mut renderer =
        PersistentStudioRenderer::new_with_redraw_hook(&state, WIN_W, WIN_H, 1.0, Some(hook))?;
    let mut widget = CalibrViewportWidget::new(std::sync::Arc::clone(&renderer.bridge));
    assert!(widget.paint_cpu_for_test(160, 120, 1.0), "initial paint");
    let start = viewport_center(&renderer)?;
    renderer.send_mouse_down(
        start[0],
        start[1],
        MouseEventButton::Secondary,
        Modifiers::empty(),
    );
    renderer.poll_and_settle();
    let before_rev = live_revision(&renderer)?;
    let before_count = count.load(std::sync::atomic::Ordering::SeqCst);
    renderer.send_mouse_move(
        start[0] + 12.0,
        start[1] + 6.0,
        MouseEventButtons::Secondary,
    );
    renderer.poll_and_settle();
    assert_ne!(live_revision(&renderer)?, before_rev, "one live change");
    assert_eq!(count_since(&count, before_count), 1, "the change asks once");
    assert!(widget.paint_cpu_for_test(160, 120, 1.0), "one paint");
    assert!(
        !widget.requires_redraw(),
        "no redraw needed after one change and one paint"
    );
    let settled = count.load(std::sync::atomic::Ordering::SeqCst);
    for _ in 0..5 {
        renderer.poll_and_settle();
    }
    assert_eq!(
        count.load(std::sync::atomic::Ordering::SeqCst),
        settled,
        "no further request without new input"
    );
    renderer.send_mouse_up(start[0] + 12.0, start[1] + 6.0, MouseEventButton::Secondary);
    Ok(())
}

//! Sketch size label checks: real pointer, wheel and key events, label read back from the document.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use blitz_dom::{Document as _, ElementData, NodeId};
use blitz_traits::events::{
    BlitzWheelDelta, BlitzWheelEvent, BlitzWheelPhase, BlitzWheelSource, MouseEventButton,
    MouseEventButtons, Point, PointerCoords, UiEvent,
};
use dioxus_native::prelude::dioxus_html::input_data::keyboard_types::Modifiers;

use super::PersistentStudioRenderer;
use super::live_redraw_sketch_tests::{WIN_H, WIN_W, sketch_point, sketch_state};
use super::live_redraw_tests::{counting_hook, live_revision};
use crate::state::{StudioState, WorkspaceMode};

/// Label text and its `(left, top)` position, or `None` when the label is centred (no sketch).
type Label = (String, Option<[f32; 2]>);

const CLASS: &str = "sketch-live-dims";

fn style_value(style: &str, key: &str) -> Option<f32> {
    style
        .split(';')
        .map(str::trim)
        .find_map(|decl| decl.strip_prefix(key)?.strip_prefix(':'))
        .and_then(|value| value.trim().strip_suffix("px"))
        .and_then(|value| value.parse::<f32>().ok())
}

fn attribute(element: &ElementData, name: &str) -> Option<String> {
    element
        .attrs()
        .iter()
        .find(|attr| &*attr.name.local == name)
        .map(|attr| attr.value.to_string())
}

/// The one dimension label in the document, or `None` when there is none.
fn size_label(renderer: &PersistentStudioRenderer) -> Result<Option<Label>, String> {
    let inner = renderer.doc.inner.borrow();
    let mut ids: Vec<NodeId> = Vec::new();
    inner.visit(|id, _| ids.push(id));
    let mut found: Vec<Label> = Vec::new();
    for id in ids {
        let Some(node) = inner.get_node(id) else {
            continue;
        };
        let Some(element) = node.element_data() else {
            continue;
        };
        let is_label =
            attribute(element, "class").is_some_and(|class| class.split(' ').any(|c| c == CLASS));
        let text = node.text_content().trim().to_owned();
        if !is_label || !text.ends_with(" mm") {
            continue;
        }
        let style = attribute(element, "style").unwrap_or_default();
        let pos = match (style_value(&style, "left"), style_value(&style, "top")) {
            (Some(x), Some(y)) => Some([x, y]),
            _ => None,
        };
        found.push((text, pos));
    }
    match found.len() {
        0 => Ok(None),
        1 => Ok(found.pop()),
        n => Err(format!("{n} size labels in the document")),
    }
}

fn shown(renderer: &PersistentStudioRenderer) -> Result<Label, String> {
    size_label(renderer)?.ok_or_else(|| "no size label in the document".to_owned())
}

fn text_of(width: f64, height: f64) -> String {
    format!("{width:.1} × {height:.1} mm")
}

fn rect_session(
    with_rect: bool,
) -> Result<(StudioState, PersistentStudioRenderer, Arc<AtomicUsize>), String> {
    let mut state = sketch_state(with_rect)?;
    let (hook, count) = counting_hook();
    let mut renderer =
        PersistentStudioRenderer::new_with_redraw_hook(&state, WIN_W, WIN_H, 1.0, Some(hook))?;
    renderer.ui_click_id("tool.rect", &mut state)?;
    Ok((state, renderer, count))
}

fn click_uv(
    renderer: &mut PersistentStudioRenderer,
    state: &mut StudioState,
    uv: [f64; 2],
) -> Result<(), String> {
    let p = sketch_point(renderer, state, uv)?;
    renderer.ui_click_at_logical(p[0], p[1], state)?;
    renderer.poll_and_settle();
    Ok(())
}

fn move_uv(
    renderer: &mut PersistentStudioRenderer,
    state: &StudioState,
    uv: [f64; 2],
) -> Result<(), String> {
    let p = sketch_point(renderer, state, uv)?;
    renderer.send_mouse_move(p[0], p[1], MouseEventButtons::None);
    renderer.poll_and_settle();
    Ok(())
}

fn wheel(renderer: &mut PersistentStudioRenderer, at: [f32; 2], delta_y: f64) {
    let [x, y] = at;
    let coords = PointerCoords {
        page_x: x,
        page_y: y,
        screen_x: x,
        screen_y: y,
        client_x: x,
        client_y: y,
    };
    renderer
        .doc
        .handle_ui_event(UiEvent::Wheel(BlitzWheelEvent {
            delta: BlitzWheelDelta::Pixels(0.0, delta_y),
            phase: BlitzWheelPhase::Moved,
            source: BlitzWheelSource::Wheel,
            coords,
            buttons: MouseEventButtons::None,
            mods: Modifiers::empty(),
            element: Point { x, y },
        }));
    renderer.poll_and_settle();
}

fn expect_offset(
    before: [f32; 2],
    after: [f32; 2],
    point_before: [f32; 2],
    point_after: [f32; 2],
    what: &str,
) -> Result<(), String> {
    let label = [after[0] - before[0], after[1] - before[1]];
    let moved = [
        point_after[0] - point_before[0],
        point_after[1] - point_before[1],
    ];
    if (label[0] - moved[0]).abs() > 1.5 || (label[1] - moved[1]).abs() > 1.5 {
        return Err(format!(
            "{what}: label moved by {label:?} but the point moved by {moved:?}"
        ));
    }
    Ok(())
}

/// Escape runs `StudioState::dismiss_overlays` from the window key loop, which the headless renderer does not drive.
fn escape(renderer: &mut PersistentStudioRenderer, state: &mut StudioState) {
    renderer.sync_state_from_mounted(state);
    state.dismiss_overlays();
    renderer.sync_mounted_from_state(state);
}

fn pos_or_err(label: &Label) -> Result<[f32; 2], String> {
    label
        .1
        .ok_or_else(|| "label has no position (sketch missing)".to_owned())
}

#[test]
fn c1_live_moves_show_the_live_size_and_follow_the_pointer() -> Result<(), String> {
    let (mut state, mut renderer, _count) = rect_session(false)?;
    click_uv(&mut renderer, &mut state, [20.0, 10.0])?;

    move_uv(&mut renderer, &state, [26.0, 16.0])?;
    let first = shown(&renderer)?;
    assert_eq!(first.0, text_of(6.0, 6.0), "first live move");

    move_uv(&mut renderer, &state, [30.0, 20.0])?;
    let second = shown(&renderer)?;
    assert_eq!(second.0, text_of(10.0, 10.0), "second live move");

    let mirrored = [10.0, 0.0];
    move_uv(&mut renderer, &state, mirrored)?;
    let third = shown(&renderer)?;
    assert_eq!(
        third.0,
        text_of(10.0, 10.0),
        "mirrored point keeps the same size text"
    );
    expect_offset(
        pos_or_err(&second)?,
        pos_or_err(&third)?,
        sketch_point(&renderer, &state, [30.0, 20.0])?,
        sketch_point(&renderer, &state, mirrored)?,
        "mirrored move",
    )?;

    let [sx, sy, w, h] = renderer
        .element_rect_logical("viewport.surface")
        .ok_or("viewport.surface is not laid out")?;
    renderer.send_mouse_move(sx + w - 3.0, sy + h - 3.0, MouseEventButtons::None);
    renderer.poll_and_settle();
    let corner = pos_or_err(&shown(&renderer)?)?;
    let max_x = (w - 148.0).max(12.0);
    let max_y = (h - 56.0).max(44.0);
    if corner[0] < 11.5 || corner[0] > max_x + 0.5 || corner[1] < 43.5 || corner[1] > max_y + 0.5 {
        return Err(format!("corner label {corner:?} left the clamp bounds"));
    }
    Ok(())
}

#[test]
fn c2_finishing_or_cancelling_the_rect_removes_the_label_for_good() -> Result<(), String> {
    let (mut state, mut renderer, _count) = rect_session(false)?;
    click_uv(&mut renderer, &mut state, [20.0, 10.0])?;
    move_uv(&mut renderer, &state, [40.0, 30.0])?;
    assert_eq!(
        shown(&renderer)?.0,
        text_of(20.0, 20.0),
        "live before finish"
    );
    click_uv(&mut renderer, &mut state, [40.0, 30.0])?;
    if size_label(&renderer)?.is_some() {
        return Err("label still shown after the rect was finished".to_owned());
    }
    move_uv(&mut renderer, &state, [38.0, 28.0])?;
    if size_label(&renderer)?.is_some() {
        return Err("label came back on a move after finish".to_owned());
    }
    click_uv(&mut renderer, &mut state, [20.0, 10.0])?;
    move_uv(&mut renderer, &state, [40.0, 30.0])?;
    let again = shown(&renderer)?;
    if again.0 != text_of(20.0, 20.0) {
        return Err(format!("new rect showed {:?}, not 20.0 × 20.0 mm", again.0));
    }
    Ok(())
}

#[test]
fn c2_escape_cancels_the_segment_and_its_label() -> Result<(), String> {
    let (mut state, mut renderer, _count) = rect_session(false)?;
    click_uv(&mut renderer, &mut state, [20.0, 10.0])?;
    move_uv(&mut renderer, &state, [30.0, 20.0])?;
    shown(&renderer)?;
    escape(&mut renderer, &mut state);
    if size_label(&renderer)?.is_some() {
        return Err("label still shown after Escape".to_owned());
    }
    move_uv(&mut renderer, &state, [34.0, 24.0])?;
    if size_label(&renderer)?.is_some() {
        return Err("label came back on a move after Escape".to_owned());
    }
    Ok(())
}

#[test]
fn c3_escape_with_the_palette_open_leaves_no_label() -> Result<(), String> {
    let (mut state, mut renderer, _count) = rect_session(false)?;
    click_uv(&mut renderer, &mut state, [20.0, 10.0])?;
    move_uv(&mut renderer, &state, [30.0, 20.0])?;
    shown(&renderer)?;
    renderer.sync_state_from_mounted(&mut state);
    state.toggle_command_palette();
    renderer.sync_mounted_from_state(&state);
    escape(&mut renderer, &mut state);
    if size_label(&renderer)?.is_some() {
        return Err("label on the frame after Escape with the palette open".to_owned());
    }
    move_uv(&mut renderer, &state, [36.0, 26.0])?;
    if size_label(&renderer)?.is_some() {
        return Err("label came back on a later move".to_owned());
    }
    Ok(())
}

#[test]
fn c4_a_state_only_write_keeps_the_live_size_and_position() -> Result<(), String> {
    let (mut state, mut renderer, _count) = rect_session(false)?;
    click_uv(&mut renderer, &mut state, [20.0, 10.0])?;
    move_uv(&mut renderer, &state, [30.0, 20.0])?;
    let before = shown(&renderer)?;
    renderer.ui_key_press("F3", &mut state)?;
    let after = shown(&renderer)?;
    if after != before {
        return Err(format!("F3 changed the label from {before:?} to {after:?}"));
    }
    renderer.ui_key_press("F8", &mut state)?;
    let ortho = shown(&renderer)?;
    if ortho.0 != before.0 {
        return Err(format!("F8 changed the label text to {:?}", ortho.0));
    }
    move_uv(&mut renderer, &state, [34.0, 24.0])?;
    let next = shown(&renderer)?;
    if next.0 != text_of(14.0, 14.0) {
        return Err(format!("next move showed {:?}, not 14.0 × 14.0 mm", next.0));
    }
    Ok(())
}

#[test]
fn c5_undo_mid_segment_follows_the_bridge_and_the_live_size_returns() -> Result<(), String> {
    let (mut state, mut renderer, _count) = rect_session(true)?;
    click_uv(&mut renderer, &mut state, [4.0, 4.0])?;
    move_uv(&mut renderer, &state, [10.0, 12.0])?;
    assert_eq!(shown(&renderer)?.0, text_of(6.0, 8.0), "live before undo");
    renderer.sync_state_from_mounted(&mut state);
    state.undo().map_err(|err| err.to_string())?;
    renderer.sync_mounted_from_state(&state);
    let (anchor, hover) = {
        let bridge = renderer.bridge.lock().map_err(|e| e.to_string())?;
        (
            bridge.latest.sketch_draw_anchor,
            bridge.latest.sketch_hover_point,
        )
    };
    match (anchor, hover, size_label(&renderer)?) {
        (Some(a), Some(h), Some((text, _))) => {
            let expected = text_of((h[0] - a[0]).abs(), (h[1] - a[1]).abs());
            if text != expected {
                return Err(format!(
                    "after undo label {text:?}, bridge says {expected:?}"
                ));
            }
        }
        (None, _, None) | (_, None, None) => {}
        (a, h, label) => {
            return Err(format!(
                "after undo bridge anchor {a:?} hover {h:?} but label {label:?}"
            ));
        }
    }
    renderer.sync_state_from_mounted(&mut state);
    if state.sketch_draw_anchor.is_some() {
        escape(&mut renderer, &mut state);
    }
    click_uv(&mut renderer, &mut state, [4.0, 4.0])?;
    move_uv(&mut renderer, &state, [10.0, 12.0])?;
    if shown(&renderer)?.0 != text_of(6.0, 8.0) {
        return Err("moving back to the earlier point did not show the live size again".to_owned());
    }
    Ok(())
}

#[test]
fn c6_wheel_zoom_and_middle_pan_keep_the_label_on_the_hover_point() -> Result<(), String> {
    let (mut state, mut renderer, _count) = rect_session(false)?;
    click_uv(&mut renderer, &mut state, [20.0, 10.0])?;
    let hover = [40.0, 28.0];
    move_uv(&mut renderer, &state, hover)?;
    let start = pos_or_err(&shown(&renderer)?)?;
    let point_start = sketch_point(&renderer, &state, hover)?;

    let [sx, sy, w, h] = renderer
        .element_rect_logical("viewport.surface")
        .ok_or("viewport.surface is not laid out")?;
    let at_hover = point_start;
    renderer.send_mouse_move(at_hover[0], at_hover[1], MouseEventButtons::None);
    renderer.poll_and_settle();
    wheel(&mut renderer, at_hover, -120.0);
    let point_zoomed = sketch_point(&renderer, &state, hover)?;
    if (point_zoomed[0] - point_start[0]).abs() < 0.5
        && (point_zoomed[1] - point_start[1]).abs() < 0.5
    {
        return Err("the wheel did not move the camera".to_owned());
    }
    let zoomed = pos_or_err(&shown(&renderer)?)?;
    expect_offset(start, zoomed, point_start, point_zoomed, "wheel zoom")?;

    let centre = [sx + w * 0.5, sy + h * 0.5];
    renderer.send_mouse_down(
        centre[0],
        centre[1],
        MouseEventButton::Auxiliary,
        Modifiers::empty(),
    );
    renderer.poll_and_settle();
    let dragged = [centre[0] + 24.0, centre[1] + 10.0];
    renderer.send_mouse_move(dragged[0], dragged[1], MouseEventButtons::Auxiliary);
    renderer.poll_and_settle();
    let point_panned = sketch_point(&renderer, &state, hover)?;
    let during = pos_or_err(&shown(&renderer)?)?;
    expect_offset(zoomed, during, point_zoomed, point_panned, "pan drag")?;
    renderer.send_mouse_up(dragged[0], dragged[1], MouseEventButton::Auxiliary);
    renderer.poll_and_settle();
    let after = pos_or_err(&shown(&renderer)?)?;
    expect_offset(
        during,
        after,
        point_panned,
        sketch_point(&renderer, &state, hover)?,
        "after pan",
    )
}

#[test]
fn c7_tool_change_mid_segment_leaves_no_label_even_after_a_move() -> Result<(), String> {
    let (mut state, mut renderer, _count) = rect_session(false)?;
    click_uv(&mut renderer, &mut state, [20.0, 10.0])?;
    move_uv(&mut renderer, &state, [30.0, 20.0])?;
    shown(&renderer)?;
    renderer.ui_click_id("tool.line", &mut state)?;
    if size_label(&renderer)?.is_some() {
        return Err("label kept after switching to the line tool".to_owned());
    }
    move_uv(&mut renderer, &state, [34.0, 24.0])?;
    if size_label(&renderer)?.is_some() {
        return Err("label came back on a line-tool move".to_owned());
    }
    renderer.ui_click_id("tool.rect", &mut state)?;
    move_uv(&mut renderer, &state, [36.0, 26.0])?;
    if size_label(&renderer)?.is_some() {
        return Err("label came back after returning to the rect tool".to_owned());
    }
    Ok(())
}

#[test]
fn n1_live_moves_leave_the_document_and_its_revisions_alone() -> Result<(), String> {
    let (mut state, mut renderer, count) = rect_session(false)?;
    click_uv(&mut renderer, &mut state, [20.0, 10.0])?;
    for _ in 0..3 {
        renderer.poll_and_settle();
    }
    let revisions = |renderer: &PersistentStudioRenderer| -> Result<(u64, u64), String> {
        let bridge = renderer.bridge.lock().map_err(|e| e.to_string())?;
        Ok((bridge.latest.scene_revision, bridge.latest.sketch_revision))
    };
    let before = revisions(&renderer)?;
    let live_before = live_revision(&renderer)?;
    let requests_before = count.load(Ordering::SeqCst);
    let undo_before = (
        state.history.undo_stack.undo_len(),
        state.sketch_undo_stack.len(),
    );
    for uv in [[26.0, 16.0], [30.0, 20.0], [34.0, 24.0]] {
        move_uv(&mut renderer, &state, uv)?;
    }
    let undo_after = (
        state.history.undo_stack.undo_len(),
        state.sketch_undo_stack.len(),
    );
    if undo_after != undo_before {
        return Err(format!(
            "live moves changed the undo depth from {undo_before:?} to {undo_after:?}"
        ));
    }
    if revisions(&renderer)? != before {
        return Err("live moves changed the state revisions the bridge was built from".to_owned());
    }
    if live_revision(&renderer)? == live_before {
        return Err("live moves did not change the bridge".to_owned());
    }
    if count.load(Ordering::SeqCst) == requests_before {
        return Err("live moves asked no redraw".to_owned());
    }
    Ok(())
}

#[test]
fn n2_repeated_moves_and_idle_settles_write_and_ask_nothing() -> Result<(), String> {
    let (mut state, mut renderer, count) = rect_session(false)?;
    click_uv(&mut renderer, &mut state, [20.0, 10.0])?;
    move_uv(&mut renderer, &state, [30.0, 20.0])?;
    let shown_before = shown(&renderer)?;
    let requests = count.load(Ordering::SeqCst);
    move_uv(&mut renderer, &state, [30.0, 20.0])?;
    if count.load(Ordering::SeqCst) != requests {
        return Err("repeated identical move asked for a redraw".to_owned());
    }
    for _ in 0..5 {
        renderer.poll_and_settle();
    }
    if count.load(Ordering::SeqCst) != requests || shown(&renderer)? != shown_before {
        return Err("idle settles changed the label or asked for a redraw".to_owned());
    }
    Ok(())
}

#[test]
fn u1_no_label_without_an_anchor_and_none_in_zen() -> Result<(), String> {
    let (mut state, mut renderer, _count) = rect_session(false)?;
    move_uv(&mut renderer, &state, [26.0, 16.0])?;
    if size_label(&renderer)?.is_some() {
        return Err("label shown with the tool armed and no anchor".to_owned());
    }
    click_uv(&mut renderer, &mut state, [20.0, 10.0])?;
    move_uv(&mut renderer, &state, [30.0, 20.0])?;
    shown(&renderer)?;
    renderer.sync_state_from_mounted(&mut state);
    state.zen_mode = true;
    renderer.sync_mounted_from_state(&state);
    if size_label(&renderer)?.is_some() {
        return Err("label shown in zen mode".to_owned());
    }
    move_uv(&mut renderer, &state, [34.0, 24.0])?;
    if size_label(&renderer)?.is_some() {
        return Err("label came back in zen mode on a move".to_owned());
    }
    Ok(())
}

/// Moves the pointer to the viewport centre, for checks after the sketch is gone and has no point to map.
fn move_to_centre(renderer: &mut PersistentStudioRenderer) -> Result<(), String> {
    let [sx, sy, w, h] = renderer
        .element_rect_logical("viewport.surface")
        .ok_or("viewport.surface is not laid out")?;
    renderer.send_mouse_move(sx + w * 0.5, sy + h * 0.5, MouseEventButtons::None);
    renderer.poll_and_settle();
    Ok(())
}

/// Applies a state-only change the way an action does: pull the live state, change it, push it back.
fn apply(
    renderer: &mut PersistentStudioRenderer,
    state: &mut StudioState,
    change: impl FnOnce(&mut StudioState) -> Result<(), String>,
) -> Result<(), String> {
    renderer.sync_state_from_mounted(state);
    change(state)?;
    renderer.sync_mounted_from_state(state);
    renderer.poll_and_settle();
    Ok(())
}

/// Starts a rectangle, moves once and checks the label is shown, ready for an action that should end it.
fn live_rect(
    renderer: &mut PersistentStudioRenderer,
    state: &mut StudioState,
) -> Result<(), String> {
    click_uv(renderer, state, [20.0, 10.0])?;
    move_uv(renderer, state, [30.0, 20.0])?;
    shown(renderer)?;
    Ok(())
}

#[test]
fn c7_sketch_finish_ends_the_label() -> Result<(), String> {
    let (mut state, mut renderer, _count) = rect_session(false)?;
    live_rect(&mut renderer, &mut state)?;
    apply(&mut renderer, &mut state, |s| {
        s.sketch_finish(false)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })?;
    if size_label(&renderer)?.is_some() {
        return Err("label kept after sketch finish".to_owned());
    }
    move_uv(&mut renderer, &state, [34.0, 24.0])?;
    if size_label(&renderer)?.is_some() {
        return Err("label came back on a move after sketch finish".to_owned());
    }
    Ok(())
}

#[test]
fn c7_sketch_discard_ends_the_label() -> Result<(), String> {
    let (mut state, mut renderer, _count) = rect_session(false)?;
    live_rect(&mut renderer, &mut state)?;
    apply(&mut renderer, &mut state, |s| {
        s.sketch_finish(true).map(|_| ()).map_err(|e| e.to_string())
    })?;
    if size_label(&renderer)?.is_some() {
        return Err("label kept after sketch discard".to_owned());
    }
    move_to_centre(&mut renderer)?;
    if size_label(&renderer)?.is_some() {
        return Err("label came back on a move after sketch discard".to_owned());
    }
    Ok(())
}

#[test]
fn c7_new_document_tab_ends_the_label() -> Result<(), String> {
    let (mut state, mut renderer, _count) = rect_session(false)?;
    live_rect(&mut renderer, &mut state)?;
    apply(&mut renderer, &mut state, |s| {
        s.new_document_tab();
        Ok(())
    })?;
    if size_label(&renderer)?.is_some() {
        return Err("label kept after opening a new document tab".to_owned());
    }
    move_to_centre(&mut renderer)?;
    if size_label(&renderer)?.is_some() {
        return Err("label came back on a move in the new tab".to_owned());
    }
    Ok(())
}

#[test]
fn c7_switch_to_drawing_ends_the_label() -> Result<(), String> {
    let (mut state, mut renderer, _count) = rect_session(false)?;
    live_rect(&mut renderer, &mut state)?;
    apply(&mut renderer, &mut state, |s| {
        s.set_workspace(WorkspaceMode::Drawing);
        Ok(())
    })?;
    if size_label(&renderer)?.is_some() {
        return Err("label kept after switching to Drawing".to_owned());
    }
    move_to_centre(&mut renderer)?;
    if size_label(&renderer)?.is_some() {
        return Err("label came back on a move in Drawing".to_owned());
    }
    Ok(())
}

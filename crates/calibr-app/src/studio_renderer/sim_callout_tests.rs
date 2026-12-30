//! Sim fixed-support callout checks: a fixed support added through the action layer, read back
//! from the document as text and `left`/`top` position. Uses only existing APIs so the same file
//! runs unchanged on the base commit.

use blitz_dom::{ElementData, NodeId};
use calibr_axp::StudioAction;

use super::PersistentStudioRenderer;
use crate::scenes::default_launch_state;
use crate::state::WorkspaceMode;

const WIN_W: u32 = 1440;
const WIN_H: u32 = 1800;

/// Expected text of the fixed-support callout, captured from the base commit.
const EXPECTED_TEXT: &str = "Fixed · X-min";
/// Expected `left` and `top` of the callout in CSS pixels, captured from the base commit.
const EXPECTED_POS: [f32; 2] = [12.0, 663.0];
/// Allowed difference in pixels, so font metrics on other platforms do not fail the test.
const TOLERANCE_PX: f32 = 0.5;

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

/// Every `sketch-live-dims` node with its text and `(left, top)` position.
fn callouts(renderer: &PersistentStudioRenderer) -> Vec<(String, Option<[f32; 2]>)> {
    let inner = renderer.doc.inner.borrow();
    let mut ids: Vec<NodeId> = Vec::new();
    inner.visit(|id, _| ids.push(id));
    let mut found = Vec::new();
    for id in ids {
        let Some(node) = inner.get_node(id) else {
            continue;
        };
        let Some(element) = node.element_data() else {
            continue;
        };
        let is_callout = attribute(element, "class")
            .is_some_and(|class| class.split(' ').any(|c| c == "sketch-live-dims"));
        if !is_callout {
            continue;
        }
        let style = attribute(element, "style").unwrap_or_default();
        let pos = match (style_value(&style, "left"), style_value(&style, "top")) {
            (Some(x), Some(y)) => Some([x, y]),
            _ => None,
        };
        found.push((node.text_content().trim().to_owned(), pos));
    }
    found
}

#[test]
fn sim_fixed_support_callout_text_and_position_are_unchanged() -> Result<(), String> {
    let mut state = default_launch_state();
    state.set_workspace(WorkspaceMode::Sim);
    let add_fixed: StudioAction = serde_json::from_value(serde_json::json!({
        "action": "sim_add_support",
        "kind": "fixed",
        "face_set": "X-min"
    }))
    .map_err(|err| format!("parse sim_add_support: {err}"))?;
    state
        .dispatch_action(&add_fixed)
        .map_err(|err| format!("sim_add_support fixed failed: {err}"))?;
    let renderer = {
        let mut renderer =
            PersistentStudioRenderer::new_with_redraw_hook(&state, WIN_W, WIN_H, 1.0, None)?;
        renderer.sync_mounted_from_state(&state);
        renderer.poll_and_settle();
        renderer
    };
    let found = callouts(&renderer);
    let fixed: Vec<_> = found
        .iter()
        .filter(|(text, _)| text.starts_with("Fixed"))
        .collect();
    let [(text, pos)] = fixed.as_slice() else {
        return Err(format!(
            "expected one fixed-support callout, found {found:?}"
        ));
    };
    let pos = pos.ok_or("callout has no position")?;
    let [x, y] = EXPECTED_POS;
    if text != EXPECTED_TEXT
        || (pos[0] - x).abs() > TOLERANCE_PX
        || (pos[1] - y).abs() > TOLERANCE_PX
    {
        return Err(format!(
            "callout {text:?} at {pos:?}, expected {EXPECTED_TEXT:?} at [{x}, {y}]"
        ));
    }
    Ok(())
}

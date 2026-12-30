//! Rectangle size label that follows the pointer, read from the off-VDOM viewport slice.

use dioxus_native::prelude::*;

use crate::state::{StudioState, ViewportLiveSlice};
use crate::viewport_bridge::{SharedViewportBridge, bridge_size};

/// Last shown `(text, position)` of the sketch size label; `None` when nothing is shown.
pub type SketchSizeLabelValue = Option<(String, Option<[f64; 2]>)>;

/// Dimension label of the rectangle being drawn, next to the live pointer.
#[component]
pub fn SketchSizeLabel() -> Element {
    let state = use_context::<Signal<StudioState>>();
    let mut live_size = use_context::<Signal<SketchSizeLabelValue>>();
    let bridge = use_context::<CopyValue<SharedViewportBridge>>();
    let live = use_hook(|| {
        try_consume_context::<ViewportLiveSlice>()
            .unwrap_or_else(|| ViewportLiveSlice::new(&state.read()))
    });
    let shown = {
        let app = state.read();
        let viewport = bridge_size(&bridge.read()).unwrap_or(app.viewport_size);
        live.sketch_size_label(&app, viewport)
    };
    live_size.read();
    let effect_live = live.clone();
    use_effect(move || {
        let next = {
            let app = state.read();
            let viewport = bridge_size(&bridge.read()).unwrap_or(app.viewport_size);
            effect_live.sketch_size_label(&app, viewport)
        };
        if *live_size.peek() != next {
            live_size.set(next);
        }
    });
    let Some((text, pos)) = shown else {
        return rsx! {};
    };
    rsx! {
        div {
            class: "sketch-live-dims mono",
            style: match pos {
                Some([x, y]) => format!("left: {x:.0}px; top: {y:.0}px;"),
                None => "left: 50%; top: 14px; transform: translateX(-50%);".to_owned(),
            },
            "{text}"
        }
    }
}

/// Brings the shown label in line with the live slice after a pointer move, using the bridge viewport size.
pub fn refresh_sketch_size_label(
    live: &ViewportLiveSlice,
    state: Signal<StudioState>,
    mut live_size: Signal<SketchSizeLabelValue>,
    viewport: (u32, u32),
) {
    let next = live.sketch_size_label(&state.peek(), viewport);
    if *live_size.peek() != next {
        live_size.set(next);
    }
}

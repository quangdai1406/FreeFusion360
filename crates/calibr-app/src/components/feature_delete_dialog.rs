//! Confirm dialog for deleting one feature with its dependents, or every feature.

use dioxus_native::prelude::*;

use crate::state::{FeatureDeleteScope, StudioState};
use crate::viewport_bridge::{SharedViewportBridge, sync_bridge};

/// Renders the pending feature delete confirm dialog, if one is open.
#[component]
pub fn FeatureDeleteDialog() -> Element {
    let mut state = use_context::<Signal<StudioState>>();
    let bridge = use_context::<CopyValue<SharedViewportBridge>>();
    let Some(pending) = state.read().pending_feature_delete.clone() else {
        return rsx! {};
    };
    let count = pending.ids.len();
    let (heading, intro) = match pending.scope {
        FeatureDeleteScope::All => (
            "Delete All Features".to_owned(),
            format!(
                "This removes all {count} features. Parameters, configurations, imported parts and meshes stay."
            ),
        ),
        FeatureDeleteScope::Feature(_) => (
            format!("Delete {}", pending.title),
            "These features depend on it and will be deleted too:".to_owned(),
        ),
    };
    let names = pending.names.clone();
    rsx! {
        div { class: "modal-backdrop",
            div { class: "modal-card",
                div { class: "modal-header",
                    span { class: "modal-title", "{heading}" }
                    button {
                        id: "feature_delete.close",
                        class: "icon-btn",
                        onclick: move |_| {
                            state.write().cancel_feature_delete();
                        },
                        "×"
                    }
                }
                div { class: "modal-body",
                    div { class: "error-box",
                        div { class: "error-detail", "{intro}" }
                        for name in names {
                            div { class: "error-hint mono", "• {name}" }
                        }
                    }
                    div {
                        style: "display: flex; flex-direction: row; justify-content: flex-end; gap: var(--space-4); margin-top: var(--space-8);",
                        button {
                            id: "feature_delete.cancel",
                            class: "secondary-btn",
                            onclick: move |_| {
                                state.write().cancel_feature_delete();
                            },
                            "Cancel"
                        }
                        button {
                            id: "feature_delete.confirm",
                            class: "primary-btn",
                            onclick: move |_| {
                                let mut app = state.write();
                                if let Err(err) = app.confirm_feature_delete() {
                                    app.toast = Some((true, format!("{err}")));
                                }
                                sync_bridge(&bridge.read(), &app);
                            },
                            "Delete all {count}"
                        }
                    }
                }
            }
        }
    }
}

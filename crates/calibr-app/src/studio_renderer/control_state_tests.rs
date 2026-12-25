//! Computed styles of rendered buttons, reached by real pointer moves and Tab presses.

use std::collections::BTreeSet;

use blitz_dom::{Document as _, NodeId};
use blitz_traits::events::{
    BlitzKeyEvent, BlitzPointerEvent, BlitzPointerId, KeyState, MouseEventButton,
    MouseEventButtons, Point, PointerCoords, PointerDetails, UiEvent,
};
use dioxus_native::prelude::dioxus_html::input_data::keyboard_types::{
    Code, Key, Location, Modifiers, NamedKey,
};

use super::PersistentStudioRenderer;
use crate::components::control_tests::{BUTTONS, Kind};
use crate::error::AppError;
use crate::screenshots::showcase_shots;

type Colour = [u8; 3];

struct Theme {
    name: &'static str,
    control: Colour,
    hover: Colour,
    accent: Colour,
    inverse: Colour,
}

const THEMES: [Theme; 2] = [
    Theme {
        name: "dark",
        control: [0x7a, 0x87, 0x94],
        hover: [0xaa, 0xb6, 0xc0],
        accent: [0x51, 0xc8, 0xbc],
        inverse: [0x10, 0x2b, 0x29],
    },
    Theme {
        name: "light",
        control: [0x77, 0x83, 0x8f],
        hover: [0x59, 0x67, 0x73],
        accent: [0x07, 0x6d, 0x67],
        inverse: [0xff, 0xff, 0xff],
    },
];

struct Look {
    border: Option<Colour>,
    edges: usize,
    ring: Option<Colour>,
}

/// Reads the three colour channels from the debug form of a computed colour.
fn rgb(colour: &dyn std::fmt::Debug) -> Colour {
    let text = format!("{colour:?}");
    let mut channels = text
        .split(['(', ')', ',', ' ', ':', '{', '}'])
        .filter_map(|part| part.parse::<f32>().ok())
        .map(|c| (c * 255.0).round() as u8);
    [0; 3].map(|_| channels.next().unwrap_or_default())
}

fn look(renderer: &PersistentStudioRenderer, id: NodeId) -> Option<Look> {
    let inner = renderer.doc.inner.borrow();
    let styles = inner.get_node(id)?.primary_styles()?;
    let current = styles.get_inherited_text().color;
    let border = styles.get_border();
    let visible = border.border_top_width.0.to_f64_px() > 0.0;
    Some(Look {
        edges: styles
            .get_effects()
            .box_shadow
            .0
            .iter()
            .filter(|shadow| shadow.inset)
            .count(),
        border: visible.then(|| rgb(&border.border_top_color.resolve_to_absolute(&current))),
        ring: styles
            .get_effects()
            .box_shadow
            .0
            .iter()
            .find(|shadow| shadow.inset && shadow.spread.px() >= 2.0)
            .map(|shadow| rgb(&shadow.base.color.resolve_to_absolute(&current))),
    })
}

fn attribute(renderer: &PersistentStudioRenderer, id: NodeId, name: &str) -> Option<String> {
    let inner = renderer.doc.inner.borrow();
    let element = inner.get_node(id)?.element_data()?;
    element
        .attrs()
        .iter()
        .find(|a| &*a.name.local == name)
        .map(|a| a.value.to_string())
}

fn listed(renderer: &PersistentStudioRenderer, id: NodeId) -> Option<(String, Kind, bool)> {
    let classes = attribute(renderer, id, "class")?;
    let has = |name: &str| classes.split(' ').any(|c| c == name);
    let (name, kind) = BUTTONS.iter().find(|(name, _)| has(name))?;
    let selected = ["active", "selected", "open", "accent", "is-active"]
        .iter()
        .any(|state| has(state));
    Some(((*name).to_owned(), *kind, selected))
}

fn settle(renderer: &mut PersistentStudioRenderer) {
    for _ in 0..3 {
        renderer.poll_and_settle();
    }
}

fn move_to(renderer: &mut PersistentStudioRenderer, x: f32, y: f32) {
    let event = BlitzPointerEvent {
        id: BlitzPointerId::mouse(),
        is_primary: true,
        coords: PointerCoords {
            page_x: x,
            page_y: y,
            screen_x: x,
            screen_y: y,
            client_x: x,
            client_y: y,
        },
        button: MouseEventButton::Main,
        buttons: MouseEventButtons::None,
        mods: Modifiers::empty(),
        details: PointerDetails::default(),
        element: Point { x, y },
        active_pointers: Default::default(),
    };
    renderer.doc.handle_ui_event(UiEvent::PointerMove(event));
    settle(renderer);
}

fn tab(renderer: &mut PersistentStudioRenderer) -> Option<NodeId> {
    renderer
        .doc
        .handle_ui_event(UiEvent::KeyDown(BlitzKeyEvent {
            key: Key::Named(NamedKey::Tab),
            code: Code::Tab,
            modifiers: Modifiers::empty(),
            location: Location::Standard,
            is_auto_repeating: false,
            is_composing: false,
            state: KeyState::Pressed,
            text: None,
        }));
    settle(renderer);
    renderer.doc.inner.borrow().get_focussed_node_id()
}

fn drawn(renderer: &PersistentStudioRenderer, id: NodeId) -> bool {
    let inner = renderer.doc.inner.borrow();
    inner
        .get_client_bounding_rect(id)
        .is_some_and(|rect| rect.width > 0.0 && rect.height > 0.0)
}

fn hit_centre(renderer: &PersistentStudioRenderer, id: NodeId) -> Option<(f32, f32)> {
    let inner = renderer.doc.inner.borrow();
    let rect = inner.get_client_bounding_rect(id)?;
    let x = (rect.x + rect.width / 2.0) as f32;
    let y = (rect.y + rect.height / 2.0) as f32;
    let mut at = inner.hit(x, y).map(|hit| hit.node_id);
    while let Some(node) = at {
        if node == id {
            return Some((x, y));
        }
        at = inner.get_node(node).and_then(|n| n.parent);
    }
    None
}

fn all_buttons(renderer: &PersistentStudioRenderer) -> Vec<NodeId> {
    let inner = renderer.doc.inner.borrow();
    let mut found = Vec::new();
    inner.visit(|id, node| {
        if node
            .element_data()
            .is_some_and(|el| &*el.name.local == "button")
        {
            found.push(id);
        }
    });
    found
}

#[test]
fn rendered_buttons_show_their_border_hover_and_tab_focus() -> Result<(), AppError> {
    let mut problems = BTreeSet::new();
    let mut reached = BTreeSet::new();
    for shot in showcase_shots()? {
        let Some(theme) = THEMES.iter().find(|t| shot.rel_path.starts_with(t.name)) else {
            continue;
        };
        let mut renderer =
            PersistentStudioRenderer::new(&shot.state, 1440, 900, 1.0).map_err(AppError::Render)?;
        let mut note = |class: &str, what: String| {
            problems.insert(format!("{} .{class}: {what}", theme.name));
        };
        move_to(&mut renderer, 1.0, 1.0);
        let mut hovered = BTreeSet::new();
        let mut chosen = BTreeSet::new();
        for id in all_buttons(&renderer) {
            let Some((class, kind, selected)) = listed(&renderer, id) else {
                continue;
            };
            if attribute(&renderer, id, "disabled").is_some() {
                continue;
            }
            let own_hover = ["checkbox-row", "hud-pill", "palette-item", "doc-tab-select"];
            if selected
                && !own_hover.contains(&class.as_str())
                && !chosen.contains(&class)
                && let Some((x, y)) = hit_centre(&renderer, id)
            {
                chosen.insert(class.clone());
                move_to(&mut renderer, x, y);
                if let Some((x, y)) = hit_centre(&renderer, id) {
                    move_to(&mut renderer, x, y);
                }
                if look(&renderer, id).is_none_or(|l| l.edges == 0) {
                    note(&class, format!("selected shows no hover {}", shot.rel_path));
                }
                move_to(&mut renderer, 1.0, 1.0);
            }
            if kind != Kind::Bordered {
                continue;
            }
            let special = class == "maker-action-btn" && selected;
            let rest = if selected {
                theme.accent
            } else {
                theme.control
            };
            let found = look(&renderer, id).and_then(|l| l.border);
            if !special && found != Some(rest) {
                note(&class, format!("rest border {found:?} {}", shot.rel_path));
            }
            if selected || !hovered.insert(class.clone()) {
                continue;
            }
            let Some((x, y)) = hit_centre(&renderer, id) else {
                hovered.remove(&class);
                continue;
            };
            move_to(&mut renderer, x, y);
            let found = look(&renderer, id).and_then(|l| l.border);
            let own = ["datum-plane-btn", "browser-cancel-btn"].contains(&class.as_str());
            if !own && found != Some(theme.hover) {
                note(&class, format!("hover border {found:?} {}", shot.rel_path));
            }
            move_to(&mut renderer, 1.0, 1.0);
        }
        let mut first = None;
        for _ in 0..400 {
            let Some(id) = tab(&mut renderer) else {
                continue;
            };
            if first == Some(id) {
                break;
            }
            first.get_or_insert(id);
            let Some((class, kind, _)) = listed(&renderer, id) else {
                continue;
            };
            if !drawn(&renderer, id) {
                continue;
            }
            reached.insert((theme.name, class.clone()));
            let wanted = match kind {
                Kind::Field => continue,
                Kind::Filled => theme.inverse,
                _ => theme.accent,
            };
            let ring = if class == "checkbox-row" {
                let child = renderer
                    .doc
                    .inner
                    .borrow()
                    .get_node(id)
                    .and_then(|node| node.children.first().copied());
                child.and_then(|child| {
                    let checked = attribute(&renderer, child, "class")?.contains("checked");
                    let wanted = if checked { theme.inverse } else { theme.accent };
                    look(&renderer, child)
                        .and_then(|l| l.ring)
                        .filter(|r| *r == wanted)
                        .map(|_| theme.accent)
                })
            } else {
                look(&renderer, id).and_then(|l| l.ring)
            };
            if ring != Some(wanted) {
                note(&class, format!("tab focus ring {ring:?} {}", shot.rel_path));
            }
        }
    }
    assert!(reached.len() > 20, "Tab reached only {reached:?}");
    assert!(problems.is_empty(), "{problems:#?}");
    Ok(())
}

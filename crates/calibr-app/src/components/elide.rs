//! Shortens sidebar names with "…" because the UI engine has no `text-overflow: ellipsis`.

use dioxus_native::prelude::*;

use crate::state::{StudioState, responsive_dock_widths, scale_chrome_px};

const ELLIPSIS: char = '…';
/// Kerning makes shaped runs slightly narrower than the summed advances.
const KERNING_SLACK_PX: f32 = 2.0;
/// A selected row uses weight 500, about 3 % wider than the advances above.
const MEDIUM_WEIGHT_FIT: f32 = 0.97;
/// Advances of `' '..='~'` in the bundled Orlo Sans at weight 400, in thousandths of an em.
const ASCII_ADVANCES: [u16; 95] = [
    250, 221, 369, 478, 648, 950, 620, 186, 290, 290, 436, 671, 207, 425, 207, 480, 671, 384, 619,
    613, 635, 626, 624, 584, 604, 624, 297, 297, 642, 671, 643, 565, 914, 670, 680, 711, 702, 603,
    590, 708, 713, 270, 597, 652, 580, 877, 743, 747, 650, 741, 672, 648, 578, 689, 669, 911, 630,
    630, 542, 359, 477, 359, 400, 563, 254, 570, 598, 552, 598, 567, 398, 597, 581, 244, 260, 590,
    284, 877, 581, 579, 598, 598, 382, 530, 395, 575, 536, 819, 585, 537, 549, 405, 263, 405, 647,
];

/// Left browser width in unzoomed CSS px, the unit sidebar font sizes and paddings are written in.
pub(crate) fn sidebar_width_px(state: &StudioState) -> f32 {
    if let Some(width) = state.left_dock_width_px {
        return width as f32;
    }
    let dpi = if state.dpi_scale.is_finite() && state.dpi_scale > 0.0 {
        state.dpi_scale
    } else {
        1.0
    };
    let view = (state.viewport_size.0 as f32 / dpi).round() as u32;
    let zoom = state.ui_zoom_percent;
    for tier in [1600, 1280, 1024] {
        let (rail, browser, inspector) = responsive_dock_widths(tier);
        let docked = if state.has_docked_inspector() {
            inspector
        } else {
            0
        };
        if view + scale_chrome_px(rail + browser + docked, zoom) >= tier {
            return browser as f32;
        }
    }
    responsive_dock_widths(0).1 as f32
}

fn char_px(c: char, font_px: f32) -> f32 {
    let units = match c {
        ' '..='~' => ASCII_ADVANCES[c as usize - ' ' as usize],
        '·' => 207,
        '°' => 423,
        '×' => 647,
        'Ø' => 751,
        '…' => 623,
        _ => 1000,
    };
    f32::from(units) * font_px / 1000.0
}

fn text_px(text: &str, font_px: f32) -> f32 {
    text.chars().map(|c| char_px(c, font_px)).sum()
}

fn prefix_within(chars: impl Iterator<Item = char>, budget: f32, font_px: f32) -> String {
    let mut used = 0.0;
    chars
        .take_while(|&c| {
            used += char_px(c, font_px);
            used <= budget
        })
        .collect()
}

/// Returns `text` unchanged when it fits `max_px`, else its start followed by "…".
pub(crate) fn end(text: &str, max_px: f32, font_px: f32) -> String {
    if text_px(text, font_px) <= max_px + KERNING_SLACK_PX {
        return text.to_owned();
    }
    let budget = max_px * MEDIUM_WEIGHT_FIT - char_px(ELLIPSIS, font_px);
    let head = prefix_within(text.chars(), budget, font_px);
    format!("{}{ELLIPSIS}", head.trim_end())
}

/// Like [`end`] but keeps both ends, for labels whose tail tells rows apart.
pub(crate) fn middle(text: &str, max_px: f32, font_px: f32) -> String {
    if text_px(text, font_px) <= max_px + KERNING_SLACK_PX {
        return text.to_owned();
    }
    let budget = max_px * MEDIUM_WEIGHT_FIT - char_px(ELLIPSIS, font_px);
    let head = prefix_within(text.chars(), budget * 0.5, font_px);
    let rest = budget - text_px(&head, font_px);
    let tail: String = prefix_within(text.chars().rev(), rest, font_px)
        .chars()
        .rev()
        .collect();
    format!("{}{ELLIPSIS}{}", head.trim_end(), tail.trim_start())
}

/// Width a browser row spends on everything but its label, by indent `depth` and action button count.
pub(crate) fn row_reserve(depth: u8, actions: u8) -> f32 {
    let buttons = if actions == 0 {
        0.0
    } else {
        26.0 * f32::from(actions) + 4.0
    };
    77.0 + 16.0 * f32::from(depth) + buttons
}

fn badge_px(badge: &str) -> f32 {
    if badge.is_empty() {
        0.0
    } else {
        6.2 * badge.chars().count() as f32 + 16.0
    }
}

/// The only way a tree row draws its name: shortened to the room the row leaves, full name on `title`.
#[component]
pub(crate) fn TreeLabel(
    text: String,
    reserve: f32,
    #[props(default)] badge: String,
    #[props(default)] keep_tail: bool,
    #[props(default)] in_virtual_tree: bool,
) -> Element {
    let shown = try_use_context::<Signal<StudioState>>().map_or_else(
        || text.clone(),
        |state| {
            let room = sidebar_width_px(&state.read()) - reserve - badge_px(&badge);
            let cut = if keep_tail { middle } else { end };
            cut(&text, room, 13.0)
        },
    );
    let class = if in_virtual_tree {
        "virtual-tree-label"
    } else {
        "browser-row-label"
    };
    rsx! {
        span { class: "{class}", title: "{text}", "{shown}" }
    }
}

#[cfg(test)]
mod tests {
    use super::{end, middle, sidebar_width_px, text_px};
    use crate::state::StudioState;

    #[test]
    fn shortened_names_keep_their_ends_and_fit() {
        assert_eq!(end("Box", 120.0, 13.0), "Box");
        let name = "Clamp Mount A (M6 CBore)";
        let cut = end(name, 120.0, 13.0);
        assert!(cut.starts_with("Clamp Mount") && cut.ends_with('…'));
        assert!(text_px(&cut, 13.0) <= 120.0);
        let both = middle("Distance · 64 mm", 90.0, 13.0);
        assert!(both.starts_with("Dist") && both.ends_with("mm") && both.contains('…'));
        assert!(text_px(&both, 13.0) <= 90.0);
    }

    #[test]
    fn sidebar_width_follows_the_window_breakpoints() {
        let mut state = StudioState::default();
        state.set_viewport_size(2000, 900);
        assert_eq!(sidebar_width_px(&state), 320.0);
        state.set_left_dock_width(400);
        assert_eq!(sidebar_width_px(&state), 400.0);
    }
}

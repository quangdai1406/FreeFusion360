//! Refusal of position keys that a solid feature would silently ignore.

use calibr_model::FeatureDecl;

use crate::error::FeatureError;

use super::solid::{FeatureOp, ProfileSource};

const POSITION_KEYS: [&str; 13] = [
    "origin",
    "orgin",
    "orign",
    "origine",
    "position",
    "pos",
    "location",
    "at",
    "center",
    "centre",
    "base_center",
    "min",
    "plane_origin",
];

#[derive(Default)]
struct Keys {
    read: Vec<&'static str>,
    accepted: Vec<&'static str>,
}

impl Keys {
    fn first_of(&mut self, decl: &FeatureDecl, aliases: &[&'static str]) {
        self.accepted.extend_from_slice(aliases);
        self.read.extend(
            aliases
                .iter()
                .copied()
                .find(|key| decl.params.contains_key(*key)),
        );
    }

    fn plane_origin(&mut self, decl: &FeatureDecl) {
        if !decl.params.contains_key("plane") {
            self.first_of(decl, &["plane_origin"]);
        }
    }

    fn profile(&mut self, decl: &FeatureDecl, source: &ProfileSource) {
        match source {
            ProfileSource::Sketch { .. } => {}
            ProfileSource::Rect { .. } | ProfileSource::Polygon { .. } => self.plane_origin(decl),
            ProfileSource::Circle { .. } => {
                self.plane_origin(decl);
                self.first_of(decl, &["center", "center_uv"]);
            }
            ProfileSource::WithHoles { outer, .. } => self.profile(decl, outer),
        }
    }
}

/// Refuses any position key of a solid-building feature that parsing did not read.
pub(super) fn refuse_unread_position_keys(
    decl: &FeatureDecl,
    kind: &str,
    op: &FeatureOp,
) -> Result<(), FeatureError> {
    if matches!(
        kind,
        "datum_plane"
            | "datum_axis"
            | "datum_point"
            | "loft_surface"
            | "surface_loft"
            | "sweep_surface"
            | "surface_sweep"
            | "boundary_surface"
            | "fill_surface"
            | "surface_trim"
            | "trim_surface"
            | "surface_extend"
            | "extend_surface"
            | "surface_knit"
            | "knit_surface"
            | "knit"
    ) {
        return Ok(());
    }
    let mut keys = Keys::default();
    match kind {
        "box" | "wedge" => keys.first_of(decl, &["origin", "min"]),
        "cylinder" if decl.params.contains_key("origin") => keys.first_of(decl, &["origin"]),
        "extrude_rect" => {
            keys.plane_origin(decl);
            if !decl.params.contains_key("origin_uv") && !decl.params.contains_key("uv0") {
                keys.first_of(decl, &["center"]);
            }
        }
        "sphere" | "torus" | "prism" | "polygon_prism" => {
            keys.first_of(decl, &["center", "origin"]);
        }
        "cone" | "frustum" => keys.first_of(decl, &["base_center", "center", "origin"]),
        "text3d" | "text_3d" | "text" => keys.first_of(decl, &["origin", "position"]),
        "hole" => keys.first_of(decl, &["entry_point", "center", "origin"]),
        "helix_thread" | "helix" | "thread" | "circular_pattern" => {
            keys.first_of(decl, &["axis_origin", "origin"]);
        }
        "scale" | "coil" => keys.first_of(decl, &["center"]),
        "emboss" => keys.first_of(decl, &["at"]),
        "mirror" | "split_body" | "replace_face" => {
            keys.first_of(decl, &["plane_origin", "origin"]);
        }
        "draft" => keys.first_of(decl, &["neutral_origin", "neutral_plane_origin", "origin"]),
        "draft_face" => keys.first_of(decl, &["neutral_plane_origin", "neutral_origin", "origin"]),
        "rib" => keys.plane_origin(decl),
        "revolve" => keys.first_of(decl, &["axis_origin", "origin"]),
        _ => {}
    }
    match op {
        FeatureOp::Extrude(extrude) if matches!(kind, "extrude" | "cut" | "cylinder") => {
            if kind != "cylinder" || !decl.params.contains_key("origin") {
                keys.profile(decl, &extrude.profile);
            }
        }
        FeatureOp::Revolve(revolve) => keys.profile(decl, &revolve.profile),
        FeatureOp::Sketch(sketch) => {
            if let Some(profile) = &sketch.inline_profile {
                keys.profile(decl, profile);
            }
        }
        _ => {}
    }

    let ignored = decl.params.keys().find(|key| {
        POSITION_KEYS
            .iter()
            .any(|known| key.eq_ignore_ascii_case(known))
            && !keys.read.contains(&key.as_str())
    });
    let Some(ignored) = ignored else {
        return Ok(());
    };
    let accepted = if keys.accepted.is_empty() {
        "none".to_string()
    } else {
        format!("`{}`", keys.accepted.join("`|`"))
    };
    Err(FeatureError::InvalidParameter(format!(
        "{kind} feature {} `{}` would ignore position key `{ignored}`; accepted position keys here: {accepted}",
        decl.id, decl.name
    )))
}

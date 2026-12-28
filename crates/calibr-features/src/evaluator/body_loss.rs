//! Refusal of feature outputs that would silently replace a live body.

use std::collections::BTreeMap;

use calibr_model::{BodyId, FeatureId};

use crate::error::FeatureError;
use crate::spec::{BodyRole, FeatureOp, FeatureTargetBody};

use super::features::extrude_target_body_id;
use super::types::{EvalOutput, LiveBodySlot};

/// Fails when `out`, computed or cached, would discard a body that is live in `slots`.
pub(super) fn refuse_body_loss(
    op: &FeatureOp,
    out: &EvalOutput,
    slots: &BTreeMap<BodyId, LiveBodySlot>,
    body_names: &BTreeMap<BodyId, String>,
) -> Result<(), FeatureError> {
    match discarded_body(op, out, slots) {
        Some((kind, body)) => Err(refusal(kind, out.feature_id, body, slots, body_names)),
        None => Ok(()),
    }
}

fn discarded_body(
    op: &FeatureOp,
    out: &EvalOutput,
    slots: &BTreeMap<BodyId, LiveBodySlot>,
) -> Option<(&'static str, BodyId)> {
    let live = |body: BodyId| slots.contains_key(&body);
    let overwritten = |kind| {
        out.updated_bodies
            .iter()
            .find(|updated| live(updated.id))
            .map(|updated| (kind, updated.id))
    };
    match op {
        FeatureOp::Sphere(_) => overwritten("sphere"),
        FeatureOp::Cone(_) => overwritten("cone"),
        FeatureOp::Torus(_) => overwritten("torus"),
        FeatureOp::Wedge(_) => overwritten("wedge"),
        FeatureOp::Prism(_) => overwritten("prism"),
        FeatureOp::Text3d(_) => overwritten("text3d"),
        FeatureOp::ImportBody(_) => overwritten("import"),
        FeatureOp::SheetBaseFlange(_) => overwritten("sheet_base_flange"),
        FeatureOp::SheetContourFlange(_) => overwritten("sheet_contour_flange"),
        FeatureOp::LoftSurface(_) => overwritten("loft_surface"),
        FeatureOp::SweepSurface(_) => overwritten("sweep_surface"),
        FeatureOp::BoundarySurface(bs) => slots
            .get(&bs.body)
            .filter(|slot| slot.role != BodyRole::Surface)
            .map(|_| ("boundary_surface", bs.body)),
        FeatureOp::Group(g) => {
            (live(g.body) && !g.target_bodies.contains(&g.body)).then_some(("group", g.body))
        }
        FeatureOp::SurfaceKnit(sk) => (live(sk.body) && !sk.source_bodies.contains(&sk.body))
            .then_some(("surface_knit", sk.body)),
        FeatureOp::LinearPattern(lp) => replaced_by_instances(
            lp.source_body,
            lp.target,
            lp.source_features.is_empty() || lp.extra_bodies.contains(&lp.source_body),
            slots,
        )
        .map(|body| ("linear_pattern", body)),
        FeatureOp::CircularPattern(cp) => replaced_by_instances(
            cp.source_body,
            cp.target,
            cp.source_features.is_empty() || cp.extra_bodies.contains(&cp.source_body),
            slots,
        )
        .map(|body| ("circular_pattern", body)),
        FeatureOp::Mirror(m) => replaced_by_instances(
            m.source_body,
            m.target,
            m.source_features.is_empty() || m.extra_bodies.contains(&m.source_body),
            slots,
        )
        .map(|body| ("mirror", body)),
        _ => None,
    }
}

fn replaced_by_instances(
    source: BodyId,
    target: FeatureTargetBody,
    copies_source: bool,
    slots: &BTreeMap<BodyId, LiveBodySlot>,
) -> Option<BodyId> {
    let body = extrude_target_body_id(target);
    let replaces = copies_source
        && !matches!(target, FeatureTargetBody::MergeInto(_))
        && body != source
        && slots.contains_key(&body);
    replaces.then_some(body)
}

fn refusal(
    kind: &str,
    fid: FeatureId,
    body: BodyId,
    slots: &BTreeMap<BodyId, LiveBodySlot>,
    body_names: &BTreeMap<BodyId, String>,
) -> FeatureError {
    let unused = slots
        .keys()
        .chain(body_names.keys())
        .map(|id| id.0)
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    FeatureError::InvalidParameter(format!(
        "{kind} feature {fid} would discard existing body {body}; target an unused id instead, e.g. `body={unused}`"
    ))
}

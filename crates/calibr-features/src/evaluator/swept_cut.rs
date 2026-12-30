//! Refusal of holes and cut patterns on bodies that hold coil or pipe geometry.

use std::collections::{BTreeMap, BTreeSet};

use calibr_model::{BodyId, FeatureId};

use crate::error::FeatureError;
use crate::spec::{BooleanKind, FeatureOp, FeatureTargetBody};

use super::features::extrude_target_body_id;
use super::types::{EvalOutput, LiveBodySlot};

/// Fails when `op` would cut a body listed in `swept`; runs before the cache and the kernel.
pub(super) fn refuse_swept_cut(
    fid: FeatureId,
    op: &FeatureOp,
    ops: &BTreeMap<FeatureId, FeatureOp>,
    slots: &BTreeMap<BodyId, LiveBodySlot>,
    swept: &BTreeSet<BodyId>,
) -> Result<(), FeatureError> {
    let cut = match op {
        FeatureOp::Hole(hole) => swept
            .contains(&hole.target_body)
            .then_some(("hole", hole.target_body)),
        _ => pattern_view(op)
            .and_then(|(kind, view)| view.cut_body(ops, swept).map(|body| (kind, body))),
    };
    let Some((kind, body)) = cut else {
        return Ok(());
    };
    let name = slots.get(&body).map_or("", |slot| slot.name.as_str());
    Err(FeatureError::InvalidParameter(format!(
        "{kind} feature {fid} cannot cut body {body} \"{name}\": it was made with a coil or pipe feature, and a cut there can give a wrong body with no warning or take very long"
    )))
}

/// Updates `swept` for what `out` creates, merges and removes; call before `out` changes `slots`.
pub(super) fn track_swept_bodies(
    op: &FeatureOp,
    out: &EvalOutput,
    slots: &BTreeMap<BodyId, LiveBodySlot>,
    swept: &mut BTreeSet<BodyId>,
) {
    let any = |bodies: &[BodyId]| bodies.iter().any(|body| swept.contains(body));
    let marked: Vec<BodyId> = match op {
        FeatureOp::Pipe(_) | FeatureOp::Coil(_) => {
            out.updated_bodies.iter().map(|body| body.id).collect()
        }
        FeatureOp::Boolean(b) if b.op != BooleanKind::Difference && any(&[b.tool_body]) => {
            vec![b.target_body]
        }
        FeatureOp::Group(group) if any(&group.target_bodies) => vec![group.body],
        FeatureOp::SurfaceKnit(knit) if any(&knit.source_bodies) => vec![knit.body],
        FeatureOp::SplitBody(split) if any(&[split.target_body]) => vec![split.new_body],
        _ => pattern_view(op).map_or_else(Vec::new, |(_, view)| view.marked(out, slots, swept)),
    };
    for body in &out.removed_bodies {
        swept.remove(body);
    }
    swept.extend(marked);
}

struct PatternView<'a> {
    source_body: BodyId,
    source_features: &'a [FeatureId],
    extra_bodies: &'a [BodyId],
    target: FeatureTargetBody,
    subtract: bool,
}

fn pattern_view(op: &FeatureOp) -> Option<(&'static str, PatternView<'_>)> {
    match op {
        FeatureOp::LinearPattern(p) => Some((
            "linear_pattern",
            PatternView {
                source_body: p.source_body,
                source_features: &p.source_features,
                extra_bodies: &p.extra_bodies,
                target: p.target,
                subtract: p.subtract,
            },
        )),
        FeatureOp::CircularPattern(p) => Some((
            "circular_pattern",
            PatternView {
                source_body: p.source_body,
                source_features: &p.source_features,
                extra_bodies: &p.extra_bodies,
                target: p.target,
                subtract: p.subtract,
            },
        )),
        FeatureOp::Mirror(m) => Some((
            "mirror",
            PatternView {
                source_body: m.source_body,
                source_features: &m.source_features,
                extra_bodies: &m.extra_bodies,
                target: m.target,
                subtract: false,
            },
        )),
        _ => None,
    }
}

impl PatternView<'_> {
    fn copied_bodies(&self) -> impl Iterator<Item = BodyId> + '_ {
        self.source_features
            .is_empty()
            .then_some(self.source_body)
            .into_iter()
            .chain(self.extra_bodies.iter().copied())
    }

    fn cut_body(
        &self,
        ops: &BTreeMap<FeatureId, FeatureOp>,
        swept: &BTreeSet<BodyId>,
    ) -> Option<BodyId> {
        let target = extrude_target_body_id(self.target);
        if !swept.contains(&target) {
            return None;
        }
        let cuts_features = self.source_features.iter().any(|id| match ops.get(id) {
            Some(FeatureOp::Extrude(extrude)) => extrude.cut,
            Some(FeatureOp::Revolve(revolve)) => revolve.cut,
            Some(FeatureOp::Hole(_)) => true,
            _ => false,
        });
        let cuts_bodies = self.subtract
            && matches!(self.target, FeatureTargetBody::MergeInto(_))
            && self.copied_bodies().any(|body| body != target);
        (cuts_features || cuts_bodies).then_some(target)
    }

    fn marked(
        &self,
        out: &EvalOutput,
        slots: &BTreeMap<BodyId, LiveBodySlot>,
        swept: &BTreeSet<BodyId>,
    ) -> Vec<BodyId> {
        let names: BTreeSet<&str> = self
            .copied_bodies()
            .filter(|body| swept.contains(body))
            .filter_map(|body| slots.get(&body))
            .map(|slot| slot.name.as_str())
            .collect();
        if names.is_empty() {
            return Vec::new();
        }
        let target = extrude_target_body_id(self.target);
        let target_takes_copy = match self.target {
            FeatureTargetBody::MergeInto(_) => !self.subtract,
            FeatureTargetBody::NewBody(_) | FeatureTargetBody::Auto(_) => {
                self.copied_bodies().next() == Some(self.source_body)
                    && swept.contains(&self.source_body)
            }
        };
        out.updated_bodies
            .iter()
            .filter(|body| match &body.name {
                Some(name) => name
                    .rsplit_once('#')
                    .is_some_and(|(source, _)| names.contains(source)),
                None => body.id == target && target_takes_copy,
            })
            .map(|body| body.id)
            .collect()
    }
}

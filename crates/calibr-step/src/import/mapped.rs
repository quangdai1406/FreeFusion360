//! MAPPED_ITEM placements of imported bodies, read only from geometric shape representations.

use std::collections::{BTreeMap, BTreeSet};

use crate::error::StepError;
use crate::model::StepPlacement;
use crate::p21::P21Value;

use super::Importer;

/// One MAPPED_ITEM that places an imported body on a geometric shape representation.
pub(super) struct MappedUse {
    pub(super) name: String,
    pub(super) body_index: usize,
    pub(super) placement: StepPlacement,
}

impl Importer<'_> {
    /// Decodes MAPPED_ITEMs that are items of a geometric shape representation, skipping draughting views.
    pub(super) fn decode_geometric_mapped_uses(
        &mut self,
        rep_to_bodies: &BTreeMap<u64, Vec<usize>>,
    ) -> Result<Vec<MappedUse>, StepError> {
        let geometric_items = self.geometric_shape_items();
        let mut uses = Vec::new();
        for (&id, ent) in &self.p21.entities {
            let Some(mi) = ent.find_record("MAPPED_ITEM") else {
                continue;
            };
            if !geometric_items.contains(&id) {
                continue;
            }
            let Some(src_id) = mi.args.get(1).and_then(P21Value::as_entity_ref) else {
                continue;
            };
            let Some(tgt_ax_id) = mi.args.get(2).and_then(P21Value::as_entity_ref) else {
                continue;
            };
            let Ok(src_ent) = self.entity(src_id) else {
                continue;
            };
            let Some(rmap) = src_ent.find_record("REPRESENTATION_MAP") else {
                continue;
            };
            let Some(orig_ax_id) = rmap.args.first().and_then(P21Value::as_entity_ref) else {
                continue;
            };
            let Some(mapped_rep_id) = rmap.args.get(1).and_then(P21Value::as_entity_ref) else {
                continue;
            };
            let Some(body_idxs) = rep_to_bodies.get(&mapped_rep_id) else {
                continue;
            };
            let Some(&body_index) = body_idxs.first() else {
                continue;
            };
            let t_orig = self.decode_axis2_placement(orig_ax_id)?;
            let t_tgt = self.decode_axis2_placement(tgt_ax_id)?;
            let name = mi
                .args
                .first()
                .and_then(P21Value::as_string)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    self.bodies
                        .get(body_index)
                        .map_or("part", |b| b.name.as_str())
                })
                .to_string();
            uses.push(MappedUse {
                name,
                body_index,
                placement: t_tgt.compose(&t_orig.inverse_rigid()),
            });
        }
        Ok(uses)
    }

    /// Entity ids of the MAPPED_ITEMs listed in the items of a geometric shape representation.
    fn geometric_shape_items(&self) -> BTreeSet<u64> {
        let mut items = BTreeSet::new();
        for ent in self.p21.entities.values() {
            for rec in ent.records() {
                if !rec.name.ends_with("SHAPE_REPRESENTATION") {
                    continue;
                }
                let Some(list) = rec.args.get(1).and_then(P21Value::as_list) else {
                    continue;
                };
                for item in list {
                    let Some(id) = item.as_entity_ref() else {
                        continue;
                    };
                    let is_mapped = self
                        .p21
                        .entities
                        .get(&id)
                        .is_some_and(|e| e.find_record("MAPPED_ITEM").is_some());
                    if is_mapped {
                        items.insert(id);
                    }
                }
            }
        }
        items
    }
}

/// Counts the placements of each body index, keeping only bodies placed at least once.
pub(super) fn instance_counts(
    occurrences: &BTreeMap<usize, Vec<StepPlacement>>,
) -> BTreeMap<usize, usize> {
    occurrences
        .iter()
        .map(|(&body, placements)| (body, placements.len()))
        .collect()
}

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

/// Identity links between representations: SHAPE_REPRESENTATION_RELATIONSHIP in either direction.
type RepLinks = BTreeMap<u64, BTreeSet<u64>>;

/// Lookups shared by the walk that resolves a representation to the bodies it holds.
struct BodyWalk<'a> {
    body_items: &'a BTreeMap<u64, Vec<usize>>,
    links: &'a RepLinks,
}

impl Importer<'_> {
    /// Decodes every MAPPED_ITEM of a geometric shape representation into the bodies it places.
    ///
    /// A target resolves through identity links and nested MAPPED_ITEMs; a target that holds no body is refused.
    pub(super) fn decode_geometric_mapped_uses(
        &mut self,
        body_items: &BTreeMap<u64, Vec<usize>>,
    ) -> Result<Vec<MappedUse>, StepError> {
        let links = self.identity_rep_links();
        let walk = BodyWalk {
            body_items,
            links: &links,
        };
        let mut uses = Vec::new();
        for id in self.geometric_mapped_items() {
            let (target, placement, label) = self.decode_mapped_target(id)?;
            let mut found = Vec::new();
            self.collect_body_placements(target, &walk, &mut Vec::new(), &mut found)?;
            let Some(&(first_body, _)) = found.first() else {
                return Err(unresolved_mapped(id));
            };
            let name = if label.is_empty() {
                self.bodies
                    .get(first_body)
                    .map_or("part", |b| b.name.as_str())
                    .to_string()
            } else {
                label
            };
            for (body_index, inner) in found {
                uses.push(MappedUse {
                    name: name.clone(),
                    body_index,
                    placement: placement.compose(&inner),
                });
            }
        }
        Ok(uses)
    }

    /// Target representation, placement and explicit label of one MAPPED_ITEM.
    fn decode_mapped_target(&mut self, id: u64) -> Result<(u64, StepPlacement, String), StepError> {
        let ent = self.entity(id)?;
        let Some(mi) = ent.find_record("MAPPED_ITEM") else {
            return Err(invalid_mapped(id, "entity is not a MAPPED_ITEM"));
        };
        let label = mi
            .args
            .first()
            .and_then(P21Value::as_string)
            .unwrap_or_default()
            .to_string();
        let Some(map_id) = mi.args.get(1).and_then(P21Value::as_entity_ref) else {
            return Err(invalid_mapped(id, "MAPPED_ITEM has no mapping source"));
        };
        let Some(tgt_ax_id) = mi.args.get(2).and_then(P21Value::as_entity_ref) else {
            return Err(invalid_mapped(
                id,
                "MAPPED_ITEM has no target axis placement",
            ));
        };
        let Some(rmap) = self.entity(map_id)?.find_record("REPRESENTATION_MAP") else {
            return Err(invalid_mapped(
                id,
                "MAPPED_ITEM source is not a REPRESENTATION_MAP",
            ));
        };
        let Some(orig_ax_id) = rmap.args.first().and_then(P21Value::as_entity_ref) else {
            return Err(invalid_mapped(id, "REPRESENTATION_MAP has no origin"));
        };
        let Some(target) = rmap.args.get(1).and_then(P21Value::as_entity_ref) else {
            return Err(invalid_mapped(
                id,
                "REPRESENTATION_MAP has no mapped representation",
            ));
        };
        let t_orig = self.decode_axis2_placement(orig_ax_id)?;
        let t_tgt = self.decode_axis2_placement(tgt_ax_id)?;
        Ok((target, t_tgt.compose(&t_orig.inverse_rigid()), label))
    }

    /// Collects the body index and placement of every body a representation holds.
    fn collect_body_placements(
        &mut self,
        rep: u64,
        walk: &BodyWalk<'_>,
        active: &mut Vec<u64>,
        out: &mut Vec<(usize, StepPlacement)>,
    ) -> Result<(), StepError> {
        if active.contains(&rep) {
            return Err(StepError::CyclicReference(rep));
        }
        active.push(rep);
        for member in link_group(walk.links, rep) {
            for item in self.shape_items(member) {
                if let Some(idxs) = walk.body_items.get(&item) {
                    out.extend(idxs.iter().map(|&idx| (idx, StepPlacement::identity())));
                } else if self.is_mapped_item(item) {
                    let (target, placement, _) = self.decode_mapped_target(item)?;
                    let mut nested = Vec::new();
                    self.collect_body_placements(target, walk, active, &mut nested)?;
                    if nested.is_empty() {
                        return Err(unresolved_mapped(item));
                    }
                    out.extend(
                        nested
                            .into_iter()
                            .map(|(idx, inner)| (idx, placement.compose(&inner))),
                    );
                }
            }
        }
        active.pop();
        Ok(())
    }

    /// Identity links from SHAPE_REPRESENTATION_RELATIONSHIP records that carry no transform.
    fn identity_rep_links(&self) -> RepLinks {
        let mut links: RepLinks = BTreeMap::new();
        for ent in self.p21.entities.values() {
            let Some(srr) = ent.find_record("SHAPE_REPRESENTATION_RELATIONSHIP") else {
                continue;
            };
            if ent
                .find_record("REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION")
                .is_some()
            {
                continue;
            }
            let first = srr.args.get(2).and_then(P21Value::as_entity_ref);
            let second = srr.args.get(3).and_then(P21Value::as_entity_ref);
            if let (Some(a), Some(b)) = (first, second) {
                links.entry(a).or_default().insert(b);
                links.entry(b).or_default().insert(a);
            }
        }
        links
    }

    /// Representations that are the source of a REPRESENTATION_MAP used by a MAPPED_ITEM listed in a shape representation.
    fn mapped_definitions(&self) -> BTreeSet<u64> {
        let used_maps: BTreeSet<u64> = self
            .shape_list_items()
            .into_iter()
            .filter_map(|item| self.p21.entities.get(&item)?.find_record("MAPPED_ITEM"))
            .filter_map(|mi| mi.args.get(1).and_then(P21Value::as_entity_ref))
            .collect();
        used_maps
            .into_iter()
            .filter_map(|map| {
                self.p21
                    .entities
                    .get(&map)?
                    .find_record("REPRESENTATION_MAP")
            })
            .filter_map(|rmap| rmap.args.get(1).and_then(P21Value::as_entity_ref))
            .collect()
    }

    /// Entity references listed in the item lists of every shape representation.
    fn shape_list_items(&self) -> Vec<u64> {
        self.p21
            .entities
            .values()
            .flat_map(|ent| ent.records())
            .filter(|rec| rec.name.ends_with("SHAPE_REPRESENTATION"))
            .filter_map(|rec| rec.args.get(1).and_then(P21Value::as_list))
            .flatten()
            .filter_map(P21Value::as_entity_ref)
            .collect()
    }

    /// Entity ids of the MAPPED_ITEMs listed in the items of a geometric shape representation outside a definition.
    fn geometric_mapped_items(&self) -> BTreeSet<u64> {
        let definitions = self.mapped_definitions();
        let mut items = BTreeSet::new();
        for (&rep_id, ent) in &self.p21.entities {
            if definitions.contains(&rep_id) {
                continue;
            }
            for rec in ent.records() {
                if !rec.name.ends_with("SHAPE_REPRESENTATION") {
                    continue;
                }
                let Some(list) = rec.args.get(1).and_then(P21Value::as_list) else {
                    continue;
                };
                for item in list.iter().filter_map(P21Value::as_entity_ref) {
                    if self.is_mapped_item(item) {
                        items.insert(item);
                    }
                }
            }
        }
        items
    }

    /// Items listed by the shape representations held under `rep`.
    fn shape_items(&self, rep: u64) -> Vec<u64> {
        let Some(ent) = self.p21.entities.get(&rep) else {
            return Vec::new();
        };
        ent.records()
            .iter()
            .filter(|rec| rec.name.ends_with("SHAPE_REPRESENTATION"))
            .filter_map(|rec| rec.args.get(1).and_then(P21Value::as_list))
            .flatten()
            .filter_map(P21Value::as_entity_ref)
            .collect()
    }

    fn is_mapped_item(&self, id: u64) -> bool {
        self.p21
            .entities
            .get(&id)
            .is_some_and(|e| e.find_record("MAPPED_ITEM").is_some())
    }
}

/// Representations reachable from `rep` through identity links, `rep` included.
fn link_group(links: &RepLinks, rep: u64) -> BTreeSet<u64> {
    let mut group = BTreeSet::from([rep]);
    let mut pending = vec![rep];
    while let Some(current) = pending.pop() {
        for &next in links.get(&current).into_iter().flatten() {
            if group.insert(next) {
                pending.push(next);
            }
        }
    }
    group
}

fn invalid_mapped(id: u64, message: &str) -> StepError {
    StepError::InvalidEntity {
        id,
        message: message.to_string(),
    }
}

fn unresolved_mapped(id: u64) -> StepError {
    invalid_mapped(
        id,
        "MAPPED_ITEM places a representation that holds no body; geometric copies must resolve to a body through SHAPE_REPRESENTATION_RELATIONSHIP or nested MAPPED_ITEMs",
    )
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

//! Feature deletion from the feature tree: dependents, rollback cursor, config overrides and one undo step.

use std::collections::BTreeSet;

use calibr::features::{EvaluatorConfig, evaluate_document, evaluate_document_with_store};
use calibr::model::{Configuration, CstDocument, CstPatch, FeatureId, ModelError, PatchOp};

use super::evaluate::sketches_for_doc;
use super::{InspectorPanel, StudioState};
use crate::error::AppError;

/// What a confirmed delete removes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeatureDeleteScope {
    /// One feature and every feature built on it.
    Feature(FeatureId),
    /// Every feature in the tree; parameters, configurations, parts and meshes stay.
    All,
}

/// A delete that waits for confirmation in the delete dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingFeatureDelete {
    /// Scope the user chose.
    pub scope: FeatureDeleteScope,
    /// Every feature that will be removed, in tree order.
    pub ids: Vec<FeatureId>,
    /// Dialog heading, usually the feature name.
    pub title: String,
    /// Names the dialog lists: the dependents for one feature, every feature for All.
    pub names: Vec<String>,
}

/// Returns `target` plus every feature that depends on it, transitively, in tree order.
pub(crate) fn delete_closure(doc: &CstDocument, target: FeatureId) -> Vec<FeatureId> {
    let features = doc.features();
    let mut removed = BTreeSet::from([target]);
    let mut changed = true;
    while changed {
        changed = false;
        for feat in &features {
            if !removed.contains(&feat.id) && feat.deps.iter().any(|dep| removed.contains(dep)) {
                removed.insert(feat.id);
                changed = true;
            }
        }
    }
    features
        .iter()
        .map(|feat| feat.id)
        .filter(|id| removed.contains(id))
        .collect()
}

fn feature_name(doc: &CstDocument, id: FeatureId) -> String {
    doc.features()
        .iter()
        .find(|feat| feat.id == id)
        .map_or_else(|| format!("Feature {}", id.0), |feat| feat.name.clone())
}

fn rollback_ops(
    doc: &CstDocument,
    removed: &BTreeSet<FeatureId>,
) -> Result<Vec<PatchOp>, AppError> {
    let Some(cursor) = doc.header().rollback else {
        return Ok(Vec::new());
    };
    if !removed.contains(&cursor) {
        return Ok(Vec::new());
    }
    let features = doc.features();
    let Some(pos) = features.iter().position(|feat| feat.id == cursor) else {
        return Ok(Vec::new());
    };
    let previous = features[..pos]
        .iter()
        .rev()
        .find(|feat| !removed.contains(&feat.id))
        .map(|feat| feat.id);
    let rolled_back_survivor = features[pos + 1..]
        .iter()
        .any(|feat| !removed.contains(&feat.id));
    match previous {
        Some(fid) => Ok(vec![PatchOp::SetRollbackCursor(Some(fid))]),
        None if rolled_back_survivor => Err(AppError::Cli(
            "Cannot delete the rolled-back feature: no feature before it would stay active. Clear the rollback first.".to_string(),
        )),
        None => Ok(vec![PatchOp::SetRollbackCursor(None)]),
    }
}

fn override_ops(doc: &CstDocument, removed: &BTreeSet<FeatureId>) -> Vec<PatchOp> {
    let mut ops = Vec::new();
    for cfg in doc.configs() {
        let current = Configuration::from(cfg);
        if current
            .suppress_overrides
            .keys()
            .any(|id| removed.contains(id))
        {
            let mut next = current;
            next.suppress_overrides
                .retain(|id, _| !removed.contains(id));
            ops.push(PatchOp::UpsertConfig(Box::new(next)));
        }
    }
    ops
}

/// Builds the one patch that removes `ids`: cursor move, override cleanup, then the removals.
fn build_delete_patch(doc: &CstDocument, ids: &[FeatureId]) -> Result<CstPatch, AppError> {
    let removed: BTreeSet<FeatureId> = ids.iter().copied().collect();
    let mut ops = rollback_ops(doc, &removed)?;
    ops.extend(override_ops(doc, &removed));
    ops.extend(ids.iter().map(|&id| PatchOp::RemoveFeature(id)));
    Ok(CstPatch::new(ops))
}

impl StudioState {
    /// Refuses `patch` unless the patched document validates and every feature still rebuilds.
    pub(crate) fn check_delete_patch(&mut self, patch: &CstPatch) -> Result<(), AppError> {
        let mut staged = self.history.doc.clone();
        staged
            .apply_patch(patch)
            .map_err(|err| AppError::Cli(format!("Cannot delete: {err}")))?;
        if staged.features().is_empty() {
            return Ok(());
        }
        let sketches = sketches_for_doc(&staged, self.active_sketch.as_ref().map(|(sk, _)| sk));
        let cfg = EvaluatorConfig::default();
        let rebuilt = if let Some(store) = self.ensure_cache_store() {
            evaluate_document_with_store(&staged, self.active_config_id, &sketches, &store, &cfg)
                .map(|_| ())
        } else {
            evaluate_document(&staged, self.active_config_id, &sketches, &cfg).map(|_| ())
        };
        rebuilt.map_err(|err| {
            AppError::Cli(format!(
                "Cannot delete: the model would not rebuild without it ({err})"
            ))
        })
    }

    /// Removes `ids` in one undoable step, or changes nothing when the rebuild would fail.
    ///
    /// The undo entry keeps the whole previous document, so undo restores the text byte for byte.
    pub(crate) fn apply_feature_delete(
        &mut self,
        ids: &[FeatureId],
        label: impl Into<String>,
    ) -> Result<(), AppError> {
        self.ensure_history_seeded();
        let patch = build_delete_patch(&self.history.doc, ids)?;
        self.check_delete_patch(&patch)?;
        let mut next = self.history.doc.clone();
        next.apply_patch(&patch)?;
        let selected_removed = self
            .features
            .iter()
            .any(|row| row.is_selected && ids.iter().any(|id| id.0 == row.id));
        let inspector_target = self
            .features
            .iter()
            .find(|row| row.is_selected)
            .map(|row| row.id)
            .or_else(|| self.history.doc.features().last().map(|feat| feat.id.0));
        let inspector_removed =
            inspector_target.is_some_and(|target| ids.iter().any(|id| id.0 == target));
        self.history.replace_document_undoable(next, label);
        self.copilot.preview_ghost_bodies.clear();
        if let Some(pending) = self.copilot.pending_patch.as_mut() {
            pending.revision_conflict = true;
        }
        self.sync_params_from_history();
        if self.history.doc.features().is_empty() {
            self.discard_evaluated_scene();
            self.rollback_index = None;
            self.bump_geometry_revision();
        } else {
            let _ = self.evaluate_and_sync_scene()?;
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.sync_live_axp_engine();
        self.pending_feature_delete = None;
        if selected_removed {
            self.selection_label.clear();
        }
        if inspector_removed && matches!(self.inspector, InspectorPanel::FeatureEdit { .. }) {
            self.inspector = InspectorPanel::Hidden;
        }
        Ok(())
    }

    /// Deletes `feature_id` and every feature built on it, or opens the dependents dialog when there are any.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] when the feature is unknown, the document is locked, the rollback
    /// cursor cannot move, or the remaining model would not rebuild. The document is then unchanged.
    pub fn request_feature_delete(&mut self, feature_id: FeatureId) -> Result<(), AppError> {
        self.ensure_history_seeded();
        let ids = delete_closure(&self.history.doc, feature_id);
        if ids.is_empty() {
            return Err(AppError::Model(ModelError::UnknownFeature(feature_id)));
        }
        let patch = build_delete_patch(&self.history.doc, &ids)?;
        self.check_delete_patch(&patch)?;
        let title = feature_name(&self.history.doc, feature_id);
        let names: Vec<String> = ids
            .iter()
            .filter(|id| **id != feature_id)
            .map(|id| feature_name(&self.history.doc, *id))
            .collect();
        if names.is_empty() {
            self.apply_feature_delete(&ids, format!("Delete {title}"))?;
            self.toast = Some((false, format!("Deleted `{title}`")));
            return Ok(());
        }
        self.pending_feature_delete = Some(PendingFeatureDelete {
            scope: FeatureDeleteScope::Feature(feature_id),
            ids,
            title,
            names,
        });
        self.bump_scene_revision();
        Ok(())
    }

    /// Opens the confirm dialog that removes every feature in the tree.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] when the document is locked or the empty tree cannot be cleared.
    pub fn request_delete_all_features(&mut self) -> Result<(), AppError> {
        self.ensure_history_seeded();
        let ids: Vec<FeatureId> = self
            .history
            .doc
            .features()
            .iter()
            .map(|feat| feat.id)
            .collect();
        if ids.is_empty() {
            self.toast = Some((false, "No features to delete".to_string()));
            return Ok(());
        }
        let patch = build_delete_patch(&self.history.doc, &ids)?;
        self.check_delete_patch(&patch)?;
        let names = ids
            .iter()
            .map(|id| feature_name(&self.history.doc, *id))
            .collect();
        self.pending_feature_delete = Some(PendingFeatureDelete {
            scope: FeatureDeleteScope::All,
            ids,
            title: "Delete all features".to_string(),
            names,
        });
        self.bump_scene_revision();
        Ok(())
    }

    /// Runs the pending delete the user confirmed in the dialog.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] when the confirmed delete is refused; nothing changes then.
    pub fn confirm_feature_delete(&mut self) -> Result<(), AppError> {
        let Some(pending) = self.pending_feature_delete.take() else {
            return Ok(());
        };
        let count = pending.ids.len();
        let label = match pending.scope {
            FeatureDeleteScope::Feature(_) => format!("Delete {}", pending.title),
            FeatureDeleteScope::All => pending.title.clone(),
        };
        self.apply_feature_delete(&pending.ids, label)?;
        self.toast = Some((false, format!("Deleted {count} feature(s)")));
        Ok(())
    }

    /// Closes the delete dialog without changing the document.
    pub fn cancel_feature_delete(&mut self) {
        if self.pending_feature_delete.take().is_some() {
            self.bump_scene_revision();
        }
    }

    /// Deletes the selected feature for a search or shortcut run.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] when no feature is selected or the delete is refused.
    pub(crate) fn delete_selected_feature_command(&mut self) -> Result<(), AppError> {
        let selected = self
            .features
            .iter()
            .find(|row| row.is_selected)
            .map(|row| row.id)
            .ok_or_else(|| AppError::Cli("Select a feature in the tree first".to_string()))?;
        self.request_feature_delete(FeatureId(selected))
    }

    /// Handles the Delete key: deletes the selected feature unless a text box, modal or sketch session has priority.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] when the selected feature cannot be deleted.
    pub fn delete_selected_feature_key(&mut self) -> Result<bool, AppError> {
        let blocked = self.text_input_focused
            || self.command_palette.is_some()
            || self.cascade_dialog.is_some()
            || self.pending_feature_delete.is_some()
            || self.in_sketch_session()
            || self.startup_modal
            || self.show_start_hub
            || self.dirty_close_prompt
            || self.file_prompt.is_some();
        if blocked {
            return Ok(false);
        }
        let Some(selected) = self
            .features
            .iter()
            .find(|row| row.is_selected)
            .map(|row| row.id)
        else {
            return Ok(false);
        };
        self.request_feature_delete(FeatureId(selected))?;
        Ok(true)
    }
}

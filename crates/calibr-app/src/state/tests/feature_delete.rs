//! Feature delete: dependents, rollback cursor, config overrides, undo, refusal and dialog state.

use std::collections::BTreeMap;

use cadr::mesh::HalfEdgeMesh;
use calibr::features::{EvaluatorConfig, evaluate_document};
use calibr::model::{
    BodyId, ConfigId, Configuration, CstDocument, CstPatch, FeatureId, LifecycleState, PatchOp,
};

use crate::document::{CommandHistory, DEFAULT_UNDO_CAPACITY};
use crate::error::AppError;
use crate::state::{FeatureDeleteScope, InspectorPanel, StudioState, WorkspaceMode};

const BLOCK_HOLES: &str = concat!(
    "calibr 1\n",
    "units mm\n",
    "lifecycle in_work\n",
    "param w = 5 mm\n",
    "body 1 \"Main\"\n",
    "feature 1 box \"Block\" body=1 {\n",
    "    dx = 40 mm\n",
    "    dy = 20 mm\n",
    "    dz = 5 mm\n",
    "}\n",
    "feature 2 hole \"Hole\" body=1 deps=1 {\n",
    "    entry_point = [5 mm, 5 mm, 5 mm]\n",
    "    direction = -z\n",
    "    diameter = 4 mm\n",
    "    depth = through\n",
    "}\n",
    "feature 3 hole \"Second\" body=1 deps=1 {\n",
    "    entry_point = [30 mm, 10 mm, 5 mm]\n",
    "    direction = -z\n",
    "    diameter = 4 mm\n",
    "    depth = through\n",
    "}\n",
);

const TWO_BOXES: &str = concat!(
    "calibr 1\n",
    "units mm\n",
    "lifecycle in_work\n",
    "body 1 \"Left\"\n",
    "body 2 \"Right\"\n",
    "feature 1 box \"Left Box\" body=1 {\n",
    "    dx = 10 mm\n",
    "    dy = 10 mm\n",
    "    dz = 10 mm\n",
    "}\n",
    "feature 2 box \"Right Box\" body=2 {\n",
    "    origin = [30 mm, 0 mm, 0 mm]\n",
    "    dx = 10 mm\n",
    "    dy = 10 mm\n",
    "    dz = 10 mm\n",
    "}\n",
);

const THREE_BOXES: &str = concat!(
    "calibr 1\n",
    "units mm\n",
    "lifecycle in_work\n",
    "body 1 \"Left\"\n",
    "body 2 \"Right\"\n",
    "body 3 \"Top\"\n",
    "feature 1 box \"Left Box\" body=1 {\n",
    "    dx = 10 mm\n",
    "    dy = 10 mm\n",
    "    dz = 10 mm\n",
    "}\n",
    "feature 2 box \"Right Box\" body=2 {\n",
    "    origin = [30 mm, 0 mm, 0 mm]\n",
    "    dx = 10 mm\n",
    "    dy = 10 mm\n",
    "    dz = 10 mm\n",
    "}\n",
    "feature 3 box \"Top Box\" body=3 {\n",
    "    origin = [60 mm, 0 mm, 0 mm]\n",
    "    dx = 10 mm\n",
    "    dy = 10 mm\n",
    "    dz = 10 mm\n",
    "}\n",
);

const PATTERN_ON_HOLE: &str = concat!(
    "calibr 1\n",
    "units mm\n",
    "lifecycle in_work\n",
    "body 1 \"Main\"\n",
    "feature 1 box \"Block\" body=1 {\n",
    "    dx = 40 mm\n",
    "    dy = 20 mm\n",
    "    dz = 5 mm\n",
    "}\n",
    "feature 2 hole \"Hole\" body=1 deps=1 {\n",
    "    entry_point = [5 mm, 5 mm, 5 mm]\n",
    "    direction = -z\n",
    "    diameter = 4 mm\n",
    "    depth = through\n",
    "}\n",
    "feature 3 linear_pattern \"Row\" body=1 deps=1 {\n",
    "    source_features = 2\n",
    "    direction = x\n",
    "    spacing = 10 mm\n",
    "    count = 3\n",
    "}\n",
);

const COMMENTED_WITH_CONFIG: &str = concat!(
    "# Part header comment\n",
    "calibr 1\n",
    "units mm\n",
    "lifecycle in_work\n",
    "\n",
    "body 1 \"Main\"\n",
    "\n",
    "feature 1 box \"Block\" body=1 {\n",
    "    dx = 40 mm\n",
    "    dy = 20 mm\n",
    "    dz = 5 mm\n",
    "}\n",
    "\n",
    "# hole below the block\n",
    "feature 2 hole \"Hole\" body=1 deps=1 {\n",
    "    entry_point = [5 mm, 5 mm, 5 mm]\n",
    "    direction = -z\n",
    "    diameter = 4 mm\n",
    "    depth = through\n",
    "}\n",
    "\n",
    "config 1 \"Small\" {\n",
    "    suppress 2 = true\n",
    "}\n",
);

fn doc_state(src: &str) -> Result<StudioState, AppError> {
    let doc = CstDocument::parse(src)?;
    let mut state = StudioState::blank();
    state.history = CommandHistory::new(doc, DEFAULT_UNDO_CAPACITY);
    state.sync_params_from_history();
    let _ = state.evaluate_and_sync_scene()?;
    Ok(state)
}

fn feature_ids(state: &StudioState) -> Vec<u64> {
    state
        .history
        .doc
        .features()
        .iter()
        .map(|feat| feat.id.0)
        .collect()
}

fn select_row(state: &mut StudioState, id: u64) {
    for row in &mut state.features {
        row.is_selected = row.id == id;
    }
}

fn config_overrides(state: &StudioState) -> Vec<(u64, Vec<(u64, bool)>)> {
    state
        .history
        .doc
        .configs()
        .iter()
        .map(|cfg| {
            let cfg = Configuration::from(*cfg);
            (
                cfg.id.0,
                cfg.suppress_overrides
                    .iter()
                    .map(|(id, on)| (id.0, *on))
                    .collect(),
            )
        })
        .collect()
}

#[test]
fn delete_single_leaf_feature_one_undo_one_redo() -> Result<(), AppError> {
    let mut state = doc_state(BLOCK_HOLES)?;
    state.add_param("spare", "7 mm")?;
    let undo_before = state.history.undo_stack.undo_len();
    let params_before = state.history.doc.params().len();
    let bodies_before = state.history.doc.bodies().len();

    state.request_feature_delete(FeatureId(3))?;

    assert_eq!(feature_ids(&state), vec![1, 2]);
    assert_eq!(state.history.undo_stack.undo_len(), undo_before + 1);
    assert_eq!(state.history.doc.params().len(), params_before);
    assert_eq!(state.history.doc.bodies().len(), bodies_before);

    assert!(state.undo()?);
    assert_eq!(feature_ids(&state), vec![1, 2, 3]);
    assert!(state.redo()?);
    assert_eq!(feature_ids(&state), vec![1, 2]);
    Ok(())
}

#[test]
fn delete_takes_full_transitive_closure_including_suppressed_and_rolled_back()
-> Result<(), AppError> {
    let mut state = doc_state(BLOCK_HOLES)?;
    state.set_feature_suppressed(FeatureId(3), true, false)?;
    let text_before = state.history.doc.to_text();

    state.request_feature_delete(FeatureId(1))?;
    let pending = state
        .pending_feature_delete
        .clone()
        .ok_or_else(|| AppError::Cli("expected a pending delete".to_string()))?;
    assert_eq!(pending.ids, vec![FeatureId(1), FeatureId(2), FeatureId(3)]);
    assert_eq!(
        pending.names,
        vec!["Hole".to_string(), "Second".to_string()]
    );
    assert_eq!(feature_ids(&state), vec![1, 2, 3]);

    state.confirm_feature_delete()?;
    assert!(feature_ids(&state).is_empty());
    assert!(state.undo()?);
    assert_eq!(state.history.doc.to_text(), text_before);
    assert!(state.history.doc.features()[2].suppressed);

    state.set_rollback_cursor(Some(FeatureId(2)))?;
    state.request_feature_delete(FeatureId(1))?;
    let rolled = state
        .pending_feature_delete
        .clone()
        .ok_or_else(|| AppError::Cli("expected a pending delete".to_string()))?;
    assert_eq!(rolled.ids, vec![FeatureId(1), FeatureId(2), FeatureId(3)]);
    Ok(())
}

#[test]
fn delete_cursor_feature_under_rollback_moves_cursor_first_and_undo_works() -> Result<(), AppError>
{
    let mut state = doc_state(THREE_BOXES)?;
    state.set_rollback_cursor(Some(FeatureId(2)))?;
    assert_eq!(state.rollback_index, Some(1));

    state.request_feature_delete(FeatureId(2))?;
    assert_eq!(feature_ids(&state), vec![1, 3]);
    assert_eq!(state.history.doc.header().rollback, Some(FeatureId(1)));
    assert_eq!(state.rollback_index, Some(0));
    assert!(state.features[1].rolled_back);

    assert!(state.undo()?);
    assert_eq!(feature_ids(&state), vec![1, 2, 3]);
    assert_eq!(state.history.doc.header().rollback, Some(FeatureId(2)));
    assert_eq!(state.rollback_index, Some(1));

    assert!(state.redo()?);
    assert_eq!(feature_ids(&state), vec![1, 3]);
    assert_eq!(state.history.doc.header().rollback, Some(FeatureId(1)));
    assert_eq!(state.rollback_index, Some(0));
    Ok(())
}

#[test]
fn delete_feature_with_config_suppress_override_strips_it_and_undo_restores() -> Result<(), AppError>
{
    let mut state = doc_state(TWO_BOXES)?;
    let mut small = Configuration::new(ConfigId(1), "Small");
    small.suppress_overrides.insert(FeatureId(2), true);
    let mut large = Configuration::new(ConfigId(2), "Large");
    large.suppress_overrides.insert(FeatureId(2), false);
    state.apply_cst_patch(
        CstPatch::new(vec![
            PatchOp::UpsertConfig(Box::new(small)),
            PatchOp::UpsertConfig(Box::new(large)),
        ]),
        "Add configurations",
    )?;
    let overrides_before = config_overrides(&state);
    assert_eq!(
        overrides_before,
        vec![(1, vec![(2, true)]), (2, vec![(2, false)])]
    );

    state.request_feature_delete(FeatureId(2))?;
    assert_eq!(feature_ids(&state), vec![1]);
    assert!(config_overrides(&state).iter().all(|(_, ov)| ov.is_empty()));
    for cfg in state.history.doc.configs() {
        let id = Configuration::from(cfg).id;
        evaluate_document(
            &state.history.doc,
            Some(id),
            &BTreeMap::new(),
            &EvaluatorConfig::default(),
        )?;
    }

    assert!(state.undo()?);
    assert_eq!(config_overrides(&state), overrides_before);
    assert_eq!(feature_ids(&state), vec![1, 2]);
    Ok(())
}

#[test]
fn delete_that_breaks_rebuild_is_refused_and_changes_nothing() -> Result<(), AppError> {
    let mut state = doc_state(PATTERN_ON_HOLE)?;
    let text_before = state.history.doc.to_text();
    let undo_before = state.history.undo_stack.undo_len();
    let redo_before = state.history.undo_stack.redo_len();
    let dirty_before = state.history.dirty;
    let bodies_before = state.scene.bodies.len();

    let err = state.request_feature_delete(FeatureId(2));
    let message = match err {
        Err(AppError::Cli(message)) => message,
        other => {
            return Err(AppError::Cli(format!(
                "expected a refusal message, got {other:?}"
            )));
        }
    };
    assert!(message.contains("Cannot delete"), "{message}");
    assert_eq!(state.history.doc.to_text(), text_before);
    assert_eq!(state.history.undo_stack.undo_len(), undo_before);
    assert_eq!(state.history.undo_stack.redo_len(), redo_before);
    assert_eq!(state.history.dirty, dirty_before);
    assert_eq!(state.scene.bodies.len(), bodies_before);
    assert!(state.pending_feature_delete.is_none());
    Ok(())
}

#[test]
fn delete_all_then_one_undo_restores_document_text() -> Result<(), AppError> {
    let mut state = doc_state(COMMENTED_WITH_CONFIG)?;
    let text_before = state.history.doc.to_text();

    state.request_delete_all_features()?;
    let pending = state
        .pending_feature_delete
        .clone()
        .ok_or_else(|| AppError::Cli("expected a pending delete".to_string()))?;
    assert_eq!(pending.scope, FeatureDeleteScope::All);
    state.confirm_feature_delete()?;

    assert!(feature_ids(&state).is_empty());
    assert!(config_overrides(&state).iter().all(|(_, ov)| ov.is_empty()));
    assert!(state.undo()?);
    assert_eq!(state.history.doc.to_text(), text_before);
    Ok(())
}

#[test]
fn delete_all_under_rollback_leaves_no_stale_cursor() -> Result<(), AppError> {
    let mut state = doc_state(THREE_BOXES)?;
    state.set_rollback_cursor(Some(FeatureId(2)))?;

    state.request_delete_all_features()?;
    state.confirm_feature_delete()?;
    assert!(state.history.doc.header().rollback.is_none());
    assert!(state.rollback_index.is_none());

    let _ = state.append_maker_shape(crate::state::MakerShapeKind::Box)?;
    assert!(
        !state
            .history
            .doc
            .to_text()
            .lines()
            .any(|line| line.starts_with("rollback "))
    );
    Ok(())
}

#[test]
fn cancel_delete_dialog_changes_nothing() -> Result<(), AppError> {
    let mut state = doc_state(BLOCK_HOLES)?;
    let text_before = state.history.doc.to_text();
    let undo_before = state.history.undo_stack.undo_len();
    let redo_before = state.history.undo_stack.redo_len();

    state.request_feature_delete(FeatureId(1))?;
    assert!(state.pending_feature_delete.is_some());
    state.cancel_feature_delete();
    assert!(state.pending_feature_delete.is_none());

    state.request_feature_delete(FeatureId(1))?;
    state.dismiss_overlays();
    assert!(state.pending_feature_delete.is_none());

    assert_eq!(state.history.doc.to_text(), text_before);
    assert_eq!(state.history.undo_stack.undo_len(), undo_before);
    assert_eq!(state.history.undo_stack.redo_len(), redo_before);

    state.request_feature_delete(FeatureId(1))?;
    select_row(&mut state, 3);
    assert!(!state.delete_selected_feature_key()?);
    assert_eq!(feature_ids(&state), vec![1, 2, 3]);
    Ok(())
}

#[test]
fn delete_all_keeps_params_configs_components_meshes() -> Result<(), AppError> {
    let mut state = doc_state(COMMENTED_WITH_CONFIG)?;
    state.add_param("spare", "7 mm")?;
    let mesh = HalfEdgeMesh::from_indexed_triangles(
        &[[0.0, 0.0, 0.0], [9.0, 0.0, 0.0], [0.0, 9.0, 0.0]],
        &[[0, 1, 2]],
    )
    .map_err(|err| AppError::Cli(err.to_string()))?;
    state.mesh_bodies.insert(BodyId(9), mesh);
    let params_before: Vec<String> = state
        .history
        .doc
        .params()
        .iter()
        .map(|p| p.name.clone())
        .collect();
    let configs_before = config_overrides(&state);
    let units_before = state.history.doc.header().units;
    let mesh_ids_before: Vec<BodyId> = state.mesh_bodies.keys().copied().collect();

    state.request_delete_all_features()?;
    state.confirm_feature_delete()?;

    let params_after: Vec<String> = state
        .history
        .doc
        .params()
        .iter()
        .map(|p| p.name.clone())
        .collect();
    assert_eq!(params_after, params_before);
    assert_eq!(config_overrides(&state).len(), configs_before.len());
    assert_eq!(state.history.doc.header().units, units_before);
    assert_eq!(
        state.mesh_bodies.keys().copied().collect::<Vec<_>>(),
        mesh_ids_before
    );
    Ok(())
}

#[test]
fn delete_key_ignored_in_text_box_modal_and_sketch_session() -> Result<(), AppError> {
    let mut state = doc_state(TWO_BOXES)?;
    let text_before = state.history.doc.to_text();
    select_row(&mut state, 2);

    state.text_input_focused = true;
    assert!(!state.delete_selected_feature_key()?);
    state.text_input_focused = false;

    state.startup_modal = true;
    assert!(!state.delete_selected_feature_key()?);
    state.startup_modal = false;

    state.workspace = WorkspaceMode::Sketch;
    assert!(!state.delete_selected_feature_key()?);
    state.workspace = WorkspaceMode::Part;

    assert_eq!(feature_ids(&state), vec![1, 2]);
    assert_eq!(state.history.doc.to_text(), text_before);

    state.apply_cst_patch(
        CstPatch::single(PatchOp::SetLifecycle(LifecycleState::InReview)),
        "Send to review",
    )?;
    let locked = state.delete_selected_feature_key();
    match locked {
        Err(AppError::Cli(message)) => assert!(message.contains("Cannot delete"), "{message}"),
        other => {
            return Err(AppError::Cli(format!(
                "expected a refusal on a locked document, got {other:?}"
            )));
        }
    }
    assert_eq!(feature_ids(&state), vec![1, 2]);
    Ok(())
}

#[test]
fn delete_dialog_lists_dependent_names_and_count() -> Result<(), AppError> {
    let mut state = doc_state(BLOCK_HOLES)?;

    state.request_feature_delete(FeatureId(1))?;
    let pending = state
        .pending_feature_delete
        .clone()
        .ok_or_else(|| AppError::Cli("expected a pending delete".to_string()))?;
    assert_eq!(
        pending.names,
        vec!["Hole".to_string(), "Second".to_string()]
    );
    assert_eq!(pending.ids.len(), 3);
    assert_eq!(pending.title, "Block");
    state.cancel_feature_delete();

    state.request_feature_delete(FeatureId(3))?;
    assert!(state.pending_feature_delete.is_none());
    assert_eq!(feature_ids(&state), vec![1, 2]);
    Ok(())
}

#[test]
fn deleted_feature_leaves_no_tree_row_selection_or_body() -> Result<(), AppError> {
    let mut state = doc_state(TWO_BOXES)?;
    select_row(&mut state, 2);
    assert!(state.scene.bodies.contains_key(&BodyId(2)));

    state.request_feature_delete(FeatureId(2))?;
    assert_eq!(feature_ids(&state), vec![1]);
    assert!(state.features.iter().all(|row| row.id != 2));
    assert!(!state.features.iter().any(|row| row.is_selected));
    assert!(!state.scene.bodies.contains_key(&BodyId(2)));
    assert!(state.scene.bodies.contains_key(&BodyId(1)));

    state.request_feature_delete(FeatureId(1))?;
    assert!(state.features.is_empty());
    assert!(state.rollback_index.is_none());
    Ok(())
}

#[test]
fn delete_closes_edit_feature_inspector_only_for_deleted_feature() -> Result<(), AppError> {
    let mut state = doc_state(TWO_BOXES)?;
    select_row(&mut state, 2);
    state.open_feature_inspector();
    assert!(matches!(
        state.inspector,
        InspectorPanel::FeatureEdit { .. }
    ));

    state.request_feature_delete(FeatureId(2))?;
    assert_eq!(state.inspector, InspectorPanel::Hidden);

    state.undo()?;
    select_row(&mut state, 1);
    state.open_feature_inspector();
    assert!(matches!(
        state.inspector,
        InspectorPanel::FeatureEdit { .. }
    ));
    state.request_feature_delete(FeatureId(2))?;
    assert!(matches!(
        state.inspector,
        InspectorPanel::FeatureEdit { .. }
    ));
    Ok(())
}

#[test]
fn delete_undo_label_names_the_deleted_feature() -> Result<(), AppError> {
    let mut state = doc_state(BLOCK_HOLES)?;
    state.request_feature_delete(FeatureId(1))?;
    state.confirm_feature_delete()?;
    assert!(state.undo()?);
    let toast = state
        .toast
        .clone()
        .map(|(_, text)| text)
        .unwrap_or_default();
    assert!(toast.starts_with("Undo: Delete Block"), "{toast}");
    Ok(())
}

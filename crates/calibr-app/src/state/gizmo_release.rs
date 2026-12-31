//! Face push/pull release: the rebuild runs on a worker and the result lands in the UI later.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use calibr::features::{EvaluatorConfig, evaluate_document, evaluate_document_with_store};
use calibr::model::{BodyId, ConfigId, CstDocument, CstPatch, ModelStore};
use calibr::sketch::Sketch2d;
use calibr::view::{GizmoKind, SceneBody};

use super::StudioState;
use super::part_types::ActiveGizmoDrag;
use super::viewport_live::active_tab_id_for_state;
use crate::error::AppError;

#[cfg(test)]
pub(crate) static RELEASE_EVAL_THREADS: Mutex<Vec<std::thread::ThreadId>> = Mutex::new(Vec::new());

static NEXT_RELEASE_ID: AtomicU64 = AtomicU64::new(1);

/// Shared slot holding the id of the release still owned by a live job, cleared when the job drops.
pub(crate) type ReleaseSlot = Arc<Mutex<Option<u64>>>;

/// Outcome of starting a release: already finished, or a job to evaluate off the UI thread.
pub(crate) enum GizmoRelease {
    Done,
    /// A face release whose evaluation must run on a worker before [`StudioState::finish_gizmo_release`].
    Pending(Box<GizmoReleaseJob>),
}

/// Patched document and inputs of one face release, ready to evaluate off the UI thread.
#[derive(Debug)]
pub(crate) struct GizmoReleaseJob {
    id: u64,
    patch: CstPatch,
    label: String,
    doc: CstDocument,
    sketches: BTreeMap<String, Sketch2d>,
    config: Option<ConfigId>,
    store: Option<Arc<ModelStore>>,
    slot: ReleaseSlot,
}

impl Drop for GizmoReleaseJob {
    fn drop(&mut self) {
        if let Ok(mut held) = self.slot.lock()
            && *held == Some(self.id)
        {
            *held = None;
        }
    }
}

/// Records the evaluating thread for tests that check the UI thread never evaluates a release.
fn note_evaluating_thread() {
    #[cfg(test)]
    if let Ok(mut threads) = RELEASE_EVAL_THREADS.lock() {
        threads.push(std::thread::current().id());
    }
}

impl GizmoReleaseJob {
    /// Returns the release identifier this job was started under.
    #[must_use]
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    /// Evaluates the patched document, filling the checkpoint cache that the release then reuses.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] when the patched model does not evaluate.
    pub(crate) fn evaluate(&self) -> Result<(), AppError> {
        note_evaluating_thread();
        super::gizmo_preview::hold_preview_job_for_tests();
        if self.doc.features().is_empty() {
            return Ok(());
        }
        let cfg = EvaluatorConfig::default();
        let combined = match self.store.as_ref() {
            Some(store) => {
                evaluate_document_with_store(&self.doc, self.config, &self.sketches, store, &cfg)
                    .map_err(|err| {
                        AppError::Render(format!("the kernel refused the face move: {err}"))
                    })?
                    .0
                    .combined_mass
            }
            None => {
                evaluate_document(&self.doc, self.config, &self.sketches, &cfg)
                    .map_err(|err| {
                        AppError::Render(format!("the kernel refused the face move: {err}"))
                    })?
                    .combined_mass
            }
        };
        if combined.is_some_and(|mass| mass.volume <= 0.0) {
            return Err(AppError::Render(
                "the face move would turn the solid inside out".to_owned(),
            ));
        }
        Ok(())
    }
}

/// A face release in flight: its moved body stays on screen until the result lands.
#[derive(Debug, Clone)]
pub(crate) struct PendingGizmoRelease {
    id: u64,
    tab: u64,
    base_doc: CstDocument,
    config: Option<ConfigId>,
    rollback_index: Option<usize>,
    body: Option<(BodyId, SceneBody)>,
    slot: ReleaseSlot,
}

impl StudioState {
    /// Returns `true` when `pending` still belongs to the document, tab and config on screen.
    fn release_matches(&self, pending: &PendingGizmoRelease) -> bool {
        pending
            .slot
            .lock()
            .is_ok_and(|held| *held == Some(pending.id))
            && pending.tab == active_tab_id_for_state(self)
            && pending.base_doc == self.history.doc
            && pending.config == self.active_config_id
            && pending.rollback_index == self.rollback_index
    }

    /// Returns `true` while a current face release is computing, and drops a stale one.
    pub(crate) fn gizmo_release_blocks(&mut self) -> bool {
        let Some(pending) = self.gizmo_release.as_ref() else {
            return false;
        };
        if self.release_matches(pending) {
            return true;
        }
        self.gizmo_release = None;
        self.bump_scene_revision();
        false
    }

    /// Returns the moved body of the current pending release, for the viewport frame.
    #[must_use]
    pub(crate) fn gizmo_release_preview(&self) -> Option<(BodyId, &SceneBody)> {
        let pending = self.gizmo_release.as_ref()?;
        if !self.release_matches(pending) {
            return None;
        }
        pending.body.as_ref().map(|(bid, body)| (*bid, body))
    }

    /// Returns `base` with the pending release body added when one is current.
    #[must_use]
    pub(crate) fn with_gizmo_release_preview(
        &self,
        mut base: BTreeMap<BodyId, SceneBody>,
    ) -> BTreeMap<BodyId, SceneBody> {
        if let Some((bid, body)) = self.gizmo_release_preview() {
            let _ = base.insert(bid, body.clone());
        }
        base
    }

    /// Returns `true` when `drag` is a push/pull of a face that the release moves through a job.
    fn is_face_release(&self, drag: &ActiveGizmoDrag) -> bool {
        drag.kind == GizmoKind::PushPullArrow
            && drag.feature_builder_target.is_none()
            && drag.explode_base_steps.is_none()
            && drag
                .target_face
                .and_then(|face| self.resolve_face_ptn_anchor(drag.target_body, face))
                .is_some()
    }

    /// Starts the release of the active gizmo drag; a face push/pull returns a job for a worker.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] when the release patch cannot be applied to the base document.
    #[cfg(test)]
    pub(crate) fn begin_gizmo_release(&mut self) -> Result<GizmoRelease, AppError> {
        self.begin_gizmo_release_keeping(None)
    }

    /// Bumps the shared drag generation so preview results of earlier drags are dropped.
    pub(crate) fn bump_drag_generation(&self) {
        self.drag_generation
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    }

    /// Starts a release like [`Self::begin_gizmo_release`]; `last` is the preview on screen at
    /// pointer-up, kept while the release computes when the face has no fast-path body.
    pub(crate) fn begin_gizmo_release_keeping(
        &mut self,
        last: Option<BTreeMap<BodyId, SceneBody>>,
    ) -> Result<GizmoRelease, AppError> {
        let Some(drag) = self.active_gizmo_drag.clone() else {
            return Ok(GizmoRelease::Done);
        };
        if !self.is_face_release(&drag) {
            return self.commit_gizmo_drag().map(|_| GizmoRelease::Done);
        }
        self.active_gizmo_drag = None;
        self.bump_drag_generation();
        for h in &mut self.active_gizmo_handles {
            h.active = false;
        }
        self.dim_hud = None;
        self.history.doc = drag.base_cst.clone();
        let delta = drag.current_delta_mm;
        if !delta.is_finite() || delta.abs() < 1e-3 {
            self.bump_scene_revision();
            return Ok(GizmoRelease::Done);
        }
        let Some((patch, label)) = self.build_gizmo_patch(&drag) else {
            self.bump_scene_revision();
            return Ok(GizmoRelease::Done);
        };
        let mut cursor_patch = patch.clone();
        self.add_rollback_cursor(&mut cursor_patch);
        let mut doc = self.history.doc.clone();
        doc.apply_patch(&cursor_patch)?;
        let body = last
            .and_then(|mut bodies| bodies.remove(&drag.target_body))
            .map(|b| (drag.target_body, b));
        let id = NEXT_RELEASE_ID.fetch_add(1, Ordering::Relaxed);
        let slot: ReleaseSlot = Arc::new(Mutex::new(Some(id)));
        let job = GizmoReleaseJob {
            id,
            patch,
            label,
            doc,
            sketches: self.active_sketches_map(),
            config: self.active_config_id,
            store: self.ensure_cache_store(),
            slot: Arc::clone(&slot),
        };
        self.gizmo_release = Some(PendingGizmoRelease {
            id,
            tab: active_tab_id_for_state(self),
            base_doc: self.history.doc.clone(),
            config: self.active_config_id,
            rollback_index: self.rollback_index,
            body,
            slot,
        });
        self.bump_scene_revision();
        Ok(GizmoRelease::Pending(Box::new(job)))
    }

    /// Lands a finished face release: applies its patch when the model still matches, else drops it.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] when applying the patch or re-evaluating fails.
    pub(crate) fn finish_gizmo_release(
        &mut self,
        job: GizmoReleaseJob,
        result: Result<(), AppError>,
    ) -> Result<bool, AppError> {
        let owned = self.gizmo_release.as_ref().is_some_and(|p| p.id == job.id);
        let current = owned && self.release_matches_pending_id(job.id);
        if owned {
            self.gizmo_release = None;
        }
        if !current {
            self.bump_scene_revision();
            self.toast = Some((
                true,
                "Release dropped: the model changed while it computed".to_owned(),
            ));
            return Ok(false);
        }
        if let Err(err) = result {
            self.bump_scene_revision();
            self.toast = Some((true, format!("{err}")));
            return Ok(false);
        }
        let label = job.label.clone();
        self.apply_cst_patch(job.patch.clone(), label.clone())?;
        self.refresh_gizmo_handles();
        self.toast = Some((false, format!("Committed {label}")));
        Ok(true)
    }

    /// Returns `true` when the pending release `id` still matches the model on screen.
    fn release_matches_pending_id(&self, id: u64) -> bool {
        self.gizmo_release
            .as_ref()
            .is_some_and(|p| p.id == id && self.release_matches(p))
    }

    /// Drops pending release `id` after its worker was lost, so the preview clears and drags resume.
    pub(crate) fn abort_gizmo_release(&mut self, id: u64) {
        if self.gizmo_release.as_ref().is_some_and(|p| p.id == id) {
            self.gizmo_release = None;
            self.toast = Some((
                true,
                "The face move was lost before it finished; nothing was changed.".to_owned(),
            ));
            self.bump_scene_revision();
        }
    }
}

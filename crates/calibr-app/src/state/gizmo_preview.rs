//! Push/pull drag preview rebuilds: a bounded preview store and a one-job-at-a-time slot.

use std::collections::BTreeMap;
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use cadr::brep::TessellationLod;
use calibr::features::{EvaluatorConfig, evaluate_document_with_store};
use calibr::model::{BodyId, ModelStore, ModelStoreConfig};
use calibr::view::{CadScene, DisplayMaterial, SceneBody};

use super::ActiveGizmoDrag;
use super::gizmo::build_gizmo_patch_with;
use super::viewport_live::LiveGizmoContext;
use crate::document::SessionCacheFileGuard;

/// Checkpoint bounds of the preview store; each drag distance adds one checkpoint set.
pub(crate) const PREVIEW_STORE_CONFIG: ModelStoreConfig = ModelStoreConfig {
    undo_capacity: 1,
    max_checkpoint_entries: 32,
    max_checkpoint_bytes: 64 * 1024 * 1024,
};

/// Preview store and the guard that deletes its file once the last holder drops it.
#[derive(Clone)]
pub(crate) struct PreviewStore {
    /// Shared checkpoint cache used only by drag previews.
    pub(crate) model: Arc<ModelStore>,
    /// Removes the store file when the last clone is dropped.
    #[allow(
        dead_code,
        reason = "held only so the store file lives as long as the store"
    )]
    pub(crate) guard: Arc<SessionCacheFileGuard>,
}

/// Fast preview shape of one move, kept with a kernel rebuild that checks it.
#[derive(Clone)]
pub(crate) struct FastShape {
    /// Body moved by the fast path.
    pub(crate) body: SceneBody,
    /// Whether the moved face is planar, which also fixes its volume change.
    pub(crate) planar: bool,
}

/// Drag snapshot captured on a pointer move, with the drag session token it belongs to.
#[derive(Clone)]
pub(crate) struct PreviewRequest {
    /// Drag session token at capture time; a mismatch later means the result is stale.
    pub(crate) token: u64,
    /// Drag state including the newest `current_delta_mm`.
    pub(crate) drag: ActiveGizmoDrag,
    /// Invariant evaluation context captured when the drag started.
    pub(crate) ctx: LiveGizmoContext,
    /// Fast shape to check against this kernel rebuild, when the drag has no verdict yet.
    pub(crate) expect: Option<FastShape>,
}

/// Job handed to the worker: its slot id, the request, and the preview store to evaluate through.
pub(crate) struct PreviewJob {
    /// Slot identifier; a finish or abandon with another id is ignored.
    pub(crate) id: u64,
    /// Snapshot to rebuild.
    pub(crate) request: PreviewRequest,
    /// Preview store, absent when it could not be opened.
    pub(crate) store: Option<PreviewStore>,
}

/// Outcome of finishing a preview job.
pub(crate) enum PreviewStep {
    /// Nothing to do: the job was stale, failed, or the result was discarded.
    Idle,
    /// The result was published, and no newer distance is waiting.
    Published,
    /// The result was published; a newer distance arrived while the job ran, so run this next.
    Next(Box<PreviewJob>),
}

/// Preview scheduling state, kept outside `ViewportLiveData` so a data reset keeps it.
#[derive(Default)]
pub(crate) struct PressPullState {
    /// Drag session token; bumped whenever results of earlier requests become stale.
    pub(crate) token: u64,
    /// Identifier of the one job in flight, if any.
    pub(crate) active_job: Option<u64>,
    /// Newest request waiting behind the job in flight; older ones are dropped.
    pub(crate) pending: Option<PreviewRequest>,
    /// Last identifier handed out for a job.
    pub(crate) next_job: u64,
    /// Lazily opened preview store.
    pub(crate) store: Option<PreviewStore>,
    /// Whether this drag's fast preview matched the kernel: `None` until the first check.
    pub(crate) verified: Option<bool>,
}

impl std::fmt::Debug for PressPullState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PressPullState")
            .field("token", &self.token)
            .field("active_job", &self.active_job)
            .field("pending", &self.pending.is_some())
            .finish_non_exhaustive()
    }
}

impl PressPullState {
    /// Makes every earlier request and job stale and frees the slot.
    pub(crate) fn invalidate(&mut self) {
        self.token = self.token.wrapping_add(1);
        self.active_job = None;
        self.pending = None;
    }

    /// Takes the job slot and returns its identifier.
    pub(crate) fn start_job(&mut self) -> u64 {
        self.next_job = self.next_job.wrapping_add(1);
        self.active_job = Some(self.next_job);
        self.next_job
    }

    /// Returns the preview store, opening it on first use.
    pub(crate) fn preview_store(&mut self) -> Option<PreviewStore> {
        if self.store.is_none() {
            self.store = open_preview_store();
        }
        self.store.clone()
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn open_preview_store() -> Option<PreviewStore> {
    let seq = PREVIEW_STORE_SEQ.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "calibr-studio-preview-{}-{seq}.redb",
        std::process::id()
    ));
    let model = ModelStore::open_with_config(&path, PREVIEW_STORE_CONFIG)
        .ok()
        .map(Arc::new)?;
    let guard = Arc::new(SessionCacheFileGuard { path });
    Some(PreviewStore { model, guard })
}

#[cfg(not(target_arch = "wasm32"))]
static PREVIEW_STORE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[cfg(target_arch = "wasm32")]
pub(crate) fn open_preview_store() -> Option<PreviewStore> {
    None
}

#[cfg(test)]
pub(crate) static REBUILD_THREADS: std::sync::Mutex<Vec<std::thread::ThreadId>> =
    std::sync::Mutex::new(Vec::new());

#[cfg(test)]
pub(crate) static HOLD_PREVIEW_JOBS: AtomicBool = AtomicBool::new(false);

/// Number of preview rebuilds that ran on the calling thread (test builds only).
#[cfg(test)]
pub(crate) fn rebuilds_on_current_thread() -> usize {
    let me = std::thread::current().id();
    REBUILD_THREADS
        .lock()
        .map_or(0, |seen| seen.iter().filter(|id| **id == me).count())
}

/// Blocks a preview job while a test holds the gate open (test builds only).
pub(crate) fn hold_preview_job_for_tests() {
    #[cfg(test)]
    {
        let start = std::time::Instant::now();
        while HOLD_PREVIEW_JOBS.load(Ordering::Acquire)
            && start.elapsed() < std::time::Duration::from_secs(20)
        {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

/// Rebuilds the drag preview bodies for `drag` at its current distance.
///
/// Uses `store` for checkpoints when given, otherwise a plain evaluation. Returns `None` when the
/// patch, evaluation, or tessellation fails.
#[must_use]
pub(crate) fn rebuild_drag_preview(
    drag: &ActiveGizmoDrag,
    ctx: &LiveGizmoContext,
    store: Option<&ModelStore>,
) -> Option<BTreeMap<BodyId, SceneBody>> {
    #[cfg(test)]
    if let Ok(mut seen) = REBUILD_THREADS.lock() {
        seen.push(std::thread::current().id());
    }
    let (patch, _) = build_gizmo_patch_with(
        drag,
        &drag.base_cst,
        ctx.next_fid,
        ctx.deps.clone(),
        ctx.before,
        ctx.resolved_face_anchor.as_deref(),
        ctx.resolved_edge_midpoint,
        ctx.pull_direction,
    )?;
    let mut preview_doc = drag.base_cst.clone();
    preview_doc.apply_patch(&patch).ok()?;
    let cfg = EvaluatorConfig::default();
    let eval = match store {
        Some(store) => {
            evaluate_document_with_store(
                &preview_doc,
                ctx.active_config_id,
                &ctx.active_sketches,
                store,
                &cfg,
            )
            .ok()?
            .0
        }
        None => calibr::features::evaluate_document(
            &preview_doc,
            ctx.active_config_id,
            &ctx.active_sketches,
            &cfg,
        )
        .ok()?,
    };
    let mut scene = CadScene::default();
    for (&bid, body_state) in &eval.bodies {
        let mat = ctx
            .base_materials
            .get(&bid)
            .copied()
            .unwrap_or_else(DisplayMaterial::aluminum);
        let _ = scene.add_solid(
            bid,
            body_state.name.clone(),
            &body_state.solid.model,
            body_state.solid.solid,
            TessellationLod::Drag,
            mat,
        );
    }
    Some(scene.bodies)
}

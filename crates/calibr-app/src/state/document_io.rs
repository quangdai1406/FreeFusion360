//! `StudioState` document import/export and slicer hand-off.

use calibr::io::THREE_DM_UNITS_WARNING;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use calibr::features::ExportMismatch;
use calibr::io::IoError;
use calibr::model::{BodyId, CstDocument, CstPatch, FeatureDecl, ModelStore, PatchOp};
use calibr::step::require_geometry;

use super::palette::profile_outer_points_cst;
use super::{BodyTreeRow, InspectorPanel, StudioState, shared_axp_tokio_rt};
use crate::document::{
    CommandHistory, ImportedFileResult, count_scene_faces, default_material_for_index,
    export_scene_bytes_with_eval_and_meshes, import_file_from_disk, scene_to_io_meshes,
    tessellated_to_half_edge, write_output_file,
};
use crate::error::AppError;

impl StudioState {
    /// Opens `InspectorPanel::ExportModal` populated with real scene face/triangle counts.
    pub fn open_export_modal(&mut self) {
        let tri_count: usize = self
            .scene
            .bodies
            .values()
            .filter(|b| b.visible)
            .map(|b| b.mesh.welded_triangles.len())
            .sum();
        let face_count = count_scene_faces(&self.scene);
        self.export_prompt = None;
        self.inspector = InspectorPanel::ExportModal {
            active_format: "STEP AP242".to_string(),
            unit: self.unit_label.clone(),
            lod_fine: true,
            tri_count,
            face_count,
            est_bytes: (tri_count * 50 + face_count * 512).max(2048),
        };
    }

    fn refuse_volume_mismatch(&self, format: &str) -> Result<(), AppError> {
        let rows = self.export_mismatches(format);
        if rows.is_empty() {
            return Ok(());
        }
        Err(AppError::Cli(format!(
            "export stopped, nothing was written: {}; use the Export dialog to choose",
            ExportMismatch::summary(&rows)
        )))
    }

    /// Writes the active export format to `path` on disk and reports exact written bytes.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] if serialization or filesystem write fails.
    pub fn export_to_disk(&mut self, path: &Path) -> Result<usize, AppError> {
        let (fmt, unit) = match &self.inspector {
            InspectorPanel::ExportModal {
                active_format,
                unit,
                ..
            } => (active_format.clone(), unit.clone()),
            _ => ("STEP AP242".to_string(), self.unit_label.clone()),
        };
        self.refuse_volume_mismatch(&fmt)?;
        let encoded = export_scene_bytes_with_eval_and_meshes(
            &self.scene,
            self.last_eval.as_deref(),
            &self.mesh_bodies,
            &self.converted_brep_bodies,
            &fmt,
            &unit,
            path,
        )?;
        let bytes = self.write_user_output(path, &encoded)?;
        self.inspector = InspectorPanel::Hidden;
        self.toast = Some((
            false,
            format!("Exported {fmt} ({bytes} B) → {}", path.display()),
        ));
        Ok(bytes)
    }

    /// Opens or imports a `.calibr`, `.step`, `.stl`, `.3mf`, `.obj`, `.glb`, or `.dxf` file from disk.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] if reading or parsing fails.
    pub fn open_file(&mut self, path: &Path) -> Result<(), AppError> {
        let res = import_file_from_disk(path)?;
        self.apply_imported_file_result(path, res)
    }

    /// Starts a non-blocking background file import on native desktop targets, falling back to
    /// synchronous import on `wasm32`.
    pub fn open_file_async(&mut self, path: PathBuf) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.import_in_progress {
                self.toast = Some((true, "File import already in progress".to_string()));
                return;
            }
            if let Err(err) = self.spawn_background_import(path) {
                self.import_in_progress = false;
                self.toast = Some((true, format!("Import start failed: {err}")));
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            if let Err(err) = self.open_file(&path) {
                self.toast = Some((true, format!("Import failed: {err}")));
            }
        }
    }

    /// Spawns disk reading and CAD parsing for `path` on `shared_axp_tokio_rt()?.spawn_blocking`.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] if an import is already active or starting the shared Tokio runtime fails.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn spawn_background_import(&mut self, path: PathBuf) -> Result<(), AppError> {
        if self.import_in_progress {
            return Err(AppError::Render(
                "a file import is already in progress".to_string(),
            ));
        }
        let rt = shared_axp_tokio_rt()?;
        self.import_in_progress = true;
        self.toast = Some((false, format!("Importing {}...", path.display())));
        let slot = Arc::clone(&self.pending_import_result);
        let _handle = rt.spawn_blocking(move || {
            let res = import_file_from_disk(&path);
            if let Ok(mut guard) = slot.lock() {
                *guard = Some((path, res));
            }
        });
        Ok(())
    }

    /// Polls and applies any completed background file import staged by [`Self::spawn_background_import`].
    ///
    /// Returns `Ok(true)` when a completed import was applied, or `Ok(false)` when none is ready.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] if the background import or scene update fails.
    pub fn poll_background_import(&mut self) -> Result<bool, AppError> {
        #[cfg(target_arch = "wasm32")]
        {
            Ok(false)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let ready = {
                let Ok(mut guard) = self.pending_import_result.lock() else {
                    return Ok(false);
                };
                guard.take()
            };
            let Some((path, outcome)) = ready else {
                return Ok(false);
            };
            self.import_in_progress = false;
            match outcome {
                Ok(res) => {
                    self.apply_imported_file_result(&path, res)?;
                    Ok(true)
                }
                Err(err) => {
                    self.toast = Some((true, format!("Import failed: {err}")));
                    Err(err)
                }
            }
        }
    }

    /// Applies an already-parsed [`ImportedFileResult`] loaded from `path` into `self.scene`.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] if scene population or evaluation fails.
    pub fn apply_imported_file_result(
        &mut self,
        path: &Path,
        mut res: ImportedFileResult,
    ) -> Result<(), AppError> {
        let skipped = drop_empty_bodies(path, &mut res)?;
        let applied = self.replace_with_imported(path, res, skipped);
        self.publish_new_document();
        applied
    }

    /// Import warnings of the current evaluation, or of the file being viewed.
    pub(super) fn import_warnings(&self) -> Vec<String> {
        match (&self.last_eval, &self.inspector) {
            (Some(eval), _) => eval.warnings.clone(),
            (None, InspectorPanel::HealReport(report)) if self.view_only_source.is_some() => {
                report.warnings.clone()
            }
            _ => Vec::new(),
        }
    }

    fn replace_with_imported(
        &mut self,
        path: &Path,
        res: ImportedFileResult,
        skipped: Option<String>,
    ) -> Result<(), AppError> {
        self.copilot_discard_pending_patch();
        self.close_explode_panel();
        self.explode_steps.clear();
        self.kinematic_base_meshes.clear();
        self.clear_motion_runtime();
        self.motion.contact_pairs.clear();
        self.cam.discard_results();
        if self.workspace == super::WorkspaceMode::Cam
            || self.inspector == super::InspectorPanel::CamSetup
        {
            self.overlay_3d_lines.clear();
            self.scene.overlay_meshes.clear();
        }
        self.assembly_components.clear();
        self.assembly_instance_transforms.clear();
        self.assembly_mates.clear();
        self.assembly_joints.clear();
        self.assembly_last_bom = None;
        self.assembly_last_interference = None;
        self.isolated_body = None;
        self.isolated_instance = None;
        self.pre_isolation_visibility.clear();
        self.import_in_progress = false;
        self.view_only_source = None;
        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("imported")
            .to_string();

        match res {
            ImportedFileResult::CalibrDoc {
                doc,
                bodies,
                notice,
            } => {
                self.baseline_doc = doc.clone();
                self.history = CommandHistory::new(doc, 128);
                self.history.file_path = Some(path.to_path_buf());
                self.doc_title = file_name.clone();
                self.params = self.history.extract_param_rows();
                self.active_config_id = None;
                self.configs = vec!["Default".to_string()];
                self.active_config = "Default".to_string();
                self.sync_configs_from_doc();
                self.discard_previous_document_geometry();
                let regen = (!self.history.doc.features().is_empty())
                    .then(|| self.evaluate_and_sync_scene());
                if matches!(regen, Some(Ok(_))) {
                    let _ = self.fit_all();
                } else if !bodies.is_empty() {
                    self.replace_scene_bodies(bodies)?;
                }
                let text = match notice {
                    Some(reason) => format!("Opened {file_name}: {reason}"),
                    None => format!("Opened {file_name}"),
                };
                let mut warnings = self.import_warnings();
                if let Some(Err(err)) = regen {
                    warnings.push(format!("the model could not be built: {err}"));
                }
                self.toast = Some(with_warnings(text, &warnings));
            }
            ImportedFileResult::Step {
                report,
                bodies,
                notice,
            } => {
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("imported");
                self.doc_title = format!("{stem}_copy.step");
                self.reset_history_to_blank();
                self.view_only_source = Some(path.to_path_buf());
                self.replace_scene_bodies(bodies)?;
                let warnings = report.warnings.clone();
                self.inspector = InspectorPanel::HealReport(report);
                let (flagged, text) = match notice {
                    Some(reason) => (
                        true,
                        format!("Imported STEP: {file_name} is not editable: {reason}"),
                    ),
                    None => (false, format!("Imported STEP: {file_name}")),
                };
                let (warned, text) = with_warnings(text, &warnings);
                self.toast = Some((flagged || warned, text));
            }
            ImportedFileResult::Svg { profiles, bodies } => {
                self.doc_title = file_name.clone();
                let mut appended = 0_usize;
                for (idx, prof) in profiles.iter().enumerate() {
                    if let Some(pts_str) = profile_outer_points_cst(prof) {
                        let fid = self.next_feature_id();
                        let bid = self.next_body_id();
                        let mut params = BTreeMap::new();
                        params.insert("plane".to_string(), "xy".to_string());
                        params.insert("points".to_string(), pts_str);
                        params.insert("distance".to_string(), "5 mm".to_string());
                        let label = format!("SVG Sketch {}", idx + 1);
                        let mut decl =
                            FeatureDecl::new(fid, "extrude", label.clone()).with_params(params);
                        decl.body = Some(bid);
                        let patch = CstPatch::new(vec![
                            PatchOp::UpsertBody {
                                id: bid,
                                name: label,
                            },
                            PatchOp::InsertFeature {
                                before: None,
                                feature: Box::new(decl),
                            },
                        ]);
                        if self
                            .history
                            .apply_patch(patch, format!("Import SVG #{}", idx + 1))
                            .is_ok()
                        {
                            appended += 1;
                        }
                    }
                }
                if appended > 0 && self.evaluate_and_sync_scene().is_ok() {
                    let _ = self.fit_all();
                } else {
                    self.replace_scene_bodies(bodies)?;
                }
                self.toast = Some((
                    false,
                    format!("Imported SVG: {file_name} ({} profiles)", profiles.len()),
                ));
            }
            ImportedFileResult::Meshes(bodies) => {
                self.doc_title = file_name.clone();
                self.reset_history_to_blank();
                let mut uneditable = 0_usize;
                for (bid, _, mesh) in &bodies {
                    match tessellated_to_half_edge(mesh) {
                        Ok(he) => {
                            self.mesh_bodies.insert(*bid, he);
                        }
                        Err(_) => uneditable += 1,
                    }
                }
                self.replace_scene_bodies(bodies)?;
                let shown = self.bodies.len();
                let text = format!("Imported {file_name} ({shown} mesh bodies)");
                let is_3dm = path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("3dm"));
                let cannot_edit = (uneditable > 0).then(|| {
                    format!("{uneditable} of {shown} bodies are shown but cannot be mesh-edited")
                });
                let warnings: Vec<String> = is_3dm
                    .then(|| THREE_DM_UNITS_WARNING.to_owned())
                    .into_iter()
                    .chain(skipped)
                    .chain(cannot_edit)
                    .collect();
                self.toast = Some(with_warnings(text, &warnings));
            }
        }
        self.file_prompt = None;
        self.hovered_file = None;
        self.record_recent_file(path.display().to_string());
        Ok(())
    }

    /// Replaces the document with a blank one that has no file, so a save cannot write an earlier document.
    fn reset_history_to_blank(&mut self) {
        self.discard_previous_document_geometry();
        self.history = CommandHistory::new(crate::document::blank_cst_document(), 128);
        self.baseline_doc = self.history.doc.clone();
        self.params = self.history.extract_param_rows();
    }

    fn replace_scene_bodies(
        &mut self,
        bodies: Vec<(BodyId, String, cadr::brep::TessellatedMesh)>,
    ) -> Result<(), AppError> {
        self.scene.bodies.clear();
        self.bodies.clear();
        for (idx, (bid, name, mesh)) in bodies.into_iter().enumerate() {
            let mat = default_material_for_index(idx);
            self.scene.add_mesh(bid, name.clone(), mesh, mat, false)?;
            self.bodies.push(BodyTreeRow {
                id: bid.0,
                label: name,
                is_open_surface: false,
                visible: true,
                color_hex: [
                    (mat.base_rgb[0] * 255.0) as u8,
                    (mat.base_rgb[1] * 255.0) as u8,
                    (mat.base_rgb[2] * 255.0) as u8,
                ],
            });
        }
        let _ = self.fit_all();
        self.bump_geometry_revision();
        Ok(())
    }

    /// Saves the document to `path`, clearing the dirty flag.
    ///
    /// A `.step` or `.stp` path gets STEP text from `save_step`; any other path gets `.calibr`
    /// text. The write goes through [`write_output_file`], which keeps a copy of an existing
    /// document file it replaces. A view-only STEP cannot be saved as a document.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] if the save is refused, serialization fails, or writing fails.
    pub fn save_document(&mut self, path: &Path) -> Result<usize, AppError> {
        let named = if path.extension().is_none() {
            path.with_extension("step")
        } else {
            path.to_path_buf()
        };
        let path = named.as_path();
        if self.view_only_source.is_some() {
            let message = "this STEP file is shown as geometry only and cannot be saved as a document; export its geometry instead".to_owned();
            self.toast = Some((true, format!("Save refused: {message}")));
            return Err(AppError::Cli(message));
        }
        if !crate::document::is_document_output(path) {
            let message = format!(
                "{} is not a document file; save as .calibr, .step or .stp, or export it instead",
                path.display()
            );
            self.toast = Some((true, format!("Save refused: {message}")));
            return Err(AppError::Cli(message));
        }
        self.ensure_history_seeded();
        let is_step = crate::document::is_step_output(path);
        let (bytes, warning) = if is_step {
            let name = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("part");
            let saved = calibr::features::step_file::save_step(&self.history.doc, name)?;
            let bytes = self.write_user_output(path, saved.text.as_bytes())?;
            (bytes, saved.warning)
        } else {
            let src = self.history.doc.to_text();
            (self.write_user_output(path, src.as_bytes())?, None)
        };
        self.history.mark_saved(Some(path.to_path_buf()));
        self.baseline_doc = self.history.doc.clone();
        if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
            self.doc_title = name.to_string();
        }
        self.file_prompt = None;
        self.dirty_close_prompt = false;
        self.sync_active_tab_metadata();
        self.record_recent_file(path.display().to_string());
        self.toast = Some(match warning {
            Some(warning) => (
                true,
                format!(
                    "Saved {} ({bytes} B) with a warning: {warning}",
                    path.display()
                ),
            ),
            None => (false, format!("Saved {} ({bytes} B)", path.display())),
        });
        Ok(bytes)
    }

    /// Writes a user output through [`write_output_file`], refusing the view-only source.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] if the target is refused or writing fails.
    pub(crate) fn write_user_output(
        &mut self,
        path: &Path,
        bytes: &[u8],
    ) -> Result<usize, AppError> {
        match write_output_file(path, bytes, self.view_only_source.as_deref()) {
            Ok(()) => Ok(bytes.len()),
            Err(err) => {
                self.toast = Some((true, format!("Write failed: {err}")));
                Err(err)
            }
        }
    }

    /// Checks `store` for uncommitted WAL crash-recovery patches matching the active document.
    ///
    /// # Errors
    ///
    /// Returns [`AppError::Model`] if reading the WAL fails.
    pub fn check_wal_recovery(&mut self, store: &ModelStore) -> Result<usize, AppError> {
        let count = self.history.check_wal_recovery(store)?;
        self.wal_recovery_available = count > 0;
        Ok(count)
    }

    /// Applies all pending WAL crash-recovery patches to the active document.
    ///
    /// # Errors
    ///
    /// Returns [`AppError::Model`] if applying a recovered patch fails.
    pub fn apply_wal_recovery(&mut self) -> Result<usize, AppError> {
        let recovered = self.history.apply_wal_recovery();
        self.sync_params_from_history();
        let regenerated = if self.history.doc.features().is_empty() {
            self.discard_evaluated_scene();
            Ok(())
        } else {
            self.evaluate_and_sync_scene().map(|_| ())
        };
        self.bump_geometry_revision();
        #[cfg(not(target_arch = "wasm32"))]
        self.sync_live_axp_engine();
        let n = recovered?;
        regenerated?;
        self.wal_recovery_available = false;
        self.toast = Some((false, format!("Recovered {n} uncommitted WAL edits")));
        Ok(n)
    }

    /// Discards pending WAL crash-recovery patches.
    pub fn discard_wal_recovery(&mut self) {
        self.history.discard_wal_recovery();
        self.wal_recovery_available = false;
        self.toast = Some((false, "Discarded WAL recovery patches".to_string()));
    }

    /// Replaces the active `CstDocument` in `self.history` and evaluates it live when features exist.
    pub fn set_cst_document(&mut self, doc: CstDocument) {
        self.replace_cst_document(doc);
        self.publish_new_document();
    }

    fn replace_cst_document(&mut self, doc: CstDocument) {
        self.view_only_source = None;
        self.copilot_discard_pending_patch();
        self.close_explode_panel();
        self.explode_steps.clear();
        self.baseline_doc = doc.clone();
        self.history = CommandHistory::new(doc, 128);
        self.active_config_id = None;
        self.configs = vec!["Default".to_string()];
        self.active_config = "Default".to_string();
        self.sync_configs_from_doc();
        self.discard_previous_document_geometry();
        self.params = self.history.extract_param_rows();
        if !self.history.doc.features().is_empty() && self.evaluate_and_sync_scene().is_ok() {
            return;
        }
        if self.history.doc.features().is_empty() {
            self.rollback_index = None;
            self.selection_label = "0 selected".to_string();
            self.sketch_dof_label = "Manifold Ready".to_string();
        }
        self.bump_geometry_revision();
    }

    /// Auto-orients the active body onto the `Z = 0` print bed plane via `drop_to_workplane`
    /// and exports a multi-body `3MF` package ready for 3D-printer slicers.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] if bed drop or 3MF export fails.
    pub fn send_to_slicer_3mf(&mut self, path: &Path) -> Result<usize, AppError> {
        let triangles = scene_to_io_meshes(&self.scene)
            .iter()
            .map(|m| m.triangles.len())
            .sum();
        require_geometry(triangles, "3MF").map_err(IoError::from)?;
        self.refuse_volume_mismatch("3MF")?;
        if !self.history.doc.features().is_empty() {
            let _ = self.drop_to_workplane()?;
            if let Err(err) = self.refuse_volume_mismatch("3MF") {
                self.undo()?;
                return Err(err);
            }
        }
        let encoded = export_scene_bytes_with_eval_and_meshes(
            &self.scene,
            self.last_eval.as_deref(),
            &self.mesh_bodies,
            &self.converted_brep_bodies,
            "3MF",
            &self.unit_label,
            path,
        )?;
        let bytes = self.write_user_output(path, &encoded)?;
        self.toast = Some((
            false,
            format!("Sent to Slicer (3MF, {bytes} B) → {}", path.display()),
        ));
        Ok(bytes)
    }
}

/// Refuses an import that brings nothing, and removes mesh bodies without triangles with a warning.
fn drop_empty_bodies(
    path: &Path,
    res: &mut ImportedFileResult,
) -> Result<Option<String>, AppError> {
    let bodies = match res {
        ImportedFileResult::Meshes(bodies) => bodies,
        ImportedFileResult::Svg { profiles, bodies }
            if bodies.is_empty()
                && profiles
                    .iter()
                    .all(|profile| profile_outer_points_cst(profile).is_none()) =>
        {
            return Err(nothing_opened(path, "no closed shapes", None));
        }
        ImportedFileResult::Step {
            bodies,
            notice,
            report,
        } if bodies.is_empty() => {
            let detail: Vec<&str> = notice
                .iter()
                .chain(&report.warnings)
                .map(String::as_str)
                .collect();
            let detail = (!detail.is_empty()).then(|| detail.join("; "));
            return Err(nothing_opened(path, "no solid bodies", detail.as_deref()));
        }
        _ => return Ok(None),
    };
    let total = bodies.len();
    bodies.retain(|(_, _, mesh)| !mesh.welded_triangles.is_empty());
    if bodies.is_empty() {
        return Err(nothing_opened(path, "no bodies", None));
    }
    let skipped = total - bodies.len();
    Ok((skipped > 0)
        .then(|| format!("{skipped} of {total} bodies had no triangles and were skipped")))
}

/// The refusal for an import of `path` that would bring nothing.
fn nothing_opened(path: &Path, missing: &str, detail: Option<&str>) -> AppError {
    let file_name = path.file_name().unwrap_or(path.as_os_str());
    let detail = detail.map(|text| format!(" ({text})")).unwrap_or_default();
    AppError::Cli(format!(
        "{}: {missing}; nothing was opened{detail}",
        file_name.to_string_lossy()
    ))
}

/// Toast for `text`, flagged and extended when there are import warnings.
pub(super) fn with_warnings(text: String, warnings: &[String]) -> (bool, String) {
    if warnings.is_empty() {
        (false, text)
    } else {
        (true, format!("{text}. Warning: {}", warnings.join("; ")))
    }
}

//! Volume check before a mesh export and the pending choice it asks of the user.

use std::path::Path;

use calibr::features::ExportMismatch;
use calibr::model::BodyId;

use super::actions::canonical_export_format;
use super::{InspectorPanel, StudioState};
use crate::document::export_scene_bytes_with_eval_and_meshes;
use crate::error::AppError;

/// A mesh export waiting for the user to choose between writing and cancelling.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportPrompt {
    /// Canonical export format.
    pub format: &'static str,
    /// Target path as entered.
    pub path: String,
    /// Bodies whose kernel and mesh volume disagree.
    pub rows: Vec<ExportMismatch>,
    bytes: Vec<u8>,
}

fn is_mesh_format(format: &str) -> bool {
    matches!(
        format.trim().to_ascii_uppercase().as_str(),
        "STL" | "3MF" | "OBJ" | "GLB" | "GLTF"
    )
}

impl StudioState {
    fn export_kernel_volume(&self, bid: BodyId) -> Option<f64> {
        if self.mesh_bodies.contains_key(&bid) {
            return None;
        }
        if let Some(body) = self
            .last_eval
            .as_ref()
            .and_then(|eval| eval.bodies.get(&bid))
        {
            return body.open_shell.is_none().then_some(body.mass.volume);
        }
        let component = self.assembly_components.get(&bid)?;
        Some(
            component
                .solid
                .mass_properties(1.0)
                .map_or(f64::NAN, |mass| mass.volume),
        )
    }

    /// Bodies a mesh export in `format` would write although their volumes disagree.
    #[must_use]
    pub fn export_mismatches(&self, format: &str) -> Vec<ExportMismatch> {
        if !is_mesh_format(format) {
            return Vec::new();
        }
        self.scene
            .bodies
            .iter()
            .filter(|(_, body)| body.visible)
            .filter_map(|(&bid, body)| {
                ExportMismatch::check(
                    &body.name,
                    self.export_kernel_volume(bid)?,
                    &body.mesh.welded_positions,
                    &body.mesh.welded_triangles,
                )
            })
            .collect()
    }

    pub(super) fn prepare_export_prompt(
        &self,
        format: &'static str,
        path: &str,
        rows: Vec<ExportMismatch>,
    ) -> Result<ExportPrompt, AppError> {
        let bytes = export_scene_bytes_with_eval_and_meshes(
            &self.scene,
            self.last_eval.as_deref(),
            &self.mesh_bodies,
            &self.converted_brep_bodies,
            format,
            &self.unit_label,
            Path::new(path),
        )?;
        Ok(ExportPrompt {
            format,
            path: path.to_owned(),
            rows,
            bytes,
        })
    }

    /// Opens the export dialog on `prompt`.
    pub(super) fn show_export_prompt(&mut self, prompt: ExportPrompt) {
        if !matches!(self.inspector, InspectorPanel::ExportModal { .. }) {
            self.open_export_modal();
        }
        if let InspectorPanel::ExportModal { active_format, .. } = &mut self.inspector {
            prompt.format.clone_into(active_format);
        }
        self.export_path.clone_from(&prompt.path);
        self.export_prompt = Some(prompt);
    }

    /// Writes the pending export if the document, visibility, format and path are unchanged.
    /// Otherwise nothing is written and the user is asked again.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] if serialization or writing fails.
    pub fn confirm_export(&mut self) -> Result<(), AppError> {
        let Some(asked) = self.export_prompt.take() else {
            return Ok(());
        };
        let InspectorPanel::ExportModal { active_format, .. } = &self.inspector else {
            return Ok(());
        };
        let format = canonical_export_format(active_format)?;
        let path = self.export_path.clone();
        let rows = self.export_mismatches(format);
        let current = self.prepare_export_prompt(format, &path, rows)?;
        if current != asked {
            if current.rows.is_empty() {
                self.toast = Some((
                    true,
                    "Nothing written: the export changed; export again".to_owned(),
                ));
            } else {
                self.show_export_prompt(current);
            }
            return Ok(());
        }
        let bytes = self.write_user_output(Path::new(&current.path), &current.bytes)?;
        self.inspector = InspectorPanel::Hidden;
        self.toast = Some((
            false,
            format!("Exported {format} ({bytes} B) → {}", current.path),
        ));
        Ok(())
    }

    /// Drops the pending export and closes the dialog without writing.
    pub fn cancel_export(&mut self) {
        self.export_prompt = None;
        self.inspector = InspectorPanel::Hidden;
    }
}

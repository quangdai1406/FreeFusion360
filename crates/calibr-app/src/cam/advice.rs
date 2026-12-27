//! Feeds and speeds advice for the selected tool, from a user-loaded cutting data file.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use calibr::cam::{
    CuttingAdvice, CuttingDataRow, CuttingDataTable, ToolKind, ToolSpec, advise, limit_spindle,
};
use serde::{Deserialize, Serialize};

use super::CamWorkbenchState;
use crate::error::AppError;

/// One row of a cutting data file, with the fields of the Python `advise` rows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CuttingRow {
    source: String,
    tool_kind: ToolKind,
    material: String,
    diameter_min_mm: f64,
    diameter_max_mm: f64,
    vc_m_min: f64,
    fz_mm: f64,
}

/// Loaded cutting data and the advice inputs exactly as typed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AdviceInputs {
    /// Rows of the loaded cutting data file; empty until one is loaded.
    pub rows: Vec<CuttingRow>,
    /// Workpiece material, matched exactly against the rows.
    pub material: String,
    /// Flute count text for each tool number, so no tool inherits another's count.
    pub flutes: BTreeMap<u32, String>,
    /// Maximum spindle speed text; empty means no limit.
    pub max_rpm: String,
}

/// What the advice section shows for the selected tool.
#[derive(Debug, Clone, PartialEq)]
pub enum AdviceReadout {
    /// No cutting data file is loaded.
    NoTable,
    /// An input the user has to type is empty.
    Ask(&'static str),
    /// No row matches the tool kind, material and diameter.
    NoData,
    /// The inputs or rows cannot give a number.
    Error(String),
    /// Numbers that the user may confirm.
    Advice {
        /// Spindle speed in revolutions per minute.
        rpm: f64,
        /// Cutting feed in millimeters per minute.
        feed_mm_min: f64,
        /// Source text of the row used.
        source: String,
    },
}

impl CamWorkbenchState {
    /// Computes the advice for the selected tool from the current inputs. Nothing is stored.
    #[must_use]
    pub fn selected_tool_advice(&self) -> AdviceReadout {
        if self.advice.rows.is_empty() {
            return AdviceReadout::NoTable;
        }
        let Some(tool) = self.tools.get(self.selected_tool_idx) else {
            return AdviceReadout::Ask("Select a tool");
        };
        let material = self.advice.material.trim();
        let flutes = self.advice.flutes.get(&tool.id).map_or("", |t| t.trim());
        match (material.is_empty(), flutes.is_empty()) {
            (true, true) => return AdviceReadout::Ask("Enter the material and flute count"),
            (true, false) => return AdviceReadout::Ask("Enter the material"),
            (false, true) => return AdviceReadout::Ask("Enter the flute count"),
            (false, false) => {}
        }
        match self.compute_advice(tool, material, flutes) {
            Ok(CuttingAdvice::NoData) => AdviceReadout::NoData,
            Ok(CuttingAdvice::Advice {
                rpm,
                feed_mm_min,
                source,
            }) => {
                if rpm.is_finite() && rpm > 0.0 && feed_mm_min.is_finite() && feed_mm_min > 0.0 {
                    AdviceReadout::Advice {
                        rpm,
                        feed_mm_min,
                        source,
                    }
                } else {
                    AdviceReadout::Error("the row gives no usable speed and feed".to_owned())
                }
            }
            Err(message) => AdviceReadout::Error(message),
        }
    }

    fn compute_advice(
        &self,
        tool: &ToolSpec,
        material: &str,
        flutes: &str,
    ) -> Result<CuttingAdvice, String> {
        let flutes: u32 = flutes
            .parse()
            .map_err(|_| "flute count must be a whole number".to_owned())?;
        let max_rpm = match self.advice.max_rpm.trim() {
            "" => None,
            text => Some(
                text.parse::<f64>()
                    .map_err(|_| "maximum spindle speed must be a positive number".to_owned())?,
            ),
        };
        let table = CuttingDataTable {
            rows: self
                .advice
                .rows
                .iter()
                .map(|row| CuttingDataRow {
                    source: row.source.clone(),
                    tool_kind: row.tool_kind,
                    material: row.material.clone(),
                    diameter_range_mm: (row.diameter_min_mm, row.diameter_max_mm),
                    vc_m_min: row.vc_m_min,
                    fz_mm: row.fz_mm,
                })
                .collect(),
        };
        let advice = advise(&table, tool, flutes, material).map_err(|e| e.to_string())?;
        match max_rpm {
            Some(max_rpm) => limit_spindle(advice, max_rpm).map_err(|e| e.to_string()),
            None => Ok(advice),
        }
    }

    /// Writes the advised speed and feed to the selected tool, dropping the generated results.
    /// Returns `false` and changes nothing when there is no advice.
    pub fn confirm_advice(&mut self) -> bool {
        let AdviceReadout::Advice {
            rpm, feed_mm_min, ..
        } = self.selected_tool_advice()
        else {
            return false;
        };
        let Some(tool) = self.edit_tool(self.selected_tool_idx) else {
            return false;
        };
        tool.rpm = rpm;
        tool.feed_mm_min = feed_mm_min;
        true
    }

    /// Replaces the cutting data with the rows of a JSON array. A text that does not parse, has
    /// no rows or has a row without a source keeps the loaded rows and sets [`Self::error`].
    pub fn load_cutting_data_text(&mut self, text: &str) -> Result<usize, AppError> {
        let outcome = serde_json::from_str::<Vec<CuttingRow>>(text)
            .map_err(|err| format!("cutting data: {err}"))
            .and_then(|rows| {
                if rows.is_empty() {
                    Err("the cutting data file has no rows".to_owned())
                } else if let Some(at) = rows.iter().position(|r| r.source.trim().is_empty()) {
                    Err(format!("cutting data row {} has no source", at + 1))
                } else {
                    Ok(rows)
                }
            });
        match outcome {
            Ok(rows) => {
                let count = rows.len();
                self.advice.rows = rows;
                self.error = None;
                self.status = Some(format!("Loaded {count} cutting data row(s)"));
                Ok(count)
            }
            Err(message) => Err(self.cutting_data_error(message)),
        }
    }

    /// Reads a cutting data file and loads it with [`Self::load_cutting_data_text`].
    pub fn load_cutting_data_file(&mut self, path: &Path) -> Result<usize, AppError> {
        match std::fs::read_to_string(path) {
            Ok(text) => self.load_cutting_data_text(&text),
            Err(err) => {
                Err(self.cutting_data_error(format!("cannot read {}: {err}", path.display())))
            }
        }
    }

    fn cutting_data_error(&mut self, message: String) -> AppError {
        self.error = Some(message.clone());
        AppError::Render(message)
    }
}

/// Opens a native file picker for a cutting data file. Returns `None` when canceled or when no
/// desktop display session is active.
#[must_use]
pub fn open_cutting_data_dialog() -> Option<PathBuf> {
    if !crate::document::has_native_file_dialog() {
        return None;
    }
    rfd::FileDialog::new()
        .set_title("Load Cutting Data")
        .add_filter("Cutting data (JSON)", &["json"])
        .pick_file()
}

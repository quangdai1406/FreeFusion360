use crate::error::{CamError, check_positive};
use crate::toolpath::{OperationKind, ToolpathOperation, compute_z_levels};
use crate::tools::{ToolKind, ToolSpec};

use super::{check_heights, line, operation, rapid, require_kind};

/// Facing parameters for a rectangular stock top.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceConfig {
    /// Operation name.
    pub name: String,
    /// Lower XY corner of the area.
    pub min_xy: [f64; 2],
    /// Upper XY corner of the area.
    pub max_xy: [f64; 2],
    /// Stock top Z.
    pub top_z_mm: f64,
    /// Finished face Z.
    pub bottom_z_mm: f64,
    /// Depth per level.
    pub stepdown_mm: f64,
    /// Distance between passes, at most the flat part of the tool end.
    pub stepover_mm: f64,
    /// Rapid height above the stock.
    pub safe_z_mm: f64,
}

/// Faces a rectangle with one-way passes along X that start and end off the part.
pub fn generate_face(tool: &ToolSpec, cfg: &FaceConfig) -> Result<ToolpathOperation, CamError> {
    require_kind(tool, "face", &[ToolKind::FaceMill, ToolKind::FlatEndMill])?;
    check_heights("face", cfg.top_z_mm, cfg.bottom_z_mm, cfg.safe_z_mm)?;
    check_positive(cfg.stepdown_mm, "face.stepdown_mm")?;
    check_positive(cfg.stepover_mm, "face.stepover_mm")?;
    let [x0, y0] = cfg.min_xy;
    let [x1, y1] = cfg.max_xy;
    check_positive(x1 - x0, "face.width_mm")?;
    check_positive(y1 - y0, "face.depth_mm")?;
    let flat_mm = tool.diameter_mm - 2.0 * tool.corner_radius_mm;
    if cfg.stepover_mm > flat_mm {
        return Err(CamError::InvalidParameter(format!(
            "face stepover_mm ({}) must be <= the flat tool end ({flat_mm})",
            cfg.stepover_mm
        )));
    }
    let rows = ((y1 - y0) / cfg.stepover_mm).ceil().max(1.0) as usize;
    let spacing = (y1 - y0) / rows as f64;
    let (start_x, end_x) = (x0 - tool.diameter_mm, x1 + tool.diameter_mm);
    let mut moves = Vec::new();
    for z in compute_z_levels(cfg.top_z_mm, cfg.bottom_z_mm, cfg.stepdown_mm) {
        for row in 0..=rows {
            let y = y0 + spacing * row as f64;
            moves.push(rapid(start_x, y, cfg.safe_z_mm));
            moves.push(line(start_x, y, z, tool.plunge_mm_min));
            moves.push(line(end_x, y, z, tool.feed_mm_min));
            moves.push(rapid(end_x, y, cfg.safe_z_mm));
        }
    }
    operation(&cfg.name, OperationKind::Face, tool, cfg.safe_z_mm, moves)
}

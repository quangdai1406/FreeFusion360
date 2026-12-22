use crate::error::{CamError, check_finite, check_non_negative, check_positive};
use crate::toolpath::{
    OperationKind, ToolMove, ToolpathOperation, Z_AXIS, normalize_polygon_ccw, unit_vec2,
};
use crate::tools::{ToolKind, ToolSpec};

use super::{line, operation, rapid, require_kind};

/// Parameters for chamfering the outer edge of a closed profile.
#[derive(Debug, Clone, PartialEq)]
pub struct Chamfer2dConfig {
    /// Operation name.
    pub name: String,
    /// Closed part profile.
    pub profile_xy: Vec<[f64; 2]>,
    /// Edge Z.
    pub top_z_mm: f64,
    /// Horizontal chamfer width.
    pub width_mm: f64,
    /// Distance of the tool tip outside the profile.
    pub tip_offset_mm: f64,
    /// Rapid height above the stock.
    pub safe_z_mm: f64,
}

/// Chamfers around the outside of the profile; the tip depth follows from the tool point angle.
pub fn generate_chamfer_2d(
    tool: &ToolSpec,
    cfg: &Chamfer2dConfig,
) -> Result<ToolpathOperation, CamError> {
    require_kind(
        tool,
        "chamfer",
        &[ToolKind::ChamferMill, ToolKind::SpotDrill],
    )?;
    check_finite(cfg.top_z_mm, "chamfer.top_z_mm")?;
    check_finite(cfg.safe_z_mm, "chamfer.safe_z_mm")?;
    check_positive(cfg.width_mm, "chamfer.width_mm")?;
    check_non_negative(cfg.tip_offset_mm, "chamfer.tip_offset_mm")?;
    if cfg.safe_z_mm <= cfg.top_z_mm {
        return Err(CamError::InvalidParameter(
            "chamfer safe_z_mm must be above top_z_mm".to_string(),
        ));
    }
    let reach = cfg.tip_offset_mm + cfg.width_mm;
    let Some(depth) = tool.tip_z_offset(reach) else {
        return Err(CamError::InvalidParameter(format!(
            "chamfer tip_offset + width ({reach}) must be within the tool radius ({})",
            tool.radius_mm()
        )));
    };
    let z = cfg.top_z_mm - depth;
    let poly = normalize_polygon_ccw(&cfg.profile_xy)?;
    let off = cfg.tip_offset_mm;
    let count = poly.len();
    let mut edges = Vec::with_capacity(count);
    for i in 0..count {
        let (a, b) = (poly[i], poly[(i + 1) % count]);
        let dir = unit_vec2([b[0] - a[0], b[1] - a[1]])?;
        let normal = [dir[1], -dir[0]];
        let start = [a[0] + off * normal[0], a[1] + off * normal[1]];
        let end = [b[0] + off * normal[0], b[1] + off * normal[1]];
        edges.push((start, end, b));
    }
    let first = edges[0].0;
    let mut moves = vec![
        rapid(first[0], first[1], cfg.safe_z_mm),
        line(first[0], first[1], z, tool.plunge_mm_min),
    ];
    for i in 0..count {
        let (_, end, corner) = edges[i];
        let next = edges[(i + 1) % count].0;
        moves.push(line(end[0], end[1], z, tool.feed_mm_min));
        if (next[0] - end[0]).hypot(next[1] - end[1]) > 1.0e-6 {
            moves.push(ToolMove::ArcCcw {
                target: [next[0], next[1], z],
                center_offset: [corner[0] - end[0], corner[1] - end[1]],
                feed_mm_min: tool.feed_mm_min,
                axis: Z_AXIS,
            });
        }
    }
    moves.push(rapid(first[0], first[1], cfg.safe_z_mm));
    operation(
        &cfg.name,
        OperationKind::Chamfer2d,
        tool,
        cfg.safe_z_mm,
        moves,
    )
}

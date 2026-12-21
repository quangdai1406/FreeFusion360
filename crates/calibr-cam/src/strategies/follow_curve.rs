use crate::error::{CamError, check_finite, check_positive};
use crate::toolpath::{OperationKind, ToolpathOperation, compute_z_levels};
use crate::tools::{ToolKind, ToolSpec};

use super::{check_heights, line, operation, rapid, require_kind};

/// Parameters for cutting along an open curve.
#[derive(Debug, Clone, PartialEq)]
pub struct FollowCurveConfig {
    /// Operation name.
    pub name: String,
    /// Tool centre polyline, at least 2 points.
    pub path_xy: Vec<[f64; 2]>,
    /// Stock top Z.
    pub top_z_mm: f64,
    /// Cut floor Z.
    pub bottom_z_mm: f64,
    /// Depth per level.
    pub stepdown_mm: f64,
    /// Rapid height above the stock.
    pub safe_z_mm: f64,
}

fn follow(
    tool: &ToolSpec,
    cfg: &FollowCurveConfig,
    kind: OperationKind,
    levels: &[f64],
) -> Result<ToolpathOperation, CamError> {
    let Some((&first, rest)) = cfg.path_xy.split_first() else {
        return Err(CamError::InvalidGeometry("curve has no points".to_string()));
    };
    if rest.is_empty() {
        return Err(CamError::InvalidGeometry(
            "curve needs at least 2 points".to_string(),
        ));
    }
    for point in &cfg.path_xy {
        check_finite(point[0], "curve.x")?;
        check_finite(point[1], "curve.y")?;
    }
    let mut moves = Vec::new();
    for &z in levels {
        moves.push(rapid(first[0], first[1], cfg.safe_z_mm));
        moves.push(line(first[0], first[1], z, tool.plunge_mm_min));
        let mut last = first;
        for &point in rest {
            moves.push(line(point[0], point[1], z, tool.feed_mm_min));
            last = point;
        }
        moves.push(rapid(last[0], last[1], cfg.safe_z_mm));
    }
    operation(&cfg.name, kind, tool, cfg.safe_z_mm, moves)
}

fn levels(strategy: &str, cfg: &FollowCurveConfig) -> Result<Vec<f64>, CamError> {
    check_heights(strategy, cfg.top_z_mm, cfg.bottom_z_mm, cfg.safe_z_mm)?;
    check_positive(cfg.stepdown_mm, "curve.stepdown_mm")?;
    Ok(compute_z_levels(
        cfg.top_z_mm,
        cfg.bottom_z_mm,
        cfg.stepdown_mm,
    ))
}

/// Cuts a slot one tool diameter wide along the curve.
pub fn generate_slot(
    tool: &ToolSpec,
    cfg: &FollowCurveConfig,
) -> Result<ToolpathOperation, CamError> {
    require_kind(
        tool,
        "slot",
        &[ToolKind::FlatEndMill, ToolKind::BallEndMill],
    )?;
    follow(tool, cfg, OperationKind::Slot, &levels("slot", cfg)?)
}

/// Follows the curve with the tool tip in depth steps.
pub fn generate_trace(
    tool: &ToolSpec,
    cfg: &FollowCurveConfig,
) -> Result<ToolpathOperation, CamError> {
    require_kind(
        tool,
        "trace",
        &[
            ToolKind::FlatEndMill,
            ToolKind::BallEndMill,
            ToolKind::Engraver,
        ],
    )?;
    follow(tool, cfg, OperationKind::Trace, &levels("trace", cfg)?)
}

/// Engraves the curve in one pass; the depth may not exceed `stepdown_mm`.
pub fn generate_engrave(
    tool: &ToolSpec,
    cfg: &FollowCurveConfig,
) -> Result<ToolpathOperation, CamError> {
    require_kind(
        tool,
        "engrave",
        &[
            ToolKind::Engraver,
            ToolKind::BallEndMill,
            ToolKind::FlatEndMill,
        ],
    )?;
    let levels = levels("engrave", cfg)?;
    if levels.len() != 1 {
        return Err(CamError::InvalidParameter(format!(
            "engrave depth {} exceeds stepdown_mm {}",
            cfg.top_z_mm - cfg.bottom_z_mm,
            cfg.stepdown_mm
        )));
    }
    follow(tool, cfg, OperationKind::Engrave, &levels)
}

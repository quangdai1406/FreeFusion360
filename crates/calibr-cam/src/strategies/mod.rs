//! 2D milling and surface finishing strategies.

mod chamfer;
mod drop_cutter;
mod face;
mod follow_curve;
mod helical;
mod pocket_offset;
mod waterline;

pub use chamfer::{Chamfer2dConfig, generate_chamfer_2d};
pub use drop_cutter::{RasterFinishConfig, drop_cutter_tip_z, generate_raster_finish};
pub use face::{FaceConfig, generate_face};
pub use follow_curve::{FollowCurveConfig, generate_engrave, generate_slot, generate_trace};
pub use helical::{HelicalConfig, generate_bore, generate_circular, generate_thread_mill};
pub use pocket_offset::{Pocket2dConfig, generate_pocket_2d};
pub use waterline::{WaterlineConfig, generate_waterline};

use crate::error::{CamError, check_finite, check_positive};
use crate::toolpath::{MachiningPlane, OperationKind, ToolMove, ToolpathOperation, Z_AXIS};
use crate::tools::{ToolKind, ToolSpec};

fn require_kind(tool: &ToolSpec, strategy: &str, kinds: &[ToolKind]) -> Result<(), CamError> {
    tool.validate()?;
    if kinds.contains(&tool.kind) {
        Ok(())
    } else {
        Err(CamError::InvalidParameter(format!(
            "{strategy} requires one of {kinds:?}, got {:?}",
            tool.kind
        )))
    }
}

fn check_heights(strategy: &str, top: f64, bottom: f64, safe: f64) -> Result<(), CamError> {
    check_finite(top, "strategy.top_z_mm")?;
    check_finite(bottom, "strategy.bottom_z_mm")?;
    check_finite(safe, "strategy.safe_z_mm")?;
    if bottom >= top || safe <= top {
        return Err(CamError::InvalidParameter(format!(
            "{strategy} needs bottom_z ({bottom}) < top_z ({top}) < safe_z ({safe})"
        )));
    }
    Ok(())
}

fn rapid(x: f64, y: f64, z: f64) -> ToolMove {
    ToolMove::Rapid {
        target: [x, y, z],
        axis: Z_AXIS,
    }
}

fn line(x: f64, y: f64, z: f64, feed_mm_min: f64) -> ToolMove {
    ToolMove::Linear {
        target: [x, y, z],
        feed_mm_min,
        axis: Z_AXIS,
    }
}

fn operation(
    name: &str,
    kind: OperationKind,
    tool: &ToolSpec,
    safe_z_mm: f64,
    moves: Vec<ToolMove>,
) -> Result<ToolpathOperation, CamError> {
    check_positive(tool.feed_mm_min, "strategy.feed_mm_min")?;
    let op = ToolpathOperation {
        name: name.to_string(),
        kind,
        plane: MachiningPlane::Xy,
        tool: tool.clone(),
        coolant: true,
        safe_z_mm,
        moves,
        stock_to_leave_mm: 0.0,
    };
    op.validate()?;
    Ok(op)
}

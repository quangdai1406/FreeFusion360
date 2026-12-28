//! Lathe XZ chuck keep-out check; it covers the nose against the chuck only.

use crate::error::{CamError, check_finite, check_positive};
use crate::toolpath::{MachiningPlane, OperationKind, ToolMove, ToolpathOperation};
use crate::tools::ToolKind;

/// Overlap treated as touching, to absorb floating point rounding.
const CONTACT_ROUNDING_MM: f64 = 1.0e-9;

/// Chuck envelope in the lathe XZ frame, supplied by the caller.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LatheChuck {
    /// Z of the frontmost chuck or jaw face.
    pub face_z_mm: f64,
    /// Largest chuck or jaw radius (`> 0`).
    pub radius_mm: f64,
}

/// Chuck hits found by [`check_lathe_collisions`]; an empty list means "not checked", not safe, as insert outline, holder, turret, tailstock, stock and the approach to the first point are not modelled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LatheCollisionReport {
    /// Indices into the operation's moves that touch or enter the grown chuck keep-out.
    pub chuck_hit_moves: Vec<usize>,
}

/// Finds moves of a `[radius, 0, z]` turning path that touch the chuck keep-out `r <= radius_mm`, `z <= face_z_mm`, grown by twice the nose radius.
pub fn check_lathe_collisions(
    op: &ToolpathOperation,
    chuck: &LatheChuck,
) -> Result<LatheCollisionReport, CamError> {
    op.validate()?;
    check_finite(chuck.face_z_mm, "chuck.face_z_mm")?;
    check_positive(chuck.radius_mm, "chuck.radius_mm")?;
    if op.plane != MachiningPlane::Xz
        || op.kind != OperationKind::LatheTurning
        || op.tool.kind != ToolKind::LatheTurningInsert
    {
        return Err(CamError::InvalidParameter(
            "lathe collision checking needs a G18 XZ turning operation with a turning insert"
                .to_string(),
        ));
    }

    let growth = 2.0 * op.tool.corner_radius_mm + CONTACT_ROUNDING_MM;
    let max_r = chuck.radius_mm + growth;
    let max_z = chuck.face_z_mm + growth;
    let mut previous: Option<[f64; 2]> = None;
    let mut chuck_hit_moves = Vec::new();
    for (index, mv) in op.moves.iter().enumerate() {
        let (target, rapid) = match *mv {
            ToolMove::Rapid { target, .. } => (target, true),
            ToolMove::Linear { target, .. } => (target, false),
            ToolMove::ArcCw { .. } | ToolMove::ArcCcw { .. } | ToolMove::DrillCycle { .. } => {
                return Err(CamError::InvalidParameter(format!(
                    "lathe collision checking supports rapid and linear moves only, move {index}"
                )));
            }
        };
        let [r, y, z] = target;
        if y != 0.0 || r < 0.0 {
            return Err(CamError::InvalidParameter(format!(
                "lathe move {index} needs y = 0 and radius >= 0, got {target:?}"
            )));
        }
        let [start_r, start_z] = previous.unwrap_or([r, z]);
        let hit = if rapid {
            start_r.min(r) <= max_r && start_z.min(z) <= max_z
        } else {
            segment_enters([start_r, start_z], [r, z], [max_r, max_z])
        };
        if hit {
            chuck_hit_moves.push(index);
        }
        previous = Some([r, z]);
    }
    Ok(LatheCollisionReport { chuck_hit_moves })
}

fn segment_enters(start: [f64; 2], end: [f64; 2], max: [f64; 2]) -> bool {
    let mut enter = 0.0_f64;
    let mut leave = 1.0_f64;
    for axis in 0..2 {
        let (a, b, limit) = (start[axis], end[axis], max[axis]);
        if a > limit && b > limit {
            return false;
        }
        if a > limit {
            enter = enter.max((limit - a) / (b - a));
        } else if b > limit {
            leave = leave.min((limit - a) / (b - a));
        }
    }
    enter <= leave
}

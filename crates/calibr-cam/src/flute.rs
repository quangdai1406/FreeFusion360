//! Conservative upper bound on the cut depth of 3+2 indexed operations against the uncut box stock.

use std::f64::consts::PI;

use crate::error::CamError;
use crate::indexed::{IndexedOperation, IndexedWorkPlane};
use crate::toolpath::{DrillCycleKind, ToolMove, arc_sweep_rad};
use crate::tools::{StockSpec, ToolKind, ToolSpec};

const MAX_CHORD_RAD: f64 = 5.0 * PI / 180.0;
const MAX_CHORDS: usize = 72;

/// Upward box face in the workplane frame: `z = z0 + dx * x + dy * y`.
struct Face {
    z0: f64,
    dx: f64,
    dy: f64,
    /// Highest rise of the face above its value at the tool axis, over the tool bottom.
    lift: f64,
}

/// The box stock seen from one workplane by one tool.
struct LocalStock {
    faces: Vec<Face>,
    min_xy: [f64; 2],
    max_xy: [f64; 2],
}

impl LocalStock {
    fn new(wp: &IndexedWorkPlane, tool: &ToolSpec, min_mm: [f64; 3], max_mm: [f64; 3]) -> Self {
        let radius = tool.radius_mm();
        let mut faces = Vec::with_capacity(3);
        for axis in 0..3 {
            for (corner, sign) in [(min_mm, -1.0), (max_mm, 1.0)] {
                let mut world_normal = [0.0; 3];
                world_normal[axis] = sign;
                let n = wp.world_to_local_vector(world_normal);
                if n[2] <= 1.0e-9 {
                    continue;
                }
                let p = wp.world_to_local_point(corner);
                let (dx, dy) = (-n[0] / n[2], -n[1] / n[2]);
                let slope = dx.hypot(dy);
                let lift = match tool.kind {
                    ToolKind::FlatEndMill | ToolKind::BallEndMill | ToolKind::BullNoseEndMill => {
                        let rc = tool.corner_radius_mm;
                        slope * (radius - rc) + rc * (slope.hypot(1.0) - 1.0)
                    }
                    _ => slope * radius,
                };
                faces.push(Face {
                    z0: p[2] - dx * p[0] - dy * p[1],
                    dx,
                    dy,
                    lift,
                });
            }
        }
        let mut min_xy = [f64::INFINITY; 2];
        let mut max_xy = [f64::NEG_INFINITY; 2];
        for i in 0..8 {
            let corner = [0, 1, 2].map(|k| {
                if i >> k & 1 == 0 {
                    min_mm[k]
                } else {
                    max_mm[k]
                }
            });
            let p = wp.world_to_local_point(corner);
            for k in 0..2 {
                min_xy[k] = min_xy[k].min(p[k]);
                max_xy[k] = max_xy[k].max(p[k]);
            }
        }
        for k in 0..2 {
            min_xy[k] -= radius;
            max_xy[k] += radius;
        }
        Self {
            faces,
            min_xy,
            max_xy,
        }
    }

    /// Depth bound for the straight tip path `a..b` whose true XY path strays at most `slack`.
    fn segment_depth(&self, a: [f64; 3], b: [f64; 3], slack: f64) -> f64 {
        let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
        for k in 0..2 {
            let (min, max) = (self.min_xy[k] - slack, self.max_xy[k] + slack);
            let d = b[k] - a[k];
            if d == 0.0 {
                if a[k] < min || a[k] > max {
                    return 0.0;
                }
            } else {
                let (s0, s1) = ((min - a[k]) / d, (max - a[k]) / d);
                lo = lo.max(s0.min(s1));
                hi = hi.min(s0.max(s1));
            }
        }
        if lo > hi {
            return 0.0;
        }
        let excess = |f: &Face, p: [f64; 3]| {
            f.z0 + f.dx * p[0] + f.dy * p[1] + f.lift + f.dx.hypot(f.dy) * slack - p[2]
        };
        let ends: Vec<(f64, f64)> = self
            .faces
            .iter()
            .map(|f| (excess(f, a), excess(f, b)))
            .collect();
        let lowest = |s: f64| {
            ends.iter()
                .map(|&(e0, e1)| e0 + (e1 - e0) * s)
                .fold(f64::INFINITY, f64::min)
        };
        let mut depth = lowest(lo).max(lowest(hi)).max(0.0);
        for (i, &(a0, a1)) in ends.iter().enumerate() {
            for &(b0, b1) in &ends[i + 1..] {
                let s = (a0 - b0) / ((a0 - b0) - (a1 - b1));
                if s > lo && s < hi {
                    depth = depth.max(lowest(s));
                }
            }
        }
        depth
    }

    fn arc_depth(
        &self,
        start: [f64; 3],
        end: [f64; 3],
        center_offset: [f64; 2],
        clockwise: bool,
    ) -> f64 {
        let (radius, a0, sweep, center) = arc_sweep_rad(
            [start[0], start[1]],
            [end[0], end[1]],
            center_offset,
            clockwise,
        );
        let chords = ((sweep / MAX_CHORD_RAD).ceil() as usize).clamp(1, MAX_CHORDS);
        let step = sweep / chords as f64;
        let mismatch = ((end[0] - center[0]).hypot(end[1] - center[1]) - radius).abs();
        let slack = radius * (1.0 - (0.5 * step).cos()) + mismatch;
        let sign = if clockwise { -1.0 } else { 1.0 };
        let point = |i: usize| {
            let angle = a0 + sign * step * i as f64;
            [
                center[0] + radius * angle.cos(),
                center[1] + radius * angle.sin(),
                start[2] + (end[2] - start[2]) * i as f64 / chords as f64,
            ]
        };
        (0..chords)
            .map(|i| self.segment_depth(point(i), point(i + 1), slack))
            .fold(self.segment_depth(end, end, 0.0), f64::max)
    }
}

/// Deepest bounded cut of one operation; `position` carries the tool tip in and out.
fn operation_depth(
    op: &IndexedOperation,
    min_mm: [f64; 3],
    max_mm: [f64; 3],
    position: &mut Option<[f64; 3]>,
) -> Result<f64, CamError> {
    op.validate()?;
    let local = &op.local_operation;
    let stock = LocalStock::new(&op.workplane, &local.tool, min_mm, max_mm);
    let mut depth = 0.0_f64;
    for mv in &local.moves {
        let axis = mv.axis();
        if mv.is_cutting() && (axis[0].abs() > 1.0e-9 || axis[1].abs() > 1.0e-9 || axis[2] <= 0.0) {
            return Err(CamError::InvalidParameter(format!(
                "flute length cannot be checked in '{}': a local tool axis is not +Z",
                local.name
            )));
        }
        let cut = match *mv {
            ToolMove::Rapid { .. } => 0.0,
            ToolMove::Linear { target, .. } => {
                stock.segment_depth(position.unwrap_or(target), target, 0.0)
            }
            ToolMove::ArcCw {
                target,
                center_offset,
                ..
            } => stock.arc_depth(position.unwrap_or(target), target, center_offset, true),
            ToolMove::ArcCcw {
                target,
                center_offset,
                ..
            } => stock.arc_depth(position.unwrap_or(target), target, center_offset, false),
            ToolMove::DrillCycle {
                x,
                y,
                z_bottom,
                cycle,
                ..
            } => {
                if matches!(cycle, Some(DrillCycleKind::FineBore { .. })) {
                    return Err(CamError::InvalidParameter(format!(
                        "flute length cannot be checked in '{}': fine boring shifts the tool",
                        local.name
                    )));
                }
                let bottom = [x, y, z_bottom];
                stock.segment_depth(bottom, bottom, 0.0)
            }
        };
        depth = depth.max(cut);
        *position = Some(mv.target());
    }
    Ok(depth)
}

/// Names the operations that may cut deeper than their flute length, measured against the uncut
/// box stock. The bound ignores material already removed, so it can refuse too much, never too
/// little. Refuses stock other than a box and cutting moves off the local `+Z` axis.
pub fn indexed_flute_overruns(
    ops: &[IndexedOperation],
    stock: &StockSpec,
) -> Result<Vec<String>, CamError> {
    stock.validate()?;
    let StockSpec::BoxStock { min_mm, max_mm } = *stock else {
        return Err(CamError::InvalidParameter(
            "indexed flute length can only be checked on box stock".to_string(),
        ));
    };
    let mut names = Vec::new();
    let mut position = None;
    let mut workplane = None;
    for op in ops {
        if workplane != Some(&op.workplane) {
            position = None;
            workplane = Some(&op.workplane);
        }
        let depth = operation_depth(op, min_mm, max_mm, &mut position)?;
        if depth > op.local_operation.tool.flute_length_mm + 1.0e-6 {
            names.push(op.local_operation.name.clone());
        }
    }
    Ok(names)
}

#[cfg(test)]
mod tests;

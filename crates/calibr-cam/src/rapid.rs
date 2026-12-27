//! Rapid moves into material still present at the moment of the move.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::dexel::DexelGrid;
use crate::error::CamError;
use crate::toolpath::{MachiningPlane, ToolpathOperation};
use crate::tools::{StockSpec, ToolSpec};

const TOUCH_MM: f64 = 1.0e-6;
const MAX_CHECK_CELLS: f64 = 4.0e6;

/// One rapid or canned-cycle approach that enters material still present.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RapidHit {
    /// Name of the operation that makes the move.
    pub op: String,
    /// Centre of the deepest struck dexel cell.
    pub xy: [f64; 2],
    /// Tool tip height of the move.
    pub tip_z: f64,
    /// Height of material above the tool at that cell.
    pub depth_mm: f64,
}

/// Result of [`check_program_rapids`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RapidCheck {
    /// One entry per offending move.
    pub hits: Vec<RapidHit>,
    /// `true` when a tilted-axis rapid or approach was left unchecked.
    pub unchecked: bool,
}

/// Simulates the G17 operations in order on a grid no coarser than a quarter of the smallest
/// tool diameter and reports every rapid that enters material.
pub fn check_program_rapids(
    stock: &StockSpec,
    operations: &[ToolpathOperation],
    resolution_mm: f64,
) -> Result<RapidCheck, CamError> {
    let (bmin, bmax) = stock.bounds_mm()?;
    let finest = operations
        .iter()
        .filter(|op| op.plane == MachiningPlane::Xy)
        .map(|op| op.tool.diameter_mm / 4.0)
        .fold(resolution_mm, f64::min);
    let area = (bmax[0] - bmin[0]) * (bmax[1] - bmin[1]);
    let floor = (area / MAX_CHECK_CELLS).sqrt().min(resolution_mm);
    let mut grid = DexelGrid::from_stock(stock, finest.max(floor))?;
    for op in operations {
        if op.plane == MachiningPlane::Xy {
            grid.simulate_operation(op)?;
        }
    }
    Ok(RapidCheck {
        hits: grid.rapid_hits,
        unchecked: grid.rapids_unchecked,
    })
}

/// One line per offending operation, naming its deepest hit and what to change.
pub fn rapid_refusal_lines(hits: &[RapidHit]) -> Vec<String> {
    let mut worst: Vec<&RapidHit> = Vec::new();
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for hit in hits {
        match seen.get(hit.op.as_str()) {
            Some(&i) => {
                if hit.depth_mm > worst[i].depth_mm {
                    worst[i] = hit;
                }
            }
            None => {
                seen.insert(&hit.op, worst.len());
                worst.push(hit);
            }
        }
    }
    worst
        .into_iter()
        .map(|hit| {
            format!(
                "rapid into stock in '{}' at X{:.3} Y{:.3}, tool tip Z{:.3}, {:.3} mm deep; \
                 face that area first, lower the stock top, or use a smaller stepover",
                hit.op, hit.xy[0], hit.xy[1], hit.tip_z, hit.depth_mm
            )
        })
        .collect()
}

pub(crate) fn is_tilted_axis(axis: [f64; 3]) -> bool {
    axis[0].abs() > 1.0e-9 || axis[1].abs() > 1.0e-9 || (axis[2] - 1.0).abs() > 1.0e-9
}

impl DexelGrid {
    pub(crate) fn check_rapid(
        &mut self,
        op: &str,
        tool: &ToolSpec,
        from: Option<[f64; 3]>,
        to: [f64; 3],
        step: f64,
    ) {
        let start = from.unwrap_or(to);
        let tip_z = start[2].min(to[2]);
        let delta = [to[0] - start[0], to[1] - start[1]];
        let samples = (delta[0].hypot(delta[1]) / step.max(1.0e-3)).ceil() as usize;
        let reach = tool.radius_mm() - TOUCH_MM;
        let mut worst: Option<([f64; 2], f64)> = None;
        for i in 0..=samples {
            let t = i as f64 / samples.max(1) as f64;
            let x = start[0] + delta[0] * t;
            let y = start[1] + delta[1] * t;
            let (ix_min, ix_max, iy_min, iy_max) = self.cell_window(x, y, reach);
            for iy in iy_min..=iy_max {
                for ix in ix_min..=ix_max {
                    let idx = iy * self.nx + ix;
                    let top = self.z_top[idx];
                    if self.active_mask[idx] <= 0.0 || top <= self.z_bottom[idx] + TOUCH_MM {
                        continue;
                    }
                    let [cx, cy] = self.cell_center_xy(ix, iy);
                    let radial = (cx - x).hypot(cy - y);
                    if radial <= reach
                        && let Some(dz) = tool.tip_z_offset(radial)
                    {
                        let depth = top - tip_z - dz;
                        if depth > TOUCH_MM && worst.is_none_or(|(_, d)| depth > d) {
                            worst = Some(([cx, cy], depth));
                        }
                    }
                }
            }
        }
        if from.is_none_or(|p| to[2] < p[2])
            && let Some(depth) = self.depth_above_tip(to)
            && worst.is_none_or(|(_, d)| depth > d)
        {
            worst = Some(([to[0], to[1]], depth));
        }
        if let Some((xy, depth_mm)) = worst {
            self.rapid_hits.push(RapidHit {
                op: op.to_string(),
                xy,
                tip_z,
                depth_mm,
            });
        }
    }

    fn depth_above_tip(&self, tip: [f64; 3]) -> Option<f64> {
        let fx = ((tip[0] - self.origin_xy[0]) / self.dx_mm).floor();
        let fy = ((tip[1] - self.origin_xy[1]) / self.dy_mm).floor();
        if !(0.0..self.nx as f64).contains(&fx) || !(0.0..self.ny as f64).contains(&fy) {
            return None;
        }
        let idx = fy as usize * self.nx + fx as usize;
        let top = self.z_top[idx];
        let present = self.active_mask[idx] > 0.0 && top > self.z_bottom[idx] + TOUCH_MM;
        (present && top - tip[2] > TOUCH_MM).then_some(top - tip[2])
    }
}

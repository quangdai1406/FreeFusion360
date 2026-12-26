use std::f64::consts::{FRAC_PI_2, PI, TAU};

use crate::error::{CamError, check_finite, check_non_negative, check_positive};
use crate::path_bounds::{point_distance, segment_distance};
use crate::toolpath::{
    OperationKind, ToolMove, ToolpathOperation, Z_AXIS, arc_sweep_rad, join_offset_lines,
    normalize_polygon_ccw, unit_vec2,
};
use crate::tools::{ToolKind, ToolSpec};

use super::{line, operation, rapid, require_kind};

const TOLERANCE_MM: f64 = 1.0e-6;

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
///
/// Convex corners are rounded and concave corners mitred; a path that would pass closer to the
/// profile than the tip offset is refused.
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
        edges.push((start, end, b, dir));
    }
    for i in 0..count {
        let prev = (i + count - 1) % count;
        let (_, end, _, into) = edges[prev];
        let (next, _, _, out) = edges[i];
        let reflex = into[0] * out[1] - into[1] * out[0] < 0.0;
        if reflex && (next[0] - end[0]).hypot(next[1] - end[1]) > TOLERANCE_MM {
            let joint = join_offset_lines((edges[prev].0, into), (next, out));
            edges[prev].1 = joint;
            edges[i].0 = joint;
        }
    }
    if edges.iter().any(|&(start, end, _, dir)| {
        (end[0] - start[0]) * dir[0] + (end[1] - start[1]) * dir[1] < -TOLERANCE_MM
    }) {
        return Err(too_tight(off));
    }
    let first = edges[0].0;
    let mut moves = vec![
        rapid(first[0], first[1], cfg.safe_z_mm),
        line(first[0], first[1], z, tool.plunge_mm_min),
    ];
    for i in 0..count {
        let (_, end, corner, _) = edges[i];
        let next = edges[(i + 1) % count].0;
        moves.push(line(end[0], end[1], z, tool.feed_mm_min));
        if (next[0] - end[0]).hypot(next[1] - end[1]) > TOLERANCE_MM {
            moves.push(ToolMove::ArcCcw {
                target: [next[0], next[1], z],
                center_offset: [corner[0] - end[0], corner[1] - end[1]],
                feed_mm_min: tool.feed_mm_min,
                axis: Z_AXIS,
            });
        }
    }
    if !keeps_offset(&moves, &poly, off - TOLERANCE_MM) {
        return Err(too_tight(off));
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

fn too_tight(tip_offset_mm: f64) -> CamError {
    CamError::InvalidParameter(format!(
        "chamfer path would come closer to the profile than tip_offset_mm ({tip_offset_mm}); \
         the profile is too tight for it"
    ))
}

/// Whether every point of every cut move stays at least `least` from every profile edge.
fn keeps_offset(moves: &[ToolMove], poly: &[[f64; 2]], least: f64) -> bool {
    moves.windows(2).all(|pair| {
        let (from, to) = (pair[0].target(), pair[1].target());
        let (from, to) = ([from[0], from[1]], [to[0], to[1]]);
        poly.iter()
            .zip(poly.iter().cycle().skip(1))
            .all(|(&a, &b)| match pair[1] {
                ToolMove::ArcCcw { center_offset, .. } => {
                    arc_distance(from, to, center_offset, a, b) >= least
                }
                _ => segment_distance(from, to, a, b) >= least,
            })
    })
}

/// Exact distance from a counter-clockwise arc to segment `a`-`b`: ends, crossings, tangents and segment ends.
fn arc_distance(
    from: [f64; 2],
    to: [f64; 2],
    center_offset: [f64; 2],
    a: [f64; 2],
    b: [f64; 2],
) -> f64 {
    let (radius, first, sweep, center) = arc_sweep_rad(from, to, center_offset, false);
    let edge = [b[0] - a[0], b[1] - a[1]];
    let normal = edge[1].atan2(edge[0]) + FRAC_PI_2;
    let height = (center[0] - a[0]) * normal.cos() + (center[1] - a[1]) * normal.sin();
    let cross = (-height / radius).clamp(-1.0, 1.0).acos();
    let toward = |p: [f64; 2]| (p[1] - center[1]).atan2(p[0] - center[0]);
    [
        normal,
        normal + PI,
        normal + cross,
        normal - cross,
        toward(a),
        toward(b),
    ]
    .into_iter()
    .filter(|angle| (angle - first).rem_euclid(TAU) <= sweep)
    .map(|angle| {
        [
            center[0] + radius * angle.cos(),
            center[1] + radius * angle.sin(),
        ]
    })
    .chain([from, to])
    .map(|p| point_distance(p, a, b))
    .fold(f64::INFINITY, f64::min)
}

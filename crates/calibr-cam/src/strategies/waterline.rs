//! Constant-Z finishing of convex bosses with a ball end mill.

use std::collections::BTreeSet;
use std::f64::consts::TAU;

use calibr_model::closed_triangle_volume;

use crate::collision::check_toolpath_collisions;
use crate::error::{CamError, check_finite, check_positive, check_vec3_finite, cross3, dot3, sub3};
use crate::toolpath::{OperationKind, ToolpathOperation, TriangleSurface};
use crate::tools::{ToolKind, ToolSpec};

use super::{line, operation, rapid, require_kind};

const ROUNDING_MM: f64 = 1.0e-6;
const OUTWARD_MARGIN_MM: f64 = 1.0e-7;
const FIRST_DIRECTIONS: usize = 16;
const MIN_ANGLE_RAD: f64 = 1.0e-6;
const MAX_DIRECTIONS: usize = 100_000;
const MAX_LEVELS: usize = 10_000;

/// Waterline parameters; every value is required.
#[derive(Debug, Clone, PartialEq)]
pub struct WaterlineConfig {
    /// Operation name.
    pub name: String,
    /// Part top Z, equal to the mesh maximum Z.
    pub top_z_mm: f64,
    /// Lowest tool-tip level.
    pub bottom_z_mm: f64,
    /// Distance between tool-tip levels.
    pub stepdown_mm: f64,
    /// Rapid height above the part.
    pub safe_z_mm: f64,
    /// Largest distance the path may stray outside the true offset curve.
    pub chord_tol_mm: f64,
}

/// Finishing only, assumes roughed stock, does not check stock, fixtures or table; flat tops are not finished.
pub fn generate_waterline(
    tool: &ToolSpec,
    mesh: &TriangleSurface,
    cfg: &WaterlineConfig,
) -> Result<ToolpathOperation, CamError> {
    require_kind(tool, "waterline", &[ToolKind::BallEndMill])?;
    if tool.shank_diameter_mm > tool.diameter_mm {
        return Err(CamError::InvalidParameter(format!(
            "waterline needs shank_diameter_mm ({}) <= diameter_mm ({})",
            tool.shank_diameter_mm, tool.diameter_mm
        )));
    }
    let boss = ConvexBoss::new(mesh)?;
    let levels = tip_levels(cfg, boss.min[2], boss.max[2])?;
    let radius = 0.5 * tool.diameter_mm;
    let mut moves = Vec::new();
    for z in levels {
        let points = boss.offset_loop(z, radius, cfg.chord_tol_mm)?;
        let Some(&[x, y]) = points.first() else {
            return Err(CamError::Toolpath(format!("waterline level {z} is empty")));
        };
        moves.push(rapid(x, y, cfg.safe_z_mm));
        moves.push(line(x, y, z, tool.plunge_mm_min));
        for &[px, py] in points.iter().skip(1).chain([&[x, y]]) {
            moves.push(line(px, py, z, tool.feed_mm_min));
        }
        moves.push(rapid(x, y, cfg.safe_z_mm));
    }
    let op = operation(
        &cfg.name,
        OperationKind::Waterline,
        tool,
        cfg.safe_z_mm,
        moves,
    )?;
    let report = check_toolpath_collisions(&op, mesh, 0.0)?;
    if !report.passed {
        return Err(CamError::Toolpath(format!(
            "waterline collides: {} shank, {} holder and {} rapid moves",
            report.shank_collision_count,
            report.holder_collision_count,
            report.rapid_collision_count
        )));
    }
    Ok(op)
}

fn tip_levels(cfg: &WaterlineConfig, mesh_min: f64, mesh_max: f64) -> Result<Vec<f64>, CamError> {
    let top = check_finite(cfg.top_z_mm, "waterline.top_z_mm")?;
    let bottom = check_finite(cfg.bottom_z_mm, "waterline.bottom_z_mm")?;
    let safe = check_finite(cfg.safe_z_mm, "waterline.safe_z_mm")?;
    let step = check_positive(cfg.stepdown_mm, "waterline.stepdown_mm")?;
    check_positive(cfg.chord_tol_mm, "waterline.chord_tol_mm")?;
    if bottom >= top - ROUNDING_MM
        || safe <= top + ROUNDING_MM
        || (top - mesh_max).abs() > ROUNDING_MM
        || bottom < mesh_min - ROUNDING_MM
    {
        return Err(CamError::InvalidParameter(format!(
            "waterline needs {mesh_min} <= bottom_z ({bottom}) < top_z ({top}) = {mesh_max} < safe_z ({safe})"
        )));
    }
    if (top - bottom) / step > MAX_LEVELS as f64 {
        return Err(CamError::InvalidParameter(format!(
            "waterline stepdown_mm ({step}) gives more than {MAX_LEVELS} levels"
        )));
    }
    let mut levels: Vec<f64> = (1..=MAX_LEVELS)
        .map(|i| top - i as f64 * step)
        .take_while(|&z| z > bottom + ROUNDING_MM)
        .collect();
    levels.push(bottom);
    Ok(levels)
}

struct ConvexBoss {
    edges: Vec<[[f64; 3]; 2]>,
    min: [f64; 3],
    max: [f64; 3],
}

#[derive(Clone, Copy)]
struct Contact {
    angle: f64,
    dir: [f64; 2],
    support: f64,
    point: [f64; 2],
}

fn refuse<T>(why: &str) -> Result<T, CamError> {
    Err(CamError::InvalidGeometry(format!(
        "waterline needs one closed convex boss: {why}"
    )))
}

impl ConvexBoss {
    fn new(mesh: &TriangleSurface) -> Result<Self, CamError> {
        for &p in &mesh.positions {
            check_vec3_finite(p, "surface.position")?;
        }
        match closed_triangle_volume(&mesh.positions, &mesh.triangles) {
            Some(volume) if volume > 0.0 => {}
            Some(_) => return refuse("the mesh is inward wound or has no volume"),
            None => return refuse("the mesh is open"),
        }
        let used: BTreeSet<usize> = mesh.triangles.iter().flatten().copied().collect();
        let vertices: Vec<[f64; 3]> = used.iter().map(|&i| mesh.positions[i]).collect();
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for v in &vertices {
            for k in 0..3 {
                min[k] = min[k].min(v[k]);
                max[k] = max[k].max(v[k]);
            }
        }
        let mut keys = BTreeSet::new();
        for &[a, b, c] in &mesh.triangles {
            let corners = [mesh.positions[a], mesh.positions[b], mesh.positions[c]];
            let [p, q, s] = corners;
            let n = cross3(sub3(q, p), sub3(s, p));
            let area2 = dot3(n, n).sqrt();
            let longest = [sub3(q, p), sub3(s, q), sub3(p, s)]
                .iter()
                .map(|&e| dot3(e, e).sqrt())
                .fold(0.0, f64::max);
            for (from, to) in [(a, b), (b, c), (c, a)] {
                if from != to {
                    keys.insert((from.min(to), from.max(to)));
                }
            }
            if area2 <= 1.0e-9 * longest {
                continue;
            }
            if vertices
                .iter()
                .any(|&v| dot3(n, sub3(v, p)) > ROUNDING_MM * area2)
            {
                return refuse("it is concave or has more than one body");
            }
            if n[2] < -1.0e-9 * area2 && corners.iter().any(|v| v[2] > min[2] + ROUNDING_MM) {
                return refuse("it has an undercut");
            }
        }
        let edges = keys
            .into_iter()
            .map(|(a, b)| [mesh.positions[a], mesh.positions[b]])
            .collect();
        Ok(Self { edges, min, max })
    }

    fn contact(&self, angle: f64, tip_z: f64, radius: f64) -> Contact {
        let dir = [angle.cos(), angle.sin()];
        let centre_z = tip_z + radius;
        let origin = [
            0.5 * (self.min[0] + self.max[0]),
            0.5 * (self.min[1] + self.max[1]),
        ];
        let mut best = Contact {
            angle,
            dir,
            support: f64::NEG_INFINITY,
            point: origin,
        };
        for &[a, b] in &self.edges {
            let d = sub3(b, a);
            let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
            if a[2] < tip_z && b[2] < tip_z {
                continue;
            } else if a[2] < tip_z {
                lo = (tip_z - a[2]) / d[2];
            } else if b[2] < tip_z {
                hi = (tip_z - a[2]) / d[2];
            }
            let mut candidates = [lo, hi, lo, lo];
            if d[2] != 0.0 {
                candidates[2] = (centre_z - a[2]) / d[2];
                let slope = -(dir[0] * d[0] + dir[1] * d[1]) / d[2];
                if slope > 0.0 {
                    let drop = radius * slope / slope.hypot(1.0);
                    candidates[3] = (centre_z - drop - a[2]) / d[2];
                }
            }
            for t in candidates {
                let t = t.clamp(lo, hi);
                let drop = (centre_z - a[2] - t * d[2]).clamp(0.0, radius);
                let reach = ((radius - drop) * (radius + drop)).sqrt();
                let point = [
                    a[0] + t * d[0] + reach * dir[0],
                    a[1] + t * d[1] + reach * dir[1],
                ];
                let support = dir[0] * (point[0] - origin[0]) + dir[1] * (point[1] - origin[1]);
                if support > best.support {
                    best.support = support;
                    best.point = point;
                }
            }
        }
        best
    }

    fn offset_loop(
        &self,
        tip_z: f64,
        radius: f64,
        chord_tol: f64,
    ) -> Result<Vec<[f64; 2]>, CamError> {
        let too_fine = || {
            CamError::InvalidParameter(format!(
                "waterline cannot meet chord_tol_mm ({chord_tol}) at tip Z {tip_z}"
            ))
        };
        let origin = [
            0.5 * (self.min[0] + self.max[0]),
            0.5 * (self.min[1] + self.max[1]),
        ];
        let step = TAU / FIRST_DIRECTIONS as f64;
        let mut from = self.contact(0.0, tip_z, radius);
        let mut pending: Vec<Contact> = (1..=FIRST_DIRECTIONS)
            .rev()
            .map(|i| self.contact(i as f64 * step, tip_z, radius))
            .collect();
        let mut points = Vec::new();
        let mut directions = FIRST_DIRECTIONS;
        while let Some(&to) = pending.last() {
            let det = from.dir[0] * to.dir[1] - from.dir[1] * to.dir[0];
            let h0 = from.support + OUTWARD_MARGIN_MM;
            let h1 = to.support + OUTWARD_MARGIN_MM;
            let corner = [
                origin[0] + (h0 * to.dir[1] - h1 * from.dir[1]) / det,
                origin[1] + (from.dir[0] * h1 - to.dir[0] * h0) / det,
            ];
            if distance_to_chord(corner, from.point, to.point) <= chord_tol {
                points.push(corner);
                from = to;
                pending.pop();
                continue;
            }
            directions += 1;
            if to.angle - from.angle < MIN_ANGLE_RAD || directions > MAX_DIRECTIONS {
                return Err(too_fine());
            }
            pending.push(self.contact(0.5 * (from.angle + to.angle), tip_z, radius));
        }
        points.reverse();
        points.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) <= OUTWARD_MARGIN_MM);
        Ok(points)
    }
}

fn distance_to_chord(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let length2 = d[0] * d[0] + d[1] * d[1];
    let t = if length2 > 0.0 {
        (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / length2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p[0] - a[0] - t * d[0]).hypot(p[1] - a[1] - t * d[1])
}

#[cfg(test)]
mod tests;

//! CPU drop-cutter and raster finishing for ball and flat end mills on a closed triangle mesh.

use calibr_model::closed_triangle_volume;

use crate::collision::check_toolpath_collisions;
use crate::error::{
    CamError, check_finite, check_positive, check_vec3_finite, cross3, dot3, norm3, scale3, sub3,
};
use crate::toolpath::{OperationKind, ToolMove, ToolpathOperation, TriangleSurface};
use crate::tools::{ToolKind, ToolSpec};

use super::{line, operation, rapid, require_kind};

const REACH_SLACK_MM: f64 = 1.0e-9;
const MIN_VOLUME_MM3: f64 = 1.0e-9;
const MIN_NORMAL_Z: f64 = 1.0e-9;
const MAX_POINTS: f64 = 1.0e6;
const POST_UNITS_PER_MM: f64 = 1000.0;
const POST_SLACK_UNITS: f64 = 1.0e-6;

/// Raster finishing parameters; every value is required.
#[derive(Debug, Clone, PartialEq)]
pub struct RasterFinishConfig {
    /// Operation name.
    pub name: String,
    /// Largest Y distance between X passes before rounding, `0 < stepover <= tool radius`.
    pub stepover_mm: f64,
    /// Largest X distance between points of a pass before rounding.
    pub step_mm: f64,
    /// Lowest tool-tip level, not below the mesh minimum Z; also used where nothing is touched.
    pub bottom_z_mm: f64,
    /// Rapid height above the mesh and the path.
    pub safe_z_mm: f64,
}

/// Lowest tool-tip Z at `(x, y)` that does not cut into `mesh`, or `None` when the tool touches nothing.
pub fn drop_cutter_tip_z(
    tool: &ToolSpec,
    mesh: &TriangleSurface,
    x_mm: f64,
    y_mm: f64,
) -> Result<Option<f64>, CamError> {
    let shape = shape_of(tool)?;
    let surface = DropSurface::new(mesh)?;
    check_finite(x_mm, "drop_cutter.x_mm")?;
    check_finite(y_mm, "drop_cutter.y_mm")?;
    Ok(surface.tip_z(shape, tool.radius_mm(), [x_mm, y_mm]))
}

/// Finishing of pre-roughed stock only: stock, fixtures and table are not checked, the first G0 approach relies on the machine starting high, and slopes and walls keep more excess stock than horizontal faces (ball `s / 2`, flat none, `s` the largest X spacing).
pub fn generate_raster_finish(
    tool: &ToolSpec,
    mesh: &TriangleSurface,
    cfg: &RasterFinishConfig,
) -> Result<ToolpathOperation, CamError> {
    let shape = shape_of(tool)?;
    let surface = DropSurface::new(mesh)?;
    let grid = Grid::new(tool, &surface, cfg)?;
    let passes: Vec<Vec<f64>> = grid
        .ys
        .iter()
        .map(|&y| {
            pass_heights(&surface, shape, tool.radius_mm(), &grid, y, cfg)
                .into_iter()
                .map(post_up)
                .collect()
        })
        .collect();
    let highest = passes
        .iter()
        .flatten()
        .fold(surface.max[2], |top, &z| top.max(z));
    let safe = check_finite(cfg.safe_z_mm, "raster.safe_z_mm")?;
    if post_down(safe) <= highest {
        return Err(CamError::InvalidParameter(format!(
            "raster safe_z_mm ({safe}) must be above the highest path and mesh Z ({highest}) after posted rounding"
        )));
    }
    let mut moves: Vec<ToolMove> = Vec::new();
    for (&y, heights) in grid.ys.iter().zip(&passes) {
        let mut points = grid.xs.iter().zip(heights);
        let Some((&x0, &z0)) = points.next() else {
            continue;
        };
        moves.push(rapid(x0, y, safe));
        moves.push(line(x0, y, z0, tool.plunge_mm_min));
        let mut end = x0;
        for (&x, &z) in points {
            moves.push(line(x, y, z, tool.feed_mm_min));
            end = x;
        }
        moves.push(rapid(end, y, safe));
    }
    let op = operation(
        &cfg.name,
        OperationKind::ParallelSurfaceFinish,
        tool,
        safe,
        moves,
    )?;
    let report = check_toolpath_collisions(&op, mesh, 0.0)?;
    if !report.passed {
        return Err(CamError::Toolpath(format!(
            "raster finish collides: {} shank, {} holder and {} rapid moves",
            report.shank_collision_count,
            report.holder_collision_count,
            report.rapid_collision_count
        )));
    }
    Ok(op)
}

#[derive(Clone, Copy)]
enum Shape {
    Ball,
    Flat,
}

fn shape_of(tool: &ToolSpec) -> Result<Shape, CamError> {
    require_kind(
        tool,
        "drop cutter",
        &[ToolKind::BallEndMill, ToolKind::FlatEndMill],
    )?;
    if tool.shank_diameter_mm > tool.diameter_mm {
        return Err(CamError::InvalidParameter(format!(
            "drop cutter needs shank_diameter_mm ({}) <= diameter_mm ({})",
            tool.shank_diameter_mm, tool.diameter_mm
        )));
    }
    Ok(if tool.kind == ToolKind::BallEndMill {
        Shape::Ball
    } else {
        Shape::Flat
    })
}

fn post_up(value: f64) -> f64 {
    (value * POST_UNITS_PER_MM - POST_SLACK_UNITS).ceil() / POST_UNITS_PER_MM
}

fn post_down(value: f64) -> f64 {
    (value * POST_UNITS_PER_MM + POST_SLACK_UNITS).floor() / POST_UNITS_PER_MM
}

fn post_nearest(value: f64) -> f64 {
    (value * POST_UNITS_PER_MM).round() / POST_UNITS_PER_MM
}

struct Grid {
    xs: Vec<f64>,
    ys: Vec<f64>,
    half_spacing: f64,
}

impl Grid {
    fn new(
        tool: &ToolSpec,
        surface: &DropSurface,
        cfg: &RasterFinishConfig,
    ) -> Result<Self, CamError> {
        let stepover = check_positive(cfg.stepover_mm, "raster.stepover_mm")?;
        let step = check_positive(cfg.step_mm, "raster.step_mm")?;
        let bottom = check_finite(cfg.bottom_z_mm, "raster.bottom_z_mm")?;
        if stepover > tool.radius_mm() {
            return Err(CamError::InvalidParameter(format!(
                "raster stepover_mm ({stepover}) must be <= tool radius ({})",
                tool.radius_mm()
            )));
        }
        if bottom < surface.min[2] {
            return Err(CamError::InvalidParameter(format!(
                "raster bottom_z_mm ({bottom}) must be >= mesh minimum Z ({})",
                surface.min[2]
            )));
        }
        let count = |axis: usize, spacing: f64| {
            ((surface.max[axis] - surface.min[axis]) / spacing).ceil() + 1.0
        };
        let (nx, ny) = (count(0, step), count(1, stepover));
        if nx * ny > MAX_POINTS {
            return Err(CamError::InvalidParameter(format!(
                "raster needs {} points, more than {MAX_POINTS}",
                nx * ny
            )));
        }
        let spread = |axis: usize, n: f64| {
            let (low, high) = (surface.min[axis], surface.max[axis]);
            let n = n as usize;
            let mut values: Vec<f64> = (0..n)
                .map(|i| {
                    if i + 1 == n {
                        post_nearest(high)
                    } else {
                        post_nearest(low + (high - low) * i as f64 / (n - 1) as f64)
                    }
                })
                .collect();
            values.dedup();
            values
        };
        let xs = spread(0, nx);
        let spacing = xs.windows(2).fold(0.0_f64, |s, w| s.max(w[1] - w[0]));
        Ok(Self {
            ys: spread(1, ny),
            xs,
            half_spacing: 0.5 * spacing,
        })
    }
}

fn pass_heights(
    surface: &DropSurface,
    shape: Shape,
    radius: f64,
    grid: &Grid,
    y: f64,
    cfg: &RasterFinishConfig,
) -> Vec<f64> {
    let d = grid.half_spacing;
    let lift = match shape {
        Shape::Ball => d,
        Shape::Flat => 0.0,
    };
    let own: Vec<f64> = grid
        .xs
        .iter()
        .map(|&x| {
            surface
                .tip_z(shape, radius + d, [x, y])
                .map_or(cfg.bottom_z_mm, |z| (z + lift).max(cfg.bottom_z_mm))
        })
        .collect();
    (0..own.len())
        .map(|i| {
            own[i.saturating_sub(1)..(i + 2).min(own.len())]
                .iter()
                .fold(own[i], |top, &z| top.max(z))
        })
        .collect()
}

struct Facet {
    corners: [[f64; 3]; 3],
    normal: Option<[f64; 3]>,
    low: [f64; 2],
    high: [f64; 2],
}

struct DropSurface {
    facets: Vec<Facet>,
    min: [f64; 3],
    max: [f64; 3],
}

fn refuse<T>(why: &str) -> Result<T, CamError> {
    Err(CamError::InvalidGeometry(format!(
        "drop cutter needs a closed outward mesh: {why}"
    )))
}

impl DropSurface {
    fn new(mesh: &TriangleSurface) -> Result<Self, CamError> {
        if mesh.positions.is_empty() || mesh.triangles.is_empty() {
            return refuse("the mesh is empty");
        }
        for &p in &mesh.positions {
            check_vec3_finite(p, "surface.position")?;
        }
        if mesh
            .triangles
            .iter()
            .flatten()
            .any(|&i| i >= mesh.positions.len())
        {
            return refuse("a triangle index is out of range");
        }
        match closed_triangle_volume(&mesh.positions, &mesh.triangles) {
            Some(volume) if volume > MIN_VOLUME_MM3 => {}
            Some(_) => return refuse("it is inward wound or has no volume"),
            None => return refuse("it is open or unwelded"),
        }
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        let facets = mesh
            .triangles
            .iter()
            .map(|triangle| {
                let corners = triangle.map(|i| mesh.positions[i]);
                let [a, b, c] = corners;
                for v in corners {
                    for k in 0..3 {
                        min[k] = min[k].min(v[k]);
                        max[k] = max[k].max(v[k]);
                    }
                }
                let n = cross3(sub3(b, a), sub3(c, a));
                let area2 = norm3(n);
                let longest = norm3(sub3(b, a))
                    .max(norm3(sub3(c, b)))
                    .max(norm3(sub3(a, c)));
                Facet {
                    corners,
                    normal: (area2 > REACH_SLACK_MM * longest).then(|| scale3(n, area2.recip())),
                    low: [a[0].min(b[0]).min(c[0]), a[1].min(b[1]).min(c[1])],
                    high: [a[0].max(b[0]).max(c[0]), a[1].max(b[1]).max(c[1])],
                }
            })
            .collect();
        Ok(Self { facets, min, max })
    }

    fn tip_z(&self, shape: Shape, radius: f64, at: [f64; 2]) -> Option<f64> {
        let reach = radius + REACH_SLACK_MM;
        let mut best: Option<f64> = None;
        let mut take = |z: f64| best = Some(best.map_or(z, |b| b.max(z)));
        for facet in &self.facets {
            if (0..2).any(|k| at[k] < facet.low[k] - reach || at[k] > facet.high[k] + reach) {
                continue;
            }
            if let Some(z) = face_tip_z(facet, shape, radius, at) {
                take(z);
            }
            let [a, b, c] = facet.corners;
            for (from, to) in [(a, b), (b, c), (c, a)] {
                if let Some(z) = edge_tip_z(from, to, shape, radius, at) {
                    take(z);
                }
            }
            if let Shape::Ball = shape {
                for v in facet.corners {
                    let d = (at[0] - v[0]).hypot(at[1] - v[1]);
                    if d <= reach {
                        take(v[2] + (radius * radius - d * d).max(0.0).sqrt() - radius);
                    }
                }
            }
        }
        best
    }
}

fn face_tip_z(facet: &Facet, shape: Shape, radius: f64, at: [f64; 2]) -> Option<f64> {
    let winding = facet.normal?;
    let up = if winding[2] < 0.0 {
        scale3(winding, -1.0)
    } else {
        winding
    };
    if up[2] <= MIN_NORMAL_Z {
        return None;
    }
    let a = facet.corners[0];
    let plane_z = |x: f64, y: f64| a[2] - ((x - a[0]) * up[0] + (y - a[1]) * up[1]) / up[2];
    let (contact, tip) = match shape {
        Shape::Ball => {
            let centre = plane_z(at[0], at[1]) + radius / up[2];
            let contact = [
                at[0] - radius * up[0],
                at[1] - radius * up[1],
                centre - radius * up[2],
            ];
            (contact, centre - radius)
        }
        Shape::Flat => {
            let lean = up[0].hypot(up[1]);
            let reach = if lean > 0.0 { radius / lean } else { 0.0 };
            let (x, y) = (at[0] - reach * up[0], at[1] - reach * up[1]);
            let z = plane_z(x, y);
            ([x, y, z], z)
        }
    };
    let inside = (0..3).all(|i| {
        let from = facet.corners[i];
        let edge = sub3(facet.corners[(i + 1) % 3], from);
        dot3(cross3(edge, sub3(contact, from)), winding) >= -REACH_SLACK_MM * norm3(edge)
    });
    inside.then_some(tip)
}

fn edge_tip_z(a: [f64; 3], b: [f64; 3], shape: Shape, radius: f64, at: [f64; 2]) -> Option<f64> {
    let e = sub3(b, a);
    let length = e[0].hypot(e[1]);
    if length <= REACH_SLACK_MM {
        let near = (at[0] - a[0]).hypot(at[1] - a[1]) <= radius + REACH_SLACK_MM;
        return match shape {
            Shape::Flat if near => Some(a[2].max(b[2])),
            _ => None,
        };
    }
    let u = [e[0] / length, e[1] / length];
    let rel = [at[0] - a[0], at[1] - a[1]];
    let along = rel[0] * u[0] + rel[1] * u[1];
    let across = (rel[0] * u[1] - rel[1] * u[0]).abs();
    if across > radius + REACH_SLACK_MM {
        return None;
    }
    let half = (radius * radius - across * across).max(0.0).sqrt();
    let slope = e[2] / length;
    match shape {
        Shape::Ball => {
            let secant = slope.hypot(1.0);
            let contact = along + half * slope / secant;
            (-REACH_SLACK_MM..=length + REACH_SLACK_MM)
                .contains(&contact)
                .then(|| a[2] + slope * along + half * secant - radius)
        }
        Shape::Flat => {
            let low = (along - half).max(0.0);
            let high = (along + half).min(length);
            (low <= high + REACH_SLACK_MM).then(|| a[2] + (slope * low).max(slope * high))
        }
    }
}

#[cfg(test)]
mod tests;

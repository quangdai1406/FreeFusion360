//! Average sheet thickness estimate for male-tool thermoforming by uniform stretch; all lengths in mm.

use std::collections::{BTreeMap, BTreeSet};

use cadr::brep::{BrepModel, SolidId, TessellationLod, tessellate_solid};
use thiserror::Error;

use crate::dfm::check_watertight;
use crate::error::{SimError, cross3, dot3, norm3, sub3};

const AXIS_TOL: f64 = 1e-9;
const LENGTH_TOL: f64 = 1e-7;
const NORMAL_TOL: f64 = 1e-6;
const SLIVER_TOL: f64 = 1e-12;

/// Which side of the tool the sheet is formed over, as declared by the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormingToolType {
    /// The sheet is stretched over the tool.
    Male,
    /// The sheet is drawn into a cavity; refused by this estimate.
    Female,
}

/// Tool geometry handed to [`estimate_uniform_stretch_thickness`].
#[derive(Debug, Clone, Copy)]
pub enum ThicknessTool<'a> {
    /// A closed B-Rep solid, tessellated at [`TessellationLod::Fine`].
    Solid {
        /// Model that owns the solid.
        model: &'a BrepModel,
        /// The tool body.
        solid: SolidId,
    },
    /// A closed outward-oriented triangle mesh.
    Mesh {
        /// Vertex positions.
        vertices: &'a [[f64; 3]],
        /// Vertex index triplets, counter-clockwise seen from outside.
        triangles: &'a [[usize; 3]],
    },
}

/// Rectangular clamp frame; its plane is the plate and `u_axis x v_axis` points to the tool side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClampFrame {
    /// Centre of the rectangle.
    pub centre: [f64; 3],
    /// Unit in-plane axis along `width`.
    pub u_axis: [f64; 3],
    /// Unit in-plane axis along `height`, perpendicular to `u_axis`.
    pub v_axis: [f64; 3],
    /// Inner size along `u_axis`.
    pub width: f64,
    /// Inner size along `v_axis`.
    pub height: f64,
}

/// What the numbers of a [`UniformStretchEstimate`] stand for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EstimateBasis {
    /// Average estimate, not compared with real formed parts; no local or minimum thickness.
    AverageEstimateNotComparedWithRealParts,
}

/// Average estimate, not compared with real formed parts; it gives no local or minimum thickness.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UniformStretchEstimate {
    /// Always [`EstimateBasis::AverageEstimateNotComparedWithRealParts`].
    pub basis: EstimateBasis,
    /// Frame area, mm^2.
    pub a_sheet: f64,
    /// Area of the tool base on the plate, mm^2.
    pub a_footprint: f64,
    /// Area of all tool faces except the base, mm^2.
    pub a_tool: f64,
    /// `a_tool + a_sheet - a_footprint`, mm^2.
    pub a_formed: f64,
    /// Average thickness `t * a_sheet / a_formed`, mm.
    pub t_avg: f64,
}

/// Why no thickness estimate was made.
#[derive(Debug, Error)]
pub enum ThicknessError {
    /// Sheet thickness, frame size, frame centre or frame axes are unusable.
    #[error("invalid input: {0}")]
    InvalidInput(&'static str),
    /// The mesh is empty, has bad data, is not closed or is not outward oriented.
    #[error("invalid tool mesh: {0}")]
    InvalidMesh(&'static str),
    /// The solid could not be checked or tessellated.
    #[error("tool solid: {0}")]
    Solid(#[from] SimError),
    /// The caller declared a female tool.
    #[error("female tools are not estimated")]
    FemaleTool,
    /// The tool is more than one separate body.
    #[error("more than one separate tool body; webbing is not modelled")]
    MultipleBodies,
    /// The tool goes below the plate or does not rest on it.
    #[error("tool goes below the plate or does not rest on it")]
    NotOnPlate,
    /// A face other than the base points toward the plate.
    #[error("tool has an undercut")]
    Undercut,
    /// The footprint has a through hole.
    #[error("tool footprint has a through hole")]
    ThroughHole,
    /// The footprint is not strictly inside the clamp frame.
    #[error("tool footprint is not strictly inside the clamp frame")]
    OutsideFrame,
}

/// Estimates the average formed thickness `t * A_sheet / A_formed` of a sheet of `thickness`
/// over a male tool; self-intersection of the tool is not checked.
pub fn estimate_uniform_stretch_thickness(
    tool_type: FormingToolType,
    tool: ThicknessTool<'_>,
    frame: &ClampFrame,
    thickness: f64,
) -> Result<UniformStretchEstimate, ThicknessError> {
    let normal = check_inputs(frame, thickness)?;
    if tool_type == FormingToolType::Female {
        return Err(ThicknessError::FemaleTool);
    }
    let tessellated;
    let (vertices, triangles) = match tool {
        ThicknessTool::Solid { model, solid } => {
            check_watertight(model, solid)?;
            tessellated =
                tessellate_solid(model, solid, TessellationLod::Fine).map_err(SimError::from)?;
            (
                tessellated.welded_positions.as_slice(),
                tessellated.welded_triangles.as_slice(),
            )
        }
        ThicknessTool::Mesh {
            vertices,
            triangles,
        } => (vertices, triangles),
    };
    let local: Vec<[f64; 3]> = vertices
        .iter()
        .map(|&p| {
            let rel = sub3(p, frame.centre);
            [
                dot3(rel, frame.u_axis),
                dot3(rel, frame.v_axis),
                dot3(rel, normal),
            ]
        })
        .collect();
    let mesh = Mesh::closed(&local, triangles)?;
    let (a_footprint, a_tool) = mesh.areas(frame)?;
    let a_sheet = frame.width * frame.height;
    let a_formed = a_tool + a_sheet - a_footprint;
    let t_avg = thickness * (a_sheet / a_formed);
    if !(a_formed.is_finite() && t_avg.is_finite() && t_avg > 0.0) {
        return Err(ThicknessError::InvalidInput("sizes out of numeric range"));
    }
    Ok(UniformStretchEstimate {
        basis: EstimateBasis::AverageEstimateNotComparedWithRealParts,
        a_sheet,
        a_footprint,
        a_tool,
        a_formed,
        t_avg,
    })
}

fn check_inputs(frame: &ClampFrame, thickness: f64) -> Result<[f64; 3], ThicknessError> {
    let positive = |x: f64| x.is_finite() && x > 0.0;
    if !positive(thickness) {
        return Err(ThicknessError::InvalidInput("thickness must be > 0"));
    }
    if !positive(frame.width) || !positive(frame.height) {
        return Err(ThicknessError::InvalidInput("frame size must be > 0"));
    }
    if !frame.centre.iter().all(|x| x.is_finite()) {
        return Err(ThicknessError::InvalidInput("frame centre must be finite"));
    }
    let unit = |a: [f64; 3]| (norm3(a) - 1.0).abs() <= AXIS_TOL;
    if !unit(frame.u_axis) || !unit(frame.v_axis) {
        return Err(ThicknessError::InvalidInput("frame axes must be unit"));
    }
    if dot3(frame.u_axis, frame.v_axis).abs() > AXIS_TOL {
        return Err(ThicknessError::InvalidInput(
            "frame axes must be perpendicular",
        ));
    }
    Ok(cross3(frame.u_axis, frame.v_axis))
}

struct Mesh {
    points: Vec<[f64; 3]>,
    triangles: Vec<[usize; 3]>,
    size: f64,
}

impl Mesh {
    fn closed(vertices: &[[f64; 3]], triangles: &[[usize; 3]]) -> Result<Self, ThicknessError> {
        let bad = ThicknessError::InvalidMesh;
        if triangles.is_empty() {
            return Err(bad("mesh is empty"));
        }
        if !vertices.iter().flatten().all(|x| x.is_finite()) {
            return Err(bad("vertex is not finite"));
        }
        if triangles.iter().flatten().any(|&i| i >= vertices.len()) {
            return Err(bad("vertex index out of range"));
        }
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for &i in triangles.iter().flatten() {
            for k in 0..3 {
                lo[k] = lo[k].min(vertices[i][k]);
                hi[k] = hi[k].max(vertices[i][k]);
            }
        }
        let size = norm3(sub3(hi, lo));
        if !(size.is_finite() && size > 0.0) {
            return Err(bad("mesh extent is zero or out of numeric range"));
        }
        let (points, ids) = weld(vertices, size * LENGTH_TOL);
        let triangles: Vec<[usize; 3]> = triangles
            .iter()
            .map(|t| t.map(|i| ids[i]))
            .filter(|[a, b, c]| a != b && b != c && c != a)
            .collect();
        let mesh = Self {
            points,
            triangles,
            size,
        };
        mesh.check_topology()?;
        Ok(mesh)
    }

    fn edges(t: [usize; 3]) -> [(usize, usize); 3] {
        [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]
    }

    fn check_topology(&self) -> Result<(), ThicknessError> {
        let bad = ThicknessError::InvalidMesh;
        let mut owner = BTreeMap::new();
        for (ti, &t) in self.triangles.iter().enumerate() {
            for edge in Self::edges(t) {
                if owner.insert(edge, ti).is_some() {
                    return Err(bad("mesh is not closed and consistently oriented"));
                }
            }
        }
        if owner.is_empty() || owner.keys().any(|&(a, b)| !owner.contains_key(&(b, a))) {
            return Err(bad("mesh is open"));
        }
        let origin = self.points[self.triangles[0][0]];
        let volume: f64 = self
            .triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| sub3(self.points[i], origin));
                dot3(a, cross3(b, c)) / 6.0
            })
            .sum();
        if !(volume.is_finite() && volume > SLIVER_TOL * self.size.powi(3)) {
            return Err(bad("mesh is inward oriented or has no volume"));
        }
        let mut seen = vec![false; self.triangles.len()];
        let mut stack = vec![0];
        seen[0] = true;
        while let Some(ti) = stack.pop() {
            for (a, b) in Self::edges(self.triangles[ti]) {
                if let Some(&next) = owner.get(&(b, a))
                    && !seen[next]
                {
                    seen[next] = true;
                    stack.push(next);
                }
            }
        }
        if seen.contains(&false) {
            return Err(ThicknessError::MultipleBodies);
        }
        Ok(())
    }

    fn areas(&self, frame: &ClampFrame) -> Result<(f64, f64), ThicknessError> {
        let tol = self.size * LENGTH_TOL;
        let used: BTreeSet<usize> = self.triangles.iter().flatten().copied().collect();
        let lowest = used
            .iter()
            .map(|&i| self.points[i][2])
            .fold(f64::INFINITY, f64::min);
        if lowest.abs() > tol {
            return Err(ThicknessError::NotOnPlate);
        }
        let (mut footprint, mut tool) = (0.0, 0.0);
        for t in &self.triangles {
            let [a, b, c] = t.map(|i| self.points[i]);
            let n = cross3(sub3(b, a), sub3(c, a));
            let len = norm3(n);
            let on_plate = [a, b, c].iter().all(|p| p[2].abs() <= tol);
            let sliver = len <= SLIVER_TOL * self.size * self.size;
            if !sliver && n[2] < -NORMAL_TOL * len {
                if !on_plate {
                    return Err(ThicknessError::Undercut);
                }
                footprint += 0.5 * len;
            } else {
                tool += 0.5 * len;
            }
        }
        if footprint <= 0.0 {
            return Err(ThicknessError::NotOnPlate);
        }
        let euler = used.len() as i64 - (self.triangles.len() / 2) as i64;
        if euler != 2 {
            return Err(ThicknessError::ThroughHole);
        }
        let inside = |i: &usize| {
            let p = self.points[*i];
            p[0].abs() < 0.5 * frame.width - tol && p[1].abs() < 0.5 * frame.height - tol
        };
        if !used.iter().all(inside) {
            return Err(ThicknessError::OutsideFrame);
        }
        Ok((footprint, tool))
    }
}

fn weld(vertices: &[[f64; 3]], tol: f64) -> (Vec<[f64; 3]>, Vec<usize>) {
    let mut order: Vec<usize> = (0..vertices.len()).collect();
    order.sort_by(|&a, &b| vertices[a][0].total_cmp(&vertices[b][0]));
    let mut points: Vec<[f64; 3]> = Vec::new();
    let mut ids = vec![0; vertices.len()];
    let mut start = 0;
    for i in order {
        let p = vertices[i];
        while start < points.len() && p[0] - points[start][0] > tol {
            start += 1;
        }
        let found = (start..points.len()).find(|&j| norm3(sub3(points[j], p)) <= tol);
        ids[i] = found.unwrap_or(points.len());
        if found.is_none() {
            points.push(p);
        }
    }
    (points, ids)
}

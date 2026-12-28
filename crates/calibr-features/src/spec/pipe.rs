//! Circular pipe feature specification, validation and CST parsing.

use calibr_model::{BodyId, FeatureDecl, ParameterTable};
use serde::{Deserialize, Serialize};

use crate::error::FeatureError;

use super::parse_helpers::{
    missing_param, opt_deg, opt_dir_vec3, opt_len, opt_len_vec3, target_merge_preference,
};
use super::solid::{FeatureOp, FeatureTargetBody};

const PIPE_PARAMS: [&str; 8] = [
    "start",
    "end",
    "outer_diameter",
    "wall_thickness",
    "arc_center",
    "arc_axis",
    "arc_angle",
    "merge",
];
const MIN_LENGTH_MM: f64 = 1e-6;
const PERPENDICULAR_TOL: f64 = 1e-6;
const MIN_ARC_GAP_MM: f64 = 1e-4;

/// Centre line of a [`PipeSpec`]: one straight segment or one circular arc.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum PipePath {
    /// Straight line from the pipe start to `end_mm`.
    Line {
        /// End point in millimeters.
        end_mm: [f64; 3],
    },
    /// Circular arc from the pipe start, turning right-handed about `axis`.
    Arc {
        /// Arc center in millimeters.
        center_mm: [f64; 3],
        /// Rotation axis direction.
        axis: [f64; 3],
        /// Swept angle in degrees, strictly between 0 and 360.
        angle_deg: f64,
    },
}

/// Circular solid or hollow pipe along a [`PipePath`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PipeSpec {
    /// Start point of the centre line in millimeters.
    pub start_mm: [f64; 3],
    /// Centre line shape.
    pub path: PipePath,
    /// Outer diameter in millimeters.
    pub outer_diameter_mm: f64,
    /// Wall thickness in millimeters; `None` makes a solid rod.
    pub wall_thickness_mm: Option<f64>,
    /// Body creation or merge policy.
    pub target: FeatureTargetBody,
}

fn invalid(message: String) -> FeatureError {
    FeatureError::InvalidParameter(message)
}

fn check_point(name: &str, p: [f64; 3]) -> Result<(), FeatureError> {
    if p.iter().all(|c| c.is_finite()) {
        Ok(())
    } else {
        Err(invalid(format!("pipe `{name}` must be finite, got {p:?}")))
    }
}

fn length(v: [f64; 3]) -> f64 {
    v[0].hypot(v[1]).hypot(v[2])
}

fn offset(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

impl PipeSpec {
    /// Refuses dimensions that do not describe a valid pipe, naming the offending parameter.
    pub fn validate(&self) -> Result<(), FeatureError> {
        let od = self.outer_diameter_mm;
        if !od.is_finite() || od <= 0.0 {
            return Err(invalid(format!(
                "pipe `outer_diameter` must be finite and positive, got {od}"
            )));
        }
        if let Some(wall) = self.wall_thickness_mm
            && !(wall.is_finite() && wall > 0.0 && wall < od / 2.0)
        {
            return Err(invalid(format!(
                "pipe `wall_thickness` must be positive and less than half of outer_diameter {od}, got {wall}"
            )));
        }
        check_point("start", self.start_mm)?;
        match self.path {
            PipePath::Line { end_mm } => {
                check_point("end", end_mm)?;
                let len = length(offset(end_mm, self.start_mm));
                if !(len.is_finite() && len > MIN_LENGTH_MM) {
                    return Err(invalid(format!(
                        "pipe `end` must differ from `start`, got line length {len}"
                    )));
                }
            }
            PipePath::Arc {
                center_mm,
                axis,
                angle_deg,
            } => {
                check_point("arc_center", center_mm)?;
                check_point("arc_axis", axis)?;
                let axis_len = length(axis);
                if !(axis_len.is_finite() && axis_len > MIN_LENGTH_MM) {
                    return Err(invalid(format!(
                        "pipe `arc_axis` must be a non-zero direction, got {axis:?}"
                    )));
                }
                if !(angle_deg.is_finite() && angle_deg > 0.0 && angle_deg < 360.0) {
                    return Err(invalid(format!(
                        "pipe `arc_angle` must be greater than 0 and less than 360 degrees, got {angle_deg}"
                    )));
                }
                let spoke = offset(self.start_mm, center_mm);
                let radius = length(spoke);
                if !(radius.is_finite() && radius > od / 2.0) {
                    return Err(invalid(format!(
                        "pipe `arc_center` gives bend radius {radius}, which must exceed half of outer_diameter {od}"
                    )));
                }
                let cosine = (0..3).map(|i| spoke[i] * axis[i]).sum::<f64>() / (radius * axis_len);
                if cosine.abs() > PERPENDICULAR_TOL {
                    return Err(invalid(
                        "pipe `arc_axis` must be perpendicular to the line from `arc_center` to `start`"
                            .to_string(),
                    ));
                }
                if radius * (360.0 - angle_deg).to_radians() <= MIN_ARC_GAP_MM {
                    return Err(invalid(format!(
                        "pipe `arc_angle` {angle_deg} is too close to 360 degrees to keep the ends apart"
                    )));
                }
            }
        }
        Ok(())
    }
}

pub(super) fn parse_pipe_op(
    decl: &FeatureDecl,
    params: &ParameterTable,
    default_body: BodyId,
) -> Result<FeatureOp, FeatureError> {
    let context = format!("pipe feature {} `{}`", decl.id, decl.name);
    if let Some(key) = decl
        .params
        .keys()
        .find(|key| !PIPE_PARAMS.contains(&key.as_str()))
    {
        return Err(invalid(format!(
            "{context} does not support parameter `{key}`"
        )));
    }
    let named = |key: &str, err: FeatureError| invalid(format!("{context} `{key}`: {err}"));
    let point = |key: &str| opt_len_vec3(decl, params, &[key]).map_err(|e| named(key, e));
    let size = |key: &str| opt_len(decl, params, &[key]).map_err(|e| named(key, e));

    let start_mm = point("start")?.ok_or_else(|| missing_param(decl, "3D point", &["start"]))?;
    let outer_diameter_mm = size("outer_diameter")?
        .ok_or_else(|| missing_param(decl, "length", &["outer_diameter"]))?;
    let wall_thickness_mm = size("wall_thickness")?;
    let end = point("end")?;
    let center = point("arc_center")?;
    let axis = opt_dir_vec3(decl, params, &["arc_axis"]).map_err(|e| named("arc_axis", e))?;
    let angle = opt_deg(decl, params, &["arc_angle"]).map_err(|e| named("arc_angle", e))?;
    let path = match (end, center, axis, angle) {
        (Some(end_mm), None, None, None) => PipePath::Line { end_mm },
        (Some(_), ..) => {
            return Err(invalid(format!(
                "{context} takes `end` or `arc_center`, `arc_axis`, `arc_angle`, not both"
            )));
        }
        (None, None, None, None) => {
            return Err(missing_param(decl, "path", &["end", "arc_center"]));
        }
        (None, center, axis, angle) => PipePath::Arc {
            center_mm: center.ok_or_else(|| missing_param(decl, "3D point", &["arc_center"]))?,
            axis: axis.ok_or_else(|| missing_param(decl, "direction", &["arc_axis"]))?,
            angle_deg: angle.ok_or_else(|| missing_param(decl, "angle", &["arc_angle"]))?,
        },
    };
    let target = match target_merge_preference(decl)? {
        Some(true) => FeatureTargetBody::MergeInto(default_body),
        Some(false) => FeatureTargetBody::NewBody(default_body),
        None => FeatureTargetBody::Auto(default_body),
    };
    let spec = PipeSpec {
        start_mm,
        path,
        outer_diameter_mm,
        wall_thickness_mm,
        target,
    };
    spec.validate()
        .map_err(|err| invalid(format!("{context}: {err}")))?;
    Ok(FeatureOp::Pipe(spec))
}

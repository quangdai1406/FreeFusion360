//! Emboss feature specification, validation and CST parsing.

use calibr_model::{BodyId, FeatureDecl, ParameterTable};
use serde::{Deserialize, Serialize};

use crate::error::FeatureError;

use super::parse_helpers::{missing_param, opt_bool, opt_len, opt_len_vec3, opt_string};
use super::sheet_metal::parse_single_face_selector;
use super::solid::{FaceSelector, FeatureOp};

const EMBOSS_PARAMS: [&str; 8] = [
    "face", "face_tol", "at", "width", "height", "depth", "cut", "merge",
];
/// Smallest and largest patch size (mm) that is accepted.
const SIZE_RANGE_MM: std::ops::RangeInclusive<f64> = 1e-3..=1e6;

/// Rectangular patch wrapped on a cylindrical face, raised or sunk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmbossSpec {
    /// Outward cylindrical face that carries the patch.
    pub face: FaceSelector,
    /// Point on the face at the centre of the patch, in millimeters.
    pub at_mm: [f64; 3],
    /// Arc length of the patch measured on the face, in millimeters.
    pub width_mm: f64,
    /// Length of the patch along the cylinder axis, in millimeters.
    pub height_mm: f64,
    /// Distance that the patch stands out of the face or goes into it, in millimeters.
    pub depth_mm: f64,
    /// Sinks the patch into the face when `true`, raises it when `false`.
    pub sunk: bool,
    /// Body that carries the face.
    pub body: BodyId,
}

fn invalid(message: String) -> FeatureError {
    FeatureError::InvalidParameter(message)
}

impl EmbossSpec {
    /// Refuses sizes and positions that cannot describe a patch, naming the parameter.
    pub fn validate(&self) -> Result<(), FeatureError> {
        for (name, value) in [
            ("width", self.width_mm),
            ("height", self.height_mm),
            ("depth", self.depth_mm),
        ] {
            if !SIZE_RANGE_MM.contains(&value) {
                return Err(invalid(format!(
                    "emboss `{name}` must be from 0.001 to 1000000 mm, got {value}"
                )));
            }
        }
        if !self.at_mm.iter().all(|c| c.abs() <= *SIZE_RANGE_MM.end()) {
            return Err(invalid(format!(
                "emboss `at` must be finite and within 1000000 mm, got {:?}",
                self.at_mm
            )));
        }
        Ok(())
    }
}

pub(super) fn parse_emboss_op(
    decl: &FeatureDecl,
    params: &ParameterTable,
    default_body: BodyId,
) -> Result<FeatureOp, FeatureError> {
    let context = format!("emboss feature {} `{}`", decl.id, decl.name);
    if let Some(key) = decl
        .params
        .keys()
        .find(|key| !EMBOSS_PARAMS.contains(&key.as_str()))
    {
        return Err(invalid(format!(
            "{context} does not support parameter `{key}`"
        )));
    }
    if opt_bool(decl, "merge")? == Some(false) {
        return Err(invalid(format!(
            "{context} is part of the body it sits on; `merge = false` is not supported"
        )));
    }
    let named = |key: &str, err: FeatureError| invalid(format!("{context} `{key}`: {err}"));
    let size = |key: &'static str| {
        opt_len(decl, params, &[key])
            .map_err(|e| named(key, e))?
            .ok_or_else(|| missing_param(decl, "length", &[key]))
    };
    let tolerance = opt_len(decl, params, &["face_tol"])?.unwrap_or(1e-3);
    let raw_face =
        opt_string(decl, "face").ok_or_else(|| missing_param(decl, "face", &["face"]))?;
    let spec = EmbossSpec {
        face: parse_single_face_selector(&raw_face, params, tolerance)
            .map_err(|e| named("face", e))?,
        at_mm: opt_len_vec3(decl, params, &["at"])
            .map_err(|e| named("at", e))?
            .ok_or_else(|| missing_param(decl, "3D point", &["at"]))?,
        width_mm: size("width")?,
        height_mm: size("height")?,
        depth_mm: size("depth")?,
        sunk: opt_bool(decl, "cut")?.unwrap_or(false),
        body: default_body,
    };
    spec.validate()
        .map_err(|err| invalid(format!("{context}: {err}")))?;
    Ok(FeatureOp::Emboss(spec))
}

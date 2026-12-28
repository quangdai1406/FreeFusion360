//! Coil (helical wire) feature specification, validation and CST parsing.

use std::f64::consts::{PI, TAU};

use calibr_model::{BodyId, Dimension, FeatureDecl, ParameterTable};
use serde::{Deserialize, Serialize};

use crate::error::FeatureError;

use super::parse_helpers::{
    missing_param, opt_bool, opt_dir_vec3, opt_len, opt_len_vec3, target_merge_preference,
};
use super::solid::{FeatureOp, FeatureTargetBody};

const COIL_PARAMS: [&str; 8] = [
    "center",
    "axis",
    "coil_diameter",
    "pitch",
    "turns",
    "section_diameter",
    "right_handed",
    "merge",
];
/// Smallest size (mm) and turn count that still describe a wire.
const MIN_SIZE: f64 = 1e-3;
/// Largest size or coordinate (mm) that is accepted.
const MAX_SIZE_MM: f64 = 1e6;
/// Largest number of turns that is accepted.
const MAX_TURNS: f64 = 100.0;
/// Smallest gap (mm) between neighbouring turns.
const MIN_GAP_MM: f64 = 3e-3;

/// Round wire wound as a helix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CoilSpec {
    /// Point on the coil axis in the plane of the start cap, in millimeters.
    pub center_mm: [f64; 3],
    /// Direction in which the coil advances.
    pub axis: [f64; 3],
    /// Diameter of the helix that the wire centre follows, in millimeters.
    pub coil_diameter_mm: f64,
    /// Advance along the axis per turn, in millimeters.
    pub pitch_mm: f64,
    /// Number of turns.
    pub turns: f64,
    /// Wire diameter in millimeters.
    pub section_diameter_mm: f64,
    /// Right-hand winding when `true`.
    pub right_handed: bool,
    /// Body creation or merge policy.
    pub target: FeatureTargetBody,
}

fn invalid(message: String) -> FeatureError {
    FeatureError::InvalidParameter(message)
}

impl CoilSpec {
    /// Distance between the wire centre points that lie `angle` radians of winding apart.
    fn separation(&self, angle: f64) -> f64 {
        let chord = self.coil_diameter_mm * (angle / 2.0).sin().abs();
        chord.hypot(self.pitch_mm * angle / TAU)
    }

    /// Smallest distance between neighbouring turns of the wire centre line, or `None` when the
    /// coil is too short to come back to itself.
    fn closest_approach(&self) -> Option<f64> {
        const STEPS: usize = 4000;
        let end = (TAU * self.turns).min(2.5 * PI);
        if end <= PI {
            return None;
        }
        let step = (end - PI) / STEPS as f64;
        let nearest = (0..=STEPS)
            .map(|i| PI + step * i as f64)
            .min_by(|a, b| self.separation(*a).total_cmp(&self.separation(*b)))?;
        let (mut low, mut high) = ((nearest - step).max(PI), (nearest + step).min(end));
        for _ in 0..60 {
            let third = (high - low) / 3.0;
            if self.separation(low + third) < self.separation(high - third) {
                high -= third;
            } else {
                low += third;
            }
        }
        Some(self.separation(low))
    }

    /// Refuses dimensions that do not describe a valid coil, naming the offending parameter.
    pub fn validate(&self) -> Result<(), FeatureError> {
        for (name, value) in [
            ("coil_diameter", self.coil_diameter_mm),
            ("pitch", self.pitch_mm),
            ("section_diameter", self.section_diameter_mm),
        ] {
            if !(MIN_SIZE..=MAX_SIZE_MM).contains(&value) {
                return Err(invalid(format!(
                    "coil `{name}` must be from {MIN_SIZE} to {MAX_SIZE_MM} mm, got {value}"
                )));
            }
        }
        if !(MIN_SIZE..=MAX_TURNS).contains(&self.turns) {
            return Err(invalid(format!(
                "coil `turns` must be from {MIN_SIZE} to {MAX_TURNS}, got {}",
                self.turns
            )));
        }
        if self.section_diameter_mm >= self.coil_diameter_mm {
            return Err(invalid(format!(
                "coil `section_diameter` must be less than coil_diameter {}, got {}",
                self.coil_diameter_mm, self.section_diameter_mm
            )));
        }
        if !self.center_mm.iter().all(|c| c.abs() <= MAX_SIZE_MM) {
            return Err(invalid(format!(
                "coil `center` must be finite and within {MAX_SIZE_MM} mm, got {:?}",
                self.center_mm
            )));
        }
        let axis_len = self.axis[0].hypot(self.axis[1]).hypot(self.axis[2]);
        if !(axis_len.is_finite() && axis_len > 1e-6) {
            return Err(invalid(format!(
                "coil `axis` must be a non-zero direction, got {:?}",
                self.axis
            )));
        }
        if let Some(distance) = self.closest_approach()
            && distance - self.section_diameter_mm < MIN_GAP_MM
        {
            return Err(invalid(format!(
                "coil `pitch` {} leaves less than {MIN_GAP_MM} mm between turns of section_diameter {}",
                self.pitch_mm, self.section_diameter_mm
            )));
        }
        Ok(())
    }
}

pub(super) fn parse_coil_op(
    decl: &FeatureDecl,
    params: &ParameterTable,
    default_body: BodyId,
) -> Result<FeatureOp, FeatureError> {
    let context = format!("coil feature {} `{}`", decl.id, decl.name);
    if let Some(key) = decl
        .params
        .keys()
        .find(|key| !COIL_PARAMS.contains(&key.as_str()))
    {
        return Err(invalid(format!(
            "{context} does not support parameter `{key}`"
        )));
    }
    let named = |key: &str, err: FeatureError| invalid(format!("{context} `{key}`: {err}"));
    let size = |key: &'static str| {
        opt_len(decl, params, &[key])
            .map_err(|e| named(key, e))?
            .ok_or_else(|| missing_param(decl, "length", &[key]))
    };

    let turns_raw = decl
        .params
        .get("turns")
        .ok_or_else(|| missing_param(decl, "number", &["turns"]))?;
    let turns = params.eval_expr(turns_raw.trim().trim_matches('"'))?;
    if turns.dim != Dimension::DIMENSIONLESS {
        return Err(invalid(format!(
            "{context} `turns` must be a plain number, got {}",
            turns.dim
        )));
    }
    let center_mm = opt_len_vec3(decl, params, &["center"])
        .map_err(|e| named("center", e))?
        .unwrap_or([0.0, 0.0, 0.0]);
    let axis = opt_dir_vec3(decl, params, &["axis"])
        .map_err(|e| named("axis", e))?
        .unwrap_or([0.0, 0.0, 1.0]);
    let target = match target_merge_preference(decl)? {
        Some(true) => FeatureTargetBody::MergeInto(default_body),
        Some(false) => FeatureTargetBody::NewBody(default_body),
        None => FeatureTargetBody::Auto(default_body),
    };
    let spec = CoilSpec {
        center_mm,
        axis,
        coil_diameter_mm: size("coil_diameter")?,
        pitch_mm: size("pitch")?,
        turns: turns.value,
        section_diameter_mm: size("section_diameter")?,
        right_handed: opt_bool(decl, "right_handed")?.unwrap_or(true),
        target,
    };
    spec.validate()
        .map_err(|err| invalid(format!("{context}: {err}")))?;
    Ok(FeatureOp::Coil(spec))
}

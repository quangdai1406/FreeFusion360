//! Uniform scaling about a point, and forming tools scaled up to compensate material shrinkage.

use cadr::brep::{EvolutionHistory, OriginFeature};

use crate::error::FeatureError;

use super::helpers::check_finite3;
use super::solid::KernelSolid;
use super::transform::{KernelTransform, transform_solid};

/// Returns a copy of `part` scaled uniformly by `1 / (1 - shrink_percent / 100)` about
/// `scale_origin_mm`, for male and female tools alike; `shrink_percent` is in percent of the
/// mold size (ASTM D955, `0.5` means 0.5 %) and must be finite and in `[0, 100)`.
pub fn kernel_forming_tool(
    part: &KernelSolid,
    shrink_percent: f64,
    scale_origin_mm: [f64; 3],
    origin: OriginFeature,
) -> Result<(KernelSolid, EvolutionHistory), FeatureError> {
    if !(0.0..100.0).contains(&shrink_percent) {
        return Err(FeatureError::InvalidParameter(format!(
            "shrink_percent must be finite and in [0, 100), got {shrink_percent}"
        )));
    }
    let k = 1.0 / (1.0 - shrink_percent / 100.0);
    kernel_scale(part, k, scale_origin_mm, origin)
}

/// Returns a copy of `solid` scaled uniformly by `factor` (finite and positive) about `center_mm`.
pub fn kernel_scale(
    solid: &KernelSolid,
    factor: f64,
    center_mm: [f64; 3],
    origin: OriginFeature,
) -> Result<(KernelSolid, EvolutionHistory), FeatureError> {
    if !factor.is_finite() || factor <= 0.0 {
        return Err(FeatureError::InvalidParameter(format!(
            "scale factor must be finite and positive, got {factor}"
        )));
    }
    check_finite3(center_mm, "scale center")?;
    let k = factor;
    let [tx, ty, tz] = center_mm.map(|c| c - k * c);
    let xform = KernelTransform::from_matrix([
        [k, 0.0, 0.0, tx],
        [0.0, k, 0.0, ty],
        [0.0, 0.0, k, tz],
        [0.0, 0.0, 0.0, 1.0],
    ])?;
    transform_solid(solid, &xform, origin)
}

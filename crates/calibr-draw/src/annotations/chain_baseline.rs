//! Chain and baseline dimension sets.

use cadr::brep::{BrepModel, EvolutionHistory};
use serde::{Deserialize, Serialize};

use super::find_view;
use crate::anchor::{DrawingAnchor, resolve_anchor};
use crate::error::DrawError;
use crate::view::ProjectedView;

/// Consecutive end-to-end linear chain dimension sharing a common dimension line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChainDimension {
    /// Ordered feature points `[x_mm, y_mm]` (requires at least 2 points).
    pub points_mm: Vec<[f64; 2]>,
    /// Signed offset of the shared dimension line in millimetres perpendicular to the chain axis.
    pub offset_mm: f64,
    /// When `true`, measures horizontal X spans; when `false`, measures vertical Y spans.
    pub horizontal: bool,
    /// Character height in millimetres.
    pub text_height_mm: f64,
    /// When not empty, `points_mm` is computed from these model anchors on every
    /// [`DrawingSheet::update_all_annotations`](super::DrawingSheet::update_all_annotations); a dangling anchor is an error.
    #[serde(default)]
    pub anchors: Vec<DrawingAnchor>,
}

impl ChainDimension {
    /// Returns the span of each consecutive point pair along the measured axis.
    pub fn spans_mm(&self) -> Vec<f64> {
        self.points_mm
            .windows(2)
            .map(|pair| span_along(pair[0], pair[1], self.horizontal))
            .collect()
    }
}

/// Baseline (parallel) dimension set: every dimension starts at the first point and the
/// dimension lines are stacked `spacing_mm` apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BaselineDimension {
    /// Feature points `[x_mm, y_mm]`; the first is the baseline datum (at least 2 points).
    pub points_mm: Vec<[f64; 2]>,
    /// When not empty, `points_mm` is computed from these model anchors on every
    /// [`DrawingSheet::update_all_annotations`](super::DrawingSheet::update_all_annotations); a dangling anchor is an error.
    #[serde(default)]
    pub anchors: Vec<DrawingAnchor>,
    /// Signed offset of the first dimension line in millimetres perpendicular to the axis.
    pub offset_mm: f64,
    /// Step between stacked dimension lines in millimetres (`> 0`).
    pub spacing_mm: f64,
    /// When `true`, measures horizontal X spans; when `false`, measures vertical Y spans.
    pub horizontal: bool,
    /// Character height in millimetres.
    pub text_height_mm: f64,
}

/// One dimension of a [`BaselineDimension`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BaselineSegment {
    /// The baseline datum point.
    pub datum_mm: [f64; 2],
    /// The measured feature point.
    pub feature_mm: [f64; 2],
    /// Coordinate of this dimension line perpendicular to the measured axis.
    pub line_coord_mm: f64,
    /// Measured distance along the axis.
    pub value_mm: f64,
}

impl BaselineDimension {
    /// Checks the point count, spacing, text height and that every value is finite.
    pub fn validate(&self) -> Result<(), DrawError> {
        if self.points_mm.len() < 2 {
            return Err(DrawError::InvalidDimension(
                "baseline dimension requires at least 2 points".to_string(),
            ));
        }
        if !self.spacing_mm.is_finite() || self.spacing_mm <= 0.0 {
            return Err(DrawError::InvalidDimension(
                "baseline dimension spacing_mm must be finite and greater than 0".to_string(),
            ));
        }
        if !self.offset_mm.is_finite()
            || !self.text_height_mm.is_finite()
            || self.text_height_mm <= 0.0
        {
            return Err(DrawError::InvalidDimension(
                "baseline dimension offset_mm and text_height_mm must be finite with text_height_mm > 0"
                    .to_string(),
            ));
        }
        for (idx, pt) in self.points_mm.iter().enumerate() {
            if !pt[0].is_finite() || !pt[1].is_finite() {
                return Err(DrawError::InvalidDimension(format!(
                    "baseline dimension points_mm[{idx}] has non-finite coordinates"
                )));
            }
        }
        Ok(())
    }

    /// Returns one segment per point after the first, with dimension lines stacked by
    /// `spacing_mm`, starting `offset_mm` from the datum.
    pub fn segments(&self) -> Result<Vec<BaselineSegment>, DrawError> {
        self.validate()?;
        let datum = self.points_mm[0];
        let base = if self.horizontal { datum[1] } else { datum[0] } + self.offset_mm;
        Ok(self.points_mm[1..]
            .iter()
            .enumerate()
            .map(|(idx, &feature)| BaselineSegment {
                datum_mm: datum,
                feature_mm: feature,
                line_coord_mm: base + idx as f64 * self.spacing_mm,
                value_mm: span_along(datum, feature, self.horizontal),
            })
            .collect())
    }
}

fn span_along(a: [f64; 2], b: [f64; 2], horizontal: bool) -> f64 {
    if horizontal {
        (b[0] - a[0]).abs()
    } else {
        (b[1] - a[1]).abs()
    }
}

pub(super) fn resolve_anchor_points(
    anchors: &[DrawingAnchor],
    views: &[ProjectedView],
    model: &BrepModel,
    history: &[EvolutionHistory],
) -> Result<Vec<[f64; 2]>, DrawError> {
    if anchors.len() < 2 {
        return Err(DrawError::InvalidDimension(
            "a dimension with anchors requires at least 2 anchors".to_string(),
        ));
    }
    anchors
        .iter()
        .map(|anchor| {
            let view = find_view(views, anchor.view_id)?;
            Ok(resolve_anchor(anchor, model, history, view)?.point_2d)
        })
        .collect()
}

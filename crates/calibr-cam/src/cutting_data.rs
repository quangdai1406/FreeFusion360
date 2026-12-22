//! Feeds and speeds advice from tool maker table rows. The table holds no built-in data: every
//! row comes from the caller with its source. No matching row gives [`CuttingAdvice::NoData`].

use crate::error::{CamError, check_finite};
use crate::tools::{ToolKind, ToolSpec};

/// One tool maker table row: a cutting speed and a feed per tooth for a tool kind, a material
/// and a diameter range.
#[derive(Debug, Clone, PartialEq)]
pub struct CuttingDataRow {
    /// Where the row comes from (catalog name, edition and page).
    pub source: String,
    /// Tool kind the row applies to.
    pub tool_kind: ToolKind,
    /// Material name, matched exactly.
    pub material: String,
    /// Lowest and highest tool diameter in millimeters, both inclusive.
    pub diameter_range_mm: (f64, f64),
    /// Cutting speed in meters per minute.
    pub vc_m_min: f64,
    /// Feed per tooth in millimeters.
    pub fz_mm: f64,
}

/// A set of [`CuttingDataRow`]s.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CuttingDataTable {
    /// Table rows.
    pub rows: Vec<CuttingDataRow>,
}

/// Advice for one tool and material. It is shown to the user and never written to a tool
/// without the user's confirmation.
#[derive(Debug, Clone, PartialEq)]
pub enum CuttingAdvice {
    /// Spindle speed and feed computed from the matching row.
    Advice {
        /// Spindle speed in revolutions per minute.
        rpm: f64,
        /// Cutting feed in millimeters per minute.
        feed_mm_min: f64,
        /// Source text of the row used.
        source: String,
    },
    /// No row matches the tool kind, material and diameter.
    NoData,
}

/// Looks up the row for `tool` and `material` and computes `rpm = vc * 1000 / (PI * D)` and
/// `feed = rpm * flutes * fz`. Returns [`CuttingAdvice::NoData`] when no row matches. Two
/// matching rows are an error, because choosing one would be a guess.
pub fn advise(
    table: &CuttingDataTable,
    tool: &ToolSpec,
    flutes: u32,
    material: &str,
) -> Result<CuttingAdvice, CamError> {
    if flutes == 0 {
        return Err(CamError::InvalidParameter(
            "flute count must be at least 1".to_string(),
        ));
    }
    check_finite(tool.diameter_mm, "tool.diameter_mm")?;
    let mut matches = table.rows.iter().filter(|row| {
        row.tool_kind == tool.kind
            && row.material == material
            && row.diameter_range_mm.0 <= tool.diameter_mm
            && tool.diameter_mm <= row.diameter_range_mm.1
    });
    let Some(row) = matches.next() else {
        return Ok(CuttingAdvice::NoData);
    };
    if let Some(other) = matches.next() {
        return Err(CamError::InvalidParameter(format!(
            "two table rows match {:?} {material} dia {} mm: '{}' and '{}'",
            tool.kind, tool.diameter_mm, row.source, other.source
        )));
    }
    check_finite(row.vc_m_min, "row.vc_m_min")?;
    check_finite(row.fz_mm, "row.fz_mm")?;
    if row.vc_m_min <= 0.0 || row.fz_mm <= 0.0 || tool.diameter_mm <= 0.0 {
        return Err(CamError::InvalidParameter(format!(
            "row '{}' and the tool need positive cutting speed, feed per tooth and diameter",
            row.source
        )));
    }
    let rpm = row.vc_m_min * 1000.0 / (std::f64::consts::PI * tool.diameter_mm);
    let feed_mm_min = rpm * f64::from(flutes) * row.fz_mm;
    Ok(CuttingAdvice::Advice {
        rpm,
        feed_mm_min,
        source: row.source.clone(),
    })
}

/// Lowers advice to `max_rpm`, keeping the feed per tooth, so the feed drops with the speed.
pub fn limit_spindle(advice: CuttingAdvice, max_rpm: f64) -> Result<CuttingAdvice, CamError> {
    if !max_rpm.is_finite() || max_rpm <= 0.0 {
        return Err(CamError::InvalidParameter(
            "maximum spindle speed must be a positive number".to_string(),
        ));
    }
    Ok(match advice {
        CuttingAdvice::Advice {
            rpm,
            feed_mm_min,
            source,
        } if rpm > max_rpm => CuttingAdvice::Advice {
            rpm: max_rpm,
            feed_mm_min: feed_mm_min * max_rpm / rpm,
            source,
        },
        unchanged => unchanged,
    })
}

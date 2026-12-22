//! Cutting tool definitions, work coordinate systems (WCS), and raw stock models.

use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

use crate::error::{
    CamError, check_finite, check_non_negative, check_positive, check_vec3_finite, normalize3,
};

/// Standard drill point half-angle in degrees (118 deg included point angle).
const DRILL_POINT_HALF_ANGLE_DEG: f64 = 59.0;

/// Supported cutting tool geometry families.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ToolKind {
    /// Square-shoulder flat endmill (`corner_radius_mm == 0`).
    FlatEndMill,
    /// Hemispherical ball-nose endmill (`corner_radius_mm == diameter_mm / 2`).
    BallEndMill,
    /// Toroidal corner-radius bull-nose endmill (`0 < corner_radius_mm < diameter_mm / 2`).
    BullNoseEndMill,
    /// Conical-tip twist drill (118-degree included point angle).
    TwistDrill,
    /// Single-point lathe turning insert with specified nose radius.
    LatheTurningInsert,
    /// Machine tap; requires `thread_pitch_mm`.
    Tap,
    /// Single-profile thread mill; requires `thread_pitch_mm`.
    ThreadMill,
    /// Conical chamfer mill; requires `point_angle_deg`.
    ChamferMill,
    /// Spot drill; requires `point_angle_deg`.
    SpotDrill,
    /// Face mill with an optional corner radius below the cutting radius.
    FaceMill,
    /// Conical engraving tool; requires `point_angle_deg`.
    Engraver,
    /// Single-point boring bar; requires `corner_radius_mm > 0`.
    BoringBar,
    /// Lathe grooving insert (G18 only); requires `insert_width_mm`.
    GroovingInsert,
    /// Lathe threading insert (G18 only); requires `thread_pitch_mm`.
    ThreadingInsert,
}

/// Complete specification of a CNC cutting tool and its nominal cutting conditions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    /// Tool magazine / turret station number (`>= 1`).
    pub id: u32,
    /// Cutting geometry family.
    pub kind: ToolKind,
    /// Cutting diameter in millimeters (`> 0`).
    pub diameter_mm: f64,
    /// Axial flute cutting length in millimeters (`> 0`).
    pub flute_length_mm: f64,
    /// Corner or nose radius in millimeters (`>= 0`).
    pub corner_radius_mm: f64,
    /// Non-cutting cylindrical shank diameter above the flutes in millimeters (`> 0`).
    #[serde(default)]
    pub shank_diameter_mm: f64,
    /// Total tool stickout length from tip to holder nose in millimeters (`>= flute_length_mm`).
    #[serde(default)]
    pub stickout_mm: f64,
    /// Tool holder body outer diameter in millimeters (`>= diameter_mm`).
    pub holder_diameter_mm: f64,
    /// Nominal spindle speed in revolutions per minute (`> 0`).
    pub rpm: f64,
    /// Nominal cutting feed rate in millimeters per minute (`> 0`).
    pub feed_mm_min: f64,
    /// Nominal axial plunge feed rate in millimeters per minute (`> 0`).
    pub plunge_mm_min: f64,
    /// Included point or cone angle in degrees for conical tools (`0 < angle < 180`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point_angle_deg: Option<f64>,
    /// Thread pitch in millimeters for taps, thread mills and threading inserts (`> 0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_pitch_mm: Option<f64>,
    /// Insert width in millimeters for grooving inserts (`> 0`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insert_width_mm: Option<f64>,
}

impl ToolSpec {
    /// Creates a flat endmill with standard holder clearance.
    pub fn flat_endmill(
        id: u32,
        diameter_mm: f64,
        flute_length_mm: f64,
        rpm: f64,
        feed_mm_min: f64,
        plunge_mm_min: f64,
    ) -> Self {
        Self {
            id,
            kind: ToolKind::FlatEndMill,
            diameter_mm,
            flute_length_mm,
            corner_radius_mm: 0.0,
            shank_diameter_mm: diameter_mm,
            stickout_mm: (flute_length_mm * 1.5).max(flute_length_mm + 10.0),
            holder_diameter_mm: (diameter_mm * 2.5).max(20.0),
            rpm,
            feed_mm_min,
            plunge_mm_min,
            point_angle_deg: None,
            thread_pitch_mm: None,
            insert_width_mm: None,
        }
    }

    /// Creates a hemispherical ball endmill (`corner_radius_mm = diameter_mm / 2`).
    pub fn ball_endmill(
        id: u32,
        diameter_mm: f64,
        flute_length_mm: f64,
        rpm: f64,
        feed_mm_min: f64,
        plunge_mm_min: f64,
    ) -> Self {
        Self {
            id,
            kind: ToolKind::BallEndMill,
            diameter_mm,
            flute_length_mm,
            corner_radius_mm: 0.5 * diameter_mm,
            shank_diameter_mm: diameter_mm,
            stickout_mm: (flute_length_mm * 1.5).max(flute_length_mm + 10.0),
            holder_diameter_mm: (diameter_mm * 2.5).max(20.0),
            rpm,
            feed_mm_min,
            plunge_mm_min,
            point_angle_deg: None,
            thread_pitch_mm: None,
            insert_width_mm: None,
        }
    }

    /// Creates a bull-nose (corner-radius) endmill.
    pub fn bull_nose_endmill(
        id: u32,
        diameter_mm: f64,
        flute_length_mm: f64,
        corner_radius_mm: f64,
        rpm: f64,
        feed_mm_min: f64,
        plunge_mm_min: f64,
    ) -> Self {
        Self {
            id,
            kind: ToolKind::BullNoseEndMill,
            diameter_mm,
            flute_length_mm,
            corner_radius_mm,
            shank_diameter_mm: diameter_mm,
            stickout_mm: (flute_length_mm * 1.5).max(flute_length_mm + 10.0),
            holder_diameter_mm: (diameter_mm * 2.5).max(20.0),
            rpm,
            feed_mm_min,
            plunge_mm_min,
            point_angle_deg: None,
            thread_pitch_mm: None,
            insert_width_mm: None,
        }
    }

    /// Creates a twist drill tool specification.
    pub fn twist_drill(
        id: u32,
        diameter_mm: f64,
        flute_length_mm: f64,
        rpm: f64,
        plunge_mm_min: f64,
    ) -> Self {
        Self {
            id,
            kind: ToolKind::TwistDrill,
            diameter_mm,
            flute_length_mm,
            corner_radius_mm: 0.0,
            shank_diameter_mm: diameter_mm,
            stickout_mm: (flute_length_mm * 1.5).max(flute_length_mm + 10.0),
            holder_diameter_mm: (diameter_mm * 2.5).max(16.0),
            rpm,
            feed_mm_min: plunge_mm_min,
            plunge_mm_min,
            point_angle_deg: None,
            thread_pitch_mm: None,
            insert_width_mm: None,
        }
    }

    /// Creates a lathe turning insert tool specification.
    pub fn lathe_insert(id: u32, nose_radius_mm: f64, rpm: f64, feed_mm_min: f64) -> Self {
        Self {
            id,
            kind: ToolKind::LatheTurningInsert,
            diameter_mm: 2.0 * nose_radius_mm,
            flute_length_mm: 12.0,
            corner_radius_mm: nose_radius_mm,
            shank_diameter_mm: 2.0 * nose_radius_mm,
            stickout_mm: 22.0,
            holder_diameter_mm: 20.0,
            rpm,
            feed_mm_min,
            plunge_mm_min: feed_mm_min,
            point_angle_deg: None,
            thread_pitch_mm: None,
            insert_width_mm: None,
        }
    }

    /// Sets the non-cutting shank diameter and total tool stickout length in millimeters.
    #[must_use]
    pub fn with_shank_and_stickout(mut self, shank_diameter_mm: f64, stickout_mm: f64) -> Self {
        self.shank_diameter_mm = shank_diameter_mm;
        self.stickout_mm = stickout_mm;
        self
    }

    /// Sets the tool holder body outer diameter in millimeters.
    #[must_use]
    pub fn with_holder_diameter(mut self, holder_diameter_mm: f64) -> Self {
        self.holder_diameter_mm = holder_diameter_mm;
        self
    }

    /// Cutting radius in millimeters (`0.5 * diameter_mm`).
    pub fn radius_mm(&self) -> f64 {
        0.5 * self.diameter_mm
    }

    /// Checks all tool dimensions, corner radius consistency, and cutting parameters.
    pub fn validate(&self) -> Result<(), CamError> {
        if self.id == 0 {
            return Err(CamError::InvalidParameter(
                "tool id must be >= 1".to_string(),
            ));
        }
        check_positive(self.diameter_mm, "diameter_mm")?;
        check_positive(self.flute_length_mm, "flute_length_mm")?;
        check_non_negative(self.corner_radius_mm, "corner_radius_mm")?;
        check_positive(self.shank_diameter_mm, "shank_diameter_mm")?;
        check_positive(self.stickout_mm, "stickout_mm")?;
        check_positive(self.holder_diameter_mm, "holder_diameter_mm")?;
        check_positive(self.rpm, "rpm")?;
        check_positive(self.feed_mm_min, "feed_mm_min")?;
        check_positive(self.plunge_mm_min, "plunge_mm_min")?;

        let r = self.radius_mm();
        if self.stickout_mm + 1.0e-9 < self.flute_length_mm {
            return Err(CamError::InvalidParameter(format!(
                "stickout_mm ({}) must be >= flute_length_mm ({})",
                self.stickout_mm, self.flute_length_mm
            )));
        }
        if self.holder_diameter_mm + 1.0e-9 < self.diameter_mm {
            return Err(CamError::InvalidParameter(format!(
                "holder_diameter_mm ({}) must be >= diameter_mm ({})",
                self.holder_diameter_mm, self.diameter_mm
            )));
        }

        match self.kind {
            ToolKind::FlatEndMill | ToolKind::TwistDrill => {
                if self.corner_radius_mm > 1.0e-9 {
                    return Err(CamError::InvalidParameter(format!(
                        "{:?} requires corner_radius_mm == 0, got {}",
                        self.kind, self.corner_radius_mm
                    )));
                }
            }
            ToolKind::BallEndMill => {
                if (self.corner_radius_mm - r).abs() > 1.0e-6 {
                    return Err(CamError::InvalidParameter(format!(
                        "BallEndMill requires corner_radius_mm == diameter_mm / 2 ({r}), got {}",
                        self.corner_radius_mm
                    )));
                }
            }
            ToolKind::BullNoseEndMill => {
                if self.corner_radius_mm <= 0.0 || self.corner_radius_mm >= r {
                    return Err(CamError::InvalidParameter(format!(
                        "BullNoseEndMill requires 0 < corner_radius_mm < {r}, got {}",
                        self.corner_radius_mm
                    )));
                }
            }
            ToolKind::LatheTurningInsert | ToolKind::BoringBar => {
                if self.corner_radius_mm <= 0.0 {
                    return Err(CamError::InvalidParameter(format!(
                        "{:?} requires corner_radius_mm > 0, got {}",
                        self.kind, self.corner_radius_mm
                    )));
                }
            }
            ToolKind::Tap | ToolKind::ThreadMill | ToolKind::ThreadingInsert => {
                require_positive_option(self.thread_pitch_mm, self.kind, "thread_pitch_mm")?;
                if self.kind != ToolKind::ThreadingInsert && self.corner_radius_mm > 1.0e-9 {
                    return Err(CamError::InvalidParameter(format!(
                        "{:?} requires corner_radius_mm == 0, got {}",
                        self.kind, self.corner_radius_mm
                    )));
                }
            }
            ToolKind::ChamferMill | ToolKind::SpotDrill | ToolKind::Engraver => {
                let angle =
                    require_positive_option(self.point_angle_deg, self.kind, "point_angle_deg")?;
                if angle >= 180.0 {
                    return Err(CamError::InvalidParameter(format!(
                        "{:?} requires 0 < point_angle_deg < 180, got {angle}",
                        self.kind
                    )));
                }
                if self.corner_radius_mm > 1.0e-9 {
                    return Err(CamError::InvalidParameter(format!(
                        "{:?} requires corner_radius_mm == 0, got {}",
                        self.kind, self.corner_radius_mm
                    )));
                }
                let cone_height = r / (0.5 * angle).to_radians().tan();
                if cone_height > self.flute_length_mm + 1.0e-9 {
                    return Err(CamError::InvalidParameter(format!(
                        "{:?} cone height {cone_height} exceeds flute_length_mm {}",
                        self.kind, self.flute_length_mm
                    )));
                }
            }
            ToolKind::FaceMill => {
                if self.corner_radius_mm >= r {
                    return Err(CamError::InvalidParameter(format!(
                        "FaceMill requires 0 <= corner_radius_mm < {r}, got {}",
                        self.corner_radius_mm
                    )));
                }
            }
            ToolKind::GroovingInsert => {
                require_positive_option(self.insert_width_mm, self.kind, "insert_width_mm")?;
            }
        }
        Ok(())
    }

    /// Returns the axial cutting-surface offset `dz >= 0` above the tool tip at radial distance
    /// `radial_dist_mm` from the tool axis, or `None` if outside the tool cutting radius.
    pub fn tip_z_offset(&self, radial_dist_mm: f64) -> Option<f64> {
        let r_max = self.radius_mm();
        if radial_dist_mm < 0.0 || radial_dist_mm > r_max {
            return None;
        }
        match self.kind {
            ToolKind::FlatEndMill => Some(0.0),
            ToolKind::BallEndMill | ToolKind::LatheTurningInsert | ToolKind::BoringBar => {
                let rad = self.corner_radius_mm;
                let under = (rad * rad - radial_dist_mm * radial_dist_mm).max(0.0);
                Some(rad - under.sqrt())
            }
            ToolKind::BullNoseEndMill | ToolKind::FaceMill => {
                let rc = self.corner_radius_mm;
                let r_flat = (r_max - rc).max(0.0);
                if radial_dist_mm <= r_flat {
                    Some(0.0)
                } else {
                    let dr = radial_dist_mm - r_flat;
                    let under = (rc * rc - dr * dr).max(0.0);
                    Some(rc - under.sqrt())
                }
            }
            ToolKind::TwistDrill => {
                let tan_half = DRILL_POINT_HALF_ANGLE_DEG.to_radians().tan();
                Some(radial_dist_mm / tan_half)
            }
            ToolKind::ChamferMill | ToolKind::SpotDrill | ToolKind::Engraver => {
                let half_angle = 0.5 * self.point_angle_deg?.to_radians();
                Some(radial_dist_mm / half_angle.tan())
            }
            ToolKind::Tap
            | ToolKind::ThreadMill
            | ToolKind::GroovingInsert
            | ToolKind::ThreadingInsert => Some(0.0),
        }
    }
}

fn require_positive_option(
    value: Option<f64>,
    kind: ToolKind,
    name: &str,
) -> Result<f64, CamError> {
    match value {
        Some(v) if v.is_finite() && v > 0.0 => Ok(v),
        Some(v) => Err(CamError::InvalidParameter(format!(
            "{kind:?} requires {name} > 0, got {v}"
        ))),
        None => Err(CamError::InvalidParameter(format!(
            "{kind:?} requires {name}"
        ))),
    }
}

/// Builder for [`ToolSpec`]; unset required values stay `0` and fail validation.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpecBuilder {
    spec: ToolSpec,
    shank_diameter_mm: Option<f64>,
    stickout_mm: Option<f64>,
    holder_diameter_mm: Option<f64>,
}

impl ToolSpec {
    /// Starts a builder for `kind`; no cutting value is defaulted.
    pub fn builder(kind: ToolKind) -> ToolSpecBuilder {
        ToolSpecBuilder {
            spec: ToolSpec {
                id: 0,
                kind,
                diameter_mm: 0.0,
                flute_length_mm: 0.0,
                corner_radius_mm: 0.0,
                shank_diameter_mm: 0.0,
                stickout_mm: 0.0,
                holder_diameter_mm: 0.0,
                rpm: 0.0,
                feed_mm_min: 0.0,
                plunge_mm_min: 0.0,
                point_angle_deg: None,
                thread_pitch_mm: None,
                insert_width_mm: None,
            },
            shank_diameter_mm: None,
            stickout_mm: None,
            holder_diameter_mm: None,
        }
    }
}

impl ToolSpecBuilder {
    /// Sets the magazine or turret station number.
    #[must_use]
    pub fn id(mut self, id: u32) -> Self {
        self.spec.id = id;
        self
    }

    /// Sets the cutting diameter in millimeters.
    #[must_use]
    pub fn diameter_mm(mut self, v: f64) -> Self {
        self.spec.diameter_mm = v;
        self
    }

    /// Sets the flute length in millimeters.
    #[must_use]
    pub fn flute_length_mm(mut self, v: f64) -> Self {
        self.spec.flute_length_mm = v;
        self
    }

    /// Sets the corner or nose radius in millimeters.
    #[must_use]
    pub fn corner_radius_mm(mut self, v: f64) -> Self {
        self.spec.corner_radius_mm = v;
        self
    }

    /// Sets the shank diameter in millimeters; unset uses the cutting diameter.
    #[must_use]
    pub fn shank_diameter_mm(mut self, v: f64) -> Self {
        self.shank_diameter_mm = Some(v);
        self
    }

    /// Sets the stickout in millimeters; unset uses the flat endmill rule.
    #[must_use]
    pub fn stickout_mm(mut self, v: f64) -> Self {
        self.stickout_mm = Some(v);
        self
    }

    /// Sets the holder diameter in millimeters; unset uses the flat endmill rule.
    #[must_use]
    pub fn holder_diameter_mm(mut self, v: f64) -> Self {
        self.holder_diameter_mm = Some(v);
        self
    }

    /// Sets the spindle speed in revolutions per minute.
    #[must_use]
    pub fn rpm(mut self, v: f64) -> Self {
        self.spec.rpm = v;
        self
    }

    /// Sets the cutting feed in millimeters per minute.
    #[must_use]
    pub fn feed_mm_min(mut self, v: f64) -> Self {
        self.spec.feed_mm_min = v;
        self
    }

    /// Sets the plunge feed in millimeters per minute.
    #[must_use]
    pub fn plunge_mm_min(mut self, v: f64) -> Self {
        self.spec.plunge_mm_min = v;
        self
    }

    /// Sets the included point angle in degrees.
    #[must_use]
    pub fn point_angle_deg(mut self, v: f64) -> Self {
        self.spec.point_angle_deg = Some(v);
        self
    }

    /// Sets the thread pitch in millimeters.
    #[must_use]
    pub fn thread_pitch_mm(mut self, v: f64) -> Self {
        self.spec.thread_pitch_mm = Some(v);
        self
    }

    /// Sets the insert width in millimeters.
    #[must_use]
    pub fn insert_width_mm(mut self, v: f64) -> Self {
        self.spec.insert_width_mm = Some(v);
        self
    }

    /// Fills the unset shank, stickout and holder values and checks every rule for the kind.
    pub fn validate(self) -> Result<ToolSpec, CamError> {
        let mut spec = self.spec;
        spec.shank_diameter_mm = self.shank_diameter_mm.unwrap_or(spec.diameter_mm);
        spec.stickout_mm = self
            .stickout_mm
            .unwrap_or_else(|| (spec.flute_length_mm * 1.5).max(spec.flute_length_mm + 10.0));
        spec.holder_diameter_mm = self
            .holder_diameter_mm
            .unwrap_or_else(|| (spec.diameter_mm * 2.5).max(20.0));
        spec.validate()?;
        Ok(spec)
    }
}

/// Standard CNC fixture work coordinate offsets (`G54` through `G59`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum WorkOffset {
    /// Work coordinate system 1 (`G54`).
    G54,
    /// Work coordinate system 2 (`G55`).
    G55,
    /// Work coordinate system 3 (`G56`).
    G56,
    /// Work coordinate system 4 (`G57`).
    G57,
    /// Work coordinate system 5 (`G58`).
    G58,
    /// Work coordinate system 6 (`G59`).
    G59,
}

impl WorkOffset {
    /// Returns the canonical G-code word for this work offset.
    pub fn gcode(self) -> &'static str {
        match self {
            Self::G54 => "G54",
            Self::G55 => "G55",
            Self::G56 => "G56",
            Self::G57 => "G57",
            Self::G58 => "G58",
            Self::G59 => "G59",
        }
    }
}

/// Work coordinate system (WCS) datum defining part zero relative to machine coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WorkCoordinateSystem {
    /// Active controller work offset register (`G54`..`G59`).
    pub offset: WorkOffset,
    /// Origin `[x, y, z]` in millimeters.
    pub origin_mm: [f64; 3],
    /// Orientation angles `[rx, ry, rz]` in degrees.
    pub orientation_deg: [f64; 3],
}

impl Default for WorkCoordinateSystem {
    fn default() -> Self {
        Self {
            offset: WorkOffset::G54,
            origin_mm: [0.0, 0.0, 0.0],
            orientation_deg: [0.0, 0.0, 0.0],
        }
    }
}

impl WorkCoordinateSystem {
    /// Checks that WCS origin and orientation components are finite.
    pub fn validate(&self) -> Result<(), CamError> {
        check_vec3_finite(self.origin_mm, "wcs.origin_mm")?;
        check_vec3_finite(self.orientation_deg, "wcs.orientation_deg")?;
        Ok(())
    }
}

/// Raw workpiece stock geometry prior to machining.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum StockSpec {
    /// Axis-aligned rectangular billet bounded by `[min_mm, max_mm]`.
    BoxStock {
        /// Minimum corner `[x_min, y_min, z_min]` in millimeters.
        min_mm: [f64; 3],
        /// Maximum corner `[x_max, y_max, z_max]` in millimeters.
        max_mm: [f64; 3],
    },
    /// Right circular cylinder billet.
    CylinderStock {
        /// Base center `[x, y, z]` in millimeters.
        center_mm: [f64; 3],
        /// Outer radius in millimeters (`> 0`).
        radius_mm: f64,
        /// Axial length in millimeters (`> 0`).
        height_mm: f64,
        /// Cylinder axis direction vector (normalized internally).
        axis: [f64; 3],
    },
}

impl StockSpec {
    /// Checks stock dimensions and finiteness.
    pub fn validate(&self) -> Result<(), CamError> {
        match *self {
            Self::BoxStock { min_mm, max_mm } => {
                check_vec3_finite(min_mm, "stock.min_mm")?;
                check_vec3_finite(max_mm, "stock.max_mm")?;
                for axis in 0..3 {
                    if max_mm[axis] <= min_mm[axis] {
                        return Err(CamError::InvalidParameter(format!(
                            "BoxStock max_mm[{axis}] ({}) must exceed min_mm[{axis}] ({})",
                            max_mm[axis], min_mm[axis]
                        )));
                    }
                }
                Ok(())
            }
            Self::CylinderStock {
                center_mm,
                radius_mm,
                height_mm,
                axis,
            } => {
                check_vec3_finite(center_mm, "stock.center_mm")?;
                check_positive(radius_mm, "stock.radius_mm")?;
                check_positive(height_mm, "stock.height_mm")?;
                let _ = normalize3(axis, "stock.axis")?;
                Ok(())
            }
        }
    }

    /// Returns the axis-aligned bounding box `(min_mm, max_mm)` enclosing the stock.
    pub fn bounds_mm(&self) -> Result<([f64; 3], [f64; 3]), CamError> {
        self.validate()?;
        match *self {
            Self::BoxStock { min_mm, max_mm } => Ok((min_mm, max_mm)),
            Self::CylinderStock {
                center_mm,
                radius_mm,
                height_mm,
                axis,
            } => {
                let u = normalize3(axis, "stock.axis")?;
                let top = [
                    center_mm[0] + u[0] * height_mm,
                    center_mm[1] + u[1] * height_mm,
                    center_mm[2] + u[2] * height_mm,
                ];
                let mut bmin = [0.0_f64; 3];
                let mut bmax = [0.0_f64; 3];
                for i in 0..3 {
                    let radial_ext = radius_mm * (1.0 - u[i] * u[i]).max(0.0).sqrt();
                    bmin[i] = center_mm[i].min(top[i]) - radial_ext;
                    bmax[i] = center_mm[i].max(top[i]) + radial_ext;
                    check_finite(bmin[i], "stock.bmin")?;
                    check_finite(bmax[i], "stock.bmax")?;
                }
                Ok((bmin, bmax))
            }
        }
    }

    /// Returns the exact analytical stock volume in cubic millimeters.
    pub fn volume_mm3(&self) -> Result<f64, CamError> {
        self.validate()?;
        match *self {
            Self::BoxStock { min_mm, max_mm } => {
                let dx = max_mm[0] - min_mm[0];
                let dy = max_mm[1] - min_mm[1];
                let dz = max_mm[2] - min_mm[2];
                Ok(dx * dy * dz)
            }
            Self::CylinderStock {
                radius_mm,
                height_mm,
                ..
            } => Ok(PI * radius_mm * radius_mm * height_mm),
        }
    }
}

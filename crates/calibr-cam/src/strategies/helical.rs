use crate::error::{CamError, check_finite, check_positive};
use crate::toolpath::{OperationKind, ToolMove, ToolpathOperation, Z_AXIS, compute_z_levels};
use crate::tools::{ToolKind, ToolSpec};

use super::{check_heights, line, operation, rapid, require_kind};

/// Parameters for a round hole or internal thread.
#[derive(Debug, Clone, PartialEq)]
pub struct HelicalConfig {
    /// Operation name.
    pub name: String,
    /// Hole centre.
    pub center_xy: [f64; 2],
    /// Finished hole diameter, or thread major diameter.
    pub diameter_mm: f64,
    /// Hole top Z.
    pub top_z_mm: f64,
    /// Hole floor Z.
    pub bottom_z_mm: f64,
    /// Depth per turn (bore), depth per level (circular) or thread pitch.
    pub pitch_mm: f64,
    /// Rapid height above the stock.
    pub safe_z_mm: f64,
}

struct Circle {
    cx: f64,
    cy: f64,
    radius: f64,
    feed: f64,
}

impl Circle {
    fn arc(&self, x: f64, y: f64, z: f64, offset: [f64; 2]) -> ToolMove {
        ToolMove::ArcCcw {
            target: [x, y, z],
            center_offset: offset,
            feed_mm_min: self.feed,
            axis: Z_AXIS,
        }
    }

    fn lead_in(&self, z: f64) -> ToolMove {
        self.arc(self.cx + self.radius, self.cy, z, [0.5 * self.radius, 0.0])
    }

    fn lead_out(&self, z: f64) -> ToolMove {
        self.arc(self.cx, self.cy, z, [-0.5 * self.radius, 0.0])
    }

    fn turn(&self, mid_z: f64, end_z: f64) -> [ToolMove; 2] {
        [
            self.arc(self.cx - self.radius, self.cy, mid_z, [-self.radius, 0.0]),
            self.arc(self.cx + self.radius, self.cy, end_z, [self.radius, 0.0]),
        ]
    }
}

fn circle(strategy: &str, tool: &ToolSpec, cfg: &HelicalConfig) -> Result<Circle, CamError> {
    check_heights(strategy, cfg.top_z_mm, cfg.bottom_z_mm, cfg.safe_z_mm)?;
    check_finite(cfg.center_xy[0], "helical.center_x")?;
    check_finite(cfg.center_xy[1], "helical.center_y")?;
    check_positive(cfg.diameter_mm, "helical.diameter_mm")?;
    check_positive(cfg.pitch_mm, "helical.pitch_mm")?;
    if tool.diameter_mm >= cfg.diameter_mm {
        return Err(CamError::InvalidParameter(format!(
            "{strategy} tool diameter ({}) must be smaller than the hole ({})",
            tool.diameter_mm, cfg.diameter_mm
        )));
    }
    Ok(Circle {
        cx: cfg.center_xy[0],
        cy: cfg.center_xy[1],
        radius: 0.5 * (cfg.diameter_mm - tool.diameter_mm),
        feed: tool.feed_mm_min,
    })
}

fn require_no_core(strategy: &str, tool: &ToolSpec, circle: &Circle) -> Result<(), CamError> {
    if circle.radius > tool.radius_mm() {
        return Err(CamError::InvalidParameter(format!(
            "{strategy} with a {} mm tool would leave a loose core; use at least half the hole diameter",
            tool.diameter_mm
        )));
    }
    Ok(())
}

/// Bores a hole with a counterclockwise helix and a full turn at the floor.
pub fn generate_bore(tool: &ToolSpec, cfg: &HelicalConfig) -> Result<ToolpathOperation, CamError> {
    require_kind(tool, "bore", &[ToolKind::FlatEndMill])?;
    let c = circle("bore", tool, cfg)?;
    require_no_core("bore", tool, &c)?;
    let mut moves = vec![
        rapid(c.cx, c.cy, cfg.safe_z_mm),
        line(c.cx, c.cy, cfg.top_z_mm, tool.plunge_mm_min),
        c.lead_in(cfg.top_z_mm),
    ];
    let mut z = cfg.top_z_mm;
    while z > cfg.bottom_z_mm {
        let end = (z - cfg.pitch_mm).max(cfg.bottom_z_mm);
        moves.extend(c.turn(0.5 * (z + end), end));
        z = end;
    }
    moves.extend(c.turn(z, z));
    moves.push(c.lead_out(z));
    moves.push(rapid(c.cx, c.cy, cfg.safe_z_mm));
    operation(&cfg.name, OperationKind::Bore, tool, cfg.safe_z_mm, moves)
}

/// Cuts a hole with one full counterclockwise circle at each depth level.
pub fn generate_circular(
    tool: &ToolSpec,
    cfg: &HelicalConfig,
) -> Result<ToolpathOperation, CamError> {
    require_kind(tool, "circular", &[ToolKind::FlatEndMill])?;
    let c = circle("circular", tool, cfg)?;
    require_no_core("circular", tool, &c)?;
    let mut moves = vec![rapid(c.cx, c.cy, cfg.safe_z_mm)];
    for z in compute_z_levels(cfg.top_z_mm, cfg.bottom_z_mm, cfg.pitch_mm) {
        moves.push(line(c.cx, c.cy, z, tool.plunge_mm_min));
        moves.push(c.lead_in(z));
        moves.extend(c.turn(z, z));
        moves.push(c.lead_out(z));
    }
    moves.push(rapid(c.cx, c.cy, cfg.safe_z_mm));
    operation(
        &cfg.name,
        OperationKind::Circular,
        tool,
        cfg.safe_z_mm,
        moves,
    )
}

/// Mills a right-hand internal thread upward with a single-point thread mill in a pre-bored hole.
pub fn generate_thread_mill(
    tool: &ToolSpec,
    cfg: &HelicalConfig,
) -> Result<ToolpathOperation, CamError> {
    require_kind(tool, "thread mill", &[ToolKind::ThreadMill])?;
    let c = circle("thread mill", tool, cfg)?;
    if tool
        .thread_pitch_mm
        .is_none_or(|pitch| (pitch - cfg.pitch_mm).abs() > 1.0e-9)
    {
        return Err(CamError::InvalidParameter(format!(
            "thread mill pitch {:?} does not match the requested pitch {}",
            tool.thread_pitch_mm, cfg.pitch_mm
        )));
    }
    let mut moves = vec![
        rapid(c.cx, c.cy, cfg.safe_z_mm),
        line(c.cx, c.cy, cfg.bottom_z_mm, tool.plunge_mm_min),
        c.lead_in(cfg.bottom_z_mm),
    ];
    let turns = ((cfg.top_z_mm - cfg.bottom_z_mm) / cfg.pitch_mm).ceil() as usize;
    let mut z = cfg.bottom_z_mm;
    for _ in 0..turns {
        moves.extend(c.turn(z + 0.5 * cfg.pitch_mm, z + cfg.pitch_mm));
        z += cfg.pitch_mm;
    }
    if z >= cfg.safe_z_mm {
        return Err(CamError::InvalidParameter(format!(
            "thread mill safe_z_mm ({}) must be above the last turn ({z})",
            cfg.safe_z_mm
        )));
    }
    moves.push(c.lead_out(z));
    moves.push(rapid(c.cx, c.cy, cfg.safe_z_mm));
    operation(
        &cfg.name,
        OperationKind::ThreadMill,
        tool,
        cfg.safe_z_mm,
        moves,
    )
}

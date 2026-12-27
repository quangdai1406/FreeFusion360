//! Setup sheet data and NC program grouping for a [`CamProgram`].

use std::collections::BTreeSet;

use crate::error::CamError;
use crate::rapid::rapid_refusal_lines;
use crate::safety::{GateResult, SafetyGateReport};
use crate::toolpath::{CamProgram, MachiningPlane, NcProgramGroup, OperationKind, ToolMove};
use crate::tools::{StockSpec, ToolSpec, WorkCoordinateSystem};

/// The three manual gates as unsigned lines. Software never marks them done.
pub const MANUAL_GATE_LINES: [&str; 3] = [
    "Gate 4: second simulator run. Signed: ____________ Date: __________",
    "Gate 5: air cut above the part, single block, reduced rapid override. Signed: ____________ Date: __________",
    "Gate 6: first cut by a trained operator under the shop's safety procedure. Signed: ____________ Date: __________",
];

/// One operation row of a [`SetupSheet`].
#[derive(Debug, Clone, PartialEq)]
pub struct SetupSheetOp {
    /// Operation label.
    pub name: String,
    /// Operation category.
    pub kind: OperationKind,
    /// Tool id used by the operation.
    pub tool_id: u32,
    /// Spindle speed in revolutions per minute.
    pub rpm: f64,
    /// Lowest and highest programmed feed in mm/min, or `None` when the operation has no feed move.
    pub feed_range_mm_min: Option<(f64, f64)>,
    /// Cutting time in seconds at the programmed feeds. Rapids and tool changes are not counted.
    /// `None` when the operation has arcs in the G18 plane, whose sweep direction is not modelled.
    pub cut_time_s: Option<f64>,
}

/// Setup sheet data for one program.
#[derive(Debug, Clone, PartialEq)]
pub struct SetupSheet {
    /// Program title.
    pub program: String,
    /// Work coordinate system.
    pub wcs: WorkCoordinateSystem,
    /// Stock geometry.
    pub stock: StockSpec,
    /// One entry per tool id, in first-use order.
    pub tools: Vec<ToolSpec>,
    /// One row per operation, in run order.
    pub operations: Vec<SetupSheetOp>,
    /// Gates 4 to 6 as unsigned lines.
    pub manual_gates: [&'static str; 3],
    /// Result of the software gates.
    pub safety: SafetyGateReport,
}

impl SetupSheet {
    /// Renders the sheet as plain text with fixed wording. It lists the tools, the operations,
    /// the software gate results and the three unsigned manual gate lines.
    pub fn to_text(&self) -> String {
        let mut lines: Vec<String> = Vec::new();
        lines.push(format!("SETUP SHEET: {}", self.program));
        lines.push(format!(
            "Work offset: {} (origin {:.3} {:.3} {:.3} mm)",
            self.wcs.offset.gcode(),
            self.wcs.origin_mm[0],
            self.wcs.origin_mm[1],
            self.wcs.origin_mm[2]
        ));
        lines.push(stock_line(&self.stock));
        lines.push(String::new());
        lines.push("TOOLS (first use first)".to_string());
        for tool in &self.tools {
            lines.push(format!(
                "  T{:02} {:?} dia {:.3} mm, flute {:.3} mm, stickout {:.3} mm, holder dia {:.3} mm, {:.0} rpm",
                tool.id,
                tool.kind,
                tool.diameter_mm,
                tool.flute_length_mm,
                tool.stickout_mm,
                tool.holder_diameter_mm,
                tool.rpm
            ));
        }
        lines.push(String::new());
        lines.push("OPERATIONS".to_string());
        for (idx, op) in self.operations.iter().enumerate() {
            let feed = match op.feed_range_mm_min {
                Some((lo, hi)) if (hi - lo).abs() < 1.0e-9 => format!("{lo:.1} mm/min"),
                Some((lo, hi)) => format!("{lo:.1} to {hi:.1} mm/min"),
                None => "no feed move".to_string(),
            };
            let time = match op.cut_time_s {
                Some(seconds) => format!("{seconds:.1} s"),
                None => "not estimated".to_string(),
            };
            lines.push(format!(
                "  {}. {} ({:?}) T{:02}, {:.0} rpm, feed {feed}, cutting time {time}",
                idx + 1,
                op.name,
                op.kind,
                op.tool_id,
                op.rpm
            ));
        }
        lines.push(
            "  Cutting time counts feed moves only. Rapids and tool changes are not counted."
                .to_string(),
        );
        lines.push(String::new());
        lines.push("SOFTWARE GATES".to_string());
        lines.push(format!(
            "  G-code lint: {}",
            gate_text(&self.safety.lint_result)
        ));
        lines.push(format!(
            "  Gouge check: {}",
            gate_text(&self.safety.gouge_result)
        ));
        lines.push(format!(
            "  Uncut material check: {}",
            self.safety.uncut_summary()
        ));
        for (name, result, _) in &self.safety.collisions {
            lines.push(format!("  Collision check, {name}: {}", gate_text(result)));
        }
        for name in &self.safety.flute_overruns {
            lines.push(format!("  Cut deeper than flute length, {name}: FAILED"));
        }
        for line in rapid_refusal_lines(&self.safety.rapid_hits) {
            lines.push(format!("  FAILED: {line}"));
        }
        if self.safety.rapids_unchecked {
            lines.push("  Rapids into stock: NOT CHECKED".to_string());
        }
        lines.push(format!(
            "  All software gates: {}",
            if self.safety.passed {
                "PASSED"
            } else {
                "NOT PASSED"
            }
        ));
        lines.push(String::new());
        lines.push("MANUAL GATES (software cannot sign these)".to_string());
        for line in self.manual_gates {
            lines.push(format!("  {line}"));
        }
        let mut text = lines.join("\n");
        text.push('\n');
        text
    }
}

fn gate_text(result: &GateResult) -> String {
    match result {
        GateResult::Passed => "PASSED".to_string(),
        GateResult::Failed => "FAILED".to_string(),
        GateResult::NotChecked { reason } => format!("NOT CHECKED ({reason})"),
    }
}

fn stock_line(stock: &StockSpec) -> String {
    match stock {
        StockSpec::BoxStock { min_mm, max_mm } => format!(
            "Stock: box {:.3} x {:.3} x {:.3} mm, min corner {:.3} {:.3} {:.3}",
            max_mm[0] - min_mm[0],
            max_mm[1] - min_mm[1],
            max_mm[2] - min_mm[2],
            min_mm[0],
            min_mm[1],
            min_mm[2]
        ),
        other => format!("Stock: {other:?}"),
    }
}

/// Builds the setup sheet data. Fails when one tool id has two different tool specifications.
pub fn build_setup_sheet(
    program: &CamProgram,
    safety: &SafetyGateReport,
) -> Result<SetupSheet, CamError> {
    program.validate()?;
    let mut tools: Vec<ToolSpec> = Vec::new();
    let mut operations = Vec::with_capacity(program.operations.len());
    for op in &program.operations {
        match tools.iter().find(|tool| tool.id == op.tool.id) {
            Some(known) if *known != op.tool => {
                return Err(CamError::InvalidParameter(format!(
                    "tool id {} has two different tool specifications",
                    op.tool.id
                )));
            }
            Some(_) => {}
            None => tools.push(op.tool.clone()),
        }
        operations.push(SetupSheetOp {
            name: op.name.clone(),
            kind: op.kind,
            tool_id: op.tool.id,
            rpm: op.tool.rpm,
            feed_range_mm_min: feed_range(&op.moves),
            cut_time_s: cut_time_s(op.plane, &op.moves),
        });
    }
    Ok(SetupSheet {
        program: program.name.clone(),
        wcs: program.wcs,
        stock: program.stock,
        tools,
        operations,
        manual_gates: MANUAL_GATE_LINES,
        safety: safety.clone(),
    })
}

/// Splits one program into several NC programs. Every operation must be in exactly one group.
pub fn split_into_nc_programs(
    program: &CamProgram,
    groups: &[NcProgramGroup],
) -> Result<Vec<CamProgram>, CamError> {
    program.validate()?;
    if groups.is_empty() {
        return Err(CamError::InvalidParameter(
            "split needs at least one group".to_string(),
        ));
    }
    let mut seen_ops = BTreeSet::new();
    let mut seen_numbers = BTreeSet::new();
    for group in groups {
        if group.operation_indices.is_empty() {
            return Err(CamError::InvalidParameter(format!(
                "group '{}' has no operations",
                group.name
            )));
        }
        if !seen_numbers.insert(group.program_number) {
            return Err(CamError::InvalidParameter(format!(
                "program number {} is used by two groups",
                group.program_number
            )));
        }
        for &idx in &group.operation_indices {
            if idx >= program.operations.len() {
                return Err(CamError::InvalidParameter(format!(
                    "group '{}' names operation {idx}, but the program has {}",
                    group.name,
                    program.operations.len()
                )));
            }
            if !seen_ops.insert(idx) {
                return Err(CamError::InvalidParameter(format!(
                    "operation {idx} is in two groups"
                )));
            }
        }
    }
    if let Some(missing) = (0..program.operations.len()).find(|idx| !seen_ops.contains(idx)) {
        return Err(CamError::InvalidParameter(format!(
            "operation {missing} is in no group"
        )));
    }
    Ok(groups
        .iter()
        .map(|group| CamProgram {
            program_number: group.program_number,
            name: group.name.clone(),
            wcs: program.wcs,
            stock: program.stock,
            operations: group
                .operation_indices
                .iter()
                .map(|&idx| program.operations[idx].clone())
                .collect(),
        })
        .collect())
}

fn move_feed(mv: &ToolMove) -> Option<f64> {
    match *mv {
        ToolMove::Rapid { .. } => None,
        ToolMove::Linear { feed_mm_min, .. }
        | ToolMove::ArcCw { feed_mm_min, .. }
        | ToolMove::ArcCcw { feed_mm_min, .. }
        | ToolMove::DrillCycle { feed_mm_min, .. } => Some(feed_mm_min),
    }
}

fn feed_range(moves: &[ToolMove]) -> Option<(f64, f64)> {
    moves
        .iter()
        .filter_map(move_feed)
        .fold(None, |acc, feed| match acc {
            None => Some((feed, feed)),
            Some((lo, hi)) => Some((lo.min(feed), hi.max(feed))),
        })
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn xy_arc_length(start: [f64; 3], target: [f64; 3], offset: [f64; 2], clockwise: bool) -> f64 {
    let cx = start[0] + offset[0];
    let cy = start[1] + offset[1];
    let radius = offset[0].hypot(offset[1]);
    let a0 = (start[1] - cy).atan2(start[0] - cx);
    let a1 = (target[1] - cy).atan2(target[0] - cx);
    let tau = std::f64::consts::TAU;
    let mut sweep = if clockwise { a0 - a1 } else { a1 - a0 };
    sweep = sweep.rem_euclid(tau);
    if sweep < 1.0e-9 {
        sweep = tau;
    }
    (radius * sweep).hypot(target[2] - start[2])
}

fn cut_time_s(plane: MachiningPlane, moves: &[ToolMove]) -> Option<f64> {
    let mut pos: Option<[f64; 3]> = None;
    let mut seconds = 0.0;
    for mv in moves {
        let target = mv.target();
        let start = pos.unwrap_or(target);
        let length = match *mv {
            ToolMove::Rapid { .. } => 0.0,
            ToolMove::Linear { .. } => dist(start, target),
            ToolMove::ArcCw { center_offset, .. } => {
                if plane != MachiningPlane::Xy {
                    return None;
                }
                xy_arc_length(start, target, center_offset, true)
            }
            ToolMove::ArcCcw { center_offset, .. } => {
                if plane != MachiningPlane::Xy {
                    return None;
                }
                xy_arc_length(start, target, center_offset, false)
            }
            ToolMove::DrillCycle {
                z_bottom,
                retract_z,
                ..
            } => (retract_z - z_bottom).abs(),
        };
        if let Some(feed) = move_feed(mv)
            && feed > 0.0
        {
            seconds += length / feed * 60.0;
        }
        pos = Some(target);
    }
    Some(seconds)
}

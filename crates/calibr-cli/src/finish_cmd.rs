//! `calibr finish`: surface finishing programs that are written only after the safety gates.

use std::path::{Path, PathBuf};

use cadr::brep::TessellationLod;
use calibr::cam::{
    CamProgram, GateResult, GougeReport, RasterFinishConfig, SafetyGateConfig, SafetyGateReport,
    StockSpec, ToolLibrary, ToolMove, ToolSpec, TriangleSurface, WorkCoordinateSystem,
    add_header_note, gate_resolution_mm, generate_raster_finish, rapid_refusal_lines,
    run_safety_gates,
};
use clap::{Args, Subcommand};
use serde::Serialize;

use crate::commands::{CliError, stem_or_default, write_output_bytes};
use crate::forming_cmd::solid_bodies;
use crate::manufacturing::CliPostDialect;
use crate::step_io;

const MAX_GOUGE_TOL_MM: f64 = 0.05;
const POSTED_STEP_MM: f64 = 0.001;
const SLACK_MM: f64 = 1.0e-6;
const SETUP_NOTE: &str = "NOTE: finishing pass only, needs roughed stock. Vise, clamps and table not checked. Start the machine high for the first G0";

/// Subcommands of `calibr finish`.
#[derive(Debug, Subcommand)]
pub enum FinishCommand {
    /// X raster finishing of roughed stock with a ball or flat end mill; there are no default machining values.
    Raster(RasterArgs),
}

/// Arguments of `calibr finish raster`; lengths are in mm in part coordinates.
#[derive(Debug, Args)]
pub struct RasterArgs {
    /// Input `.calibr`, `.step` or `.stp` part with one body.
    pub input: PathBuf,
    /// Output G-code file.
    #[arg(short, long)]
    pub output: PathBuf,
    /// Tool library file (`*.calibr-tools`).
    #[arg(long)]
    pub tools: PathBuf,
    /// Id of the ball or flat end mill in the library.
    #[arg(long)]
    pub tool_id: u32,
    /// Largest Y distance between passes, at most the tool radius.
    #[arg(long, allow_hyphen_values = true)]
    pub stepover: f64,
    /// Largest X distance between points of a pass.
    #[arg(long, allow_hyphen_values = true)]
    pub step: f64,
    /// Largest gouge depth that the check accepts, above 0 and at most 0.05.
    #[arg(long, allow_hyphen_values = true)]
    pub tolerance: f64,
    /// Lowest tool tip Z, not below the part bottom.
    #[arg(long, allow_hyphen_values = true)]
    pub bottom_z: f64,
    /// Top Z of the stock on the machine, not below the part top; no tool tip may go more than the flute length below it.
    #[arg(long, allow_hyphen_values = true)]
    pub stock_top_z: f64,
    /// Rapid height, at least 0.001 above the stock top.
    #[arg(long, allow_hyphen_values = true)]
    pub safe_z: f64,
    /// Controller dialect of the posted program.
    #[arg(long, value_enum)]
    pub dialect: CliPostDialect,
    /// Emit machine-readable JSON output.
    #[arg(long)]
    pub json: bool,
}

#[derive(Serialize)]
struct RasterReport {
    input: String,
    output: String,
    tool_id: u32,
    tool_diameter_mm: f64,
    total_moves: usize,
    bytes_written: usize,
    safety_gates: &'static str,
    gouge: Option<GougeReport>,
    gouge_cell_mm: f64,
    uncut_material: String,
    notes: Vec<String>,
}

struct Written {
    report: SafetyGateReport,
    notes: Vec<String>,
    bytes: usize,
}

/// Runs one `calibr finish` subcommand and returns its stdout text.
pub(crate) fn cmd_finish(command: FinishCommand) -> Result<String, CliError> {
    match command {
        FinishCommand::Raster(args) => cmd_raster(&args),
    }
}

fn cmd_raster(args: &RasterArgs) -> Result<String, CliError> {
    check_args(args)?;
    let tool = library_tool(&args.tools, args.tool_id)?;
    let eval = solid_bodies(&args.input)?;
    if let Some(reason) = calibr_axp::cam_body_count_refusal(eval.bodies.len()) {
        return Err(CliError::CheckFailed(reason));
    }
    let Some(body) = eval.bodies.values().next() else {
        return Err(CliError::CheckFailed(
            "the part has zero solid bodies".to_string(),
        ));
    };
    let surface = TriangleSurface::from_brep_solid(
        &body.solid.model,
        body.solid.solid,
        TessellationLod::Fine,
    )?;
    let name = if body.name.trim().is_empty() {
        stem_or_default(&args.input)
    } else {
        body.name.clone()
    };
    let (program, cfg) = raster_program(args, &tool, &surface, name)?;
    let written = check_and_write(&program, &surface, &cfg, &args.output)?;

    let report = RasterReport {
        input: args.input.display().to_string(),
        output: args.output.display().to_string(),
        tool_id: tool.id,
        tool_diameter_mm: tool.diameter_mm,
        total_moves: program.total_move_count(),
        bytes_written: written.bytes,
        safety_gates: "lint, gouge, flute length, rapid and collision gates passed",
        gouge_cell_mm: cfg.dexel_resolution_mm,
        uncut_material: written.report.uncut_summary(),
        gouge: written.report.gouge,
        notes: written.notes,
    };
    if args.json {
        return Ok(format!("{}\n", serde_json::to_string_pretty(&report)?));
    }
    Ok(format!(
        concat!(
            "finish raster {} -> {}: tool {} ({:.3} mm), moves={}, bytes={}\n",
            "  safety gates: {}\n",
            "  gouge checked against the part mesh on cells of {:.3} mm\n",
            "  uncut material: {}\n",
            "  {}\n"
        ),
        report.input,
        report.output,
        report.tool_id,
        report.tool_diameter_mm,
        report.total_moves,
        report.bytes_written,
        report.safety_gates,
        report.gouge_cell_mm,
        report.uncut_material,
        SETUP_NOTE,
    ))
}

fn check_args(args: &RasterArgs) -> Result<(), CliError> {
    let invalid = |why: String| Err(CliError::InvalidArgs(why));
    if step_io::is_step_path(&args.output) || step_io::is_calibr_path(&args.output) {
        return invalid(format!(
            "output `{}` is a part file name; give an NC program name",
            args.output.display()
        ));
    }
    if !(args.tolerance > 0.0 && args.tolerance <= MAX_GOUGE_TOL_MM) {
        return invalid(format!(
            "--tolerance must be above 0 and at most {MAX_GOUGE_TOL_MM} mm, got {}",
            args.tolerance
        ));
    }
    for (flag, value) in [
        ("--stock-top-z", args.stock_top_z),
        ("--safe-z", args.safe_z),
    ] {
        if !value.is_finite() {
            return invalid(format!("{flag} must be finite, got {value}"));
        }
    }
    if args.safe_z < args.stock_top_z + POSTED_STEP_MM - SLACK_MM {
        return invalid(format!(
            "--safe-z ({}) must be at least {POSTED_STEP_MM} mm above --stock-top-z ({})",
            args.safe_z, args.stock_top_z
        ));
    }
    Ok(())
}

fn library_tool(path: &Path, id: u32) -> Result<ToolSpec, CliError> {
    let text = std::fs::read_to_string(path).map_err(|source| CliError::Io {
        path: path.display().to_string(),
        source,
    })?;
    ToolLibrary::parse(&text)?
        .get(id)
        .cloned()
        .ok_or_else(|| CliError::InvalidArgs(format!("tool {id} is not in {}", path.display())))
}

fn raster_program(
    args: &RasterArgs,
    tool: &ToolSpec,
    surface: &TriangleSurface,
    name: String,
) -> Result<(CamProgram, SafetyGateConfig), CliError> {
    let (bmin, bmax) = surface.bounds_mm()?;
    if args.stock_top_z < bmax[2] - SLACK_MM {
        return Err(CliError::InvalidArgs(format!(
            "--stock-top-z ({}) is below the part top ({:.3})",
            args.stock_top_z, bmax[2]
        )));
    }
    let operation = generate_raster_finish(
        tool,
        surface,
        &RasterFinishConfig {
            name: "Raster Finish".to_string(),
            stepover_mm: args.stepover,
            step_mm: args.step,
            bottom_z_mm: args.bottom_z,
            safe_z_mm: args.safe_z,
        },
    )?;
    let radius = tool.radius_mm();
    let stock_min = [bmin[0] - radius, bmin[1] - radius, bmin[2]];
    let stock_max = [bmax[0] + radius, bmax[1] + radius, args.stock_top_z];
    let program = CamProgram {
        program_number: 1001,
        name,
        wcs: WorkCoordinateSystem::default(),
        stock: StockSpec::BoxStock {
            min_mm: stock_min,
            max_mm: stock_max,
        },
        operations: vec![operation],
    };
    let cfg = SafetyGateConfig {
        dialect: args.dialect.to_post_dialect(),
        min_rapid_z_mm: args.stock_top_z,
        gouge_tol_mm: args.tolerance,
        collision_tol_mm: 0.0,
        dexel_resolution_mm: gate_resolution_mm(stock_min, stock_max),
        expect_indexed_planes: false,
    };
    Ok((program, cfg))
}

/// The one place where a finishing program is written: every gate runs first.
fn check_and_write(
    program: &CamProgram,
    target: &TriangleSurface,
    cfg: &SafetyGateConfig,
    output: &Path,
) -> Result<Written, CliError> {
    let report = run_safety_gates(program, target, cfg)?;
    let mut failed = refusals(&report);
    failed.extend(below_reach(program)?);
    if !failed.is_empty() {
        return Err(CliError::CheckFailed(format!(
            "safety gates failed, nothing written: {}",
            failed.join("; ")
        )));
    }
    let mut notes = vec![SETUP_NOTE.to_string()];
    match &report.uncut_result {
        GateResult::Passed => {}
        GateResult::Failed => notes.push(report.uncut.as_ref().map_or_else(
            || "WARNING: MATERIAL LEFT UNCUT".to_string(),
            |uncut| {
                format!(
                    "WARNING: MATERIAL LEFT UNCUT, up to {:.3} mm deep, worst at X{:.3} Y{:.3}",
                    uncut.max_depth_mm, uncut.worst_xy_mm[0], uncut.worst_xy_mm[1]
                )
            },
        )),
        GateResult::NotChecked { reason } => {
            notes.push(format!("NOT CHECKED: uncut material, {reason}"));
        }
    }
    let gcode = notes
        .iter()
        .rev()
        .fold(report.gcode.clone(), |gcode, note| {
            add_header_note(&gcode, cfg.dialect, note)
        });
    let bytes = write_output_bytes(output, gcode.as_bytes())?;
    Ok(Written {
        report,
        notes,
        bytes,
    })
}

/// Compares every cutting tip height with the solid stock block, because the sampled flute gate can miss a thin or sloped cut.
fn below_reach(program: &CamProgram) -> Result<Vec<String>, CliError> {
    let (_, stock_max) = program.stock.bounds_mm()?;
    Ok(program
        .operations
        .iter()
        .filter_map(|op| {
            let reach = op.tool.flute_length_mm.min(op.tool.stickout_mm);
            let lowest = op
                .moves
                .iter()
                .filter(|step| !matches!(step, ToolMove::Rapid { .. }))
                .map(|step| step.target()[2])
                .fold(f64::INFINITY, f64::min);
            let depth = stock_max[2] - lowest;
            (depth > reach + SLACK_MM).then(|| {
                format!(
                    "cut deeper than the flute length in '{}': the tool tip goes {depth:.3} mm below --stock-top-z and the tool reaches {reach:.3} mm",
                    op.name
                )
            })
        })
        .collect())
}

/// Every gate result that stops the write; uncut material alone does not.
fn refusals(report: &SafetyGateReport) -> Vec<String> {
    let gate = |name: &str, result: &GateResult| match result {
        GateResult::Passed => None,
        GateResult::Failed => Some(format!("{name} failed")),
        GateResult::NotChecked { reason } => Some(format!("{name} not checked: {reason}")),
    };
    let mut failed: Vec<String> = [
        gate("G-code lint", &report.lint_result),
        gate("gouge", &report.gouge_result),
    ]
    .into_iter()
    .flatten()
    .collect();
    failed.extend(
        report
            .flute_overruns
            .iter()
            .map(|name| format!("cut deeper than the flute length in '{name}'")),
    );
    failed.extend(rapid_refusal_lines(&report.rapid_hits));
    if report.rapids_unchecked {
        failed.push("rapids into stock not checked".to_string());
    }
    failed.extend(
        report
            .collisions
            .iter()
            .filter_map(|(name, result, _)| gate(&format!("collision in '{name}'"), result)),
    );
    failed
}

#[cfg(test)]
mod tests;

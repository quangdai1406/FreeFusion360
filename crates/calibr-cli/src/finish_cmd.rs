//! `calibr finish`: surface finishing programs that are written only after the safety gates.

use std::path::{Path, PathBuf};

use cadr::brep::TessellationLod;
use calibr::cam::{
    CamProgram, GateResult, GougeReport, OperationKind, RasterFinishConfig, SafetyGateConfig,
    SafetyGateReport, StockSpec, ToolLibrary, ToolMove, ToolSpec, ToolpathOperation,
    TriangleSurface, WaterlineConfig, WorkCoordinateSystem, add_header_note, gate_resolution_mm,
    generate_raster_finish, generate_waterline, rapid_refusal_lines, run_safety_gates,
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
const WATERLINE_NOTE: &str = "NOTE: waterline cuts walls only. Flat tops are not finished, and the wall is not fully finished up to one tool radius above the bottom Z";

/// Subcommands of `calibr finish`.
#[derive(Debug, Subcommand)]
pub enum FinishCommand {
    /// X raster finishing of roughed stock with a ball or flat end mill; there are no default machining values.
    Raster(RasterArgs),
    /// Constant-Z wall finishing of one convex boss with a ball end mill; there are no default machining values.
    Waterline(WaterlineArgs),
}

impl FinishCommand {
    /// Each file the command reads, paired with the file it writes.
    pub(crate) fn input_output_pairs(&self) -> [(&Path, &Path); 2] {
        let (input, tools, output) = match self {
            Self::Raster(args) => (&args.input, &args.tools, &args.output),
            Self::Waterline(args) => (&args.input, &args.tools, &args.output),
        };
        [(input, output), (tools, output)]
    }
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

/// Arguments of `calibr finish waterline`; lengths are in mm in part coordinates.
#[derive(Debug, Args)]
pub struct WaterlineArgs {
    /// Input `.calibr`, `.step` or `.stp` part with one convex body.
    pub input: PathBuf,
    /// Output G-code file.
    #[arg(short, long)]
    pub output: PathBuf,
    /// Tool library file (`*.calibr-tools`).
    #[arg(long)]
    pub tools: PathBuf,
    /// Id of the ball end mill in the library.
    #[arg(long)]
    pub tool_id: u32,
    /// Distance between tool tip levels.
    #[arg(long, allow_hyphen_values = true)]
    pub stepdown: f64,
    /// Largest distance the path may stray outward from the true offset curve.
    #[arg(long, allow_hyphen_values = true)]
    pub chord_tol: f64,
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
struct FinishReport {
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
        FinishCommand::Waterline(args) => cmd_waterline(&args),
    }
}

fn cmd_raster(args: &RasterArgs) -> Result<String, CliError> {
    check_args(&args.output, args.tolerance, args.stock_top_z, args.safe_z)?;
    let tool = library_tool(&args.tools, args.tool_id)?;
    let (surface, name) = load_part(&args.input)?;
    let (program, cfg) = raster_program(args, &tool, &surface, name)?;
    let written = check_and_write(&program, &surface, &cfg, &args.output)?;
    let report = finish_report(&args.input, &args.output, &tool, &program, &cfg, written);
    report_text("raster", report, &program, args.json)
}

fn cmd_waterline(args: &WaterlineArgs) -> Result<String, CliError> {
    check_args(&args.output, args.tolerance, args.stock_top_z, args.safe_z)?;
    let tool = library_tool(&args.tools, args.tool_id)?;
    let (surface, name) = load_part(&args.input)?;
    let (program, cfg) = waterline_program(args, &tool, &surface, name)?;
    let written = check_and_write(&program, &surface, &cfg, &args.output)?;
    let report = finish_report(&args.input, &args.output, &tool, &program, &cfg, written);
    report_text("waterline", report, &program, args.json)
}

fn load_part(input: &Path) -> Result<(TriangleSurface, String), CliError> {
    let eval = solid_bodies(input)?;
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
        stem_or_default(input)
    } else {
        body.name.clone()
    };
    Ok((surface, name))
}

fn finish_report(
    input: &Path,
    output: &Path,
    tool: &ToolSpec,
    program: &CamProgram,
    cfg: &SafetyGateConfig,
    written: Written,
) -> FinishReport {
    FinishReport {
        input: input.display().to_string(),
        output: output.display().to_string(),
        tool_id: tool.id,
        tool_diameter_mm: tool.diameter_mm,
        total_moves: program.total_move_count(),
        bytes_written: written.bytes,
        safety_gates: "lint, gouge, flute length, rapid and collision gates passed",
        gouge_cell_mm: cfg.dexel_resolution_mm,
        uncut_material: written.report.uncut_summary(),
        gouge: written.report.gouge,
        notes: written.notes,
    }
}

fn report_text(
    kind: &str,
    report: FinishReport,
    program: &CamProgram,
    json: bool,
) -> Result<String, CliError> {
    if json {
        return Ok(format!("{}\n", serde_json::to_string_pretty(&report)?));
    }
    let limits: String = limit_notes(program)
        .iter()
        .map(|note| format!("  {note}\n"))
        .collect();
    Ok(format!(
        concat!(
            "finish {} {} -> {}: tool {} ({:.3} mm), moves={}, bytes={}\n",
            "  safety gates: {}\n",
            "  gouge checked against the part mesh on cells of {:.3} mm\n",
            "  uncut material: {}\n",
            "{}"
        ),
        kind,
        report.input,
        report.output,
        report.tool_id,
        report.tool_diameter_mm,
        report.total_moves,
        report.bytes_written,
        report.safety_gates,
        report.gouge_cell_mm,
        report.uncut_material,
        limits,
    ))
}

/// What the gates do not cover, for the program header and the output.
fn limit_notes(program: &CamProgram) -> Vec<&'static str> {
    let mut notes = vec![SETUP_NOTE];
    if program
        .operations
        .iter()
        .any(|op| op.kind == OperationKind::Waterline)
    {
        notes.push(WATERLINE_NOTE);
    }
    notes
}

fn check_args(
    output: &Path,
    tolerance: f64,
    stock_top_z: f64,
    safe_z: f64,
) -> Result<(), CliError> {
    let invalid = |why: String| Err(CliError::InvalidArgs(why));
    if step_io::is_step_path(output) || step_io::is_calibr_path(output) {
        return invalid(format!(
            "output `{}` is a part file name; give an NC program name",
            output.display()
        ));
    }
    if !(tolerance > 0.0 && tolerance <= MAX_GOUGE_TOL_MM) {
        return invalid(format!(
            "--tolerance must be above 0 and at most {MAX_GOUGE_TOL_MM} mm, got {tolerance}"
        ));
    }
    for (flag, value) in [("--stock-top-z", stock_top_z), ("--safe-z", safe_z)] {
        if !value.is_finite() {
            return invalid(format!("{flag} must be finite, got {value}"));
        }
    }
    if safe_z < stock_top_z + POSTED_STEP_MM - SLACK_MM {
        return invalid(format!(
            "--safe-z ({safe_z}) must be at least {POSTED_STEP_MM} mm above --stock-top-z ({stock_top_z})"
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
    let bounds = surface.bounds_mm()?;
    check_stock_top(args.stock_top_z, bounds.1[2])?;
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
    Ok(finishing_program(
        operation,
        name,
        bounds,
        &Setup {
            margin_mm: tool.radius_mm(),
            stock_top_z: args.stock_top_z,
            tolerance: args.tolerance,
            dialect: args.dialect,
        },
    ))
}

fn waterline_program(
    args: &WaterlineArgs,
    tool: &ToolSpec,
    surface: &TriangleSurface,
    name: String,
) -> Result<(CamProgram, SafetyGateConfig), CliError> {
    let bounds = surface.bounds_mm()?;
    check_stock_top(args.stock_top_z, bounds.1[2])?;
    let operation = generate_waterline(
        tool,
        surface,
        &WaterlineConfig {
            name: "Waterline Finish".to_string(),
            top_z_mm: bounds.1[2],
            bottom_z_mm: args.bottom_z,
            stepdown_mm: args.stepdown,
            safe_z_mm: args.safe_z,
            chord_tol_mm: args.chord_tol,
        },
    )?;
    Ok(finishing_program(
        operation,
        name,
        bounds,
        &Setup {
            margin_mm: tool.diameter_mm,
            stock_top_z: args.stock_top_z,
            tolerance: args.tolerance,
            dialect: args.dialect,
        },
    ))
}

fn check_stock_top(stock_top_z: f64, part_top_z: f64) -> Result<(), CliError> {
    if stock_top_z < part_top_z - SLACK_MM {
        return Err(CliError::InvalidArgs(format!(
            "--stock-top-z ({stock_top_z}) is below the part top ({part_top_z:.3})"
        )));
    }
    Ok(())
}

/// Stock and gate values of one finishing run; `margin_mm` is how far the stock block reaches past the part in X and Y.
struct Setup {
    margin_mm: f64,
    stock_top_z: f64,
    tolerance: f64,
    dialect: CliPostDialect,
}

fn finishing_program(
    operation: ToolpathOperation,
    name: String,
    (bmin, bmax): ([f64; 3], [f64; 3]),
    setup: &Setup,
) -> (CamProgram, SafetyGateConfig) {
    let stock_min = [
        bmin[0] - setup.margin_mm,
        bmin[1] - setup.margin_mm,
        bmin[2],
    ];
    let stock_max = [
        bmax[0] + setup.margin_mm,
        bmax[1] + setup.margin_mm,
        setup.stock_top_z,
    ];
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
        dialect: setup.dialect.to_post_dialect(),
        min_rapid_z_mm: setup.stock_top_z,
        gouge_tol_mm: setup.tolerance,
        collision_tol_mm: 0.0,
        dexel_resolution_mm: gate_resolution_mm(stock_min, stock_max),
        expect_indexed_planes: false,
    };
    (program, cfg)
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
    let mut notes: Vec<String> = limit_notes(program)
        .iter()
        .map(|&n| n.to_string())
        .collect();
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

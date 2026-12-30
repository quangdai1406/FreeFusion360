//! `calibr forming`: forming tool scaling, draft check and average sheet thickness estimate.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use cadr::brep::OriginFeature;
use calibr::features::{
    EvaluatorConfig, ImportSolid, PartEvaluation, kernel_forming_tool, save_step, solids_document,
};
use calibr::sim::{
    ClampFrame, FormingToolType, ThicknessTool, estimate_uniform_stretch_thickness,
    forming_draft_check,
};
use clap::{Subcommand, ValueEnum};
use serde::Serialize;

use crate::commands::{CliError, evaluate, read_and_parse, report_warnings, stem_or_default};
use crate::engineering::{DfmFindingSummary, dfm_kind_str};
use crate::step_io;

const ESTIMATE_NOTE: &str = "This is an average estimate not compared with real parts; it gives no local or minimum thickness.";

/// Subcommands of `calibr forming`.
#[derive(Debug, Subcommand)]
pub enum FormingCommand {
    /// Write a forming tool as STEP: every body scaled by `1 / (1 - shrink_percent / 100)`.
    Tool {
        /// Input `.calibr`, `.step` or `.stp` part.
        input: PathBuf,
        /// Output `.step` or `.stp` file.
        output: PathBuf,
        /// Material shrinkage in percent, in `[0, 100)`.
        #[arg(long, allow_hyphen_values = true)]
        shrink_percent: f64,
        /// Point the part is scaled about, `x,y,z` in mm.
        #[arg(long, value_parser = parse_vec3, allow_hyphen_values = true)]
        scale_origin: [f64; 3],
    },
    /// Check the draft of a forming tool against a minimum angle and pull direction.
    Draft {
        /// Input `.calibr`, `.step` or `.stp` tool.
        input: PathBuf,
        /// Minimum draft angle in degrees, in `[0, 90)`.
        #[arg(long, allow_hyphen_values = true)]
        min_draft_deg: f64,
        /// Pull direction, `x,y,z`.
        #[arg(long, value_parser = parse_vec3, allow_hyphen_values = true)]
        pull: [f64; 3],
        /// Emit machine-readable JSON output.
        #[arg(long)]
        json: bool,
    },
    /// Estimate the average formed sheet thickness; not compared with real parts, no local or minimum thickness.
    Thickness {
        /// Input `.calibr`, `.step` or `.stp` tool with one body.
        input: PathBuf,
        /// Which side of the tool the sheet is formed over.
        #[arg(long, value_enum)]
        tool_type: CliToolType,
        /// Sheet thickness before forming, in mm.
        #[arg(long, allow_hyphen_values = true)]
        sheet_thickness_mm: f64,
        /// Centre of the clamp frame on the plate, `x,y,z` in mm.
        #[arg(long, value_parser = parse_vec3, allow_hyphen_values = true)]
        frame_centre: [f64; 3],
        /// Unit axis along the frame width, `x,y,z`.
        #[arg(long, value_parser = parse_vec3, allow_hyphen_values = true)]
        frame_u: [f64; 3],
        /// Unit axis along the frame height, `x,y,z`.
        #[arg(long, value_parser = parse_vec3, allow_hyphen_values = true)]
        frame_v: [f64; 3],
        /// Inner frame width in mm.
        #[arg(long, allow_hyphen_values = true)]
        frame_width_mm: f64,
        /// Inner frame height in mm.
        #[arg(long, allow_hyphen_values = true)]
        frame_height_mm: f64,
        /// Emit machine-readable JSON output.
        #[arg(long)]
        json: bool,
    },
}

/// Tool type accepted by `--tool-type`.
#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum CliToolType {
    /// The sheet is stretched over the tool.
    Male,
    /// The sheet is drawn into a cavity.
    Female,
}

#[derive(Serialize)]
struct DraftBody {
    id: u64,
    name: String,
    passed: bool,
    findings: Vec<DfmFindingSummary>,
}

#[derive(Serialize)]
struct DraftReport {
    input: String,
    passed: bool,
    min_draft_deg: f64,
    pull_direction: [f64; 3],
    total_findings: usize,
    bodies: Vec<DraftBody>,
}

#[derive(Serialize)]
struct ThicknessReport {
    input: String,
    average_thickness_mm: f64,
    sheet_area_mm2: f64,
    footprint_area_mm2: f64,
    tool_area_mm2: f64,
    formed_area_mm2: f64,
    note: &'static str,
}

fn parse_vec3(text: &str) -> Result<[f64; 3], String> {
    let values = text
        .split(',')
        .map(|part| part.trim().parse::<f64>().ok().filter(|v| v.is_finite()))
        .collect::<Option<Vec<_>>>();
    values
        .and_then(|v| <[f64; 3]>::try_from(v).ok())
        .ok_or_else(|| format!("expected three finite numbers `x,y,z`, got `{text}`"))
}

/// Runs one `calibr forming` subcommand and returns its stdout text.
pub(crate) fn cmd_forming(command: FormingCommand) -> Result<String, CliError> {
    match command {
        FormingCommand::Tool {
            input,
            output,
            shrink_percent,
            scale_origin,
        } => cmd_tool(&input, &output, shrink_percent, scale_origin),
        FormingCommand::Draft {
            input,
            min_draft_deg,
            pull,
            json,
        } => cmd_draft(&input, min_draft_deg, pull, json),
        FormingCommand::Thickness {
            input,
            tool_type,
            sheet_thickness_mm,
            frame_centre,
            frame_u,
            frame_v,
            frame_width_mm,
            frame_height_mm,
            json,
        } => {
            let tool_type = match tool_type {
                CliToolType::Male => FormingToolType::Male,
                CliToolType::Female => FormingToolType::Female,
            };
            let frame = ClampFrame {
                centre: frame_centre,
                u_axis: frame_u,
                v_axis: frame_v,
                width: frame_width_mm,
                height: frame_height_mm,
            };
            cmd_thickness(&input, tool_type, &frame, sheet_thickness_mm, json)
        }
    }
}

/// Evaluates a `.calibr`, `.step` or `.stp` part that has at least one body and no open surface.
pub(crate) fn solid_bodies(input: &Path) -> Result<PartEvaluation, CliError> {
    if !step_io::is_step_path(input) && !step_io::is_calibr_path(input) {
        return Err(CliError::InvalidArgs(format!(
            "input `{}` must end in .calibr, .step or .stp",
            input.display()
        )));
    }
    let doc = read_and_parse(input)?;
    let eval = evaluate(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())?;
    if eval.bodies.is_empty() {
        return Err(CliError::CheckFailed(
            "the part has zero solid bodies".to_string(),
        ));
    }
    if let Some(body) = eval.bodies.values().find(|body| body.open_shell.is_some()) {
        return Err(CliError::CheckFailed(format!(
            "body '{}' is an open surface, not a solid body",
            body.name
        )));
    }
    Ok(eval)
}

fn cmd_tool(
    input: &Path,
    output: &Path,
    shrink_percent: f64,
    scale_origin: [f64; 3],
) -> Result<String, CliError> {
    if !step_io::is_step_path(output) {
        return Err(CliError::InvalidArgs(format!(
            "output `{}` must end in .step or .stp",
            output.display()
        )));
    }
    let eval = solid_bodies(input)?;
    let mut scaled = Vec::with_capacity(eval.bodies.len());
    for body in eval.bodies.values() {
        let origin = OriginFeature::new(body.id.0, 0);
        let (solid, _) = kernel_forming_tool(&body.solid, shrink_percent, scale_origin, origin)?;
        scaled.push((body.name.clone(), solid));
    }
    let solids: Vec<ImportSolid<'_>> = scaled
        .iter()
        .map(|(name, solid)| ImportSolid {
            name: name.clone(),
            model: &solid.model,
            solid: solid.solid,
        })
        .collect();
    let saved = save_step(&solids_document(&solids)?, &stem_or_default(output))?;
    if let Some(warning) = &saved.warning {
        report_warnings(std::slice::from_ref(warning));
    }
    let text = saved.text;
    let made = "forming tool produced geometry";
    let bytes = if step_io::is_step_path(input) {
        let raw = fs::read_to_string(input).map_err(|source| CliError::Io {
            path: input.display().to_string(),
            source,
        })?;
        step_io::write_step_text_from(&raw, output, &text, made)?
    } else {
        step_io::write_step_text(output, &text, made)?
    };
    Ok(format!(
        "forming tool {} -> {} (bodies={}, bytes_written={bytes})\n",
        input.display(),
        output.display(),
        solids.len()
    ))
}

fn cmd_draft(
    input: &Path,
    min_draft_deg: f64,
    pull: [f64; 3],
    json: bool,
) -> Result<String, CliError> {
    let eval = solid_bodies(input)?;
    let mut bodies = Vec::with_capacity(eval.bodies.len());
    for body in eval.bodies.values() {
        let findings: Vec<DfmFindingSummary> =
            forming_draft_check(&body.solid.model, body.solid.solid, min_draft_deg, pull)?
                .into_iter()
                .map(|f| DfmFindingSummary {
                    kind: dfm_kind_str(f.kind).to_string(),
                    face: format!("{:?}", f.face),
                    measured: f.measured,
                    limit: f.limit,
                    message: f.message,
                })
                .collect();
        bodies.push(DraftBody {
            id: body.id.0,
            name: body.name.clone(),
            passed: findings.is_empty(),
            findings,
        });
    }
    let report = DraftReport {
        input: input.display().to_string(),
        passed: bodies.iter().all(|b| b.passed),
        min_draft_deg,
        pull_direction: pull,
        total_findings: bodies.iter().map(|b| b.findings.len()).sum(),
        bodies,
    };
    if json {
        return Ok(format!("{}\n", serde_json::to_string_pretty(&report)?));
    }
    let status = |passed| if passed { "PASS" } else { "FAIL" };
    let mut out = format!(
        "forming draft {} [{}]: bodies={}, findings={}\n",
        report.input,
        status(report.passed),
        report.bodies.len(),
        report.total_findings
    );
    for body in &report.bodies {
        out.push_str(&format!(
            "  body {} \"{}\" [{}]: findings={}\n",
            body.id,
            body.name,
            status(body.passed),
            body.findings.len()
        ));
        for f in &body.findings {
            out.push_str(&format!(
                "    [{}] body \"{}\" {}: measured={:.4}, limit={:.4} -- {}\n",
                f.kind, body.name, f.face, f.measured, f.limit, f.message
            ));
        }
    }
    Ok(out)
}

fn cmd_thickness(
    input: &Path,
    tool_type: FormingToolType,
    frame: &ClampFrame,
    thickness: f64,
    json: bool,
) -> Result<String, CliError> {
    let eval = solid_bodies(input)?;
    let mut bodies = eval.bodies.values();
    let (Some(body), None) = (bodies.next(), bodies.next()) else {
        return Err(CliError::CheckFailed(format!(
            "thickness takes one body, the part has {}",
            eval.bodies.len()
        )));
    };
    let tool = ThicknessTool::Solid {
        model: &body.solid.model,
        solid: body.solid.solid,
    };
    let estimate = estimate_uniform_stretch_thickness(tool_type, tool, frame, thickness)
        .map_err(|err| CliError::CheckFailed(err.to_string()))?;
    let report = ThicknessReport {
        input: input.display().to_string(),
        average_thickness_mm: estimate.t_avg,
        sheet_area_mm2: estimate.a_sheet,
        footprint_area_mm2: estimate.a_footprint,
        tool_area_mm2: estimate.a_tool,
        formed_area_mm2: estimate.a_formed,
        note: ESTIMATE_NOTE,
    };
    if json {
        return Ok(format!("{}\n", serde_json::to_string_pretty(&report)?));
    }
    Ok(format!(
        "forming thickness {}\n  average thickness = {:.6} mm\n  sheet area = {:.3} mm^2\n  footprint area = {:.3} mm^2\n  tool area = {:.3} mm^2\n  formed area = {:.3} mm^2\n  {}\n",
        report.input,
        report.average_thickness_mm,
        report.sheet_area_mm2,
        report.footprint_area_mm2,
        report.tool_area_mm2,
        report.formed_area_mm2,
        report.note
    ))
}

//! Safety gate runner: posts a program and runs the G-code lint, gouge, uncut and collision gates.

use numr::dtype::DType;
use numr::ops::{BinaryOps, ReduceOps, ScalarOps};
use numr::runtime::Runtime;
use numr::runtime::cpu::{CpuDevice, CpuRuntime};

use crate::collision::{CollisionReport, check_toolpath_collisions};
use crate::dexel::{DexelGrid, GougeReport, verify_toolpath_gouges_with_runtime};
use crate::error::CamError;
use crate::post::{
    GcodeLintReport, GcodeSummary, LATHE_REFUSAL, PostDialect, lint_gcode_safety,
    post_process_with_template,
};
use crate::post_template::PostTemplate;
use crate::rapid::{RapidCheck, RapidHit, check_program_rapids};
use crate::toolpath::{CamProgram, MachiningPlane, ToolpathOperation, TriangleSurface};
use crate::uncut::{UncutReport, check_uncut, unsupported_program};

/// Outcome of one safety gate.
#[derive(Debug, Clone, PartialEq)]
pub enum GateResult {
    /// The gate ran and found no violation.
    Passed,
    /// The gate ran and found a violation.
    Failed,
    /// The gate could not run; this is never a pass.
    NotChecked {
        /// Why the gate did not run.
        reason: String,
    },
}

/// Limits and options for [`run_safety_gates`]; every value is supplied by the caller.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SafetyGateConfig {
    /// Controller dialect used to post the program.
    pub dialect: PostDialect,
    /// Lowest allowed work-coordinate Z for non-home rapid moves.
    pub min_rapid_z_mm: f64,
    /// Gouge depth tolerance.
    pub gouge_tol_mm: f64,
    /// Collision tolerance.
    pub collision_tol_mm: f64,
    /// Dexel grid spacing for the stock simulation.
    pub dexel_resolution_mm: f64,
    /// Whether the program is expected to contain indexed workplanes.
    pub expect_indexed_planes: bool,
}

/// Result of every gate for one program.
#[derive(Debug, Clone, PartialEq)]
pub struct SafetyGateReport {
    /// Posted G-code that the lint ran on; empty for a program with a lathe operation.
    pub gcode: String,
    /// Lint report for [`SafetyGateReport::gcode`].
    pub lint: GcodeLintReport,
    /// Result of the G-code safety lint.
    pub lint_result: GateResult,
    /// Dexel gouge report, when the gouge gate ran.
    pub gouge: Option<GougeReport>,
    /// Result of the dexel gouge gate.
    pub gouge_result: GateResult,
    /// Uncut material measurements, when the check reached the stock comparison.
    pub uncut: Option<UncutReport>,
    /// Result of the uncut material gate.
    pub uncut_result: GateResult,
    /// Operations with a single move that cuts deeper than the tool's flute length.
    pub flute_overruns: Vec<String>,
    /// Rapid moves and canned-cycle approaches that enter material still present.
    pub rapid_hits: Vec<RapidHit>,
    /// `true` when some rapid was not checked, which is never a pass.
    pub rapids_unchecked: bool,
    /// Per-operation collision result: operation name, result and report.
    pub collisions: Vec<(String, GateResult, Option<CollisionReport>)>,
    /// `true` only when no gate failed and no gate is not checked.
    pub passed: bool,
}

impl SafetyGateReport {
    /// One line that states the uncut material result, its measurements and its notes.
    pub fn uncut_summary(&self) -> String {
        let measured = self.uncut.as_ref();
        match &self.uncut_result {
            GateResult::Passed => {
                let mut text = "PASSED".to_string();
                if let Some(r) = measured.filter(|r| r.corner_cells > 0) {
                    text.push_str(&format!(
                        "; note: {} cells left in inside corners the tool cannot reach, up to \
                         {:.3} mm deep",
                        r.corner_cells, r.corner_depth_mm
                    ));
                }
                if let Some(r) = measured.filter(|r| r.allowance_cells > 0) {
                    text.push_str(&format!(
                        "; note: {} cells left within the declared stock allowance",
                        r.allowance_cells
                    ));
                }
                text
            }
            GateResult::Failed => match measured {
                Some(r) => format!(
                    "FAILED ({} cells left uncut, up to {:.3} mm deep, worst at X{:.3} Y{:.3})",
                    r.uncut_cells, r.max_depth_mm, r.worst_xy_mm[0], r.worst_xy_mm[1]
                ),
                None => "FAILED".to_string(),
            },
            GateResult::NotChecked { reason } => format!("NOT CHECKED ({reason})"),
        }
    }
}

/// Runs the post, lint, dexel gouge, uncut and collision gates on the CPU.
pub fn run_safety_gates(
    program: &CamProgram,
    target: &TriangleSurface,
    cfg: &SafetyGateConfig,
) -> Result<SafetyGateReport, CamError> {
    let device = CpuDevice::new();
    let client = CpuRuntime::default_client(&device);
    run_safety_gates_with_runtime::<CpuRuntime>(program, target, cfg, &client, DType::F64)
}

/// Runs the safety gates on the CPU, posting with `template` instead of the built-in one.
/// The lint gate always runs on the text the template produces.
pub fn run_safety_gates_with_template(
    program: &CamProgram,
    target: &TriangleSurface,
    cfg: &SafetyGateConfig,
    template: &PostTemplate,
) -> Result<SafetyGateReport, CamError> {
    let device = CpuDevice::new();
    let client = CpuRuntime::default_client(&device);
    run_gates::<CpuRuntime>(program, target, cfg, template, &client, DType::F64)
}

/// Runs the post, lint, dexel gouge, uncut and collision gates on the supplied runtime.
pub fn run_safety_gates_with_runtime<R>(
    program: &CamProgram,
    target: &TriangleSurface,
    cfg: &SafetyGateConfig,
    client: &R::Client,
    dtype: DType,
) -> Result<SafetyGateReport, CamError>
where
    R: Runtime<DType = DType>,
    R::Client: BinaryOps<R> + ReduceOps<R> + ScalarOps<R>,
{
    let template = PostTemplate::builtin(cfg.dialect);
    run_gates::<R>(program, target, cfg, &template, client, dtype)
}

fn run_gates<R>(
    program: &CamProgram,
    target: &TriangleSurface,
    cfg: &SafetyGateConfig,
    template: &PostTemplate,
    client: &R::Client,
    dtype: DType,
) -> Result<SafetyGateReport, CamError>
where
    R: Runtime<DType = DType>,
    R::Client: BinaryOps<R> + ReduceOps<R> + ScalarOps<R>,
{
    program.validate()?;
    let has_non_milling = program.operations.iter().any(ToolpathOperation::is_lathe);
    let (gcode, lint, lint_result) = if has_non_milling {
        (
            String::new(),
            unposted_lint(),
            GateResult::NotChecked {
                reason: LATHE_REFUSAL.to_string(),
            },
        )
    } else {
        let gcode = post_process_with_template(program, template)?;
        let lint = lint_gcode_safety(&gcode, cfg.min_rapid_z_mm, cfg.expect_indexed_planes)?;
        let result = if lint.passed {
            GateResult::Passed
        } else {
            GateResult::Failed
        };
        (gcode, lint, result)
    };
    let mut flute_overruns = Vec::new();
    let mut uncut = None;
    let mut uncut_result = GateResult::NotChecked {
        reason: unsupported_program(program)
            .unwrap_or("the stock was not simulated")
            .to_string(),
    };
    let (gouge, gouge_result) = if has_non_milling {
        (
            None,
            GateResult::NotChecked {
                reason: "the dexel simulation covers G17 XY operations only".to_string(),
            },
        )
    } else {
        let mut dexel = DexelGrid::from_stock(&program.stock, cfg.dexel_resolution_mm)?;
        for op in &program.operations {
            dexel.simulate_operation(op)?;
            if dexel.deepest_cut_mm() > op.tool.flute_length_mm + 1.0e-6 {
                flute_overruns.push(op.name.clone());
            }
        }
        let report = verify_toolpath_gouges_with_runtime::<R>(
            &dexel,
            target,
            cfg.gouge_tol_mm,
            client,
            dtype,
        )?;
        let result = if !report.passed {
            GateResult::Failed
        } else if report.compared_cell_count == 0 {
            GateResult::NotChecked {
                reason: "no dexel cell overlaps an upward-facing target surface".to_string(),
            }
        } else {
            GateResult::Passed
        };
        if unsupported_program(program).is_none() {
            (uncut_result, uncut) = check_uncut(program, target, &dexel, cfg.gouge_tol_mm)?;
        }
        (Some(report), result)
    };

    let rapids = if has_non_milling {
        RapidCheck {
            unchecked: true,
            ..RapidCheck::default()
        }
    } else {
        check_program_rapids(&program.stock, &program.operations, cfg.dexel_resolution_mm)?
    };

    let mut collisions = Vec::with_capacity(program.operations.len());
    for op in &program.operations {
        if op.plane == MachiningPlane::Xy && !op.is_lathe() {
            let report = check_toolpath_collisions(op, target, cfg.collision_tol_mm)?;
            let result = if report.passed {
                GateResult::Passed
            } else {
                GateResult::Failed
            };
            collisions.push((op.name.clone(), result, Some(report)));
        } else {
            collisions.push((
                op.name.clone(),
                GateResult::NotChecked {
                    reason: "collision checking supports G17 XY operations only".to_string(),
                },
                None,
            ));
        }
    }

    let all_passed = lint_result == GateResult::Passed
        && gouge_result == GateResult::Passed
        && uncut_result == GateResult::Passed
        && flute_overruns.is_empty()
        && rapids.hits.is_empty()
        && !rapids.unchecked
        && collisions
            .iter()
            .all(|(_, result, _)| *result == GateResult::Passed);

    Ok(SafetyGateReport {
        gcode,
        lint,
        lint_result,
        gouge,
        gouge_result,
        uncut,
        uncut_result,
        flute_overruns,
        rapid_hits: rapids.hits,
        rapids_unchecked: rapids.unchecked,
        collisions,
        passed: all_passed,
    })
}

fn unposted_lint() -> GcodeLintReport {
    GcodeLintReport {
        summary: GcodeSummary {
            line_count: 0,
            g_codes: Default::default(),
            m_codes: Default::default(),
            has_percent_framing: false,
            has_program_end: false,
            has_safe_retract: false,
        },
        min_observed_rapid_z_mm: None,
        low_rapid_count: 0,
        spindle_off_cut_count: 0,
        missing_safe_retract_before_index_count: 0,
        unbalanced_workplane_count: 0,
        missing_spindle_stop: false,
        missing_coolant_off: false,
        warnings: vec![LATHE_REFUSAL.to_string()],
        passed: false,
    }
}

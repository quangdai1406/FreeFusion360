//! CNC CAM toolpath generation and mechanical design accelerator CLI handlers.

use std::collections::BTreeMap;
use std::path::Path;

use cadr::brep::TessellationLod;
use calibr::accel::{
    BearingKind, BearingLifeResult, BearingSpec, BoltedJointResult, BoltedJointSpec,
    CompressionSpringResult, CompressionSpringSpec, GearGeometry, GearLoadSpec, GearSpec,
    GearStressResult, compute_bearing_life, compute_bolted_joint, compute_compression_spring,
    compute_gear_geometry, compute_gear_stress,
};
use calibr::cam::{
    CamProgram, DexelGrid, GateResult, GcodeLintReport, GcodeSummary, GougeReport,
    IndexedOperation, IndexedWorkPlane, PostDialect, SafetyGateReport, SetupSheet, ToolLibrary,
    ToolSpec, TriangleSurface, WorkCoordinateSystem, build_indexed_world_operations,
    build_setup_sheet, check_indexed_collisions, generate_adaptive_pocket, generate_contour_2d,
    indexed_flute_overruns, lint_gcode_safety, outline_milling, post_process_gcode,
    post_process_indexed_gcode, run_safety_gates, validate_gcode,
    verify_toolpath_gouges_with_runtime,
};
use calibr::draw::{
    DrawingSheet, PartMetadata, ProjectionStandard, SheetSize, TextAlignment, TextNote,
};
use calibr::features::EvaluatorConfig;
use clap::ValueEnum;
use numr::dtype::DType;
use numr::runtime::Runtime;
use numr::runtime::cpu::{CpuDevice, CpuRuntime};
use serde::Serialize;

use crate::commands::{CliError, read_and_parse, stem_or_default, write_output_bytes};
use crate::engineering::CliBackend;

/// Supported CNC controller G-code dialects for `calibr cam`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliPostDialect {
    /// Fanuc ISO milling dialect (`Oxxxx`, `G28 G91 Z0`, `G43 Hxx`).
    Fanuc,
    /// Haas NGC dialect (`Oxxxxx`, `G53 G00 Z0`, `G43 Hxx`).
    Haas,
    /// Siemens Sinumerik dialect (`; comments`, `T.. D1`, `SUPA G00 Z0 D0`).
    Siemens,
    /// Grbl lightweight ISO dialect.
    Grbl,
    /// LinuxCNC RS274NGC controller dialect.
    LinuxCnc,
}

impl CliPostDialect {
    const fn to_post_dialect(self) -> PostDialect {
        match self {
            Self::Fanuc => PostDialect::Fanuc,
            Self::Haas => PostDialect::Haas,
            Self::Siemens => PostDialect::Siemens,
            Self::Grbl => PostDialect::Grbl,
            Self::LinuxCnc => PostDialect::LinuxCnc,
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Fanuc => "fanuc",
            Self::Haas => "haas",
            Self::Siemens => "siemens",
            Self::Grbl => "grbl",
            Self::LinuxCnc => "linuxcnc",
        }
    }
}

/// Supported mechanical design accelerator calculators for `calibr accel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliAccelKind {
    /// Involute spur gear geometry and Lewis/AGMA stress calculator.
    Gear,
    /// VDI 2230 concentric bolted joint stiffness, torque, and safety factor calculator.
    Bolt,
    /// ISO 281 rolling-element bearing `L10` / `L10h` rating life calculator.
    Bearing,
    /// Wahl helical compression spring rate, stress, solid height, and buckling calculator.
    Spring,
}

impl CliAccelKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Gear => "gear",
            Self::Bolt => "bolt",
            Self::Bearing => "bearing",
            Self::Spring => "spring",
        }
    }
}

/// JSON report emitted by `calibr cam`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CamReport {
    /// Source `.calibr` document path.
    pub input: String,
    /// Destination G-code file path.
    pub output: String,
    /// Selected post-processor controller dialect.
    pub dialect: String,
    /// Active compute backend (`cpu`, `wgpu`, or `cuda`).
    pub backend: String,
    /// `true` when 3+2 indexed workplane post-processing was enabled.
    pub indexed: bool,
    /// Indexed workplane rotary tilt angles `[A, B, C]` in degrees.
    pub tilt_deg: [f64; 3],
    /// Primary evaluated body identifier.
    pub body_id: u64,
    /// Primary evaluated body name.
    pub body_name: String,
    /// Flat endmill cutting diameter in millimeters.
    pub tool_diameter_mm: f64,
    /// Number of generated CAM operations.
    pub operation_count: usize,
    /// Total toolpath moves across all operations.
    pub total_moves: usize,
    /// Dexel stock removal and gouge verification report.
    pub gouge: GougeReport,
    /// Validated G-code summary.
    pub gcode: GcodeSummary,
    /// G-code safety lint report; the command fails when it does not pass.
    pub lint: GcodeLintReport,
    /// Outcome of the lint, gouge and collision gates, and what they did not check.
    pub safety_gates: String,
    /// Result of the uncut material gate, with its notes.
    pub uncut_material: String,
    /// Total bytes written to `output`.
    pub bytes_written: usize,
}

/// Gear accelerator bundle serialized by `calibr accel gear --json`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct GearAccelReport {
    /// Input gear specification.
    pub spec: GearSpec,
    /// Input load specification.
    pub load: GearLoadSpec,
    /// Exact involute geometry results.
    pub geometry: GearGeometry,
    /// Lewis bending and AGMA contact stress results.
    pub stress: GearStressResult,
}

/// Bolted joint accelerator bundle serialized by `calibr accel bolt --json`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct BoltAccelReport {
    /// Input VDI 2230 bolted joint specification.
    pub spec: BoltedJointSpec,
    /// Computed stiffness, preload, torque, and safety factor results.
    pub result: BoltedJointResult,
}

/// Bearing life accelerator bundle serialized by `calibr accel bearing --json`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct BearingAccelReport {
    /// Input ISO 281 bearing specification.
    pub spec: BearingSpec,
    /// Computed `L10` and `L10h` rating life results.
    pub result: BearingLifeResult,
}

/// Compression spring accelerator bundle serialized by `calibr accel spring --json`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SpringAccelReport {
    /// Input helical compression spring specification.
    pub spec: CompressionSpringSpec,
    /// Computed Wahl rate, stress, solid height, and buckling results.
    pub result: CompressionSpringResult,
}

/// Tagged payload emitted by `calibr accel`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(untagged)]
pub enum AccelPayload {
    /// Involute gear analysis payload.
    Gear(GearAccelReport),
    /// VDI 2230 bolted joint analysis payload.
    Bolt(BoltAccelReport),
    /// ISO 281 bearing life analysis payload.
    Bearing(BearingAccelReport),
    /// Helical compression spring analysis payload.
    Spring(SpringAccelReport),
}

/// JSON report emitted by `calibr accel`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct AccelReport {
    /// Calculator kind (`gear`, `bolt`, `bearing`, or `spring`).
    pub kind: &'static str,
    /// Deterministic calculator specification and results.
    #[serde(flatten)]
    pub payload: AccelPayload,
}

/// Generates 2.5D or 3+2 indexed facing pocket and outer contour toolpaths for `input`, verifies
/// dexel stock removal against the target B-Rep solid on `backend`, and writes post-processed
/// G-code to `output`.
#[allow(clippy::too_many_arguments)]
pub fn cmd_cam(
    input: &Path,
    output: &Path,
    dialect: CliPostDialect,
    tool_dia: f64,
    indexed: bool,
    tilt_deg: [f64; 3],
    backend: CliBackend,
    tool_library: Option<(&Path, u32)>,
    setup_sheet: Option<&Path>,
    json: bool,
) -> Result<String, CliError> {
    let [tilt_a, tilt_b, tilt_c] = tilt_deg;
    backend.validate_available()?;
    if setup_sheet.is_some() && indexed {
        return Err(CliError::InvalidArgs(
            "--setup-sheet is not available with --indexed".to_string(),
        ));
    }
    if !tool_dia.is_finite() || tool_dia <= 0.0 {
        return Err(CliError::InvalidArgs(format!(
            "tool-dia must be finite and positive, got {tool_dia}"
        )));
    }
    for (flag, val) in [("tilt-a", tilt_a), ("tilt-b", tilt_b), ("tilt-c", tilt_c)] {
        if !val.is_finite() {
            return Err(CliError::InvalidArgs(format!(
                "{flag} must be finite, got {val}"
            )));
        }
    }

    let library_tool = match tool_library {
        Some((path, tool_id)) => {
            let text = std::fs::read_to_string(path).map_err(|source| CliError::Io {
                path: path.display().to_string(),
                source,
            })?;
            let library = ToolLibrary::parse(&text)?;
            let tool = library.get(tool_id).cloned().ok_or_else(|| {
                CliError::InvalidArgs(format!("tool {tool_id} is not in {}", path.display()))
            })?;
            Some(tool)
        }
        None => None,
    };
    let tool_dia = library_tool
        .as_ref()
        .map_or(tool_dia, |tool| tool.diameter_mm);

    let doc = read_and_parse(input)?;
    let eval =
        crate::commands::evaluate(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())?;
    let Some(body) = eval.bodies.values().next() else {
        return Err(CliError::CheckFailed(
            "document produced zero evaluated solid bodies".to_string(),
        ));
    };

    let target_surface = TriangleSurface::from_brep_solid(
        &body.solid.model,
        body.solid.solid,
        TessellationLod::Fine,
    )?;
    let (bmin, bmax) = target_surface.bounds_mm()?;
    let span_x = bmax[0] - bmin[0];
    let span_y = bmax[1] - bmin[1];
    let part_height = bmax[2] - bmin[2];
    if span_x <= 1.0e-6 || span_y <= 1.0e-6 || part_height <= 1.0e-6 {
        return Err(CliError::CheckFailed(
            "evaluated solid bounding box is degenerate for 2.5D CAM".to_string(),
        ));
    }

    let part_profile_xy = vec![
        [bmin[0], bmin[1]],
        [bmax[0], bmin[1]],
        [bmax[0], bmax[1]],
        [bmin[0], bmax[1]],
    ];
    let setup = outline_milling(
        bmin,
        bmax,
        tool_dia,
        part_profile_xy,
        (0.5 * tool_dia).min(part_height).max(0.5),
        dialect.to_post_dialect(),
    );
    let (stock, stock_max, safe_z) = (setup.stock, setup.stock_max_mm, setup.safe_z_mm);
    let tool = match library_tool {
        Some(tool) => tool,
        None => ToolSpec::flat_endmill(1, tool_dia, setup.flute_length_mm, 8000.0, 600.0, 200.0),
    };

    let pocket_op = generate_adaptive_pocket(&tool, &setup.facing)?;
    let contour_op = generate_contour_2d(&tool, &setup.contour)?;

    let program_name = if body.name.trim().is_empty() {
        stem_or_default(input)
    } else {
        body.name.clone()
    };
    let program = CamProgram {
        program_number: 1001,
        name: program_name,
        wcs: WorkCoordinateSystem::default(),
        stock,
        operations: vec![pocket_op, contour_op],
    };

    let dexel_res = setup.gates.dexel_resolution_mm;
    let mut dexel = DexelGrid::from_stock(&stock, dexel_res)?;

    let (gcode_text, indexed_job) = if indexed {
        let diag = (span_x * span_x + span_y * span_y + part_height * part_height).sqrt();
        let clearance_r = (diag * 1.5).max(safe_z + 20.0);
        let wp = IndexedWorkPlane {
            name: "INDEXED".to_string(),
            origin_mm: [0.0, 0.0, 0.0],
            a_deg: tilt_a,
            b_deg: tilt_b,
            c_deg: tilt_c,
        };
        let indexed_ops: Vec<IndexedOperation> = program
            .operations
            .iter()
            .cloned()
            .map(|local_operation| IndexedOperation {
                workplane: wp.clone(),
                local_operation,
                clearance_sphere_radius_mm: clearance_r,
            })
            .collect();
        let center = [
            0.5 * (bmin[0] + bmax[0]),
            0.5 * (bmin[1] + bmax[1]),
            0.5 * (bmin[2] + bmax[2]),
        ];
        let world_ops = build_indexed_world_operations(&indexed_ops, center)?;
        for wop in &world_ops {
            dexel.simulate_operation(wop)?;
        }
        let text = post_process_indexed_gcode(
            program.program_number,
            &program.name,
            &program.wcs,
            &indexed_ops,
            dialect.to_post_dialect(),
        )?;
        (text, Some((indexed_ops, center)))
    } else {
        dexel.simulate_program(&program)?;
        (
            post_process_gcode(&program, dialect.to_post_dialect())?,
            None,
        )
    };

    let gouge = verify_gouges_on_backend(backend, &dexel, &target_surface, 0.05)?;
    let gcode = validate_gcode(&gcode_text)?;
    if !gouge.passed {
        return Err(CliError::CheckFailed(format!(
            "gouge check failed (max {:.4} mm), nothing written",
            gouge.max_gouge_mm
        )));
    }
    if gouge.compared_cell_count == 0 {
        return Err(CliError::CheckFailed(
            "gouge check compared no cells, nothing written".to_string(),
        ));
    }
    let lint = lint_gcode_safety(&gcode_text, stock_max[2], indexed)?;
    if !lint.passed {
        return Err(CliError::CheckFailed(format!(
            "G-code safety lint failed, nothing written: {}",
            lint.warnings.join("; ")
        )));
    }
    let safety = if let Some((indexed_ops, center)) = &indexed_job {
        let report = check_indexed_collisions(
            indexed_ops,
            *center,
            &target_surface,
            setup.gates.collision_tol_mm,
        )?;
        if !report.passed {
            return Err(CliError::CheckFailed(format!(
                "safety gates failed, nothing written: collision with the finished part on the modelled toolpath (moves hit: {} shank, {} holder, {} rapid)",
                report.shank_collision_count,
                report.holder_collision_count,
                report.rapid_collision_count
            )));
        }
        if let Some(first) = indexed_ops.first() {
            let overruns = indexed_flute_overruns(
                &stock,
                &first.workplane,
                indexed_ops.iter().map(|op| &op.local_operation),
            )?;
            if !overruns.is_empty() {
                return Err(CliError::CheckFailed(format!(
                    "safety gates failed, nothing written: {}",
                    flute_failures(&overruns).join(", ")
                )));
            }
        }
        None
    } else {
        let safety = run_safety_gates(&program, &target_surface, &setup.gates)?;
        if !safety.passed {
            return Err(CliError::CheckFailed(format!(
                "safety gates failed, nothing written: {}",
                failed_gates(&safety)
            )));
        }
        Some(safety)
    };
    let safety_gates = if safety.is_some() {
        "passed"
    } else {
        "lint, gouge, and shank, holder and rapid-flute collision passed against the finished part on the modelled toolpath; flute length passed against the stock along the setup tool axis; not checked: uncut material, machine retracts, rotary index moves, controller tilted-plane transform"
    };
    let uncut = safety.as_ref().map_or_else(
        || "not checked: the uncut material gate does not cover indexed toolpaths".to_string(),
        |safety| {
            safety
                .uncut_summary()
                .replacen("PASSED", "passed", 1)
                .replacen("NOT CHECKED", "not checked", 1)
        },
    );
    if let (Some(sheet_path), Some(safety)) = (setup_sheet, &safety) {
        let sheet = build_setup_sheet(&program, safety)?;
        if is_pdf_path(sheet_path) {
            let pdf = calibr::draw::export_sheet_pdfa2b(&setup_sheet_drawing(&sheet)?)?;
            write_output_bytes(sheet_path, &pdf)?;
        } else {
            write_output_bytes(sheet_path, sheet.to_text().as_bytes())?;
        }
    }
    let bytes_written = write_output_bytes(output, gcode_text.as_bytes())?;

    let report = CamReport {
        input: input.display().to_string(),
        output: output.display().to_string(),
        dialect: dialect.as_str().to_string(),
        backend: backend.as_str().to_string(),
        indexed,
        tilt_deg: [tilt_a, tilt_b, tilt_c],
        body_id: body.id.0,
        body_name: body.name.clone(),
        tool_diameter_mm: tool_dia,
        operation_count: program.operations.len(),
        total_moves: program.total_move_count(),
        gouge,
        gcode,
        lint,
        safety_gates: safety_gates.to_string(),
        uncut_material: uncut,
        bytes_written,
    };

    if json {
        return Ok(format!("{}\n", serde_json::to_string_pretty(&report)?));
    }

    let status = if report.gouge.passed { "PASS" } else { "GOUGE" };
    Ok(format!(
        concat!(
            "cam {} -> {} [{}]: dialect={}, backend={}, indexed={}, tool_dia={:.2} mm, ops={}, moves={}, lines={}, bytes={}\n",
            "  dexel: removed={:.2} mm^3, remaining={:.2} mm^3, max_gouge={:.4} mm, gouge_cells={}\n",
            "  safety gates: {}\n",
            "  uncut material: {}\n"
        ),
        report.input,
        report.output,
        status,
        report.dialect,
        report.backend,
        report.indexed,
        report.tool_diameter_mm,
        report.operation_count,
        report.total_moves,
        report.gcode.line_count,
        report.bytes_written,
        report.gouge.removed_volume_mm3,
        report.gouge.remaining_volume_mm3,
        report.gouge.max_gouge_mm,
        report.gouge.gouge_cell_count,
        report.safety_gates,
        report.uncut_material,
    ))
}

fn failed_gates(report: &SafetyGateReport) -> String {
    let mut failed = Vec::new();
    if report.lint_result != GateResult::Passed {
        failed.push("G-code lint".to_string());
    }
    if report.gouge_result != GateResult::Passed {
        failed.push("gouge".to_string());
    }
    match &report.uncut_result {
        GateResult::Passed => {}
        GateResult::Failed => failed.push(format!("uncut material {}", report.uncut_summary())),
        GateResult::NotChecked { reason } => {
            failed.push(format!("uncut material not checked: {reason}"));
        }
    }
    failed.extend(flute_failures(&report.flute_overruns));
    failed.extend(
        report
            .collisions
            .iter()
            .filter(|(_, result, _)| *result != GateResult::Passed)
            .map(|(name, _, _)| format!("collision in '{name}'")),
    );
    failed.join(", ")
}

fn flute_failures(overruns: &[String]) -> Vec<String> {
    overruns
        .iter()
        .map(|name| format!("cut deeper than flute length in '{name}'"))
        .collect()
}

fn is_pdf_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

/// Lays the plain-text setup sheet on a blank drawing sheet. The title block carries only the
/// program name; no part number, material or other value is invented.
fn setup_sheet_drawing(sheet: &SetupSheet) -> Result<DrawingSheet, CliError> {
    let lines: Vec<String> = sheet.to_text().lines().map(str::to_string).collect();
    let text_height_mm = 2.2;
    let step_mm = 1.4 * text_height_mm;
    let widest = lines
        .iter()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(0);
    let needed_height = 60.0 + lines.len() as f64 * step_mm;
    let needed_width = 30.0 + widest as f64 * 0.62 * text_height_mm;
    let size = [
        SheetSize::A4,
        SheetSize::A3,
        SheetSize::A2,
        SheetSize::A1,
        SheetSize::A0,
    ]
    .into_iter()
    .find(|size| {
        let [w, h] = size.dimensions_mm();
        w >= needed_width && h >= needed_height
    })
    .ok_or_else(|| CliError::CheckFailed("setup sheet is too large for one A0 page".to_string()))?;
    let [_, height_mm] = size.dimensions_mm();
    let mut drawing = DrawingSheet::new(
        size,
        ProjectionStandard::AsmeThirdAngle,
        PartMetadata {
            part_number: String::new(),
            title: format!("SETUP SHEET {}", sheet.program),
            material: String::new(),
            finish: String::new(),
            drawn_by: String::new(),
            checked_by: String::new(),
            scale_label: String::new(),
            units_label: "MM".to_string(),
        },
    );
    drawing.text_notes.push(TextNote {
        position_mm: [15.0, height_mm - 20.0],
        lines,
        height_mm: text_height_mm,
        rotation_deg: 0.0,
        alignment: TextAlignment::Left,
    });
    Ok(drawing)
}

fn verify_gouges_on_backend(
    backend: CliBackend,
    dexel: &DexelGrid,
    target_surface: &TriangleSurface,
    tol_mm: f64,
) -> Result<GougeReport, CliError> {
    match backend {
        CliBackend::Cpu => {
            let device = CpuDevice::new();
            let client = CpuRuntime::default_client(&device);
            Ok(verify_toolpath_gouges_with_runtime::<CpuRuntime>(
                dexel,
                target_surface,
                tol_mm,
                &client,
                DType::F64,
            )?)
        }
        CliBackend::Wgpu => {
            #[cfg(feature = "wgpu")]
            {
                use numr::runtime::wgpu::{WgpuDevice, WgpuRuntime};
                let device = WgpuDevice::new(0);
                let client = WgpuRuntime::default_client(&device);
                Ok(verify_toolpath_gouges_with_runtime::<WgpuRuntime>(
                    dexel,
                    target_surface,
                    tol_mm,
                    &client,
                    DType::F32,
                )?)
            }
            #[cfg(not(feature = "wgpu"))]
            {
                let _ = (dexel, target_surface, tol_mm);
                Err(CliError::InvalidArgs(
                    "backend `wgpu` is not enabled in this build; rebuild with `--features wgpu` or use `--backend cpu`"
                        .to_string(),
                ))
            }
        }
        CliBackend::Cuda => {
            #[cfg(feature = "cuda")]
            {
                use numr::runtime::cuda::{CudaDevice, CudaRuntime};
                let device = CudaDevice::new(0);
                let client = CudaRuntime::default_client(&device);
                Ok(verify_toolpath_gouges_with_runtime::<CudaRuntime>(
                    dexel,
                    target_surface,
                    tol_mm,
                    &client,
                    DType::F64,
                )?)
            }
            #[cfg(not(feature = "cuda"))]
            {
                let _ = (dexel, target_surface, tol_mm);
                Err(CliError::InvalidArgs(
                    "backend `cuda` is not enabled in this build; rebuild with `--features cuda` or use `--backend cpu`"
                        .to_string(),
                ))
            }
        }
    }
}

/// Runs a deterministic textbook mechanical design accelerator calculation.
pub fn cmd_accel(kind: CliAccelKind, json: bool) -> Result<String, CliError> {
    match kind {
        CliAccelKind::Gear => {
            let spec = GearSpec {
                module_mm: 2.0,
                teeth: 20,
                pressure_angle_deg: 20.0,
                helix_angle_deg: 0.0,
                face_width_mm: 20.0,
                profile_shift: 0.0,
                bore_diameter_mm: Some(12.0),
            };
            let load = GearLoadSpec {
                transmitted_torque_nm: 50.0,
                lewis_form_factor_y: 0.320,
                application_factor_ka: 1.0,
                dynamic_factor_kv: 1.15,
                load_distribution_km: 1.10,
                elastic_coeff_cp_sqrt_mpa: 191.0,
                gear_ratio_u: 2.0,
                allowable_bending_mpa: 250.0,
                allowable_contact_mpa: 1200.0,
            };
            let geometry = compute_gear_geometry(&spec)?;
            let stress = compute_gear_stress(&spec, &load)?;
            let report = AccelReport {
                kind: kind.as_str(),
                payload: AccelPayload::Gear(GearAccelReport {
                    spec,
                    load,
                    geometry,
                    stress,
                }),
            };
            if json {
                return Ok(format!("{}\n", serde_json::to_string_pretty(&report)?));
            }
            Ok(format!(
                concat!(
                    "accel gear (m={:.2} mm, z={}, alpha={:.1} deg, b={:.1} mm, T={:.1} N*m):\n",
                    "  pitch_dia={:.3} mm, base_dia={:.3} mm, tip_dia={:.3} mm, root_dia={:.3} mm\n",
                    "  Wt={:.2} N, sigma_b={:.2} MPa (SF={:.2}), sigma_c={:.2} MPa (SF={:.2})\n"
                ),
                spec.module_mm,
                spec.teeth,
                spec.pressure_angle_deg,
                spec.face_width_mm,
                load.transmitted_torque_nm,
                geometry.pitch_diameter_mm,
                geometry.base_diameter_mm,
                geometry.addendum_diameter_mm,
                geometry.dedendum_diameter_mm,
                stress.tangential_load_n,
                stress.lewis_bending_stress_mpa,
                stress.bending_safety_factor,
                stress.agma_contact_stress_mpa,
                stress.contact_safety_factor,
            ))
        }
        CliAccelKind::Bolt => {
            let spec = BoltedJointSpec {
                nominal_diameter_mm: 12.0,
                thread_pitch_mm: 1.75,
                shank_diameter_mm: 12.0,
                shank_length_mm: 20.0,
                free_thread_length_mm: 10.0,
                bolt_youngs_modulus_mpa: 210_000.0,
                bolt_yield_strength_mpa: 940.0,
                clamp_length_mm: 30.0,
                hole_diameter_mm: 13.0,
                bearing_outer_diameter_mm: 18.0,
                joint_outer_diameter_mm: 36.0,
                part_youngs_modulus_mpa: 210_000.0,
                thread_friction_mu_g: 0.12,
                head_friction_mu_k: 0.12,
                preload_fv_n: 45_000.0,
                working_axial_force_n: 12_000.0,
                embedding_loss_n: 2_500.0,
                load_introduction_factor: 0.7,
            };
            let result = compute_bolted_joint(&spec)?;
            let report = AccelReport {
                kind: kind.as_str(),
                payload: AccelPayload::Bolt(BoltAccelReport { spec, result }),
            };
            if json {
                return Ok(format!("{}\n", serde_json::to_string_pretty(&report)?));
            }
            Ok(format!(
                concat!(
                    "accel bolt (M{:.0}x{:.2}, Fv={:.0} N, FA={:.0} N):\n",
                    "  As={:.2} mm^2, phi={:.4}, T_A={:.2} N*m, F_KR={:.1} N\n",
                    "  sigma_a={:.2} MPa, yield_SF={:.2}, sep_SF={:.2}\n"
                ),
                spec.nominal_diameter_mm,
                spec.thread_pitch_mm,
                spec.preload_fv_n,
                spec.working_axial_force_n,
                result.tensile_stress_area_mm2,
                result.force_ratio_phi,
                result.installation_torque_nm,
                result.residual_clamp_force_n,
                result.working_axial_stress_mpa,
                result.yield_safety_factor,
                result.separation_safety_factor,
            ))
        }
        CliAccelKind::Bearing => {
            let spec = BearingSpec {
                kind: BearingKind::Ball,
                dynamic_load_rating_c_n: 25_000.0,
                equivalent_load_p_n: 4_000.0,
                speed_rpm: 1_500.0,
                reliability_factor_a1: 1.0,
            };
            let result = compute_bearing_life(&spec)?;
            let report = AccelReport {
                kind: kind.as_str(),
                payload: AccelPayload::Bearing(BearingAccelReport { spec, result }),
            };
            if json {
                return Ok(format!("{}\n", serde_json::to_string_pretty(&report)?));
            }
            Ok(format!(
                concat!(
                    "accel bearing (Ball, C={:.0} N, P={:.0} N, n={:.0} rpm):\n",
                    "  p={:.2}, L10={:.2} Mrev, L10h={:.1} hr, Lnah={:.1} hr\n"
                ),
                spec.dynamic_load_rating_c_n,
                spec.equivalent_load_p_n,
                spec.speed_rpm,
                result.exponent_p,
                result.l10_million_revs,
                result.l10h_hours,
                result.lnah_hours,
            ))
        }
        CliAccelKind::Spring => {
            let spec = CompressionSpringSpec {
                wire_diameter_d_mm: 2.0,
                mean_coil_diameter_d_mm: 16.0,
                active_coils_na: 8.0,
                total_coils_nt: 10.0,
                free_length_l0_mm: 45.0,
                shear_modulus_g_mpa: 79_300.0,
                allowable_shear_mpa: 650.0,
                working_load_f_n: 80.0,
                end_condition_alpha: 0.5,
            };
            let result = compute_compression_spring(&spec)?;
            let report = AccelReport {
                kind: kind.as_str(),
                payload: AccelPayload::Spring(SpringAccelReport { spec, result }),
            };
            if json {
                return Ok(format!("{}\n", serde_json::to_string_pretty(&report)?));
            }
            Ok(format!(
                concat!(
                    "accel spring (d={:.1} mm, D={:.1} mm, Na={:.0}, L0={:.1} mm, F={:.1} N):\n",
                    "  C={:.2}, Kw={:.4}, k={:.3} N/mm, delta={:.2} mm, Ls={:.1} mm\n",
                    "  tau={:.2} MPa (SF={:.2}), buckling_safe={}\n"
                ),
                spec.wire_diameter_d_mm,
                spec.mean_coil_diameter_d_mm,
                spec.active_coils_na,
                spec.free_length_l0_mm,
                spec.working_load_f_n,
                result.spring_index_c,
                result.wahl_factor_kw,
                result.spring_rate_n_per_mm,
                result.working_deflection_mm,
                result.solid_height_mm,
                result.shear_stress_mpa,
                result.shear_safety_factor,
                result.buckling_safe,
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use clap::Parser;

    use calibr::cam::{ToolLibrary, ToolSpec};

    use crate::commands::{Cli, CliUnit, cmd_new, dispatch};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

    struct TempDirGuard(PathBuf);

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn make_temp_dir(tag: &str) -> Result<TempDirGuard, std::io::Error> {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "calibr_cli_mfg_{tag}_{}_{}",
            std::process::id(),
            id
        ));
        fs::create_dir_all(&dir)?;
        Ok(TempDirGuard(dir))
    }

    /// Writes the starter part with its bore suppressed, which the two CLI operations complete.
    fn new_block(path: &std::path::Path, name: &str) -> Result<(), Box<dyn std::error::Error>> {
        cmd_new(path, CliUnit::Mm, name)?;
        let text = fs::read_to_string(path)?.replace("active_config 1", "active_config 2");
        fs::write(path, text)?;
        Ok(())
    }

    #[test]
    fn cli_cam_refuses_the_starter_bore_and_writes_nothing()
    -> Result<(), Box<dyn std::error::Error>> {
        let guard = make_temp_dir("cam_bore")?;
        let part_path = guard.0.join("block.calibr");
        let nc_path = guard.0.join("block.nc");
        let sheet_path = guard.0.join("block.txt");
        cmd_new(&part_path, CliUnit::Mm, "Fixture Block")?;
        let cli = Cli::try_parse_from([
            "calibr",
            "cam",
            &part_path.display().to_string(),
            "--output",
            &nc_path.display().to_string(),
            "--setup-sheet",
            &sheet_path.display().to_string(),
        ])?;
        let message = dispatch(cli).err().map(|e| e.to_string());
        assert!(
            message
                .as_deref()
                .is_some_and(|m| m.contains("uncut material") && m.contains("nothing written")),
            "{message:?}"
        );
        assert!(!nc_path.exists() && !sheet_path.exists());
        Ok(())
    }

    #[test]
    fn cli_cam_generates_gcode_and_verifies_gouges() -> Result<(), Box<dyn std::error::Error>> {
        let guard = make_temp_dir("cam")?;
        let part_path = guard.0.join("block.calibr");
        let nc_path = guard.0.join("block.nc");
        new_block(&part_path, "Fixture Block")?;

        let cam_cli = Cli::try_parse_from([
            "calibr",
            "cam",
            &part_path.display().to_string(),
            "--output",
            &nc_path.display().to_string(),
            "--dialect",
            "haas",
            "--tool-dia",
            "6.0",
            "--json",
        ])?;
        let cam_json = dispatch(cam_cli)?;
        let parsed: serde_json::Value = serde_json::from_str(&cam_json)?;
        assert_eq!(parsed["dialect"], serde_json::json!("haas"));
        assert_eq!(parsed["operation_count"], serde_json::json!(2));
        assert_eq!(parsed["safety_gates"], serde_json::json!("passed"));
        assert!(parsed["total_moves"].as_u64().unwrap_or(0) > 10);
        assert_eq!(parsed["gouge"]["passed"], serde_json::json!(true));
        assert_eq!(parsed["gouge"]["gouge_cell_count"], serde_json::json!(0));
        assert!(
            parsed["gouge"]["removed_volume_mm3"]
                .as_f64()
                .unwrap_or(0.0)
                > 0.0
        );
        assert_eq!(
            parsed["gcode"]["has_percent_framing"],
            serde_json::json!(true)
        );
        assert_eq!(parsed["gcode"]["has_program_end"], serde_json::json!(true));
        assert_eq!(parsed["gcode"]["has_safe_retract"], serde_json::json!(true));

        let gcode_text = fs::read_to_string(&nc_path)?;
        assert!(gcode_text.starts_with('%'));
        assert!(gcode_text.contains("G53 G00 Z0.000"));
        assert!(gcode_text.contains("M30"));

        // Verify human-readable output and Siemens dialect path.
        let siemens_path = guard.0.join("block_siemens.nc");
        let siemens_cli = Cli::try_parse_from([
            "calibr",
            "cam",
            &part_path.display().to_string(),
            "--output",
            &siemens_path.display().to_string(),
            "--dialect",
            "siemens",
        ])?;
        let text = dispatch(siemens_cli)?;
        assert!(text.contains("[PASS]"));
        assert!(text.contains("dialect=siemens"));
        let siemens_gcode = fs::read_to_string(&siemens_path)?;
        assert!(siemens_gcode.contains("SUPA G00 Z0.000 D0"));
        Ok(())
    }

    #[test]
    fn cli_cam_refuses_a_cross_drilled_cylinder() -> Result<(), Box<dyn std::error::Error>> {
        let guard = make_temp_dir("cam_mesh")?;
        let part_path = guard.0.join("cross.calibr");
        fs::write(
            &part_path,
            "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"P\"\nfeature 1 cylinder \"c\" body=1 {\n    radius = 10 mm\n    height = 20 mm\n}\nfeature 2 hole \"h\" body=1 deps=1 {\n    entry_point = [-10 mm, 0 mm, 10 mm]\n    direction = +x\n    diameter = 3 mm\n    depth = 40 mm\n}\n",
        )?;
        let nc_path = guard.0.join("cross.nc");
        let sheet_path = guard.0.join("sheet.txt");
        let part = part_path.display().to_string();
        let nc = nc_path.display().to_string();
        let sheet = sheet_path.display().to_string();
        for extra in [
            vec!["--setup-sheet", sheet.as_str()],
            vec!["--indexed", "--tilt-b", "-10.0"],
        ] {
            let mut args = vec!["calibr", "cam", &part, "--output", &nc];
            args.extend(extra);
            let message = dispatch(Cli::try_parse_from(args)?)
                .err()
                .map(|e| e.to_string())
                .ok_or("CAM should have refused")?;
            assert!(message.contains("differ by"), "{message}");
            assert!(!nc_path.exists());
            assert!(!sheet_path.exists());
        }
        Ok(())
    }

    #[test]
    fn cli_cam_writes_plain_text_setup_sheet() -> Result<(), Box<dyn std::error::Error>> {
        let guard = make_temp_dir("cam_sheet")?;
        let part_path = guard.0.join("block.calibr");
        let nc_path = guard.0.join("block.nc");
        let sheet_path = guard.0.join("block_setup.txt");
        new_block(&part_path, "Fixture Block")?;
        let cli = Cli::try_parse_from([
            "calibr",
            "cam",
            &part_path.display().to_string(),
            "--output",
            &nc_path.display().to_string(),
            "--setup-sheet",
            &sheet_path.display().to_string(),
        ])?;
        dispatch(cli)?;
        let sheet = fs::read_to_string(&sheet_path)?;
        assert!(sheet.starts_with("SETUP SHEET:"));
        assert_eq!(sheet.matches("  T01 ").count(), 1);
        assert!(
            sheet.contains("Gate 4:") && sheet.contains("Gate 5:") && sheet.contains("Gate 6:")
        );
        assert!(sheet.contains("Signed: ____"));
        assert!(sheet.contains("G-code lint: PASSED"));

        let indexed_cli = Cli::try_parse_from([
            "calibr",
            "cam",
            &part_path.display().to_string(),
            "--output",
            &guard.0.join("x.nc").display().to_string(),
            "--indexed",
            "--setup-sheet",
            &guard.0.join("x.txt").display().to_string(),
        ])?;
        assert!(dispatch(indexed_cli).is_err());
        assert!(!guard.0.join("x.nc").exists());
        Ok(())
    }

    #[test]
    fn cli_cam_writes_pdfa_setup_sheet_for_pdf_path() -> Result<(), Box<dyn std::error::Error>> {
        let guard = make_temp_dir("cam_sheet_pdf")?;
        let part_path = guard.0.join("block.calibr");
        let nc_path = guard.0.join("block.nc");
        let pdf_path = guard.0.join("block_setup.PDF");
        new_block(&part_path, "Fixture Block")?;
        let cli = Cli::try_parse_from([
            "calibr",
            "cam",
            &part_path.display().to_string(),
            "--output",
            &nc_path.display().to_string(),
            "--setup-sheet",
            &pdf_path.display().to_string(),
        ])?;
        dispatch(cli)?;
        let pdf = fs::read(&pdf_path)?;
        assert!(pdf.starts_with(b"%PDF-"));
        assert!(pdf.windows(5).any(|w| w == b"%%EOF"));
        Ok(())
    }

    #[test]
    fn setup_sheet_drawing_carries_the_text_and_no_invented_values()
    -> Result<(), Box<dyn std::error::Error>> {
        use calibr::cam::{
            CamProgram, Contour2dConfig, ContourSide, GateResult, PostDialect, StockSpec,
            TriangleSurface, WorkCoordinateSystem, build_setup_sheet, generate_contour_2d,
            run_safety_gates,
        };
        let tool = ToolSpec::flat_endmill(3, 6.0, 20.0, 10_000.0, 1_200.0, 300.0);
        let op = generate_contour_2d(
            &tool,
            &Contour2dConfig {
                name: "SAFE_CONTOUR".to_string(),
                profile_xy: vec![[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]],
                side: ContourSide::Outer,
                top_z_mm: 5.0,
                bottom_z_mm: 0.0,
                safe_z_mm: 15.0,
                stepdown_mm: 5.0,
                lead_radius_mm: 2.0,
                stock_to_leave_mm: 0.0,
            },
        )?;
        let program = CamProgram {
            program_number: 1001,
            name: "SHEET_TEST".to_string(),
            wcs: WorkCoordinateSystem::default(),
            stock: StockSpec::BoxStock {
                min_mm: [0.0, 0.0, 0.0],
                max_mm: [20.0, 20.0, 5.0],
            },
            operations: vec![op],
        };
        let positions = vec![
            [0.0, 0.0, 0.0],
            [20.0, 0.0, 0.0],
            [20.0, 20.0, 0.0],
            [0.0, 20.0, 0.0],
            [0.0, 0.0, 5.0],
            [20.0, 0.0, 5.0],
            [20.0, 20.0, 5.0],
            [0.0, 20.0, 5.0],
        ];
        let triangles = vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        let target = TriangleSurface::new(positions, triangles)?;
        let cfg = calibr::cam::SafetyGateConfig {
            dialect: PostDialect::Fanuc,
            min_rapid_z_mm: 10.0,
            gouge_tol_mm: 0.05,
            collision_tol_mm: 0.0,
            dexel_resolution_mm: 1.0,
            expect_indexed_planes: false,
        };
        let safety = run_safety_gates(&program, &target, &cfg)?;
        assert_eq!(safety.lint_result, GateResult::Passed);
        let sheet = build_setup_sheet(&program, &safety)?;
        let drawing = super::setup_sheet_drawing(&sheet)?;
        let svg = calibr::draw::export_sheet_svg(&drawing)?;
        assert!(svg.contains("SETUP SHEET: SHEET_TEST"));
        assert!(svg.contains("Gate 6:"));
        assert!(svg.contains("T03"));
        assert_eq!(drawing.metadata.part_number, "");
        assert_eq!(drawing.metadata.material, "");
        assert!(!svg.contains("6061"));
        assert!(!svg.contains("CAL-0001"));
        Ok(())
    }

    #[test]
    fn cli_cam_uses_tool_from_library() -> Result<(), Box<dyn std::error::Error>> {
        let guard = make_temp_dir("cam_tools")?;
        let part_path = guard.0.join("block.calibr");
        let nc_path = guard.0.join("block.nc");
        let tools_path = guard.0.join("shop.calibr-tools");
        new_block(&part_path, "Fixture Block")?;
        let tool = ToolSpec::flat_endmill(4, 8.0, 24.0, 9000.0, 700.0, 250.0);
        fs::write(&tools_path, ToolLibrary::new(vec![tool])?.to_text())?;
        let run = |extra: &[&str]| {
            let mut args = vec![
                "calibr".to_string(),
                "cam".to_string(),
                part_path.display().to_string(),
                "--output".to_string(),
                nc_path.display().to_string(),
                "--tools".to_string(),
                tools_path.display().to_string(),
            ];
            args.extend(extra.iter().map(|s| s.to_string()));
            Cli::try_parse_from(args).map(dispatch)
        };
        let json = run(&["--tool-id", "4", "--json"])??;
        let parsed: serde_json::Value = serde_json::from_str(&json)?;
        assert_eq!(parsed["tool_diameter_mm"], serde_json::json!(8.0));
        let gcode = fs::read_to_string(&nc_path)?;
        assert!(gcode.contains("T04 M06"));
        assert!(gcode.contains("S9000 M03"));

        fs::remove_file(&nc_path)?;
        assert!(run(&[])?.is_err());
        assert!(run(&["--tool-id", "9"])?.is_err());
        fs::write(&tools_path, "format_version = 2\n")?;
        assert!(run(&["--tool-id", "4"])?.is_err());
        assert!(!nc_path.exists());
        Ok(())
    }

    fn run_cam_with_tool(
        label: &str,
        tool: ToolSpec,
    ) -> Result<(Result<String, String>, bool), Box<dyn std::error::Error>> {
        let guard = make_temp_dir(label)?;
        let part_path = guard.0.join("block.calibr");
        let nc_path = guard.0.join("block.nc");
        let tools_path = guard.0.join("tools.calibr-tools");
        new_block(&part_path, "Fixture Block")?;
        let id = tool.id.to_string();
        fs::write(&tools_path, ToolLibrary::new(vec![tool])?.to_text())?;
        let cli = Cli::try_parse_from([
            "calibr",
            "cam",
            &part_path.display().to_string(),
            "--output",
            &nc_path.display().to_string(),
            "--tools",
            &tools_path.display().to_string(),
            "--tool-id",
            &id,
        ])?;
        let result = dispatch(cli).map_err(|e| e.to_string());
        Ok((result, nc_path.exists()))
    }

    #[test]
    fn cli_cam_refuses_a_colliding_tool_without_setup_sheet()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut tool = ToolSpec::flat_endmill(4, 6.0, 8.0, 8000.0, 600.0, 200.0);
        tool.stickout_mm = 9.0;
        let (result, written) = run_cam_with_tool("cam_collision", tool)?;
        assert!(
            result
                .as_ref()
                .is_err_and(|m| m.contains("collision") && m.contains("nothing written")),
            "{result:?}"
        );
        assert!(!written);
        Ok(())
    }

    #[test]
    fn cli_cam_refuses_a_cut_deeper_than_the_flute() -> Result<(), Box<dyn std::error::Error>> {
        let mut tool = ToolSpec::flat_endmill(4, 8.0, 2.0, 9000.0, 700.0, 250.0);
        tool.shank_diameter_mm = 7.9;
        tool.stickout_mm = 20.0;
        let (result, written) = run_cam_with_tool("cam_flute", tool)?;
        assert!(
            result.as_ref().is_err_and(|m| m.contains("flute length")),
            "{result:?}"
        );
        assert!(!written);
        Ok(())
    }

    #[test]
    fn cli_cam_accepts_a_shank_up_to_the_cutter_size() -> Result<(), Box<dyn std::error::Error>> {
        for shank in [5.97, 5.999, 6.0] {
            let mut tool = ToolSpec::flat_endmill(4, 6.0, 8.0, 8000.0, 600.0, 200.0);
            tool.shank_diameter_mm = shank;
            tool.stickout_mm = 27.0;
            let (result, written) = run_cam_with_tool("cam_shank", tool)?;
            assert!(result.is_ok(), "shank {shank}: {result:?}");
            assert!(written);
        }
        Ok(())
    }

    #[test]
    fn cli_cam_indexed_and_backend_flags_work() -> Result<(), Box<dyn std::error::Error>> {
        let guard = make_temp_dir("cam_indexed")?;
        let part_path = guard.0.join("indexed_block.calibr");
        let fanuc_nc = guard.0.join("indexed_fanuc.nc");
        let siemens_nc = guard.0.join("indexed_siemens.nc");
        cmd_new(&part_path, CliUnit::Mm, "Indexed Block")?;

        let fanuc_cli = Cli::try_parse_from([
            "calibr",
            "cam",
            &part_path.display().to_string(),
            "--output",
            &fanuc_nc.display().to_string(),
            "--dialect",
            "fanuc",
            "--indexed",
            "--tilt-b",
            "-10.0",
            "--backend",
            "cpu",
            "--json",
        ])?;
        let gouging_cli = Cli::try_parse_from([
            "calibr",
            "cam",
            &part_path.display().to_string(),
            "--output",
            &guard.0.join("gouging.nc").display().to_string(),
            "--indexed",
            "--tilt-a",
            "15.0",
            "--tilt-b",
            "-10.0",
            "--tilt-c",
            "5.0",
        ])?;
        let gouging_err = dispatch(gouging_cli).err().map(|e| e.to_string());
        assert!(
            gouging_err
                .as_deref()
                .is_some_and(|m| m.contains("gouge check failed"))
        );
        assert!(!guard.0.join("gouging.nc").exists());
        let fanuc_val: serde_json::Value = serde_json::from_str(&dispatch(fanuc_cli)?)?;
        assert_eq!(fanuc_val["indexed"], serde_json::json!(true));
        assert_eq!(fanuc_val["safety_gates"], serde_json::json!(INDEXED_PASS));
        assert_eq!(
            fanuc_val["uncut_material"],
            serde_json::json!(
                "not checked: the uncut material gate does not cover indexed toolpaths"
            )
        );
        assert_eq!(fanuc_val["backend"], serde_json::json!("cpu"));
        assert_eq!(fanuc_val["tilt_deg"], serde_json::json!([0.0, -10.0, 0.0]));
        let fanuc_gcode = fs::read_to_string(&fanuc_nc)?;
        assert!(fanuc_gcode.contains("G68.2"));
        assert!(fanuc_gcode.contains("G53.1"));
        assert!(fanuc_gcode.contains("G69"));

        let siemens_cli = Cli::try_parse_from([
            "calibr",
            "cam",
            &part_path.display().to_string(),
            "--output",
            &siemens_nc.display().to_string(),
            "--dialect",
            "siemens",
            "--indexed",
            "--tilt-b",
            "-10.0",
        ])?;
        let siemens_text = dispatch(siemens_cli)?;
        assert!(siemens_text.contains(&format!("  safety gates: {INDEXED_PASS}\n")));
        let siemens_gcode = fs::read_to_string(&siemens_nc)?;
        assert!(siemens_gcode.contains("CYCLE800(1,\"TABLE\",100000,57,"));
        assert!(siemens_gcode.contains("CYCLE800()"));

        #[cfg(not(feature = "wgpu"))]
        {
            let wgpu_nc = guard.0.join("wgpu.nc");
            let wgpu_cli = Cli::try_parse_from([
                "calibr",
                "cam",
                &part_path.display().to_string(),
                "--output",
                &wgpu_nc.display().to_string(),
                "--backend",
                "wgpu",
            ])?;
            let err = dispatch(wgpu_cli).err().ok_or("expected wgpu cam error")?;
            assert!(err.to_string().contains("--features wgpu"));
        }
        Ok(())
    }

    fn flute_names(message: &str) -> Vec<&str> {
        message
            .split("cut deeper than flute length in '")
            .skip(1)
            .filter_map(|rest| rest.split('\'').next())
            .collect()
    }

    fn short_flute_tool() -> ToolSpec {
        let mut tool = ToolSpec::flat_endmill(4, 8.0, 2.0, 9000.0, 700.0, 250.0);
        tool.shank_diameter_mm = 7.9;
        tool.stickout_mm = 20.0;
        tool
    }

    #[test]
    fn cli_cam_indexed_refuses_a_tilted_cut_deeper_than_the_flute()
    -> Result<(), Box<dyn std::error::Error>> {
        let guard = make_temp_dir("cam_ix_flute")?;
        let part_path = guard.0.join("block.calibr");
        let tools_path = guard.0.join("tools.calibr-tools");
        new_block(&part_path, "Fixture Block")?;
        fs::write(
            &tools_path,
            ToolLibrary::new(vec![short_flute_tool()])?.to_text(),
        )?;
        let kept = guard.0.join("kept.nc");
        fs::write(&kept, b"sentinel\r\n\0")?;
        let fresh = guard.0.join("fresh.nc");
        for nc_path in [&fresh, &kept] {
            let cli = Cli::try_parse_from([
                "calibr",
                "cam",
                &part_path.display().to_string(),
                "--output",
                &nc_path.display().to_string(),
                "--tools",
                &tools_path.display().to_string(),
                "--tool-id",
                "4",
                "--indexed",
                "--tilt-b",
                "-10",
            ])?;
            let message = dispatch(cli)
                .err()
                .map(|e| e.to_string())
                .ok_or("CAM should have refused")?;
            assert!(message.contains("nothing written"), "{message}");
            assert!(!flute_names(&message).is_empty(), "{message}");
        }
        assert!(!fresh.exists());
        assert_eq!(fs::read(&kept)?, b"sentinel\r\n\0");
        Ok(())
    }

    #[test]
    fn cli_cam_indexed_without_tilt_names_the_same_flute_overruns()
    -> Result<(), Box<dyn std::error::Error>> {
        let guard = make_temp_dir("cam_ix_flat_flute")?;
        let part_path = guard.0.join("block.calibr");
        let tools_path = guard.0.join("tools.calibr-tools");
        new_block(&part_path, "Fixture Block")?;
        fs::write(
            &tools_path,
            ToolLibrary::new(vec![short_flute_tool()])?.to_text(),
        )?;
        let nc_path = guard.0.join("block.nc");
        let run = |extra: &[&str]| -> Result<String, Box<dyn std::error::Error>> {
            let mut args = vec![
                "calibr".to_string(),
                "cam".to_string(),
                part_path.display().to_string(),
                "--output".to_string(),
                nc_path.display().to_string(),
                "--tools".to_string(),
                tools_path.display().to_string(),
                "--tool-id".to_string(),
                "4".to_string(),
            ];
            args.extend(extra.iter().map(|s| s.to_string()));
            Ok(dispatch(Cli::try_parse_from(args)?)
                .err()
                .map(|e| e.to_string())
                .ok_or("CAM should have refused")?)
        };
        let flat = run(&[])?;
        let indexed = run(&["--indexed"])?;
        assert!(!flute_names(&flat).is_empty(), "{flat}");
        assert_eq!(flute_names(&indexed), flute_names(&flat), "{indexed}");
        assert!(!nc_path.exists());
        Ok(())
    }

    #[test]
    fn cli_cam_indexed_accepts_the_default_tool_on_the_fixture_block()
    -> Result<(), Box<dyn std::error::Error>> {
        let guard = make_temp_dir("cam_ix_default")?;
        let part_path = guard.0.join("block.calibr");
        new_block(&part_path, "Fixture Block")?;
        for dialect in ["fanuc", "siemens"] {
            let nc_path = guard.0.join(format!("{dialect}.nc"));
            let cli = Cli::try_parse_from([
                "calibr",
                "cam",
                &part_path.display().to_string(),
                "--output",
                &nc_path.display().to_string(),
                "--dialect",
                dialect,
                "--indexed",
                "--tilt-b",
                "-10",
            ])?;
            let text = dispatch(cli)?;
            assert!(
                text.contains(&format!("  safety gates: {INDEXED_PASS}\n")),
                "{text}"
            );
            assert!(nc_path.exists());
        }
        Ok(())
    }

    #[test]
    fn cli_cam_indexed_reads_the_full_tilted_depth() -> Result<(), Box<dyn std::error::Error>> {
        let guard = make_temp_dir("cam_ix_depth")?;
        let part_path = guard.0.join("block.calibr");
        let tools_path = guard.0.join("tools.calibr-tools");
        let nc_path = guard.0.join("block.nc");
        new_block(&part_path, "Fixture Block")?;
        for (diameter, tilt, too_short, long_enough) in [
            (8.0, "-20", 4.303, 4.326),
            (8.0, "-25", 4.823, 4.859),
            (8.0, "-30", 5.0, 5.264),
            (8.0, "-30", 5.247, 5.264),
            (8.0, "-45", 5.645, 5.683),
            (6.0, "-30", 3.747, 3.764),
        ] {
            for (flute, fits) in [(too_short, false), (long_enough, true)] {
                let mut tool = ToolSpec::flat_endmill(4, diameter, flute, 9000.0, 700.0, 250.0);
                tool.shank_diameter_mm = diameter - 0.1;
                tool.stickout_mm = 40.0;
                fs::write(&tools_path, ToolLibrary::new(vec![tool])?.to_text())?;
                let tilt_arg = format!("--tilt-b={tilt}");
                let cli = Cli::try_parse_from([
                    "calibr",
                    "cam",
                    &part_path.display().to_string(),
                    "--output",
                    &nc_path.display().to_string(),
                    "--tools",
                    &tools_path.display().to_string(),
                    "--tool-id",
                    "4",
                    "--indexed",
                    &tilt_arg,
                ])?;
                let result = dispatch(cli).map_err(|e| e.to_string());
                if fits {
                    assert!(result.is_ok(), "{diameter} {tilt} {flute}: {result:?}");
                    fs::remove_file(&nc_path)?;
                } else {
                    assert!(
                        result.as_ref().is_err_and(|m| m.contains("flute length")),
                        "{diameter} {tilt} {flute}: {result:?}"
                    );
                    assert!(!nc_path.exists());
                }
            }
        }
        Ok(())
    }

    const INDEXED_PASS: &str = "lint, gouge, and shank, holder and rapid-flute collision passed against the finished part on the modelled toolpath; flute length passed against the stock along the setup tool axis; not checked: uncut material, machine retracts, rotary index moves, controller tilted-plane transform";

    /// Runs `cam --indexed` with `tool` onto an existing sentinel file and a new path, expecting a collision refusal.
    fn assert_indexed_collision(
        label: &str,
        tool: ToolSpec,
        extra: &[&str],
        hits: &str,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let guard = make_temp_dir(label)?;
        let part_path = guard.0.join("block.calibr");
        let tools_path = guard.0.join("tools.calibr-tools");
        new_block(&part_path, "Fixture Block")?;
        let id = tool.id.to_string();
        fs::write(&tools_path, ToolLibrary::new(vec![tool])?.to_text())?;
        let kept = guard.0.join("kept.nc");
        fs::write(&kept, b"sentinel\r\n\0")?;
        let fresh = guard.0.join("fresh.nc");
        for nc_path in [&fresh, &kept] {
            let mut args = vec![
                "calibr".to_string(),
                "cam".to_string(),
                part_path.display().to_string(),
                "--output".to_string(),
                nc_path.display().to_string(),
                "--tools".to_string(),
                tools_path.display().to_string(),
                "--tool-id".to_string(),
                id.clone(),
                "--indexed".to_string(),
            ];
            args.extend(extra.iter().map(|s| s.to_string()));
            let message = dispatch(Cli::try_parse_from(args)?)
                .err()
                .map(|e| e.to_string())
                .ok_or("CAM should have refused")?;
            assert!(
                message.contains("collision") && message.contains("nothing written"),
                "{message}"
            );
            assert!(message.contains(hits), "{message}");
        }
        assert!(!fresh.exists());
        assert_eq!(fs::read(&kept)?, b"sentinel\r\n\0");
        Ok(())
    }

    #[test]
    fn cli_cam_indexed_refuses_a_shank_collision() -> Result<(), Box<dyn std::error::Error>> {
        let mut tool = ToolSpec::flat_endmill(4, 6.0, 8.0, 8000.0, 600.0, 200.0);
        tool.stickout_mm = 27.0;
        tool.shank_diameter_mm = 8.0;
        assert_indexed_collision("cam_ix_shank", tool.clone(), &[], " 0 holder")?;
        assert_indexed_collision("cam_ix_tilt", tool, &["--tilt-b", "-10.0"], " 0 holder")
    }

    #[test]
    fn cli_cam_indexed_refuses_a_holder_collision() -> Result<(), Box<dyn std::error::Error>> {
        let mut tool = ToolSpec::flat_endmill(4, 6.0, 8.0, 8000.0, 600.0, 200.0);
        tool.stickout_mm = 8.0;
        assert_indexed_collision("cam_ix_holder", tool, &[], "hit: 0 shank")
    }

    #[test]
    fn cli_accel_evaluates_all_four_calculators() -> Result<(), Box<dyn std::error::Error>> {
        let gear_cli = Cli::try_parse_from(["calibr", "accel", "gear", "--json"])?;
        let gear_val: serde_json::Value = serde_json::from_str(&dispatch(gear_cli)?)?;
        assert_eq!(gear_val["kind"], serde_json::json!("gear"));
        let pitch_d = gear_val["geometry"]["pitch_diameter_mm"]
            .as_f64()
            .ok_or("missing pitch_diameter_mm")?;
        assert!((pitch_d - 40.0).abs() < 1.0e-9);
        assert!(
            gear_val["stress"]["bending_safety_factor"]
                .as_f64()
                .unwrap_or(0.0)
                > 1.0
        );

        let bolt_cli = Cli::try_parse_from(["calibr", "accel", "bolt", "--json"])?;
        let bolt_val: serde_json::Value = serde_json::from_str(&dispatch(bolt_cli)?)?;
        assert_eq!(bolt_val["kind"], serde_json::json!("bolt"));
        assert!(
            bolt_val["result"]["installation_torque_nm"]
                .as_f64()
                .unwrap_or(0.0)
                > 50.0
        );
        assert!(
            bolt_val["result"]["yield_safety_factor"]
                .as_f64()
                .unwrap_or(0.0)
                > 1.0
        );

        let bearing_cli = Cli::try_parse_from(["calibr", "accel", "bearing", "--json"])?;
        let bearing_val: serde_json::Value = serde_json::from_str(&dispatch(bearing_cli)?)?;
        assert_eq!(bearing_val["kind"], serde_json::json!("bearing"));
        assert!(bearing_val["result"]["l10h_hours"].as_f64().unwrap_or(0.0) > 1000.0);

        let spring_cli = Cli::try_parse_from(["calibr", "accel", "spring", "--json"])?;
        let spring_val: serde_json::Value = serde_json::from_str(&dispatch(spring_cli)?)?;
        assert_eq!(spring_val["kind"], serde_json::json!("spring"));
        assert_eq!(
            spring_val["result"]["buckling_safe"],
            serde_json::json!(true)
        );
        assert!(
            spring_val["result"]["spring_rate_n_per_mm"]
                .as_f64()
                .unwrap_or(0.0)
                > 0.0
        );

        // Verify concise human-readable output mode.
        let text_cli = Cli::try_parse_from(["calibr", "accel", "gear"])?;
        let text = dispatch(text_cli)?;
        assert!(text.contains("accel gear"));
        assert!(text.contains("pitch_dia=40.000 mm"));
        Ok(())
    }
}

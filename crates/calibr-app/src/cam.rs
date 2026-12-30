//! Interactive CNC CAM Workbench state, 3D toolpath backplot segments,
//! dexel stock removal preview meshes, and G-code post-processing for Calibr Studio.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cadr::brep::{BrepModel, SolidId, TessellationLod};
use calibr::cam::{
    AdaptivePocketConfig, BrepMachiningFeatures, CURVED_REFUSAL, CamProgram, CollisionReport,
    Contour2dConfig, ContourSide, DexelGrid, DrillCycleConfig, DrillHole, FaceConfig,
    GcodeLintReport, GcodeSummary, GougeReport, ParallelFinishConfig, PostDialect, StockSpec,
    ToolKind, ToolLibrary, ToolMove, ToolSpec, ToolpathOperation, TriangleSurface,
    WorkCoordinateSystem, WorkOffset, check_program_rapids, check_toolpath_collisions,
    extract_brep_machining_features, generate_adaptive_pocket, generate_contour_2d,
    generate_drill_cycles, generate_face, generate_parallel_surface_finish, is_flat_and_straight,
    outline_milling, rapid_refusal_lines, validate_gcode, verify_toolpath_gouges,
};
use calibr::view::{OverlayLine3d, OverlayMesh3d, ToolpathMoveKind, ToolpathSegment3d};
use serde::{Deserialize, Serialize};

use crate::document::replace_output_file;
use crate::error::AppError;
use crate::state::{InspectorPanel, StudioState, WorkspaceMode};

mod post_gate;
use post_gate::{GatedPost, gated_post};

mod advice;
pub use advice::{AdviceInputs, AdviceReadout, CuttingRow, open_cutting_data_dialog};

const CAM_REMOVED_STOCK_RGBA: [f32; 4] = [0.22, 0.66, 0.92, 0.34];
const CAM_STOCK_FACE_RGBA: [f32; 4] = [0.35, 0.65, 0.90, 0.18];
const CAM_STOCK_EDGE_RGBA: [f32; 4] = [0.40, 0.72, 0.95, 0.65];

/// Refuses an operation that follows straight segments on a part with a curve.
fn refuse_curved_outline(model: &BrepModel, solid_id: SolidId) -> Result<(), AppError> {
    if is_flat_and_straight(model, solid_id) {
        return Ok(());
    }
    Err(AppError::Render(format!(
        "{CURVED_REFUSAL}; disable that operation"
    )))
}

/// Supported CAM operation types configurable in `InspectorPanel::CamSetup`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CamOpKind {
    /// Facing passes from the stock top down to the part top.
    Face,
    /// 2.5D cutter-compensated contour profiling.
    Contour2d,
    /// 2.5D constant-engagement adaptive pocket clearing.
    AdaptivePocket,
    /// Spot or peck drilling canned cycle (`G81`/`G83`).
    Drill,
    /// 3-axis parallel ball-endmill surface finishing.
    ParallelFinish,
}

impl CamOpKind {
    /// Human-readable operation kind label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Face => "Face",
            Self::Contour2d => "2D Contour",
            Self::AdaptivePocket => "Adaptive Pocket",
            Self::Drill => "Drill Cycle",
            Self::ParallelFinish => "Parallel Finish",
        }
    }
}

/// Editable CAM operation entry stored in [`CamWorkbenchState`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CamOpEntry {
    /// Stable operation entry identifier.
    pub id: u64,
    /// User-visible operation name.
    pub name: String,
    /// Machining operation kind.
    pub kind: CamOpKind,
    /// Assigned tool station ID from `CamWorkbenchState::tools`.
    pub tool_id: u32,
    /// Whether this operation is included when generating toolpaths.
    pub enabled: bool,
    /// Axial stepdown per pass in millimeters.
    pub stepdown_mm: f64,
    /// Radial stepover in millimeters (pocket & parallel finish).
    pub stepover_mm: f64,
    /// Radial or surface stock allowance in millimeters.
    pub stock_to_leave_mm: f64,
    /// Parallel finishing scan angle in degrees.
    pub scan_angle_deg: f64,
    /// Optional peck depth for drilling cycles in millimeters.
    pub peck_depth_mm: Option<f64>,
    /// Cutter compensation side for 2D contour operations.
    pub contour_side: ContourSide,
    /// The tool the user last picked for this operation. Generation uses the tool number only
    /// while the library still holds this same tool.
    #[serde(default)]
    pub picked_tool: Option<ToolSpec>,
}

/// One value typed, picked or added in CAM setup.
#[derive(Debug, Clone, Copy)]
pub(crate) enum CamEdit {
    AddOperation(CamOpKind),
    AddTool(ToolKind),
    ToggleOperation(usize),
    PickTool(usize, u32),
    Stepdown(usize, f64),
    Stepover(usize, f64),
    Allowance(usize, f64),
    ScanAngle(usize, f64),
    ContourSide(usize, ContourSide),
    ToolKind(usize, ToolKind),
    Diameter(usize, f64),
    FluteLength(usize, f64),
    Spindle(usize, f64),
    Feed(usize, f64),
    Plunge(usize, f64),
    StockMin(usize, f64),
    StockMax(usize, f64),
    FitStock,
    WcsOffset(WorkOffset),
    WcsOrigin(usize, f64),
    SafeZ(f64),
}

/// Interactive CAM Workbench state stored on [`StudioState`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CamWorkbenchState {
    /// Active segmented tab inside `InspectorPanel::CamSetup` (`"Setup"|"Tools"|"Operations"|"Post"`).
    pub tab: String,
    /// Configured raw stock geometry.
    pub stock: StockSpec,
    /// When `true`, user manually customized stock bounds and auto-fit will not overwrite them.
    pub stock_manual: bool,
    /// Work coordinate system datum (`G54`..`G59`, origin).
    pub wcs: WorkCoordinateSystem,
    /// Safe rapid clearance Z height in millimeters.
    pub safe_z_mm: f64,
    /// Whether the user typed `safe_z_mm`, so that no sync may change it.
    #[serde(default)]
    pub safe_z_manual: bool,
    /// Tool magazine / library available to operations.
    pub tools: Vec<ToolSpec>,
    /// Whether a tool library file has been loaded. Once it has, no operation gets a tool on its own.
    #[serde(default)]
    pub library_loaded: bool,
    /// Zero-based selected tool index inside `tools`.
    pub selected_tool_idx: usize,
    /// Ordered CAM operation queue.
    pub operations: Vec<CamOpEntry>,
    /// Zero-based selected operation index inside `operations`.
    pub selected_op_idx: usize,
    /// Monotonic operation ID allocator.
    pub next_op_id: u64,
    /// Most recently generated CAM program.
    pub program: Option<CamProgram>,
    /// Most recently simulated uniform 2D dexel stock removal grid.
    pub dexel_grid: Option<DexelGrid>,
    /// Whether to display 3D toolpath backplot overlay lines in the viewport.
    pub show_backplot: bool,
    /// Whether to display translucent dexel/stock preview mesh in the viewport.
    pub show_dexel_preview: bool,
    /// Active CNC controller dialect for G-code post-processing.
    pub dialect: PostDialect,
    /// Post-processed G-code text.
    pub gcode_text: String,
    /// Lexical/modal validation summary for `gcode_text`.
    pub gcode_summary: Option<GcodeSummary>,
    /// Safety lint report for `gcode_text`.
    pub gcode_lint: Option<GcodeLintReport>,
    /// Why the safety gates refused the last post, if they did.
    #[serde(default)]
    pub gate_refusal: Option<String>,
    /// Dexel gouge check report against target B-Rep surface.
    pub gouge_report: Option<GougeReport>,
    /// Holder/shank/rapid collision report against target B-Rep surface.
    pub collision_report: Option<CollisionReport>,
    /// Why the last verification run could not complete a gouge or collision check.
    pub verification_error: Option<String>,
    /// Total toolpath length across operations in millimeters.
    pub toolpath_length_mm: f64,
    /// Estimated machining cycle time in minutes.
    pub cycle_time_min: f64,
    /// Latest extracted B-Rep machining features (outer loop, pockets, holes).
    pub extracted_features: Option<BrepMachiningFeatures>,
    /// Status summary string displayed in `CamSetup`.
    pub status: Option<String>,
    /// Most recent CAM generation or simulation error message.
    pub error: Option<String>,
    /// Cutting data and inputs of the feeds and speeds advice.
    #[serde(default)]
    pub advice: AdviceInputs,
}

/// Warning message shown when posting CNC G-code is requested before dexel gouge/collision verification passes.
pub const CAM_POST_VERIFY_GATE_MSG: &str = "Run Simulate & Verify (0 gouges) before posting G-Code";

impl CamWorkbenchState {
    /// Drops everything computed from the part: program, G-code, reports and features.
    pub(crate) fn discard_results(&mut self) {
        self.program = None;
        self.gcode_text.clear();
        self.gcode_summary = None;
        self.gcode_lint = None;
        self.gate_refusal = None;
        self.dexel_grid = None;
        self.gouge_report = None;
        self.collision_report = None;
        self.verification_error = None;
        self.toolpath_length_mm = 0.0;
        self.cycle_time_min = 0.0;
        self.extracted_features = None;
        self.status = None;
    }

    /// Returns `true` when the gouge check and every operation's collision check ran and passed.
    #[must_use]
    pub fn is_verified_for_post(&self) -> bool {
        self.post_block_reason().is_none()
    }

    /// Returns why posting is blocked, or `None` when the program is verified.
    #[must_use]
    pub fn post_block_reason(&self) -> Option<String> {
        let not_run = || Some(CAM_POST_VERIFY_GATE_MSG.to_owned());
        if self.dexel_grid.is_none() {
            return self.gate_refusal.clone().or_else(not_run);
        }
        if let Some(error) = &self.verification_error {
            return Some(format!("Posting blocked: {error}"));
        }
        let Some(gouge) = &self.gouge_report else {
            return not_run();
        };
        if !gouge.passed {
            return Some(format!(
                "Posting blocked: gouge check found {:.3} mm gouge",
                gouge.max_gouge_mm
            ));
        }
        let Some(collision) = &self.collision_report else {
            return not_run();
        };
        if !collision.passed {
            let hits = collision
                .shank_collision_count
                .saturating_add(collision.holder_collision_count)
                .saturating_add(collision.rapid_collision_count);
            return Some(format!(
                "Posting blocked: collision check found {hits} hits"
            ));
        }
        self.gate_refusal.clone()
    }
}

impl CamWorkbenchState {
    /// Replaces the tool list with the tools of a `*.calibr-tools` text and selects the first
    /// tool. A text that does not parse, or has no tools, leaves the tool list unchanged and
    /// sets [`Self::error`].
    pub fn load_tool_library_text(&mut self, text: &str) -> Result<usize, AppError> {
        let outcome = ToolLibrary::parse(text)
            .map_err(|err| err.to_string())
            .and_then(|library| {
                if library.tools.is_empty() {
                    Err("the tool library has no tools".to_owned())
                } else {
                    Ok(library.tools)
                }
            });
        match outcome {
            Ok(tools) => {
                let count = tools.len();
                if !self.library_loaded {
                    for entry in &mut self.operations {
                        entry.picked_tool = None;
                    }
                }
                self.tools = tools;
                self.library_loaded = true;
                self.advice.flutes.clear();
                self.selected_tool_idx = 0;
                self.clear_generated_results();
                self.error = None;
                self.status = Some(format!("Loaded {count} tool(s) from the tool library"));
                Ok(count)
            }
            Err(message) => {
                self.error = Some(message.clone());
                Err(AppError::Render(message))
            }
        }
    }

    /// Points operation `op_idx` at tool number `tool_id` and records the library tool with that
    /// number as the one the user picked for it. An unknown number records no tool, so the
    /// operation refuses to generate.
    pub fn pick_operation_tool(&mut self, op_idx: usize, tool_id: u32) {
        let picked = tool_with_id(&self.tools, tool_id);
        if let Some(entry) = self.operations.get_mut(op_idx) {
            entry.tool_id = tool_id;
            entry.picked_tool = picked;
        }
        self.clear_generated_results();
    }

    /// Tool number and picked tool for an operation the app seeds or adds on its own. With a
    /// library loaded it is number 0 and nothing picked, so the user must pick a tool first.
    fn seeded_tool(&self, number: u32) -> (u32, Option<ToolSpec>) {
        if self.library_loaded {
            (0, None)
        } else {
            (number, tool_with_id(&self.tools, number))
        }
    }

    /// Returns tool `idx` for editing. Any edit makes the generated program stale, so the
    /// generated results are dropped first.
    pub fn edit_tool(&mut self, idx: usize) -> Option<&mut ToolSpec> {
        self.clear_generated_results();
        self.tools.get_mut(idx)
    }

    /// Returns operation `idx` for editing, dropping the generated results first.
    pub(crate) fn edit_operation(&mut self, idx: usize) -> Option<&mut CamOpEntry> {
        self.clear_generated_results();
        self.operations.get_mut(idx)
    }

    /// Drops the generated program, simulation, verification and posted G-code, which were
    /// made with the previous setup, tools or operations.
    fn clear_generated_results(&mut self) {
        self.program = None;
        self.dexel_grid = None;
        self.gouge_report = None;
        self.collision_report = None;
        self.verification_error = None;
        self.gcode_text.clear();
        self.gcode_summary = None;
        self.gcode_lint = None;
        self.gate_refusal = None;
        self.toolpath_length_mm = 0.0;
        self.cycle_time_min = 0.0;
        self.status = None;
    }

    /// Reads a `*.calibr-tools` file and loads it with [`Self::load_tool_library_text`].
    pub fn load_tool_library_file(&mut self, path: &Path) -> Result<usize, AppError> {
        match std::fs::read_to_string(path) {
            Ok(text) => self.load_tool_library_text(&text),
            Err(err) => {
                let message = format!("cannot read {}: {err}", path.display());
                self.error = Some(message.clone());
                Err(AppError::Render(message))
            }
        }
    }
}

/// Returns a copy of the library tool numbered `id`, if there is one.
fn tool_with_id(tools: &[ToolSpec], id: u32) -> Option<ToolSpec> {
    tools.iter().find(|tool| tool.id == id).cloned()
}

/// Returns the tool an operation may use: the tool numbered like the operation, only if it is
/// still the tool the user picked for that operation. No other tool is ever used.
fn operation_tool(tools: &[ToolSpec], entry: &CamOpEntry) -> Result<ToolSpec, AppError> {
    if entry.picked_tool.is_none() {
        return Err(AppError::Render(format!(
            "operation '{}' has no tool; pick or confirm a tool for it",
            entry.name
        )));
    }
    let tool = tools
        .iter()
        .find(|tool| tool.id == entry.tool_id)
        .ok_or_else(|| {
            AppError::Render(format!(
                "operation '{}' uses T{}, which is not in the tool library; pick a tool for it",
                entry.name, entry.tool_id
            ))
        })?;
    if entry.picked_tool.as_ref() != Some(tool) {
        return Err(AppError::Render(format!(
            "operation '{}' uses T{}, which changed since it was picked; pick the tool again",
            entry.name, entry.tool_id
        )));
    }
    Ok(tool.clone())
}

/// Refuses an operation whose tool is not of the kind it needs. No other tool is made in its
/// place.
fn require_tool_kind(op_name: &str, tool: &ToolSpec, kind: ToolKind) -> Result<(), AppError> {
    if tool.kind == kind {
        return Ok(());
    }
    Err(AppError::Render(format!(
        "operation '{op_name}' needs a {}; T{} is not one",
        tool_kind_name(kind),
        tool.id
    )))
}

/// Returns the name of `kind` used in messages.
const fn tool_kind_name(kind: ToolKind) -> &'static str {
    match kind {
        ToolKind::TwistDrill => "twist drill",
        ToolKind::BallEndMill => "ball end mill",
        _ => "tool of another kind",
    }
}

/// Opens a native file picker for `*.calibr-tools` files. Returns `None` when canceled or when
/// no desktop display session is active.
#[must_use]
pub fn open_tool_library_dialog() -> Option<PathBuf> {
    if !crate::document::has_native_file_dialog() {
        return None;
    }
    rfd::FileDialog::new()
        .set_title("Load CAM Tool Library")
        .add_filter("Calibr tool library", &["calibr-tools"])
        .pick_file()
}

/// Opens a native save dialog for a `*.calibr-tools` file. Returns `None` when canceled or when
/// no desktop display session is active.
#[must_use]
pub fn save_tool_library_dialog() -> Option<PathBuf> {
    if !crate::document::has_native_file_dialog() {
        return None;
    }
    rfd::FileDialog::new()
        .set_title("Save CAM Tool Library")
        .set_file_name("tools.calibr-tools")
        .add_filter("Calibr tool library", &["calibr-tools"])
        .save_file()
}

impl Default for CamWorkbenchState {
    fn default() -> Self {
        Self {
            tab: "Setup".to_owned(),
            stock: StockSpec::BoxStock {
                min_mm: [-2.0, -2.0, -1.0],
                max_mm: [62.0, 42.0, 21.0],
            },
            stock_manual: false,
            wcs: WorkCoordinateSystem::default(),
            safe_z_mm: 30.0,
            safe_z_manual: false,
            tools: default_tool_library(),
            library_loaded: false,
            selected_tool_idx: 0,
            operations: Vec::new(),
            selected_op_idx: 0,
            next_op_id: 1,
            program: None,
            dexel_grid: None,
            show_backplot: true,
            show_dexel_preview: true,
            dialect: PostDialect::Fanuc,
            gcode_text: String::new(),
            gcode_summary: None,
            gcode_lint: None,
            gate_refusal: None,
            gouge_report: None,
            collision_report: None,
            verification_error: None,
            toolpath_length_mm: 0.0,
            cycle_time_min: 0.0,
            extracted_features: None,
            status: None,
            error: None,
            advice: AdviceInputs::default(),
        }
    }
}

fn default_tool_library() -> Vec<ToolSpec> {
    vec![
        ToolSpec::flat_endmill(1, 6.0, 20.0, 12_000.0, 800.0, 280.0),
        ToolSpec::ball_endmill(2, 6.0, 20.0, 14_000.0, 900.0, 300.0),
        ToolSpec::twist_drill(3, 5.0, 25.0, 6_000.0, 240.0),
        ToolSpec::bull_nose_endmill(4, 8.0, 24.0, 1.0, 11_000.0, 950.0, 320.0),
    ]
}

/// Parses a post-processor dialect slug (`"fanuc"`, `"haas"`, `"siemens"`, `"grbl"`, `"linuxcnc"`).
pub(crate) fn parse_post_dialect(raw: &str) -> Result<PostDialect, AppError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "fanuc" => Ok(PostDialect::Fanuc),
        "haas" => Ok(PostDialect::Haas),
        "siemens" => Ok(PostDialect::Siemens),
        "grbl" => Ok(PostDialect::Grbl),
        "linuxcnc" | "linux_cnc" => Ok(PostDialect::LinuxCnc),
        other => Err(AppError::Cli(format!(
            "unknown CAM post dialect '{other}'; expected fanuc, haas, siemens, grbl, or linuxcnc"
        ))),
    }
}

/// Returns the canonical UI label for `dialect`.
#[must_use]
pub const fn post_dialect_label(dialect: PostDialect) -> &'static str {
    match dialect {
        PostDialect::Fanuc => "Fanuc",
        PostDialect::Haas => "Haas",
        PostDialect::Siemens => "Siemens",
        PostDialect::Grbl => "Grbl",
        PostDialect::LinuxCnc => "LinuxCNC",
    }
}

/// Returns the canonical UI label for `offset`.
#[must_use]
pub const fn work_offset_label(offset: WorkOffset) -> &'static str {
    match offset {
        WorkOffset::G54 => "G54",
        WorkOffset::G55 => "G55",
        WorkOffset::G56 => "G56",
        WorkOffset::G57 => "G57",
        WorkOffset::G58 => "G58",
        WorkOffset::G59 => "G59",
    }
}

/// Parses a WCS offset slug (`"G54"`..`"G59"`).
pub(crate) fn parse_work_offset(raw: &str) -> Result<WorkOffset, AppError> {
    match raw.trim().to_ascii_uppercase().as_str() {
        "G54" => Ok(WorkOffset::G54),
        "G55" => Ok(WorkOffset::G55),
        "G56" => Ok(WorkOffset::G56),
        "G57" => Ok(WorkOffset::G57),
        "G58" => Ok(WorkOffset::G58),
        "G59" => Ok(WorkOffset::G59),
        other => Err(AppError::Cli(format!(
            "unknown work offset '{other}'; expected G54..G59"
        ))),
    }
}

/// Gouge and collision results for one program, with why any check could not run.
struct ProgramChecks {
    gouge: Option<GougeReport>,
    collision: Option<CollisionReport>,
    error: Option<String>,
}

/// Runs the gouge check and every operation's collision check. The collision report is `None`
/// unless every operation was checked.
fn verify_program(
    grid: &DexelGrid,
    operations: &[ToolpathOperation],
    surface: &TriangleSurface,
) -> ProgramChecks {
    let mut errors = Vec::new();
    let gouge = verify_toolpath_gouges(grid, surface, 0.05)
        .map_err(|e| errors.push(format!("gouge check failed to run: {e}")))
        .ok();
    let mut reports = Vec::with_capacity(operations.len());
    for op in operations {
        match check_toolpath_collisions(op, surface, 0.02) {
            Ok(report) => reports.push(report),
            Err(e) => errors.push(format!(
                "collision check did not run for '{}': {e}",
                op.name
            )),
        }
    }
    let all_checked = reports.len() == operations.len();
    let collision = reports
        .into_iter()
        .reduce(|prev, next| CollisionReport {
            shank_collision_count: prev
                .shank_collision_count
                .saturating_add(next.shank_collision_count),
            holder_collision_count: prev
                .holder_collision_count
                .saturating_add(next.holder_collision_count),
            rapid_collision_count: prev
                .rapid_collision_count
                .saturating_add(next.rapid_collision_count),
            min_clearance_mm: prev.min_clearance_mm.min(next.min_clearance_mm),
            passed: prev.passed && next.passed,
        })
        .filter(|_| all_checked);
    ProgramChecks {
        gouge,
        collision,
        error: (!errors.is_empty()).then(|| errors.join("; ")),
    }
}

/// Converts a generated [`CamProgram`] into 3D [`ToolpathSegment3d`] backplot primitives
/// distinguishing rapid, feed, and plunge moves (subdividing circular arcs cleanly).
#[must_use]
pub fn build_cam_toolpath_segments(program: &CamProgram) -> Vec<ToolpathSegment3d> {
    let mut out = Vec::new();
    for op in &program.operations {
        let mut cursor = [0.0, 0.0, op.safe_z_mm];
        let mut has_cursor = false;
        for mv in &op.moves {
            match *mv {
                ToolMove::Rapid { target, .. } => {
                    if has_cursor {
                        out.push(ToolpathSegment3d {
                            start: cursor,
                            end: target,
                            kind: ToolpathMoveKind::Rapid,
                        });
                    }
                    cursor = target;
                    has_cursor = true;
                }
                ToolMove::Linear { target, .. } => {
                    if has_cursor {
                        let dz = target[2] - cursor[2];
                        let dxy = (target[0] - cursor[0]).hypot(target[1] - cursor[1]);
                        let kind = if dz < -1.0e-4 && dxy <= 0.25 * (-dz) {
                            ToolpathMoveKind::Plunge
                        } else {
                            ToolpathMoveKind::Feed
                        };
                        out.push(ToolpathSegment3d {
                            start: cursor,
                            end: target,
                            kind,
                        });
                    }
                    cursor = target;
                    has_cursor = true;
                }
                ToolMove::ArcCw {
                    target,
                    center_offset,
                    ..
                } => {
                    if has_cursor {
                        push_arc_segments(cursor, target, center_offset, true, &mut out);
                    }
                    cursor = target;
                    has_cursor = true;
                }
                ToolMove::ArcCcw {
                    target,
                    center_offset,
                    ..
                } => {
                    if has_cursor {
                        push_arc_segments(cursor, target, center_offset, false, &mut out);
                    }
                    cursor = target;
                    has_cursor = true;
                }
                ToolMove::DrillCycle {
                    x,
                    y,
                    z_bottom,
                    retract_z,
                    ..
                } => {
                    let top = [x, y, retract_z];
                    let bot = [x, y, z_bottom];
                    if has_cursor {
                        out.push(ToolpathSegment3d {
                            start: cursor,
                            end: top,
                            kind: ToolpathMoveKind::Rapid,
                        });
                    }
                    out.push(ToolpathSegment3d {
                        start: top,
                        end: bot,
                        kind: ToolpathMoveKind::Plunge,
                    });
                    out.push(ToolpathSegment3d {
                        start: bot,
                        end: top,
                        kind: ToolpathMoveKind::Rapid,
                    });
                    cursor = top;
                    has_cursor = true;
                }
            }
        }
    }
    out
}

fn push_arc_segments(
    start: [f64; 3],
    end: [f64; 3],
    center_offset: [f64; 2],
    cw: bool,
    out: &mut Vec<ToolpathSegment3d>,
) {
    let cx = start[0] + center_offset[0];
    let cy = start[1] + center_offset[1];
    let r = (start[0] - cx).hypot(start[1] - cy);
    if r <= 1.0e-6 {
        out.push(ToolpathSegment3d {
            start,
            end,
            kind: ToolpathMoveKind::Feed,
        });
        return;
    }
    let a0 = (start[1] - cy).atan2(start[0] - cx);
    let a1 = (end[1] - cy).atan2(end[0] - cx);
    let mut sweep = a1 - a0;
    if cw {
        while sweep >= 0.0 {
            sweep -= std::f64::consts::TAU;
        }
    } else {
        while sweep <= 0.0 {
            sweep += std::f64::consts::TAU;
        }
    }
    let steps = 12_usize;
    let mut prev = start;
    for s in 1..=steps {
        let frac = (s as f64) / (steps as f64);
        let next = if s == steps {
            end
        } else {
            let ang = a0 + frac * sweep;
            [
                cx + r * ang.cos(),
                cy + r * ang.sin(),
                start[2] + frac * (end[2] - start[2]),
            ]
        };
        out.push(ToolpathSegment3d {
            start: prev,
            end: next,
            kind: ToolpathMoveKind::Feed,
        });
        prev = next;
    }
}

fn stock_resolution_mm(smin: [f64; 3], smax: [f64; 3]) -> f64 {
    let span_xy = (smax[0] - smin[0])
        .abs()
        .max((smax[1] - smin[1]).abs())
        .max(1.0);
    (span_xy / 32.0).clamp(0.5, 2.5)
}

/// Builds a translucent 3D [`OverlayMesh3d`] representing a simulated [`DexelGrid`] stock heightfield.
#[must_use]
pub fn build_dexel_preview_mesh(grid: &DexelGrid) -> OverlayMesh3d {
    let mut positions: Vec<[f64; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut indices: Vec<[u32; 3]> = Vec::new();

    let push_quad = |p0: [f64; 3],
                     p1: [f64; 3],
                     p2: [f64; 3],
                     p3: [f64; 3],
                     n: [f32; 3],
                     positions: &mut Vec<[f64; 3]>,
                     normals: &mut Vec<[f32; 3]>,
                     indices: &mut Vec<[u32; 3]>| {
        if let Ok(base) = u32::try_from(positions.len()) {
            positions.extend_from_slice(&[p0, p1, p2, p3]);
            normals.extend_from_slice(&[n, n, n, n]);
            indices.push([base, base + 1, base + 2]);
            indices.push([base, base + 2, base + 3]);
        }
    };

    for iy in 0..grid.ny {
        for ix in 0..grid.nx {
            let idx = iy * grid.nx + ix;
            if grid.active_mask[idx] < 0.5 {
                continue;
            }
            let zt = grid.z_top[idx];
            let zb = grid.z_bottom[idx];
            if zt <= zb + 1.0e-4 {
                continue;
            }
            let x0 = grid.origin_xy[0] + (ix as f64) * grid.dx_mm;
            let x1 = x0 + grid.dx_mm;
            let y0 = grid.origin_xy[1] + (iy as f64) * grid.dy_mm;
            let y1 = y0 + grid.dy_mm;

            // Top dexel cap.
            push_quad(
                [x0, y0, zt],
                [x1, y0, zt],
                [x1, y1, zt],
                [x0, y1, zt],
                [0.0, 0.0, 1.0],
                &mut positions,
                &mut normals,
                &mut indices,
            );

            // Side step walls where neighboring dexel height is lower or inactive.
            let neighbor_z = |nx_i: isize, ny_i: isize| -> f64 {
                if nx_i < 0 || ny_i < 0 || nx_i >= grid.nx as isize || ny_i >= grid.ny as isize {
                    return zb;
                }
                let nidx = (ny_i as usize) * grid.nx + (nx_i as usize);
                if grid.active_mask[nidx] < 0.5 {
                    zb
                } else {
                    grid.z_top[nidx].max(zb)
                }
            };

            let z_left = neighbor_z(ix as isize - 1, iy as isize);
            if zt > z_left + 1.0e-3 {
                push_quad(
                    [x0, y1, z_left],
                    [x0, y0, z_left],
                    [x0, y0, zt],
                    [x0, y1, zt],
                    [-1.0, 0.0, 0.0],
                    &mut positions,
                    &mut normals,
                    &mut indices,
                );
            }
            let z_right = neighbor_z(ix as isize + 1, iy as isize);
            if zt > z_right + 1.0e-3 {
                push_quad(
                    [x1, y0, z_right],
                    [x1, y1, z_right],
                    [x1, y1, zt],
                    [x1, y0, zt],
                    [1.0, 0.0, 0.0],
                    &mut positions,
                    &mut normals,
                    &mut indices,
                );
            }
            let z_front = neighbor_z(ix as isize, iy as isize - 1);
            if zt > z_front + 1.0e-3 {
                push_quad(
                    [x0, y0, z_front],
                    [x1, y0, z_front],
                    [x1, y0, zt],
                    [x0, y0, zt],
                    [0.0, -1.0, 0.0],
                    &mut positions,
                    &mut normals,
                    &mut indices,
                );
            }
            let z_back = neighbor_z(ix as isize, iy as isize + 1);
            if zt > z_back + 1.0e-3 {
                push_quad(
                    [x1, y1, z_back],
                    [x0, y1, z_back],
                    [x0, y1, zt],
                    [x1, y1, zt],
                    [0.0, 1.0, 0.0],
                    &mut positions,
                    &mut normals,
                    &mut indices,
                );
            }
        }
    }

    OverlayMesh3d {
        positions,
        normals,
        indices,
        color: CAM_REMOVED_STOCK_RGBA,
    }
}

type StockQuadFace = ([f64; 3], [f64; 3], [f64; 3], [f64; 3], [f32; 3]);

fn build_stock_box_preview_mesh(stock: &StockSpec) -> Option<OverlayMesh3d> {
    let Ok((bmin, bmax)) = stock.bounds_mm() else {
        return None;
    };
    let [x0, y0, z0] = bmin;
    let [x1, y1, z1] = bmax;
    let faces: [StockQuadFace; 6] = [
        (
            [x0, y0, z0],
            [x0, y1, z0],
            [x1, y1, z0],
            [x1, y0, z0],
            [0.0, 0.0, -1.0],
        ),
        (
            [x0, y0, z1],
            [x1, y0, z1],
            [x1, y1, z1],
            [x0, y1, z1],
            [0.0, 0.0, 1.0],
        ),
        (
            [x0, y0, z0],
            [x1, y0, z0],
            [x1, y0, z1],
            [x0, y0, z1],
            [0.0, -1.0, 0.0],
        ),
        (
            [x1, y1, z0],
            [x0, y1, z0],
            [x0, y1, z1],
            [x1, y1, z1],
            [0.0, 1.0, 0.0],
        ),
        (
            [x0, y1, z0],
            [x0, y0, z0],
            [x0, y0, z1],
            [x0, y1, z1],
            [-1.0, 0.0, 0.0],
        ),
        (
            [x1, y0, z0],
            [x1, y1, z0],
            [x1, y1, z1],
            [x1, y0, z1],
            [1.0, 0.0, 0.0],
        ),
    ];
    let mut positions = Vec::with_capacity(24);
    let mut normals = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(12);
    for (p0, p1, p2, p3, n) in faces {
        let base = positions.len() as u32;
        positions.extend_from_slice(&[p0, p1, p2, p3]);
        normals.extend_from_slice(&[n, n, n, n]);
        indices.push([base, base + 1, base + 2]);
        indices.push([base, base + 2, base + 3]);
    }
    Some(OverlayMesh3d {
        positions,
        normals,
        indices,
        color: CAM_STOCK_FACE_RGBA,
    })
}

fn push_stock_wireframe(stock: &StockSpec, out: &mut Vec<OverlayLine3d>) {
    let Ok((bmin, bmax)) = stock.bounds_mm() else {
        return;
    };
    let [x0, y0, z0] = bmin;
    let [x1, y1, z1] = bmax;
    let color = CAM_STOCK_EDGE_RGBA;
    let edges = [
        ([x0, y0, z0], [x1, y0, z0]),
        ([x1, y0, z0], [x1, y1, z0]),
        ([x1, y1, z0], [x0, y1, z0]),
        ([x0, y1, z0], [x0, y0, z0]),
        ([x0, y0, z1], [x1, y0, z1]),
        ([x1, y0, z1], [x1, y1, z1]),
        ([x1, y1, z1], [x0, y1, z1]),
        ([x0, y1, z1], [x0, y0, z1]),
        ([x0, y0, z0], [x0, y0, z1]),
        ([x1, y0, z0], [x1, y0, z1]),
        ([x1, y1, z0], [x1, y1, z1]),
        ([x0, y1, z0], [x0, y1, z1]),
    ];
    for (start, end) in edges {
        out.push(OverlayLine3d { start, end, color });
    }
}

impl StudioState {
    /// Opens `InspectorPanel::CamSetup`, extracts B-Rep machining features, and refreshes overlays.
    pub fn open_cam_setup(&mut self) {
        if self.exploded_view || self.inspector == InspectorPanel::ExplodedView {
            self.close_explode_panel();
        }
        self.inspector = InspectorPanel::CamSetup;
        self.sync_cam_from_eval(false);
        self.refresh_cam_overlays();
    }

    fn refuse_cam_part(&mut self, reason: String) {
        self.cam.discard_results();
        self.cam.error = Some(reason.clone());
        self.toast = Some((true, reason));
        self.refresh_cam_overlays();
    }

    /// Extracts B-Rep contour/pocket/hole features from the active evaluated body and seeds default
    /// stock bounds and CAM operations when empty (or when `force_reset_ops` is `true`).
    pub fn sync_cam_from_eval(&mut self, force_reset_ops: bool) {
        if self.last_eval.is_none() && !self.history.doc.features().is_empty() {
            let _ = self.evaluate_and_sync_scene();
        }
        let Some(eval) = self.last_eval.as_ref() else {
            self.cam.extracted_features = None;
            return;
        };
        if let Some(reason) = calibr_axp::cam_body_count_refusal(eval.bodies.len()) {
            self.refuse_cam_part(reason);
            return;
        }
        let Some(body_state) = eval.bodies.values().next() else {
            self.cam.extracted_features = None;
            return;
        };
        let features = match extract_brep_machining_features(
            &body_state.solid.model,
            body_state.solid.solid,
        ) {
            Ok(features) => features,
            Err(err) => {
                self.refuse_cam_part(err.to_string());
                return;
            }
        };
        if self.cam.extracted_features.is_none() {
            self.cam.error = None;
        }
        let (bmin, bmax) = body_state.mass.bounding_box;
        if !self.cam.stock_manual {
            self.cam.stock = StockSpec::BoxStock {
                min_mm: [bmin[0] - 2.0, bmin[1] - 2.0, features.z_bottom_mm - 1.0],
                max_mm: [bmax[0] + 2.0, bmax[1] + 2.0, features.z_top_mm + 1.0],
            };
        }
        if !self.cam.safe_z_manual {
            let part_clear = features.z_top_mm + 10.0;
            self.cam.safe_z_mm = self
                .cam
                .stock
                .bounds_mm()
                .map_or(part_clear, |(_, smax)| part_clear.max(smax[2] + 2.0));
        }

        if self.cam.operations.is_empty() || force_reset_ops {
            let mut ops = Vec::new();
            let mut next_id = 1_u64;
            ops.push(CamOpEntry {
                id: next_id,
                name: "2.5D Outer Contour".to_owned(),
                kind: CamOpKind::Contour2d,
                tool_id: self.cam.seeded_tool(1).0,
                picked_tool: self.cam.seeded_tool(1).1,
                enabled: true,
                stepdown_mm: 2.0,
                stepover_mm: 2.4,
                stock_to_leave_mm: 0.2,
                scan_angle_deg: 0.0,
                peck_depth_mm: None,
                contour_side: ContourSide::Outer,
            });
            next_id += 1;

            if !features.pockets.is_empty() {
                ops.push(CamOpEntry {
                    id: next_id,
                    name: "Adaptive Pocket".to_owned(),
                    kind: CamOpKind::AdaptivePocket,
                    tool_id: self.cam.seeded_tool(1).0,
                    picked_tool: self.cam.seeded_tool(1).1,
                    enabled: true,
                    stepdown_mm: 2.0,
                    stepover_mm: 2.4,
                    stock_to_leave_mm: 0.1,
                    scan_angle_deg: 0.0,
                    peck_depth_mm: None,
                    contour_side: ContourSide::Inner,
                });
                next_id += 1;
            }

            if !features.holes.is_empty() {
                ops.push(CamOpEntry {
                    id: next_id,
                    name: "Drill Holes".to_owned(),
                    kind: CamOpKind::Drill,
                    tool_id: self.cam.seeded_tool(3).0,
                    picked_tool: self.cam.seeded_tool(3).1,
                    enabled: true,
                    stepdown_mm: 2.0,
                    stepover_mm: 2.0,
                    stock_to_leave_mm: 0.0,
                    scan_angle_deg: 0.0,
                    peck_depth_mm: Some(4.0),
                    contour_side: ContourSide::Inner,
                });
                next_id += 1;
            }

            ops.push(CamOpEntry {
                id: next_id,
                name: "3-Axis Parallel Finish".to_owned(),
                kind: CamOpKind::ParallelFinish,
                tool_id: self.cam.seeded_tool(2).0,
                picked_tool: self.cam.seeded_tool(2).1,
                enabled: true,
                stepdown_mm: 2.0,
                stepover_mm: 2.4,
                stock_to_leave_mm: 0.0,
                scan_angle_deg: 0.0,
                peck_depth_mm: None,
                contour_side: ContourSide::Outer,
            });
            next_id += 1;

            self.cam.operations = ops;
            self.cam.next_op_id = next_id;
            self.cam.selected_op_idx = 0;
        }
        self.cam.extracted_features = Some(features);
    }

    /// Appends a new operation of `kind` to the CAM operation queue.
    pub fn add_cam_operation(&mut self, kind: CamOpKind) {
        let id = self.cam.next_op_id;
        self.cam.next_op_id = self.cam.next_op_id.saturating_add(1);
        let number = match kind {
            CamOpKind::Face | CamOpKind::Contour2d | CamOpKind::AdaptivePocket => self
                .cam
                .tools
                .iter()
                .find(|t| matches!(t.kind, ToolKind::FlatEndMill | ToolKind::BullNoseEndMill))
                .map_or(1, |t| t.id),
            CamOpKind::Drill => self
                .cam
                .tools
                .iter()
                .find(|t| t.kind == ToolKind::TwistDrill)
                .map_or(3, |t| t.id),
            CamOpKind::ParallelFinish => self
                .cam
                .tools
                .iter()
                .find(|t| t.kind == ToolKind::BallEndMill)
                .map_or(2, |t| t.id),
        };
        let (tool_id, picked_tool) = self.cam.seeded_tool(number);
        let entry = CamOpEntry {
            id,
            name: format!("{} #{id}", kind.label()),
            kind,
            tool_id,
            picked_tool,
            enabled: true,
            stepdown_mm: 2.0,
            stepover_mm: 2.4,
            stock_to_leave_mm: if matches!(kind, CamOpKind::Face | CamOpKind::ParallelFinish) {
                0.0
            } else {
                0.2
            },
            scan_angle_deg: 0.0,
            peck_depth_mm: (kind == CamOpKind::Drill).then_some(4.0),
            contour_side: if kind == CamOpKind::AdaptivePocket {
                ContourSide::Inner
            } else {
                ContourSide::Outer
            },
        };
        self.cam.operations.push(entry);
        self.cam.selected_op_idx = self.cam.operations.len().saturating_sub(1);
        self.cam.clear_generated_results();
        self.refresh_cam_overlays();
    }

    /// Appends a new cutting tool to the CAM tool library and selects it.
    pub fn add_cam_tool(&mut self, kind: ToolKind) {
        let next_id = self
            .cam
            .tools
            .iter()
            .map(|t| t.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let tool = match kind {
            ToolKind::FlatEndMill => {
                ToolSpec::flat_endmill(next_id, 6.0, 20.0, 12_000.0, 800.0, 280.0)
            }
            ToolKind::BallEndMill => {
                ToolSpec::ball_endmill(next_id, 6.0, 20.0, 14_000.0, 900.0, 300.0)
            }
            ToolKind::BullNoseEndMill => {
                ToolSpec::bull_nose_endmill(next_id, 8.0, 24.0, 1.0, 11_000.0, 950.0, 320.0)
            }
            ToolKind::TwistDrill => ToolSpec::twist_drill(next_id, 5.0, 25.0, 6_000.0, 240.0),
            ToolKind::LatheTurningInsert => ToolSpec::lathe_insert(next_id, 0.4, 2_000.0, 200.0),
            ToolKind::Tap
            | ToolKind::ThreadMill
            | ToolKind::ChamferMill
            | ToolKind::SpotDrill
            | ToolKind::FaceMill
            | ToolKind::Engraver
            | ToolKind::BoringBar
            | ToolKind::GroovingInsert
            | ToolKind::ThreadingInsert => return,
        };
        self.cam.tools.push(tool);
        self.cam.selected_tool_idx = self.cam.tools.len().saturating_sub(1);
        self.cam.clear_generated_results();
        self.refresh_cam_overlays();
    }

    /// Applies one CAM setup edit, or returns why its value is rejected and changes nothing.
    pub(crate) fn apply_cam_edit(&mut self, edit: CamEdit) -> Result<(), &'static str> {
        match edit {
            CamEdit::AddOperation(kind) => self.add_cam_operation(kind),
            CamEdit::AddTool(kind) => self.add_cam_tool(kind),
            CamEdit::ToggleOperation(idx) => {
                if let Some(entry) = self.cam.edit_operation(idx) {
                    entry.enabled = !entry.enabled;
                }
            }
            CamEdit::PickTool(idx, tool_id) => self.cam.pick_operation_tool(idx, tool_id),
            CamEdit::Stepdown(idx, v) if v > 0.05 => {
                if let Some(entry) = self.cam.edit_operation(idx) {
                    entry.stepdown_mm = v;
                }
            }
            CamEdit::Stepdown(..) => return Err("Stepdown must be > 0.05 mm"),
            CamEdit::Stepover(idx, v) if v > 0.05 => {
                if let Some(entry) = self.cam.edit_operation(idx) {
                    entry.stepover_mm = v;
                }
            }
            CamEdit::Stepover(..) => return Err("Stepover must be > 0.05 mm"),
            CamEdit::Allowance(idx, v) if v >= 0.0 => {
                if let Some(entry) = self.cam.edit_operation(idx) {
                    entry.stock_to_leave_mm = v;
                }
            }
            CamEdit::Allowance(..) => return Err("Allowance must be >= 0"),
            CamEdit::ScanAngle(idx, v) => {
                if let Some(entry) = self.cam.edit_operation(idx) {
                    entry.scan_angle_deg = v;
                }
            }
            CamEdit::ContourSide(idx, side) => {
                if let Some(entry) = self.cam.edit_operation(idx) {
                    entry.contour_side = side;
                }
            }
            CamEdit::ToolKind(idx, kind) => {
                if let Some(tool) = self.cam.edit_tool(idx) {
                    tool.kind = kind;
                    match kind {
                        ToolKind::FlatEndMill | ToolKind::TwistDrill => {
                            tool.corner_radius_mm = 0.0;
                        }
                        ToolKind::BallEndMill => {
                            tool.corner_radius_mm = 0.5 * tool.diameter_mm;
                        }
                        ToolKind::BullNoseEndMill => {
                            tool.corner_radius_mm = (0.15 * tool.diameter_mm).max(0.2);
                        }
                        ToolKind::LatheTurningInsert
                        | ToolKind::Tap
                        | ToolKind::ThreadMill
                        | ToolKind::ChamferMill
                        | ToolKind::SpotDrill
                        | ToolKind::FaceMill
                        | ToolKind::Engraver
                        | ToolKind::BoringBar
                        | ToolKind::GroovingInsert
                        | ToolKind::ThreadingInsert => {}
                    }
                }
            }
            CamEdit::Diameter(idx, v) if v > 0.05 => {
                if let Some(tool) = self.cam.edit_tool(idx) {
                    tool.diameter_mm = v;
                    tool.shank_diameter_mm = tool.shank_diameter_mm.max(v);
                    tool.holder_diameter_mm = tool.holder_diameter_mm.max(v);
                    if tool.kind == ToolKind::BallEndMill {
                        tool.corner_radius_mm = 0.5 * v;
                    }
                }
            }
            CamEdit::Diameter(..) => return Err("Diameter must be > 0.05 mm"),
            CamEdit::FluteLength(idx, v) if v > 0.5 => {
                if let Some(tool) = self.cam.edit_tool(idx) {
                    tool.flute_length_mm = v;
                    tool.stickout_mm = tool.stickout_mm.max(v);
                }
            }
            CamEdit::FluteLength(..) => return Err("Flute length must be > 0.5 mm"),
            CamEdit::Spindle(idx, v) if v >= 100.0 => {
                if let Some(tool) = self.cam.edit_tool(idx) {
                    tool.rpm = v;
                }
            }
            CamEdit::Spindle(..) => return Err("RPM must be >= 100"),
            CamEdit::Feed(idx, v) if v > 1.0 => {
                if let Some(tool) = self.cam.edit_tool(idx) {
                    tool.feed_mm_min = v;
                }
            }
            CamEdit::Feed(..) => return Err("Feed must be > 1 mm/min"),
            CamEdit::Plunge(idx, v) if v > 1.0 => {
                if let Some(tool) = self.cam.edit_tool(idx) {
                    tool.plunge_mm_min = v;
                }
            }
            CamEdit::Plunge(..) => return Err("Plunge feed must be > 1"),
            CamEdit::StockMin(axis, v) => {
                let (mut min_mm, max_mm) = self.stock_bounds_or_default();
                if v < max_mm[axis] - 0.1 {
                    min_mm[axis] = v;
                    self.set_manual_stock(min_mm, max_mm);
                } else {
                    return Err("Stock Min must be < Max");
                }
            }
            CamEdit::StockMax(axis, v) => {
                let (min_mm, mut max_mm) = self.stock_bounds_or_default();
                if v > min_mm[axis] + 0.1 {
                    max_mm[axis] = v;
                    self.set_manual_stock(min_mm, max_mm);
                } else {
                    return Err("Stock Max must be > Min");
                }
            }
            CamEdit::FitStock => {
                self.cam.clear_generated_results();
                self.cam.stock_manual = false;
                self.sync_cam_from_eval(false);
            }
            CamEdit::WcsOffset(offset) => {
                self.cam.clear_generated_results();
                self.cam.wcs.offset = offset;
            }
            CamEdit::WcsOrigin(axis, v) => {
                self.cam.clear_generated_results();
                self.cam.wcs.origin_mm[axis] = v;
            }
            CamEdit::SafeZ(v) if v.is_finite() => {
                self.cam.clear_generated_results();
                self.cam.safe_z_mm = v;
                self.cam.safe_z_manual = true;
            }
            CamEdit::SafeZ(..) => return Err("Safe Z must be a finite number"),
        }
        self.refresh_cam_overlays();
        Ok(())
    }

    fn stock_bounds_or_default(&self) -> ([f64; 3], [f64; 3]) {
        self.cam
            .stock
            .bounds_mm()
            .unwrap_or(([0.0; 3], [60.0, 40.0, 20.0]))
    }

    fn set_manual_stock(&mut self, min_mm: [f64; 3], max_mm: [f64; 3]) {
        self.cam.clear_generated_results();
        self.cam.stock = StockSpec::BoxStock { min_mm, max_mm };
        self.cam.stock_manual = true;
        self.sync_cam_from_eval(false);
    }

    /// Loads a tool library into the active tab's CAM workbench and tells the app-hosted AXP engine.
    pub fn load_cam_tool_library(&mut self, path: &Path) -> Result<usize, AppError> {
        let loaded = self.cam.load_tool_library_file(path);
        if loaded.is_ok() {
            self.cam_library_loads = self.cam_library_loads.wrapping_add(1);
        }
        self.publish_tool_library();
        loaded
    }

    /// Writes the CAM tool list to a `*.calibr-tools` file. The list must pass
    /// [`ToolLibrary::new`] first, so a saved file always loads back; otherwise nothing is written.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] if the list is empty or invalid, or if the target cannot be written.
    pub fn save_cam_tool_library(&mut self, path: &Path) -> Result<usize, AppError> {
        let library = match self.checked_cam_tool_library() {
            Ok(library) => library,
            Err(message) => {
                self.toast = Some((true, message.clone()));
                return Err(AppError::Render(message));
            }
        };
        let text = library.to_text();
        let view_only = self.view_only_source.as_deref();
        if let Err(err) = replace_output_file(path, text.as_bytes(), view_only) {
            self.toast = Some((true, format!("Write failed: {err}")));
            return Err(err);
        }
        self.toast = Some((false, format!("Saved tool library {}", path.display())));
        Ok(text.len())
    }

    /// Checks the CAM tool list with [`ToolLibrary::new`], naming the first tool that fails.
    fn checked_cam_tool_library(&self) -> Result<ToolLibrary, String> {
        if self.cam.tools.is_empty() {
            return Err("the tool library has no tools; nothing was saved".to_owned());
        }
        ToolLibrary::new(self.cam.tools.clone()).map_err(|err| {
            match self.cam.tools.iter().find(|tool| tool.validate().is_err()) {
                Some(tool) => format!("tool {} cannot be saved: {err}", tool.id),
                None => format!("tool library cannot be saved: {err}"),
            }
        })
    }

    /// Generates toolpaths for all enabled operations in [`CamWorkbenchState`], post-processes
    /// G-code using `self.cam.dialect`, and updates 3D viewport backplot overlays.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] if no 3D body is evaluated, no operations are enabled, or CAM
    /// generation fails.
    pub fn generate_cam_workbench_program(&mut self) -> Result<(), AppError> {
        self.cam.discard_results();
        self.refresh_cam_overlays();
        self.sync_cam_from_eval(false);
        let eval = self.last_eval.as_deref().ok_or_else(|| {
            AppError::Render("no evaluated 3D bodies available for CAM generation".to_owned())
        })?;
        if let Some(reason) = calibr_axp::cam_body_count_refusal(eval.bodies.len()) {
            return Err(AppError::Render(reason));
        }
        let body_state = eval.bodies.values().next().ok_or_else(|| {
            AppError::Render("no evaluated 3D bodies available for CAM generation".to_owned())
        })?;
        let features =
            extract_brep_machining_features(&body_state.solid.model, body_state.solid.solid)
                .map_err(|e| AppError::Render(e.to_string()))?;
        let surface = TriangleSurface::from_brep_solid(
            &body_state.solid.model,
            body_state.solid.solid,
            TessellationLod::Fine,
        )
        .map_err(|e| AppError::Render(e.to_string()))?;
        let (bmin, bmax) = body_state.mass.bounding_box;
        let span_xy = (bmax[0] - bmin[0])
            .abs()
            .max((bmax[1] - bmin[1]).abs())
            .max(1.0);
        let (_, stock_top) = self
            .cam
            .stock
            .bounds_mm()
            .map_err(|e| AppError::Render(e.to_string()))?;
        let stock_top = stock_top[2];
        let safe_z = self.cam.safe_z_mm;
        let floor = stock_top.max(features.z_top_mm) + 2.0;
        if safe_z < floor {
            let reason = format!(
                "Safe Z {safe_z} mm is too low; it must be at least {floor} mm \
                 (stock top {stock_top} mm)"
            );
            self.cam.error = Some(reason.clone());
            self.toast = Some((true, reason.clone()));
            return Err(AppError::Render(reason));
        }

        let mut built_ops: Vec<ToolpathOperation> = Vec::new();
        let mut spare_ids = self.cam.tools.iter().map(|t| t.id).max().unwrap_or(0) + 1..;
        for entry in &self.cam.operations {
            if !entry.enabled {
                continue;
            }
            let tool = if self.cam.library_loaded {
                operation_tool(&self.cam.tools, entry)?
            } else {
                self.cam
                    .tools
                    .iter()
                    .find(|t| t.id == entry.tool_id)
                    .cloned()
                    .or_else(|| self.cam.tools.first().cloned())
                    .ok_or_else(|| AppError::Render("CAM tool library is empty".to_owned()))?
            };

            match entry.kind {
                CamOpKind::Face => {
                    let (stock_min, stock_max) = self
                        .cam
                        .stock
                        .bounds_mm()
                        .map_err(|e| AppError::Render(e.to_string()))?;
                    let op = generate_face(
                        &tool,
                        &FaceConfig {
                            name: entry.name.clone(),
                            min_xy: [stock_min[0], stock_min[1]],
                            max_xy: [stock_max[0], stock_max[1]],
                            top_z_mm: stock_max[2],
                            bottom_z_mm: features.z_top_mm,
                            stepdown_mm: entry.stepdown_mm.max(0.1),
                            stepover_mm: entry.stepover_mm,
                            safe_z_mm: safe_z,
                        },
                    )
                    .map_err(|e| AppError::Render(e.to_string()))?;
                    built_ops.push(op);
                }
                CamOpKind::Contour2d => {
                    if entry.contour_side == ContourSide::Inner {
                        return Err(AppError::Render(
                            "the contour follows the part's outer outline, so the inside side \
                             would cut into the part; set it to outside or disable that operation"
                                .to_owned(),
                        ));
                    }
                    refuse_curved_outline(&body_state.solid.model, body_state.solid.solid)?;
                    let (bmin, bmax) = surface
                        .bounds_mm()
                        .map_err(|e| AppError::Render(e.to_string()))?;
                    let setup = outline_milling(
                        bmin,
                        bmax,
                        tool.diameter_mm,
                        features.outer_profile_xy.clone(),
                        entry.stepdown_mm.max(0.1),
                        self.cam.dialect,
                    );
                    if features.outer_obstructed || setup.contour_would_cut(&surface) {
                        return Err(AppError::Render(
                            "the part extends past the outline the contour follows, so it would \
                             cut into the part; disable that operation"
                                .to_owned(),
                        ));
                    }
                    let op = generate_contour_2d(
                        &tool,
                        &Contour2dConfig {
                            name: entry.name.clone(),
                            profile_xy: features.outer_profile_xy.clone(),
                            side: entry.contour_side,
                            top_z_mm: features.z_top_mm,
                            bottom_z_mm: features.z_bottom_mm,
                            safe_z_mm: safe_z,
                            stepdown_mm: entry.stepdown_mm.max(0.1),
                            lead_radius_mm: (tool.diameter_mm * 0.5).max(0.5),
                            stock_to_leave_mm: entry.stock_to_leave_mm.max(0.0),
                        },
                    )
                    .map_err(|e| AppError::Render(e.to_string()))?;
                    built_ops.push(op);
                }
                CamOpKind::AdaptivePocket => {
                    refuse_curved_outline(&body_state.solid.model, body_state.solid.solid)?;
                    if features.pockets.is_empty() {
                        return Err(AppError::Render(
                            "no pocket features detected in active B-Rep solid".to_owned(),
                        ));
                    }
                    for (p_idx, pocket) in features.pockets.iter().enumerate() {
                        if pocket.bottom_z_mm >= pocket.top_z_mm - 1.0e-3 {
                            continue;
                        }
                        if pocket.obstructed {
                            return Err(AppError::Render(
                                "a pocket has material above its floor that Adaptive Pocket \
                                 would cut; disable that operation"
                                    .to_owned(),
                            ));
                        }
                        let op = generate_adaptive_pocket(
                            &tool,
                            &AdaptivePocketConfig {
                                name: if features.pockets.len() == 1 {
                                    entry.name.clone()
                                } else {
                                    format!("{} #{}", entry.name, p_idx + 1)
                                },
                                boundary_xy: pocket.boundary_xy.clone(),
                                top_z_mm: pocket.top_z_mm,
                                bottom_z_mm: pocket.bottom_z_mm,
                                safe_z_mm: safe_z,
                                stepover_mm: entry.stepover_mm.clamp(0.1, tool.diameter_mm),
                                stepdown_mm: entry.stepdown_mm.max(0.1),
                                stock_to_leave_mm: entry.stock_to_leave_mm.max(0.0),
                                trochoidal_pitch_mm: None,
                            },
                        )
                        .map_err(|e| AppError::Render(e.to_string()))?;
                        built_ops.push(op);
                    }
                }
                CamOpKind::Drill => {
                    if features.holes.is_empty() {
                        return Err(AppError::Render(
                            "no vertical cylindrical holes detected in active B-Rep solid"
                                .to_owned(),
                        ));
                    }
                    if features.holes.iter().any(|h| h.obstructed) {
                        return Err(AppError::Render(
                            "a hole cannot be drilled straight from the top: it is covered, \
                             partial or tilted; disable that operation"
                                .to_owned(),
                        ));
                    }
                    let mut groups: BTreeMap<i64, (f64, Vec<DrillHole>)> = BTreeMap::new();
                    for h in &features.holes {
                        let key = (h.diameter_mm * 100.0).round() as i64;
                        groups
                            .entry(key)
                            .or_insert_with(|| (h.diameter_mm, Vec::new()))
                            .1
                            .push(DrillHole {
                                center_xy: h.center_xy,
                                top_z_mm: features.z_top_mm,
                                depth_mm: features.z_top_mm - h.top_z_mm + h.depth_mm,
                            });
                    }
                    let count = groups.len();
                    if self.cam.library_loaded && count > 0 {
                        require_tool_kind(&entry.name, &tool, ToolKind::TwistDrill)?;
                    }
                    for (diameter, holes) in groups.into_values() {
                        let drill_tool = if tool.kind == ToolKind::TwistDrill {
                            if diameter < tool.diameter_mm - 0.01 {
                                return Err(AppError::Render(format!(
                                    "drill D{:.2} mm is larger than a D{diameter:.2} mm hole; \
                                     choose a smaller drill or a non-drill tool to size by hole",
                                    tool.diameter_mm
                                )));
                            }
                            tool.clone()
                        } else {
                            ToolSpec::twist_drill(
                                spare_ids.next().unwrap_or(u32::MAX),
                                diameter,
                                (features.z_top_mm - features.z_bottom_mm).max(10.0),
                                tool.rpm,
                                tool.plunge_mm_min,
                            )
                        };
                        let op = generate_drill_cycles(
                            &drill_tool,
                            &DrillCycleConfig {
                                name: if count == 1 {
                                    entry.name.clone()
                                } else {
                                    format!("{} D{diameter:.2}", entry.name)
                                },
                                holes,
                                safe_z_mm: safe_z,
                                retract_clearance_mm: 2.0,
                                peck_depth_mm: entry.peck_depth_mm,
                            },
                        )
                        .map_err(|e| AppError::Render(e.to_string()))?;
                        built_ops.push(op);
                    }
                }
                CamOpKind::ParallelFinish => {
                    if self.cam.library_loaded {
                        require_tool_kind(&entry.name, &tool, ToolKind::BallEndMill)?;
                    }
                    let ball_tool = if tool.kind == ToolKind::BallEndMill {
                        tool
                    } else {
                        ToolSpec::ball_endmill(
                            spare_ids.next().unwrap_or(u32::MAX),
                            tool.diameter_mm,
                            tool.flute_length_mm,
                            tool.rpm,
                            tool.feed_mm_min,
                            tool.plunge_mm_min,
                        )
                    };
                    let op = generate_parallel_surface_finish(
                        &ball_tool,
                        &surface,
                        &ParallelFinishConfig {
                            name: entry.name.clone(),
                            stepover_mm: entry.stepover_mm.max(0.25),
                            sample_step_mm: (span_xy / 16.0).max(1.0),
                            scan_angle_deg: entry.scan_angle_deg,
                            safe_z_mm: safe_z,
                            stock_to_leave_mm: entry.stock_to_leave_mm.max(0.0),
                            lead_angle_deg: 0.0,
                            tilt_angle_deg: 0.0,
                            five_axis_normal_follow: false,
                            min_z_mm: Some(features.z_bottom_mm),
                        },
                    )
                    .map_err(|e| AppError::Render(e.to_string()))?;
                    built_ops.push(op);
                }
            }
        }

        if built_ops.is_empty() {
            return Err(AppError::Render(
                "enable at least one CAM operation before generating toolpaths".to_owned(),
            ));
        }

        let program = CamProgram {
            program_number: 1001,
            name: format!("CALIBR_{}", body_state.name),
            wcs: self.cam.wcs,
            stock: self.cam.stock,
            operations: built_ops,
        };
        let (smin, smax) = program
            .stock
            .bounds_mm()
            .map_err(|e| AppError::Render(e.to_string()))?;
        let rapids = check_program_rapids(
            &program.stock,
            &program.operations,
            stock_resolution_mm(smin, smax),
        )
        .map_err(|e| AppError::Render(e.to_string()))?;
        let mut refusals = rapid_refusal_lines(&rapids.hits);
        if rapids.unchecked {
            refusals.push("a tilted-axis rapid cannot be checked against the stock".to_owned());
        }
        if !refusals.is_empty() {
            let reason = refusals.join("; ");
            self.cam.error = Some(reason.clone());
            self.toast = Some((true, reason.clone()));
            return Err(AppError::Render(reason));
        }
        let (length_mm, cycle_min) = calibr_axp::compute_toolpath_metrics(&program);
        let posted = gated_post(&program, &surface, self.cam.dialect);
        let not_machined = features.not_machined.clone();
        self.cam.extracted_features = Some(features);
        self.cam.program = Some(program);
        self.cam.dexel_grid = None;
        self.cam.gouge_report = None;
        self.cam.collision_report = None;
        self.cam.verification_error = None;
        self.cam.toolpath_length_mm = length_mm;
        self.cam.cycle_time_min = cycle_min;
        self.cam.error = None;
        let notice = match posted.and_then(|post| self.store_gated_post(post)) {
            Ok((_, notice)) => notice,
            Err(reason) => {
                self.refuse_post(reason.clone());
                self.refresh_cam_overlays();
                return Err(AppError::Render(reason));
            }
        };
        let warn = !not_machined.is_empty() || notice.is_some();
        let mut msg = format!(
            "Generated {} CAM ops ({:.1} mm, {:.2} min)",
            self.cam.program.as_ref().map_or(0, |p| p.operations.len()),
            length_mm,
            cycle_min
        );
        if warn {
            if !not_machined.is_empty() {
                msg = format!("{msg}. Not machined: {}", not_machined.join("; "));
            }
            if let Some(notice) = notice {
                msg = format!("{msg}. {notice}");
            }
        }
        self.cam.status = Some(msg.clone());
        self.toast = Some((warn, msg));
        self.refresh_cam_overlays();
        Ok(())
    }

    /// Re-runs CNC G-code post-processing for `dialect` on the current CAM program.
    ///
    /// Always updates `self.cam.dialect`. Emits post-processed G-code only when dexel stock
    /// verification has passed with zero gouges and zero collisions; otherwise clears any stale
    /// G-code output and sets a warning toast.
    pub fn post_process_cam_dialect(&mut self, dialect: PostDialect) -> Result<(), AppError> {
        self.cam.dialect = dialect;
        self.cam.gcode_text.clear();
        self.cam.gcode_summary = None;
        self.cam.gcode_lint = None;
        let earlier = self.cam.gate_refusal.take();
        if let Some(reason) = self.cam.post_block_reason() {
            if self.cam.dexel_grid.is_none() {
                self.cam.gate_refusal = earlier;
            }
            let reason = self.cam.post_block_reason().unwrap_or(reason);
            self.cam.status = Some(reason.clone());
            self.toast = Some((true, reason));
            return Ok(());
        }
        let Some(ref prog) = self.cam.program else {
            self.cam.status = Some(CAM_POST_VERIFY_GATE_MSG.to_owned());
            self.toast = Some((true, CAM_POST_VERIFY_GATE_MSG.to_owned()));
            return Ok(());
        };
        let surface = self.cam_target_surface()?;
        let posted = gated_post(prog, &surface, dialect);
        let (line_count, notice) = match posted.and_then(|post| self.store_gated_post(post)) {
            Ok(stored) => stored,
            Err(reason) => {
                self.refuse_post(reason);
                return Ok(());
            }
        };
        self.cam.error = None;
        let mut msg = format!(
            "Posted {} G-code ({line_count} lines)",
            post_dialect_label(dialect)
        );
        let warn = notice.is_some();
        if let Some(notice) = notice {
            msg = format!("{msg}. {notice}");
        }
        self.cam.status = Some(msg.clone());
        self.toast = Some((warn, msg));
        Ok(())
    }

    /// Keeps the gated G-code and returns its line count and its warning notice.
    fn store_gated_post(&mut self, post: GatedPost) -> Result<(usize, Option<String>), String> {
        let summary = validate_gcode(&post.gcode).map_err(|e| e.to_string())?;
        let line_count = summary.line_count;
        self.cam.gcode_text = post.gcode;
        self.cam.gcode_summary = Some(summary);
        self.cam.gcode_lint = Some(post.report.lint);
        let notice = (!post.notes.is_empty()).then(|| post.notes.join(". "));
        Ok((line_count, notice))
    }

    /// Records why no G-code was posted.
    fn refuse_post(&mut self, reason: String) {
        self.cam.gate_refusal = Some(reason.clone());
        self.cam.error = Some(reason.clone());
        self.cam.status = Some(reason.clone());
        self.toast = Some((true, reason));
    }

    /// Triangle surface of the evaluated body, the target of every gate and check.
    fn cam_target_surface(&self) -> Result<TriangleSurface, AppError> {
        let body_state = self
            .last_eval
            .as_deref()
            .and_then(|eval| eval.bodies.values().next())
            .ok_or_else(|| {
                AppError::Render("no evaluated 3D bodies available for dexel simulation".to_owned())
            })?;
        TriangleSurface::from_brep_solid(
            &body_state.solid.model,
            body_state.solid.solid,
            TessellationLod::Fine,
        )
        .map_err(|e| AppError::Render(e.to_string()))
    }

    /// Runs dexel stock removal simulation, gouge verification, and holder collision checks.
    pub fn simulate_cam_stock(&mut self) -> Result<(), AppError> {
        if self.cam.program.is_none()
            && let Err(err) = self.generate_cam_workbench_program()
            && self.cam.program.is_none()
        {
            return Err(err);
        }
        let surface = self.cam_target_surface()?;
        let program = self
            .cam
            .program
            .as_ref()
            .ok_or_else(|| AppError::Render("no CAM program generated".to_owned()))?;
        let (smin, smax) = program
            .stock
            .bounds_mm()
            .map_err(|e| AppError::Render(e.to_string()))?;
        let res_mm = stock_resolution_mm(smin, smax);

        let mut grid = DexelGrid::from_stock(&program.stock, res_mm)
            .map_err(|e| AppError::Render(e.to_string()))?;
        grid.simulate_program(program)
            .map_err(|e| AppError::Render(e.to_string()))?;

        let checks = verify_program(&grid, &program.operations, &surface);

        let removed_mm3 = grid.removed_volume_mm3().unwrap_or(0.0);
        self.cam.dexel_grid = Some(grid);
        self.cam.gouge_report = checks.gouge;
        self.cam.collision_report = checks.collision;
        self.cam.verification_error = checks.error;
        self.cam.error = None;
        let msg = format!(
            "Dexel simulated: removed {:.1} mm³ (gouge {})",
            removed_mm3,
            checks
                .gouge
                .map_or("n/a", |g| if g.passed { "PASS" } else { "WARN" })
        );
        let blocked = self.cam.post_block_reason();
        let warn = blocked.is_some();
        let msg = blocked.map_or_else(|| msg.clone(), |reason| format!("{msg}. {reason}"));
        self.cam.status = Some(msg.clone());
        self.toast = Some((warn, msg));
        self.refresh_cam_overlays();
        Ok(())
    }

    /// Rebuilds CAM 3D viewport overlays (backplot lines + dexel/stock translucent preview)
    /// when `WorkspaceMode::Cam` or `InspectorPanel::CamSetup` is active.
    pub fn refresh_cam_overlays(&mut self) {
        if self.workspace != WorkspaceMode::Cam && self.inspector != InspectorPanel::CamSetup {
            return;
        }
        self.overlay_3d_lines.clear();
        self.scene.overlay_meshes.clear();

        if self.cam.show_backplot
            && let Some(ref prog) = self.cam.program
        {
            let segs = build_cam_toolpath_segments(prog);
            self.overlay_3d_lines = calibr::view::build_toolpath_overlay_lines(&segs);
        }

        let one_body = self
            .last_eval
            .as_deref()
            .is_none_or(|eval| calibr_axp::cam_body_count_refusal(eval.bodies.len()).is_none());
        if self.cam.show_dexel_preview && one_body {
            if let Some(ref grid) = self.cam.dexel_grid {
                let mesh = build_dexel_preview_mesh(grid);
                if !mesh.indices.is_empty() {
                    self.scene.overlay_meshes.push(mesh);
                }
            } else {
                if let Some(mesh) = build_stock_box_preview_mesh(&self.cam.stock) {
                    self.scene.overlay_meshes.push(mesh);
                }
                push_stock_wireframe(&self.cam.stock, &mut self.overlay_3d_lines);
            }
        }
        self.bump_scene_revision();
        self.bump_sketch_revision();
    }

    pub(crate) fn clear_cam_ui_on_workspace_switch(
        &mut self,
        prev_workspace: WorkspaceMode,
        next_workspace: WorkspaceMode,
    ) {
        if next_workspace == WorkspaceMode::Cam {
            return;
        }
        let had_cam = self.inspector == InspectorPanel::CamSetup;
        if had_cam {
            self.inspector = InspectorPanel::Hidden;
        }
        if prev_workspace == WorkspaceMode::Cam || had_cam {
            self.overlay_3d_lines.clear();
            self.scene.overlay_meshes.clear();
            self.bump_scene_revision();
            self.bump_sketch_revision();
        }
    }
}

#[cfg(test)]
mod advice_tests;
#[cfg(test)]
mod body_tests;
#[cfg(test)]
mod gate_tests;
#[cfg(test)]
mod outline_tests;
#[cfg(test)]
mod rapid_tests;
#[cfg(test)]
mod safe_z_tests;
#[cfg(test)]
mod stale_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod verify_tests;

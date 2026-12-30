//! CNC CAM toolpath generation (2.5D milling, 3+2/5-axis surface finishing, lathe turning),
//! uniform dexel stock removal verification, and modal G-code post-processors for Calibr.

pub mod brep_features;
pub mod collision;
pub mod cutting_data;
pub mod dexel;
pub mod error;
mod flute;
mod hole_features;
pub mod indexed;
pub mod lathe;
mod mesh_check;
mod outline_milling;
mod path_bounds;
mod pocket_clearance;
pub mod post;
pub mod post_template;
mod rapid;
pub mod safety;
pub mod setup_sheet;
mod strategies;
pub mod tool_library;
pub mod toolpath;
pub mod tools;
mod uncut;

pub use brep_features::{
    BrepHoleFeature, BrepMachiningFeatures, BrepPocketFeature, drill_cycle_for_hole,
    extract_brep_machining_features,
};
pub use collision::{
    CollisionReport, DEFAULT_HOLDER_LENGTH_MM, check_indexed_collisions, check_toolpath_collisions,
};
pub use cutting_data::{CuttingAdvice, CuttingDataRow, CuttingDataTable, advise, limit_spindle};
pub use dexel::{
    DexelGrid, GougeReport, verify_indexed_operation_gouges,
    verify_indexed_operation_gouges_with_runtime, verify_toolpath_gouges,
    verify_toolpath_gouges_with_runtime,
};
pub use error::CamError;
pub use flute::indexed_flute_overruns;
pub use indexed::{
    IndexedOperation, IndexedWorkPlane, build_indexed_world_operations, safe_retract_transition,
};
pub use lathe::{LatheChuck, LatheCollisionReport, check_lathe_collisions};
pub use outline_milling::{
    CURVED_REFUSAL, OutlineMilling, gate_resolution_mm, is_flat_and_straight, outline_milling,
};
pub use post::{
    GcodeLintReport, GcodeSummary, PostDialect, add_header_note, lint_gcode_safety,
    post_process_gcode,
    post_process_indexed_gcode, post_process_with_template, validate_gcode,
};
pub use post_template::PostTemplate;
pub use rapid::{RapidCheck, RapidHit, check_program_rapids, rapid_refusal_lines};
pub use safety::{
    GateResult, SafetyGateConfig, SafetyGateReport, run_safety_gates,
    run_safety_gates_with_runtime, run_safety_gates_with_template,
};
pub use setup_sheet::{
    MANUAL_GATE_LINES, SetupSheet, SetupSheetOp, build_setup_sheet, split_into_nc_programs,
};
pub use strategies::{
    Chamfer2dConfig, FaceConfig, FollowCurveConfig, HelicalConfig, Pocket2dConfig,
    RasterFinishConfig, WaterlineConfig, drop_cutter_tip_z, generate_bore, generate_chamfer_2d,
    generate_circular, generate_engrave, generate_face, generate_pocket_2d, generate_raster_finish,
    generate_slot, generate_thread_mill, generate_trace, generate_waterline,
};
pub use tool_library::{TOOL_LIBRARY_FORMAT_VERSION, ToolLibrary};
pub use toolpath::{
    AdaptivePocketConfig, CamProgram, Contour2dConfig, ContourSide, DrillCycleConfig,
    DrillCycleKind, DrillHole, LatheProfilePoint, LatheTurningConfig, MachiningPlane,
    NcProgramGroup, OperationKind, ParallelFinishConfig, ToolMove, ToolpathOperation,
    TriangleSurface, Z_AXIS, generate_adaptive_pocket, generate_contour_2d, generate_drill_cycles,
    generate_hole_cycle, generate_lathe_turning, generate_parallel_surface_finish,
};
pub use tools::{StockSpec, ToolKind, ToolSpec, ToolSpecBuilder, WorkCoordinateSystem, WorkOffset};
pub use uncut::UncutReport;

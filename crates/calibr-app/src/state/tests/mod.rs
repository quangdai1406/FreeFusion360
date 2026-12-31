//! State test modules.

#[cfg(not(target_arch = "wasm32"))]
mod actions;
#[cfg(not(target_arch = "wasm32"))]
mod active_document;
mod assistant;
mod cam_gates;
mod cam_library;
mod cam_mesh;
mod command_baseline;
#[cfg(not(target_arch = "wasm32"))]
mod empty_export;
mod empty_import;
#[cfg(not(target_arch = "wasm32"))]
mod export_check;
mod feature_delete;
mod io;
mod key_defaults;
mod keys;
mod mesh_open;
mod motion_contacts;
mod motion_limits;
mod part;
mod part_workbenches;
mod run_command;
mod sim;
mod sketch_collinear;
mod sketch_curvature;
mod sketch_unmet;
mod step;
#[cfg(not(target_arch = "wasm32"))]
mod step_warnings;
mod support;
mod unmeshed_step;
mod volume_warning;

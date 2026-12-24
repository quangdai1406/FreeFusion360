//! State test modules.

#[cfg(not(target_arch = "wasm32"))]
mod actions;
#[cfg(not(target_arch = "wasm32"))]
mod active_document;
mod assistant;
mod cam_library;
mod io;
mod part;
mod part_workbenches;
mod sim;
mod step;
mod support;
mod volume_warning;

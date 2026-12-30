//! Persistent single-document Studio UI + viewport renderer for fast video and interactive capture.

#[cfg(test)]
mod control_state_tests;
mod digests;
#[cfg(test)]
mod dim_hud_tests;
#[cfg(test)]
mod live_redraw_sketch_tests;
#[cfg(test)]
mod live_redraw_tests;
mod pointer;
mod renderer;
#[cfg(test)]
mod row_state_tests;
#[cfg(test)]
mod sim_callout_tests;
#[cfg(test)]
mod sketch_size_label_tests;
#[cfg(test)]
mod tests;

pub use pointer::{SyntheticPointer, resolve_pointer_from_ui_tree};
pub use renderer::PersistentStudioRenderer;

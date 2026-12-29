//! Typed parametric feature specifications and CST-to-feature parser.

mod coil;
mod emboss;
mod outline;
mod parse;
mod parse_helpers;
mod pipe;
mod position;
mod sheet_metal;
mod solid;
mod surface;

pub use coil::CoilSpec;
pub use emboss::EmbossSpec;
pub(crate) use outline::refuse_crossing_sketch;
pub use parse::parse_feature_op;
pub use parse_helpers::parse_entity_anchor;
pub use pipe::{PipePath, PipeSpec};
pub use sheet_metal::{
    SheetBaseFlangeSpec, SheetChainedFlangeSpec, SheetContourFlangeSpec, SheetEdgeFlangeSpec,
    SheetHemSpec, SheetJogSpec,
};
pub use solid::{
    AlignMode, AlignSpec, BodyRole, BooleanKind, BooleanOpSpec, ChamferMode, ChamferOp,
    CircularPatternOp, ConeSpec, DatumAxisSource, DatumAxisSpec, DatumPlaneRef, DatumPlaneSpec,
    DatumPointSource, DatumPointSpec, DraftSpec, DropToWorkplaneSpec, EdgeSelection, EdgeSelector,
    ExtrudeDirection2, ExtrudeEndCondition, ExtrudeOp, FaceSelector, FarSideSeatSpec, FeatureOp,
    FeatureTargetBody, FilletOp, FilletRadiusLaw, GroupSpec, HelixThreadSpec, HoleKindSpec, HoleOp,
    ImportBodySpec, LinearPatternOp, MirrorOp, NurbsLoftEndCondition, NurbsLoftFeatureSpec,
    NurbsSectionSpec, NurbsSweepFeatureSpec, OffsetSolidSpec, PrismSpec, ProfileHoleSpec,
    ProfileSource, RevolveOp, RibSide, RibSpec, ScaleSpec, ShellSpec, SketchFeatureOp,
    SketchPlaneSpec, SphereSpec, SplitBodyOp, Text3dSpec, ThreadClearancePreset, TorusSpec,
    VariableFilletSpec, VertexSelector, WedgeSpec,
};
pub use surface::{
    BoundaryContinuitySpec, BoundarySurfaceSpec, LoftSurfaceSpec, SurfaceExtendSideSpec,
    SurfaceExtendSpec, SurfaceKnitSpec, SurfaceTrimSpec, SweepSurfaceSpec, ThickenSpec,
};

#[cfg(test)]
use calibr_model::{BodyId, FeatureId};

#[cfg(test)]
use crate::direct_edit::DirectEditOp;

#[cfg(test)]
#[path = "../spec_tests.rs"]
mod tests;

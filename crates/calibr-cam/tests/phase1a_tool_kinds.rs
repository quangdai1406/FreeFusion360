//! New tool kind tests for `calibr-cam`: validation, holder and shank, missing geometry, old JSON.

use calibr_cam::{
    CamError, DexelGrid, MachiningPlane, OperationKind, StockSpec, ToolKind, ToolMove, ToolSpec,
    ToolSpecBuilder, ToolpathOperation,
};

fn base(kind: ToolKind) -> ToolSpecBuilder {
    ToolSpec::builder(kind)
        .id(1)
        .diameter_mm(8.0)
        .flute_length_mm(20.0)
        .rpm(4_000.0)
        .feed_mm_min(400.0)
        .plunge_mm_min(150.0)
}

fn has_holder_and_shank(tool: &ToolSpec) -> bool {
    tool.shank_diameter_mm > 0.0
        && tool.stickout_mm >= tool.flute_length_mm
        && tool.holder_diameter_mm >= tool.diameter_mm
}

fn is_invalid(result: Result<ToolSpec, CamError>) -> bool {
    matches!(result, Err(CamError::InvalidParameter(_)))
}

#[test]
fn tap_validates_and_has_holder_and_shank() -> Result<(), CamError> {
    let tool = base(ToolKind::Tap).thread_pitch_mm(1.25).validate()?;
    assert!(has_holder_and_shank(&tool));
    Ok(())
}

#[test]
fn tap_rejects_missing_required_geometry() {
    assert!(is_invalid(base(ToolKind::Tap).validate()));
    assert!(is_invalid(
        base(ToolKind::Tap).thread_pitch_mm(0.0).validate()
    ));
}

#[test]
fn thread_mill_validates_and_has_holder_and_shank() -> Result<(), CamError> {
    let tool = base(ToolKind::ThreadMill).thread_pitch_mm(1.5).validate()?;
    assert!(has_holder_and_shank(&tool));
    Ok(())
}

#[test]
fn thread_mill_rejects_missing_required_geometry() {
    assert!(is_invalid(base(ToolKind::ThreadMill).validate()));
}

#[test]
fn chamfer_mill_validates_and_has_holder_and_shank() -> Result<(), CamError> {
    let tool = base(ToolKind::ChamferMill)
        .point_angle_deg(90.0)
        .validate()?;
    assert!(has_holder_and_shank(&tool));
    let dz = tool
        .tip_z_offset(2.0)
        .ok_or(CamError::InvalidParameter("offset".to_string()))?;
    assert!((dz - 2.0).abs() < 1.0e-9);
    Ok(())
}

#[test]
fn chamfer_mill_rejects_missing_required_geometry() {
    assert!(is_invalid(base(ToolKind::ChamferMill).validate()));
    assert!(is_invalid(
        base(ToolKind::ChamferMill)
            .point_angle_deg(180.0)
            .validate()
    ));
}

#[test]
fn spot_drill_validates_and_has_holder_and_shank() -> Result<(), CamError> {
    let tool = base(ToolKind::SpotDrill)
        .point_angle_deg(120.0)
        .validate()?;
    assert!(has_holder_and_shank(&tool));
    Ok(())
}

#[test]
fn spot_drill_rejects_missing_required_geometry() {
    assert!(is_invalid(base(ToolKind::SpotDrill).validate()));
}

#[test]
fn face_mill_validates_and_has_holder_and_shank() -> Result<(), CamError> {
    let tool = base(ToolKind::FaceMill).corner_radius_mm(0.8).validate()?;
    assert!(has_holder_and_shank(&tool));
    Ok(())
}

#[test]
fn face_mill_rejects_missing_required_geometry() {
    assert!(is_invalid(
        base(ToolKind::FaceMill).corner_radius_mm(4.0).validate()
    ));
}

#[test]
fn engraver_validates_and_has_holder_and_shank() -> Result<(), CamError> {
    let tool = base(ToolKind::Engraver).point_angle_deg(60.0).validate()?;
    assert!(has_holder_and_shank(&tool));
    Ok(())
}

#[test]
fn engraver_rejects_missing_required_geometry() {
    assert!(is_invalid(base(ToolKind::Engraver).validate()));
}

#[test]
fn boring_bar_validates_and_has_holder_and_shank() -> Result<(), CamError> {
    let tool = base(ToolKind::BoringBar).corner_radius_mm(0.4).validate()?;
    assert!(has_holder_and_shank(&tool));
    Ok(())
}

#[test]
fn boring_bar_rejects_missing_required_geometry() {
    assert!(is_invalid(base(ToolKind::BoringBar).validate()));
}

#[test]
fn grooving_insert_validates_and_has_holder_and_shank() -> Result<(), CamError> {
    let tool = base(ToolKind::GroovingInsert)
        .insert_width_mm(3.0)
        .validate()?;
    assert!(has_holder_and_shank(&tool));
    Ok(())
}

#[test]
fn grooving_insert_rejects_missing_required_geometry() {
    assert!(is_invalid(base(ToolKind::GroovingInsert).validate()));
}

#[test]
fn threading_insert_validates_and_has_holder_and_shank() -> Result<(), CamError> {
    let tool = base(ToolKind::ThreadingInsert)
        .thread_pitch_mm(1.5)
        .validate()?;
    assert!(has_holder_and_shank(&tool));
    Ok(())
}

#[test]
fn threading_insert_rejects_missing_required_geometry() {
    assert!(is_invalid(base(ToolKind::ThreadingInsert).validate()));
}

#[test]
fn old_tool_json_without_new_fields_still_loads() -> Result<(), Box<dyn std::error::Error>> {
    let old = r#"{"id":1,"kind":"FlatEndMill","diameter_mm":6.0,"flute_length_mm":20.0,
        "corner_radius_mm":0.0,"shank_diameter_mm":6.0,"stickout_mm":30.0,
        "holder_diameter_mm":20.0,"rpm":10000.0,"feed_mm_min":1200.0,"plunge_mm_min":300.0}"#;
    let tool: ToolSpec = serde_json::from_str(old)?;
    tool.validate()?;
    assert_eq!(tool.point_angle_deg, None);
    let round = serde_json::to_string(&tool)?;
    assert!(!round.contains("point_angle_deg"));
    Ok(())
}

fn linear_op(tool: ToolSpec, plane: MachiningPlane, axis: [f64; 3]) -> ToolpathOperation {
    ToolpathOperation {
        name: "TEST".to_string(),
        kind: OperationKind::Contour2d,
        plane,
        tool,
        coolant: false,
        safe_z_mm: 10.0,
        moves: vec![ToolMove::Linear {
            target: [5.0, 5.0, 1.0],
            feed_mm_min: 100.0,
            axis,
        }],
        stock_to_leave_mm: 0.0,
    }
}

#[test]
fn engraver_cone_uses_half_angle_for_60_degrees() -> Result<(), CamError> {
    let tool = base(ToolKind::Engraver).point_angle_deg(60.0).validate()?;
    let dz = tool
        .tip_z_offset(1.0)
        .ok_or(CamError::InvalidParameter("offset".to_string()))?;
    let expected = 1.0 / 30.0_f64.to_radians().tan();
    assert!((dz - expected).abs() < 1.0e-9);
    assert_eq!(tool.tip_z_offset(5.0), None);
    Ok(())
}

#[test]
fn cone_tool_rejects_cone_taller_than_flute() {
    assert!(is_invalid(
        base(ToolKind::Engraver)
            .flute_length_mm(20.0)
            .point_angle_deg(10.0)
            .validate()
    ));
}

#[test]
fn face_mill_flat_and_corner_regions() -> Result<(), CamError> {
    let tool = base(ToolKind::FaceMill).corner_radius_mm(1.0).validate()?;
    let flat = tool
        .tip_z_offset(2.0)
        .ok_or(CamError::InvalidParameter("offset".to_string()))?;
    assert!(flat.abs() < 1.0e-12);
    let corner = tool
        .tip_z_offset(4.0)
        .ok_or(CamError::InvalidParameter("offset".to_string()))?;
    assert!((corner - 1.0).abs() < 1.0e-9);
    Ok(())
}

#[test]
fn new_tool_fields_reject_non_finite_values() {
    assert!(is_invalid(
        base(ToolKind::Tap).thread_pitch_mm(f64::NAN).validate()
    ));
    assert!(is_invalid(
        base(ToolKind::ChamferMill)
            .point_angle_deg(f64::INFINITY)
            .validate()
    ));
}

#[test]
fn lathe_only_inserts_are_rejected_on_the_xy_plane() -> Result<(), CamError> {
    let groove = base(ToolKind::GroovingInsert)
        .insert_width_mm(3.0)
        .validate()?;
    let op = linear_op(groove, MachiningPlane::Xy, [0.0, 0.0, 1.0]);
    assert!(op.validate().is_err());
    let thread = base(ToolKind::ThreadingInsert)
        .thread_pitch_mm(1.5)
        .validate()?;
    let op = linear_op(thread, MachiningPlane::Xz, [0.0, 0.0, 1.0]);
    assert!(op.validate().is_ok());
    Ok(())
}

#[test]
fn tilted_dexel_simulation_errors_for_new_kinds() -> Result<(), CamError> {
    let stock = StockSpec::BoxStock {
        min_mm: [0.0, 0.0, 0.0],
        max_mm: [20.0, 20.0, 10.0],
    };
    let mut dexel = DexelGrid::from_stock(&stock, 1.0)?;
    let tool = base(ToolKind::FaceMill).validate()?;
    let tilted = linear_op(tool.clone(), MachiningPlane::Xy, [0.6, 0.0, 0.8]);
    assert!(dexel.simulate_operation(&tilted).is_err());
    let upright = linear_op(tool, MachiningPlane::Xy, [0.0, 0.0, 1.0]);
    assert!(dexel.simulate_operation(&upright).is_ok());
    Ok(())
}

#[test]
fn tilted_drill_cycle_is_rejected_by_dexel_simulation() -> Result<(), CamError> {
    let stock = StockSpec::BoxStock {
        min_mm: [0.0, 0.0, 0.0],
        max_mm: [20.0, 20.0, 10.0],
    };
    let tool = base(ToolKind::TwistDrill)
        .point_angle_deg(118.0)
        .validate()?;
    let drill = |axis: [f64; 3]| {
        let mut op = linear_op(tool.clone(), MachiningPlane::Xy, axis);
        op.moves = vec![ToolMove::DrillCycle {
            x: 10.0,
            y: 10.0,
            z_bottom: 2.0,
            retract_z: 15.0,
            peck_depth_mm: None,
            feed_mm_min: 150.0,
            axis,
            cycle: None,
        }];
        op
    };
    let mut dexel = DexelGrid::from_stock(&stock, 1.0)?;
    let tilted = dexel.simulate_operation(&drill([0.6, 0.0, 0.8]));
    assert!(matches!(tilted, Err(CamError::Simulation(_))));
    dexel.simulate_operation(&drill([0.0, 0.0, 1.0]))?;
    Ok(())
}

#[test]
fn builder_rejects_explicit_zero_holder_and_shank_values() {
    let tap = || base(ToolKind::Tap).thread_pitch_mm(1.25);
    assert!(is_invalid(tap().stickout_mm(0.0).validate()));
    assert!(is_invalid(tap().shank_diameter_mm(0.0).validate()));
    assert!(is_invalid(tap().holder_diameter_mm(0.0).validate()));
}

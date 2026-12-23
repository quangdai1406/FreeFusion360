//! Round faces that a vendor file bounds with closed circles and no seam edge.

use calibr_step::{StepBodyKind, StepImportConfig, import_step};

fn assert_closed_solid(
    text: &str,
    genus: usize,
    expected: f64,
) -> Result<(), Box<dyn std::error::Error>> {
    let document = import_step(text, &StepImportConfig::default())?;
    let report = &document.report;
    assert_eq!(report.removed_slivers, 0, "{report:?}");
    assert_eq!(report.flipped_faces, 0, "{report:?}");
    assert_eq!(document.bodies.len(), 1, "{report:?}");
    let Some(StepBodyKind::ClosedSolid(solid)) = document.bodies.first().map(|b| &b.kind) else {
        return Err(format!("not a closed solid: {report:?}").into());
    };
    let topology = document.model.check_manifold_and_euler(*solid)?;
    assert_eq!(topology.genus, genus);
    assert!(
        (topology.volume - expected).abs() < 1e-3,
        "volume {} expected {expected}",
        topology.volume
    );
    Ok(())
}

fn assert_closed_tube(text: &str) -> Result<(), Box<dyn std::error::Error>> {
    assert_closed_solid(text, 1, std::f64::consts::PI * (100.0 - 36.0) * 20.0)
}

#[test]
fn a_tube_with_no_seam_edges_imports_as_a_closed_solid() -> Result<(), Box<dyn std::error::Error>> {
    assert_closed_tube(include_str!("fixtures/seamless_tube.step"))
}

#[test]
fn a_tube_whose_circles_start_at_different_angles_imports_as_a_closed_solid()
-> Result<(), Box<dyn std::error::Error>> {
    assert_closed_tube(include_str!("fixtures/seamless_tube_turned.step"))
}

#[test]
fn a_cone_tip_with_no_seam_edge_imports_as_a_closed_solid() -> Result<(), Box<dyn std::error::Error>>
{
    let volume = std::f64::consts::PI * 100.0 * 10.0 / 3.0;
    assert_closed_solid(include_str!("fixtures/seamless_cone.step"), 0, volume)
}

#[test]
fn a_sphere_cap_above_its_rim_imports_as_a_closed_solid() -> Result<(), Box<dyn std::error::Error>>
{
    let volume = 2.0 / 3.0 * std::f64::consts::PI * 1000.0;
    assert_closed_solid(include_str!("fixtures/seamless_dome.step"), 0, volume)
}

#[test]
fn a_sphere_cap_below_its_rim_imports_as_a_closed_solid() -> Result<(), Box<dyn std::error::Error>>
{
    let volume = 2.0 / 3.0 * std::f64::consts::PI * 1000.0;
    assert_closed_solid(include_str!("fixtures/seamless_bowl.step"), 0, volume)
}

#[test]
fn a_torus_round_between_two_circles_imports_as_a_closed_solid()
-> Result<(), Box<dyn std::error::Error>> {
    let volume = std::f64::consts::PI * (800.0 + 128.0 + 16.0 * std::f64::consts::PI + 16.0 / 3.0);
    assert_closed_solid(
        include_str!("fixtures/seamless_rounded_puck.step"),
        0,
        volume,
    )
}

const SIDE_POCKET: f64 = std::f64::consts::PI * 100.0 * 20.0 - 0.3 * 36.0 * 10.0;

#[test]
fn a_seamed_cylinder_keeps_its_face_around_a_centred_pocket()
-> Result<(), Box<dyn std::error::Error>> {
    assert_closed_solid(include_str!("fixtures/pocket_seamed.step"), 0, SIDE_POCKET)
}

#[test]
fn a_seamless_cylinder_keeps_its_face_around_a_centred_pocket()
-> Result<(), Box<dyn std::error::Error>> {
    assert_closed_solid(
        include_str!("fixtures/pocket_seamless.step"),
        0,
        SIDE_POCKET,
    )
}

#[test]
fn a_new_seam_does_not_run_through_a_pocket() -> Result<(), Box<dyn std::error::Error>> {
    let volume = std::f64::consts::PI * 100.0 * 20.0 - 0.3 * 36.0 * 6.0;
    assert_closed_solid(include_str!("fixtures/pocket_across_seam.step"), 0, volume)
}

#[test]
fn a_torus_face_with_reversed_loops_is_not_closed_as_the_other_patch()
-> Result<(), Box<dyn std::error::Error>> {
    let text = include_str!("fixtures/torus_loops_reversed.step");
    let document = import_step(text, &StepImportConfig::default())?;
    let closed = document
        .bodies
        .iter()
        .any(|b| matches!(b.kind, StepBodyKind::ClosedSolid(_)));
    assert!(!closed, "{:?}", document.report);
    Ok(())
}

#[test]
fn a_wide_pocket_is_not_taken_as_the_outline_of_a_sphere_face()
-> Result<(), Box<dyn std::error::Error>> {
    let text = include_str!("fixtures/pocket_sphere_wide.step");
    assert_closed_solid(text, 0, 2691.121_842)
}

#[test]
fn the_loop_with_the_seam_is_the_outline_of_a_torus_face() -> Result<(), Box<dyn std::error::Error>>
{
    let text = include_str!("fixtures/pocket_torus_seamed.step");
    let document = import_step(text, &StepImportConfig::default())?;
    let Some(StepBodyKind::ClosedSolid(solid)) = document.bodies.first().map(|b| &b.kind) else {
        return Err(format!("not a closed solid: {:?}", document.report).into());
    };
    let volume = document.model.check_manifold_and_euler(*solid)?.volume;
    assert!((volume - 727.950).abs() < 0.01, "volume {volume}");
    Ok(())
}

//! Forming tool draft check, cases C5 to C7.

use cadr::brep::{
    BooleanOp, BrepModel, ExtrudeConfig, FaceId, OriginFeature, Profile2d, ProfileLoop2d,
    ProfileSegment2d, SolidId, Surface, boolean_solids, extrude_profile,
};
use calibr_sim::{DfmFinding, DfmFindingKind, SimError, forming_draft_check};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Tool = Result<(BrepModel, SolidId), Box<dyn std::error::Error>>;

const PULL_Z: [f64; 3] = [0.0, 0.0, 1.0];
const PULL_Y: [f64; 3] = [0.0, 1.0, 0.0];

fn tan_deg(deg: f64) -> f64 {
    deg.to_radians().tan()
}

fn prism(origin: [f64; 3], u: [f64; 3], v: [f64; 3], points: &[[f64; 2]], length: f64) -> Tool {
    let segments = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(&start, &end)| ProfileSegment2d::Line { start, end })
        .collect();
    let outer = ProfileLoop2d::from_segments(segments)?;
    let profile = Profile2d::new(origin, u, v, outer, Vec::new())?;
    let mut model = BrepModel::new();
    let (solid, _) = extrude_profile(
        &mut model,
        &profile,
        ExtrudeConfig::new(length, false, OriginFeature::new(1, 0)),
    )?;
    Ok((model, solid))
}

fn male_tool() -> Tool {
    let (t1, t5) = (tan_deg(1.0), tan_deg(5.0));
    let x = prism(
        [0.0, 40.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        &[
            [0.0, 0.0],
            [40.0, 0.0],
            [40.0 - 10.0 * t5, 10.0],
            [10.0 * t1, 10.0],
        ],
        50.0,
    )?;
    let y = prism(
        [-10.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        &[
            [-5.0 * t5, -5.0],
            [30.0 + 5.0 * t5, -5.0],
            [30.0 - 15.0 * t5, 15.0],
            [15.0 * t5, 15.0],
        ],
        60.0,
    )?;
    let (model, _) = boolean_solids(&x.0, x.1, &y.0, y.1, BooleanOp::Intersection)?;
    let solid = model
        .solids
        .iter()
        .map(|(id, _)| id)
        .next()
        .ok_or("no solid")?;
    Ok((model, solid))
}

fn female_tool(left_deg: f64, right_deg: f64) -> Tool {
    let (l, r) = (10.0 * tan_deg(left_deg), 10.0 * tan_deg(right_deg));
    prism(
        [0.0; 3],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        &[
            [0.0, 0.0],
            [60.0, 0.0],
            [60.0, 20.0],
            [40.0 + r, 20.0],
            [40.0, 10.0],
            [20.0, 10.0],
            [20.0 - l, 20.0],
            [0.0, 20.0],
        ],
        30.0,
    )
}

fn normal(model: &BrepModel, face: FaceId) -> Option<[f64; 3]> {
    match model.faces.get(face)?.surface {
        Surface::Plane { .. } => Some(model.faces.get(face)?.face_normal_at(0.0, 0.0)),
        _ => None,
    }
}

fn on_wall(model: &BrepModel, found: &[DfmFinding], x: f64) -> Vec<(DfmFindingKind, f64)> {
    found
        .iter()
        .filter(|f| normal(model, f.face).is_some_and(|n| n[0] * x > 0.9 && n[0].abs() < 0.9999999))
        .map(|f| (f.kind, f.measured))
        .collect()
}

#[test]
fn draft_check_flags_wall_below_limit() -> TestResult {
    let (model, solid) = male_tool()?;
    assert_eq!(model.faces.iter().count(), 6);
    let found = forming_draft_check(&model, solid, 3.0, PULL_Z)?;
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, DfmFindingKind::InsufficientDraft);
    assert!((found[0].measured - 1.0).abs() < 0.01, "{found:?}");
    assert_eq!(found[0].limit, 3.0);
    assert!(normal(&model, found[0].face).is_some_and(|n| n[0] < -0.9));
    Ok(())
}

#[test]
fn caller_limit_is_used_and_wall_at_limit_passes() -> TestResult {
    let (model, solid) = male_tool()?;
    let at = forming_draft_check(&model, solid, 1.0, PULL_Z)?;
    assert!(at.is_empty(), "{at:?}");
    assert_eq!(forming_draft_check(&model, solid, 5.0, PULL_Z)?.len(), 1);
    assert_eq!(forming_draft_check(&model, solid, 6.0, PULL_Z)?.len(), 4);
    for bad in [f64::NAN, f64::INFINITY, -1.0, 90.0, 120.0] {
        let got = forming_draft_check(&model, solid, bad, PULL_Z);
        assert!(matches!(got, Err(SimError::InvalidParameter(_))), "{bad}");
    }
    Ok(())
}

#[test]
fn female_cavity_wall_and_undercut_are_reported() -> TestResult {
    let (model, solid) = female_tool(5.0, 1.0)?;
    let found = forming_draft_check(&model, solid, 3.0, PULL_Y)?;
    let wall = on_wall(&model, &found, -1.0);
    assert_eq!(wall.len(), 1, "{found:?}");
    assert_eq!(wall[0].0, DfmFindingKind::InsufficientDraft);
    assert!((wall[0].1 - 1.0).abs() < 0.01, "{found:?}");
    assert!(on_wall(&model, &found, 1.0).is_empty(), "{found:?}");

    let (model, solid) = female_tool(5.0, -5.0)?;
    let found = forming_draft_check(&model, solid, 3.0, PULL_Y)?;
    let kinds: Vec<_> = on_wall(&model, &found, -1.0).iter().map(|w| w.0).collect();
    assert_eq!(
        kinds,
        [
            DfmFindingKind::InsufficientDraft,
            DfmFindingKind::UndercutToolAccess
        ],
        "{found:?}"
    );
    Ok(())
}

#[test]
fn open_solid_is_an_error() -> TestResult {
    let (mut model, solid) = female_tool(5.0, 5.0)?;
    let shell = model.solids.get(solid).ok_or("no solid")?.outer_shell;
    model.shells.get_mut(shell).ok_or("no shell")?.faces.pop();
    let got = forming_draft_check(&model, solid, 3.0, PULL_Y);
    assert!(
        matches!(got, Err(SimError::NonWatertight(_) | SimError::Brep(_))),
        "{got:?}"
    );
    Ok(())
}

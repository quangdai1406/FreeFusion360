//! Draft check cases C6, C7 and the face-count part of C10, built directly on `cadr` prisms.

use cadr::brep::{
    BrepModel, ExtrudeConfig, OriginFeature, Profile2d, ProfileLoop2d, ProfileSegment2d, SolidId,
    Surface, extrude_profile,
};
use calibr_sim::{DfmConfig, DfmFinding, DfmFindingKind, design_advice, run_dfm_check};
use numr::dtype::DType;
use numr::runtime::Runtime;
use numr::runtime::cpu::{CpuDevice, CpuRuntime};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn prism(points: &[[f64; 2]]) -> Result<(BrepModel, SolidId), Box<dyn std::error::Error>> {
    let segments = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(&start, &end)| ProfileSegment2d::Line { start, end })
        .collect();
    let profile = Profile2d::xy(ProfileLoop2d::from_segments(segments)?, Vec::new())?;
    let mut model = BrepModel::new();
    let (solid, _) = extrude_profile(
        &mut model,
        &profile,
        ExtrudeConfig::new(10.0, false, OriginFeature::new(1, 0)),
    )?;
    Ok((model, solid))
}

fn advice(points: &[[f64; 2]], limit: f64) -> Result<Vec<DfmFinding>, Box<dyn std::error::Error>> {
    let (model, solid) = prism(points)?;
    let cfg = DfmConfig {
        min_draft_deg: limit,
        pull_direction: [0.0, 1.0, 0.0],
        ..DfmConfig::default()
    };
    Ok(design_advice(&model, solid, &cfg)?)
}

#[test]
fn c6_shallow_slope_is_below_limit() -> TestResult {
    let rise = 20.0 * 5.0_f64.to_radians().tan();
    let found = advice(
        &[[0.0, 0.0], [20.0, 0.0], [20.0, 10.0], [0.0, 10.0 + rise]],
        86.0,
    )?;
    assert!(found.iter().any(|f| {
        f.kind == DfmFindingKind::InsufficientDraft && (f.measured - 85.0).abs() < 0.01
    }));
    Ok(())
}

#[test]
fn c7_faces_under_an_overhang_are_undercut() -> TestResult {
    for overhang in [15.0, 5.2] {
        let found = advice(
            &[
                [0.0, 0.0],
                [20.0, 0.0],
                [20.0, 5.0],
                [5.0, 5.0],
                [5.0, 15.0],
                [overhang, 15.0],
                [overhang, 20.0],
                [0.0, 20.0],
            ],
            0.0,
        )?;
        let measured: Vec<i64> = found
            .iter()
            .filter(|f| f.kind == DfmFindingKind::UndercutToolAccess)
            .map(|f| f.measured.round() as i64)
            .collect();
        assert_eq!(measured.len(), 3, "{found:?}");
        for expected in [90, 0, -90] {
            assert!(measured.contains(&expected), "{found:?}");
        }
    }
    let pedestal = advice(&[[0.0, 0.0], [20.0, 0.0], [20.0, 10.0], [0.0, 10.0]], 0.0)?;
    assert!(pedestal.is_empty(), "{pedestal:?}");
    Ok(())
}

#[test]
fn c10_every_face_of_a_large_solid_is_checked() -> TestResult {
    let sides = 2_100;
    let points: Vec<[f64; 2]> = (0..sides)
        .map(|i| {
            let a = std::f64::consts::TAU * f64::from(i) / f64::from(sides);
            [1000.0 * a.cos(), 1000.0 * a.sin()]
        })
        .collect();
    let (model, solid) = prism(&points)?;
    let cfg = DfmConfig::default();
    let found = design_advice(&model, solid, &cfg)?;
    assert_eq!(
        found
            .iter()
            .filter(|f| f.kind == DfmFindingKind::InsufficientDraft)
            .count(),
        2_100
    );
    let client = CpuRuntime::default_client(&CpuDevice::new());
    let report = run_dfm_check::<CpuRuntime>(&model, solid, &cfg, &client, DType::F64)?;
    let from_check: Vec<_> = report
        .findings
        .into_iter()
        .filter(|f| {
            matches!(
                f.kind,
                DfmFindingKind::InsufficientDraft | DfmFindingKind::UndercutToolAccess
            )
        })
        .collect();
    assert_eq!(from_check, found);
    Ok(())
}

#[test]
fn c5_convex_half_cylinder_fails_on_draft_alone() -> TestResult {
    let segments = vec![
        ProfileSegment2d::Line {
            start: [-10.0, 0.0],
            end: [10.0, 0.0],
        },
        ProfileSegment2d::Arc {
            center: [0.0, 0.0],
            radius: 10.0,
            start_angle: 0.0,
            sweep: std::f64::consts::PI,
        },
    ];
    let profile = Profile2d::xy(ProfileLoop2d::from_segments(segments)?, Vec::new())?;
    let mut model = BrepModel::new();
    let (solid, _) = extrude_profile(
        &mut model,
        &profile,
        ExtrudeConfig::new(40.0, false, OriginFeature::new(1, 0)),
    )?;
    let cfg = DfmConfig {
        pull_direction: [0.0, 1.0, 0.0],
        ..DfmConfig::default()
    };
    let found = design_advice(&model, solid, &cfg)?;
    let curved = found
        .iter()
        .filter(|f| {
            model
                .faces
                .get(f.face)
                .is_some_and(|face| matches!(face.surface, Surface::Cylinder { .. }))
        })
        .collect::<Vec<_>>();
    assert_eq!(curved.len(), 1, "{found:?}");
    assert_eq!(curved[0].kind, DfmFindingKind::InsufficientDraft);
    assert!(curved[0].measured.abs() < 0.01);
    Ok(())
}

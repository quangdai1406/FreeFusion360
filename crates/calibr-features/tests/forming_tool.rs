//! Forming tool shrink scaling, cases C1 to C4.

use cadr::brep::{
    ExtrudeConfig, OriginFeature, Profile2d, ProfileLoop2d, ProfileSegment2d, Surface,
};
use calibr_features::{KernelSolid, kernel_extrude, kernel_extrude_drafted, kernel_forming_tool};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Solid = Result<KernelSolid, Box<dyn std::error::Error>>;

fn origin() -> OriginFeature {
    OriginFeature::new(2, 0)
}

fn rect(min: [f64; 2], max: [f64; 2]) -> Result<ProfileLoop2d, Box<dyn std::error::Error>> {
    let p = [min, [max[0], min[1]], max, [min[0], max[1]]];
    let segments = (0..4)
        .map(|i| ProfileSegment2d::Line {
            start: p[i],
            end: p[(i + 1) % 4],
        })
        .collect();
    Ok(ProfileLoop2d::from_segments(segments)?)
}

fn circle(radius: f64) -> Result<ProfileLoop2d, Box<dyn std::error::Error>> {
    Ok(ProfileLoop2d::from_segments(vec![
        ProfileSegment2d::Circle {
            center: [0.0, 0.0],
            radius,
            ccw: true,
        },
    ])?)
}

fn extrude(outer: ProfileLoop2d, holes: Vec<ProfileLoop2d>, height: f64) -> Solid {
    let profile = Profile2d::xy(outer, holes)?;
    let cfg = ExtrudeConfig::new(height, false, OriginFeature::new(1, 0));
    Ok(kernel_extrude(&profile, cfg)?.0)
}

fn tool(part: &KernelSolid, shrink_percent: f64, at: [f64; 3]) -> Solid {
    Ok(kernel_forming_tool(part, shrink_percent, at, origin())?.0)
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

fn size(solid: &KernelSolid) -> Result<[f64; 3], Box<dyn std::error::Error>> {
    let (lo, hi) = solid.bounding_box()?;
    Ok([hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]])
}

#[test]
fn tool_scaled_by_shrink_from_data_sheet() -> TestResult {
    let part = extrude(rect([0.0, 0.0], [300.0, 200.0])?, Vec::new(), 50.0)?;
    let got = size(&tool(&part, 0.5, [0.0; 3])?)?;
    for (g, want) in got.iter().zip([301.507538, 201.005025, 50.251256]) {
        assert!(near(*g, want), "{got:?}");
    }
    let bar = extrude(rect([0.0, 0.0], [100.0, 10.0])?, Vec::new(), 10.0)?;
    let long = size(&tool(&bar, 0.6, [0.0; 3])?)?[0];
    assert!(near(long, 100.603622), "{long}");
    Ok(())
}

#[test]
fn shrink_is_percent_and_bad_values_are_errors() -> TestResult {
    let part = extrude(rect([0.0, 0.0], [100.0, 10.0])?, Vec::new(), 10.0)?;
    for bad in [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        -0.5,
        100.0,
        150.0,
    ] {
        assert!(
            kernel_forming_tool(&part, bad, [0.0; 3], origin()).is_err(),
            "{bad}"
        );
    }
    assert_eq!(
        tool(&part, 0.0, [7.0, 8.0, 9.0])?.bounding_box()?,
        part.bounding_box()?
    );
    let half = size(&tool(&part, 50.0, [0.0; 3])?)?[0];
    assert!(near(half, 200.0), "{half}");
    Ok(())
}

#[test]
fn scaling_is_uniform_about_the_stated_origin() -> TestResult {
    let part = extrude(rect([100.0, 0.0], [200.0, 10.0])?, Vec::new(), 10.0)?;
    for (at, lo_x, hi_x) in [(0.0, 100.502513, 201.005025), (100.0, 100.0, 200.502513)] {
        let scaled = tool(&part, 0.5, [at, 0.0, 0.0])?;
        let (lo, hi) = scaled.bounding_box()?;
        assert!(near(lo[0], lo_x) && near(hi[0], hi_x), "{lo:?} {hi:?}");
        let s = size(&scaled)?;
        assert!(near(s[0], 100.502513) && near(s[1], 10.050251) && near(s[2], 10.050251));
    }
    for bad in [f64::NAN, f64::INFINITY] {
        for axis in 0..3 {
            let mut at = [0.0; 3];
            at[axis] = bad;
            assert!(kernel_forming_tool(&part, 0.5, at, origin()).is_err());
        }
    }
    Ok(())
}

fn plane_normals(solid: &KernelSolid) -> Vec<[f64; 3]> {
    solid
        .face_ids()
        .into_iter()
        .filter_map(|f| solid.face_plane_info(f).ok().map(|(_, n)| n))
        .collect()
}

fn radii(solid: &KernelSolid) -> Vec<f64> {
    solid
        .face_ids()
        .into_iter()
        .filter_map(|f| solid.model.faces.get(f))
        .filter_map(|face| match face.surface {
            Surface::Cylinder { radius, .. } => Some(radius),
            _ => None,
        })
        .collect()
}

fn check_tool(part: &KernelSolid) -> TestResult {
    let before = part.canonical_hash(1.0)?;
    let scaled = tool(part, 0.5, [3.0, -4.0, 5.0])?;
    assert_eq!(part.canonical_hash(1.0)?, before);
    assert_eq!(scaled.topology_counts(), part.topology_counts());
    let ratio = scaled.mass_properties(1.0)?.volume / part.mass_properties(1.0)?.volume;
    assert!(near(ratio, 1.015151), "{ratio}");
    let (a, b) = (plane_normals(part), plane_normals(&scaled));
    assert_eq!(a.len(), b.len());
    for (n, m) in a.iter().zip(&b) {
        assert!((0..3).all(|k| near(n[k], m[k])), "{n:?} {m:?}");
    }
    Ok(())
}

#[test]
fn male_and_female_tools_both_grow_and_stay_exact() -> TestResult {
    let boss = extrude(circle(10.0)?, Vec::new(), 20.0)?;
    let cavity = extrude(
        rect([-20.0, -20.0], [20.0, 20.0])?,
        vec![circle(10.0)?],
        20.0,
    )?;
    for part in [&boss, &cavity] {
        check_tool(part)?;
        let got = radii(&tool(part, 0.5, [0.0; 3])?);
        assert!(!got.is_empty(), "no cylinder");
        assert_eq!(got.len(), radii(part).len());
        assert!(got.iter().all(|&r| near(r, 10.050251)), "{got:?}");
    }
    let profile = Profile2d::xy(rect([0.0, 0.0], [40.0, 30.0])?, Vec::new())?;
    let drafted = kernel_extrude_drafted(&profile, 10.0, false, 5.0, OriginFeature::new(1, 0))?.0;
    check_tool(&drafted)?;
    let round = Profile2d::xy(circle(10.0)?, Vec::new())?;
    let cone = kernel_extrude_drafted(&round, 10.0, false, 5.0, OriginFeature::new(1, 0))?.0;
    check_tool(&cone)
}

//! Uniform-stretch thickness estimate for male forming tools, cases C1 to C8.

use std::f64::consts::{PI, TAU};

use cadr::brep::{
    BrepModel, ExtrudeConfig, OriginFeature, Profile2d, ProfileLoop2d, ProfileSegment2d,
    RevolveConfig, SolidId, extrude_profile, revolve_profile,
};
use calibr_sim::{
    ClampFrame, EstimateBasis, FormingToolType, ThicknessError, ThicknessTool,
    UniformStretchEstimate, estimate_uniform_stretch_thickness,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Built = Result<(BrepModel, SolidId), Box<dyn std::error::Error>>;
type Mesh = (Vec<[f64; 3]>, Vec<[usize; 3]>);
type Outcome = Result<UniformStretchEstimate, ThicknessError>;

const FRAME: ClampFrame = ClampFrame {
    centre: [0.0; 3],
    u_axis: [1.0, 0.0, 0.0],
    v_axis: [0.0, 1.0, 0.0],
    width: 200.0,
    height: 150.0,
};

fn rect(x: f64, y: f64) -> [[f64; 2]; 4] {
    [[-x, -y], [x, -y], [x, y], [-x, y]]
}

fn loop_of(points: &[[f64; 2]]) -> Result<ProfileLoop2d, Box<dyn std::error::Error>> {
    let segments = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(&start, &end)| ProfileSegment2d::Line { start, end })
        .collect();
    Ok(ProfileLoop2d::from_segments(segments)?)
}

fn prism(origin: [f64; 3], u: [f64; 3], v: [f64; 3], points: &[[f64; 2]], length: f64) -> Built {
    let profile = Profile2d::new(origin, u, v, loop_of(points)?, Vec::new())?;
    let mut model = BrepModel::new();
    let config = ExtrudeConfig::new(length, false, OriginFeature::new(1, 0));
    let (solid, _) = extrude_profile(&mut model, &profile, config)?;
    Ok((model, solid))
}

fn frustum_solid(base: f64, top: f64, height: f64) -> Built {
    let points = [[0.0, 0.0], [base, 0.0], [top, height], [0.0, height]];
    let profile = Profile2d::new(
        [0.0; 3],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        loop_of(&points)?,
        Vec::new(),
    )?;
    let mut model = BrepModel::new();
    let config = RevolveConfig {
        axis_origin: [0.0; 3],
        axis_dir: [0.0, 0.0, 1.0],
        angle: TAU,
        origin: OriginFeature::new(1, 0),
    };
    let (solid, _) = revolve_profile(&mut model, &profile, config)?;
    Ok((model, solid))
}

fn loft(rings: &[Vec<[f64; 3]>]) -> Mesh {
    let n = rings[0].len();
    let vertices: Vec<[f64; 3]> = rings.iter().flatten().copied().collect();
    let mut triangles = Vec::new();
    for r in 0..rings.len() - 1 {
        for i in 0..n {
            let (a, b) = (r * n + i, r * n + (i + 1) % n);
            triangles.push([a, b, b + n]);
            triangles.push([a, b + n, a + n]);
        }
    }
    let top = (rings.len() - 1) * n;
    for i in 1..n - 1 {
        triangles.push([0, i + 1, i]);
        triangles.push([top, top + i, top + i + 1]);
    }
    (vertices, triangles)
}

fn ring(x: f64, y: f64, z: f64) -> Vec<[f64; 3]> {
    rect(x, y).iter().map(|p| [p[0], p[1], z]).collect()
}

fn circle(radius: f64, z: f64) -> Vec<[f64; 3]> {
    (0..720)
        .map(|i| {
            let a = TAU * f64::from(i) / 720.0;
            [radius * a.cos(), radius * a.sin(), z]
        })
        .collect()
}

fn box_mesh() -> Mesh {
    loft(&[ring(50.0, 30.0, 0.0), ring(50.0, 30.0, 40.0)])
}

fn shifted(mesh: &Mesh, by: [f64; 3]) -> Mesh {
    let vertices = mesh
        .0
        .iter()
        .map(|p| [p[0] + by[0], p[1] + by[1], p[2] + by[2]])
        .collect();
    (vertices, mesh.1.clone())
}

fn on_mesh(mesh: &Mesh, frame: &ClampFrame, t: f64) -> Outcome {
    let tool = ThicknessTool::Mesh {
        vertices: &mesh.0,
        triangles: &mesh.1,
    };
    estimate_uniform_stretch_thickness(FormingToolType::Male, tool, frame, t)
}

fn on_solid(built: &(BrepModel, SolidId), frame: &ClampFrame, t: f64) -> Outcome {
    let tool = ThicknessTool::Solid {
        model: &built.0,
        solid: built.1,
    };
    estimate_uniform_stretch_thickness(FormingToolType::Male, tool, frame, t)
}

fn box_solid() -> Built {
    prism(
        [0.0; 3],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        &rect(50.0, 30.0),
        40.0,
    )
}

fn close(got: f64, want: f64, rel: f64) -> bool {
    (got - want).abs() <= rel * want.abs()
}

fn assert_box(got: &UniformStretchEstimate) {
    assert_eq!(
        got.basis,
        EstimateBasis::AverageEstimateNotComparedWithRealParts
    );
    for (value, want) in [
        (got.a_sheet, 30000.0),
        (got.a_footprint, 6000.0),
        (got.a_tool, 18800.0),
        (got.a_formed, 42800.0),
        (got.t_avg, 2.102803738),
    ] {
        assert!(close(value, want, 1e-9), "{got:?}");
    }
}

#[test]
fn thickness_uniform_stretch_box_matches_closed_form() -> TestResult {
    assert_box(&on_solid(&box_solid()?, &FRAME, 3.0)?);
    assert_box(&on_mesh(&box_mesh(), &FRAME, 3.0)?);
    Ok(())
}

#[test]
fn cone_frustum_matches_closed_form() -> TestResult {
    let mesh = loft(&[circle(40.0, 0.0), circle(25.0, 20.0)]);
    let solid = on_solid(&frustum_solid(40.0, 25.0, 20.0)?, &FRAME, 3.0)?;
    for got in [solid, on_mesh(&mesh, &FRAME, 3.0)?] {
        assert!(close(got.a_footprint, 1600.0 * PI, 1e-3), "{got:?}");
        assert!(close(got.a_tool, 2250.0 * PI, 1e-3), "{got:?}");
        assert!(close(got.a_formed, 30000.0 + 650.0 * PI, 1e-3), "{got:?}");
        assert!(close(got.t_avg, 2.808810, 1e-3), "{got:?}");
    }
    Ok(())
}

#[test]
fn rigid_motion_shift_and_thickness_scaling() -> TestResult {
    let (s, c) = 0.7_f64.sin_cos();
    let (s2, c2) = 0.4_f64.sin_cos();
    let turn = |p: [f64; 3]| {
        let q = [p[0], c * p[1] - s * p[2], s * p[1] + c * p[2]];
        [c2 * q[0] + s2 * q[2], q[1], -s2 * q[0] + c2 * q[2]]
    };
    let moved = |p: [f64; 3]| {
        let q = turn(p);
        [q[0] + 11.0, q[1] - 7.0, q[2] + 300.0]
    };
    let frame = ClampFrame {
        centre: moved([0.0; 3]),
        u_axis: turn(FRAME.u_axis),
        v_axis: turn(FRAME.v_axis),
        ..FRAME
    };
    let mesh = box_mesh();
    let tilted = (mesh.0.iter().map(|&p| moved(p)).collect(), mesh.1.clone());
    assert_box(&on_mesh(&tilted, &frame, 3.0)?);
    let corners = rect(50.0, 30.0);
    let solid = prism(moved([0.0; 3]), frame.u_axis, frame.v_axis, &corners, 40.0)?;
    assert_box(&on_solid(&solid, &frame, 3.0)?);

    let aside = on_mesh(&shifted(&mesh, [40.0, 0.0, 0.0]), &FRAME, 3.0)?;
    assert!(close(aside.t_avg, 2.102803738, 1e-9), "{aside:?}");
    let thick = on_mesh(&mesh, &FRAME, 6.0)?;
    assert!(close(thick.t_avg, 4.205607477, 1e-9), "{thick:?}");
    Ok(())
}

#[test]
fn footprint_outside_frame_or_off_plate_is_refused() -> TestResult {
    let mesh = box_mesh();
    for x in [50.0, 60.0] {
        let got = on_mesh(&shifted(&mesh, [x, 0.0, 0.0]), &FRAME, 3.0);
        assert!(matches!(got, Err(ThicknessError::OutsideFrame)), "{got:?}");
    }
    let turned = loft(&[ring(30.0, 50.0, 0.0), ring(30.0, 50.0, 40.0)]);
    let narrow = ClampFrame {
        height: 90.0,
        ..FRAME
    };
    let got = on_mesh(&turned, &narrow, 3.0);
    assert!(matches!(got, Err(ThicknessError::OutsideFrame)), "{got:?}");
    for z in [5.0, -5.0] {
        let got = on_mesh(&shifted(&mesh, [0.0, 0.0, z]), &FRAME, 3.0);
        assert!(matches!(got, Err(ThicknessError::NotOnPlate)), "{got:?}");
    }
    Ok(())
}

#[test]
fn female_undercut_hole_and_two_bodies_are_refused() -> TestResult {
    let mesh = box_mesh();
    let tool = ThicknessTool::Mesh {
        vertices: &mesh.0,
        triangles: &mesh.1,
    };
    let got = estimate_uniform_stretch_thickness(FormingToolType::Female, tool, &FRAME, 3.0);
    assert!(matches!(got, Err(ThicknessError::FemaleTool)), "{got:?}");

    let got = on_solid(&frustum_solid(25.0, 40.0, 20.0)?, &FRAME, 3.0);
    assert!(matches!(got, Err(ThicknessError::Undercut)), "{got:?}");
    let mushroom = prism(
        [0.0, 15.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        &[
            [-10.0, 0.0],
            [10.0, 0.0],
            [10.0, 20.0],
            [30.0, 20.0],
            [30.0, 30.0],
            [-30.0, 30.0],
            [-30.0, 20.0],
            [-10.0, 20.0],
        ],
        30.0,
    )?;
    let got = on_solid(&mushroom, &FRAME, 3.0);
    assert!(matches!(got, Err(ThicknessError::Undercut)), "{got:?}");

    let profile = Profile2d::new(
        [0.0; 3],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        loop_of(&rect(50.0, 30.0))?,
        vec![loop_of(&[
            [-10.0, -10.0],
            [-10.0, 10.0],
            [10.0, 10.0],
            [10.0, -10.0],
        ])?],
    )?;
    let mut model = BrepModel::new();
    let config = ExtrudeConfig::new(40.0, false, OriginFeature::new(1, 0));
    let (solid, _) = extrude_profile(&mut model, &profile, config)?;
    let got = on_solid(&(model, solid), &FRAME, 3.0);
    assert!(matches!(got, Err(ThicknessError::ThroughHole)), "{got:?}");

    let second = shifted(&mesh, [0.0, 65.0, 0.0]);
    let offset = mesh.0.len();
    let mut both = mesh.clone();
    both.0.extend(second.0);
    both.1
        .extend(second.1.iter().map(|t| t.map(|i| i + offset)));
    let got = on_mesh(&both, &FRAME, 3.0);
    assert!(
        matches!(got, Err(ThicknessError::MultipleBodies)),
        "{got:?}"
    );
    Ok(())
}

#[test]
fn bad_numbers_frames_and_meshes_are_refused() {
    let mesh = box_mesh();
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let width = ClampFrame {
            width: bad,
            ..FRAME
        };
        let height = ClampFrame {
            height: bad,
            ..FRAME
        };
        for got in [
            on_mesh(&mesh, &FRAME, bad),
            on_mesh(&mesh, &width, 3.0),
            on_mesh(&mesh, &height, 3.0),
        ] {
            assert!(
                matches!(got, Err(ThicknessError::InvalidInput(_))),
                "{bad}: {got:?}"
            );
        }
    }
    for u_axis in [[2.0, 0.0, 0.0], [0.6, 0.8, 0.0], [f64::NAN, 0.0, 0.0]] {
        let got = on_mesh(&mesh, &ClampFrame { u_axis, ..FRAME }, 3.0);
        assert!(
            matches!(got, Err(ThicknessError::InvalidInput(_))),
            "{got:?}"
        );
    }
    let mut nan_vertex = mesh.clone();
    nan_vertex.0[0][0] = f64::NAN;
    let mut bad_index = mesh.clone();
    bad_index.1[0][0] = 99;
    let empty: Mesh = (Vec::new(), Vec::new());
    let mut open = mesh.clone();
    open.1.pop();
    let mut inward = mesh.clone();
    inward.1.iter_mut().for_each(|t| t.swap(1, 2));
    for broken in [nan_vertex, bad_index, empty, open, inward] {
        let got = on_mesh(&broken, &FRAME, 3.0);
        assert!(
            matches!(got, Err(ThicknessError::InvalidMesh(_))),
            "{got:?}"
        );
    }
}

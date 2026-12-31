//! Sphere faces whose boundary passes through a pole of the file frame are re-framed and mesh.

use std::collections::BTreeMap;
use std::f64::consts::PI;

use cadr::brep::{Surface, TessellatedMesh, TessellationLod};
use calibr_step::{StepBodyKind, StepDocument, StepImportConfig, import_step};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const PIN: &str = include_str!("fixtures/pole_on_boundary_pin.step");
const AXIS_PIN: &str = include_str!("fixtures/polar_axis_pin.step");

fn mesh(doc: &StepDocument) -> Result<TessellatedMesh, Box<dyn std::error::Error>> {
    let [body] = doc.bodies.as_slice() else {
        return Err("expected one body".into());
    };
    let StepBodyKind::ClosedSolid(solid) = body.kind else {
        return Err("expected a closed solid".into());
    };
    Ok(doc.model.tessellate_solid(solid, TessellationLod::Fine)?)
}

type SphereFrame = ([f64; 3], [f64; 3], [f64; 3], f64);

fn spheres(doc: &StepDocument) -> Vec<SphereFrame> {
    doc.model
        .faces
        .iter()
        .filter_map(|(_, f)| match f.surface {
            Surface::Sphere {
                center,
                axis,
                ref_dir,
                radius,
            } => Some((center, axis, ref_dir, radius)),
            _ => None,
        })
        .collect()
}

fn volume(m: &TessellatedMesh) -> f64 {
    m.welded_triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| m.welded_positions.get(i).copied().unwrap_or([0.0; 3]));
            (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0]))
                / 6.0
        })
        .sum()
}

fn bbox(m: &TessellatedMesh) -> ([f64; 3], [f64; 3]) {
    m.welded_positions
        .iter()
        .fold(([f64::MAX; 3], [f64::MIN; 3]), |(lo, hi), p| {
            (
                [lo[0].min(p[0]), lo[1].min(p[1]), lo[2].min(p[2])],
                [hi[0].max(p[0]), hi[1].max(p[1]), hi[2].max(p[2])],
            )
        })
}

fn assert_watertight(m: &TessellatedMesh) {
    let mut uses: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for t in &m.welded_triangles {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *uses.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    let bad: Vec<_> = uses.iter().filter(|(_, n)| **n != 2).take(6).collect();
    assert!(
        bad.is_empty(),
        "mesh is not watertight: {} bad edges, e.g. {bad:?} of {} positions; frames",
        uses.values().filter(|&&n| n != 2).count(),
        m.welded_positions.len()
    );
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[test]
fn pin_with_a_pole_on_its_dome_boundary_meshes_with_the_right_shape() -> TestResult {
    let doc = import_step(PIN, &StepImportConfig::default())?;
    let found = spheres(&doc);
    let [(center, axis, ref_dir, radius)] = found.as_slice() else {
        return Err("expected one sphere face".into());
    };
    assert_eq!(*center, [0.0, 0.0, 20.0]);
    assert!((radius - 10.0).abs() <= 1e-9);
    assert!(
        dot(*axis, [1.0, 0.0, 0.0]).abs() < 1.0 - 1e-3,
        "axis kept: {axis:?}"
    );
    assert!(dot(*axis, *ref_dir).abs() <= 1e-9);
    assert!(
        (dot(*axis, *axis) - 1.0).abs() <= 1e-9 && (dot(*ref_dir, *ref_dir) - 1.0).abs() <= 1e-9
    );
    let m = mesh(&doc)?;
    assert_watertight(&m);
    let exact = PI * 100.0 * 20.0 + 2.0 / 3.0 * PI * 1000.0;
    let v = volume(&m);
    assert!((v - exact).abs() <= 0.005 * exact, "volume {v} vs {exact}");
    let (lo, hi) = bbox(&m);
    for (got, want) in lo
        .iter()
        .chain(&hi)
        .zip([-10.0, -10.0, 0.0, 10.0, 10.0, 30.0])
    {
        assert!((got - want).abs() <= 0.05, "bbox {lo:?} {hi:?}");
    }
    let axis_pin = mesh(&import_step(AXIS_PIN, &StepImportConfig::default())?)?;
    assert!((v - volume(&axis_pin)).abs() <= 0.001 * v);
    Ok(())
}

#[test]
fn a_sphere_with_no_pole_on_its_boundary_keeps_the_file_frame() -> TestResult {
    let doc = import_step(AXIS_PIN, &StepImportConfig::default())?;
    let found = spheres(&doc);
    let [(_, axis, ref_dir, _)] = found.as_slice() else {
        return Err("expected one sphere face".into());
    };
    assert_eq!((*axis, *ref_dir), ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]));
    assert_watertight(&mesh(&doc)?);
    Ok(())
}

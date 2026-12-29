//! `side:0` stays on the start end of a sweep or loft when its path changes.

use std::collections::BTreeMap;

use cadr::brep::{EntityKind, LocalRole, OriginFeature, PersistentRef};
use calibr_features::{EvaluatorConfig, PartEvaluation, evaluate_document};
use calibr_model::{BodyId, CstDocument, EntityAnchor, PtnResolver};
use calibr_sketch::Sketch2d;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn eval(
    feature: &str,
    sketches: &BTreeMap<String, Sketch2d>,
) -> Result<PartEvaluation, Box<dyn std::error::Error>> {
    let source = format!("calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"S\"\n{feature}");
    Ok(evaluate_document(
        &CstDocument::parse(&source)?,
        None,
        sketches,
        &EvaluatorConfig::default(),
    )?)
}

fn anchor(kind: EntityKind, index: u32) -> EntityAnchor {
    EntityAnchor::from_persistent_ref(PersistentRef::root(
        OriginFeature::new(1, 0),
        kind,
        LocalRole::Side { index },
    ))
}

fn check_ends(part: &PartEvaluation, ends: [[f64; 3]; 2], rims: [u32; 2]) -> TestResult {
    let body = part.bodies.get(&BodyId(1)).ok_or("missing body")?;
    for (index, at) in [(0, ends[0]), (1, ends[1])] {
        let (face, _, _) = PtnResolver::new()
            .resolve_face_anchor_in_model(
                &body.solid.model,
                &body.history,
                &anchor(EntityKind::Face, index),
            )?
            .into_result()?;
        let got = body.solid.face_signature(face)?.centroid;
        assert!(
            got.iter().zip(at).all(|(a, b)| (a - b).abs() < 1e-6),
            "face side:{index} at {got:?}, expected {at:?}"
        );
    }
    for (index, at) in rims.into_iter().zip(ends) {
        let (edge, _, _) = PtnResolver::new()
            .resolve_edge_anchor_in_model(
                &body.solid.model,
                &body.history,
                &anchor(EntityKind::Edge, index),
            )?
            .into_result()?;
        let edge = body.solid.model.edges.get(edge).ok_or("edge")?;
        for vertex in [edge.start, edge.end] {
            let point = body.solid.model.vertices.get(vertex).ok_or("vertex")?.point;
            let away = (0..3)
                .map(|k| (point[k] - at[k]).powi(2))
                .sum::<f64>()
                .sqrt();
            assert!(
                away < 6.0,
                "edge side:{index} at {point:?}, expected {at:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn sweep_ends_keep_their_names() -> TestResult {
    for end in [
        [60.0, 0.0, 30.0],
        [60.0, 0.0, -30.0],
        [-60.0, 0.0, 30.0],
        [0.0, 60.0, -30.0],
    ] {
        let feature = format!(
            "feature 1 nurbs_sweep \"W\" body=1 {{\n profile_radius = 2 mm\n spine_points = [[0 mm, 0 mm, 0 mm], [20 mm, 0 mm, 5 mm], [40 mm, 0 mm, 10 mm], [{} mm, {} mm, {} mm]]\n}}\n",
            end[0], end[1], end[2]
        );
        check_ends(&eval(&feature, &BTreeMap::new())?, [[0.0; 3], end], [0, 2])?;
    }
    Ok(())
}

#[test]
fn loft_ends_keep_their_names() -> TestResult {
    for z in [20.0, -20.0] {
        let feature = format!(
            "feature 1 nurbs_loft \"L\" body=1 {{\n sections = \"[[0 mm, 0 mm, 0 mm], [10 mm, 0 mm, 0 mm], [10 mm, 10 mm, 0 mm], [0 mm, 10 mm, 0 mm]] | [[0 mm, 0 mm, {z} mm], [10 mm, 0 mm, {z} mm], [10 mm, 10 mm, {z} mm], [0 mm, 10 mm, {z} mm]]\"\n section_degree = 1\n}}\n"
        );
        let part = eval(&feature, &BTreeMap::new())?;
        let body = part.bodies.get(&BodyId(1)).ok_or("missing body")?;
        for (index, at) in [(0, 0.0), (1, z)] {
            let (face, _, _) = PtnResolver::new()
                .resolve_face_anchor_in_model(
                    &body.solid.model,
                    &body.history,
                    &anchor(EntityKind::Face, index),
                )?
                .into_result()?;
            let got = body.solid.face_signature(face)?.centroid;
            assert!((got[2] - at).abs() < 1e-6, "side:{index} at {got:?}");
        }
    }
    Ok(())
}

#[test]
fn sketch_path_sweep_ends_keep_their_names() -> TestResult {
    for end in [[60.0, 30.0], [-60.0, -30.0], [0.0, 50.0], [0.0, -50.0]] {
        let mut sketch = Sketch2d::xy();
        sketch.add_line([0.0, 0.0], end, false, false)?;
        let sketches = BTreeMap::from([("path".to_owned(), sketch)]);
        let feature = "feature 1 nurbs_sweep \"W\" body=1 {\n profile_radius = 2 mm\n path_sketches = [\"path\"]\n}\n";
        check_ends(
            &eval(feature, &sketches)?,
            [[0.0; 3], [end[0], end[1], 0.0]],
            [0, 2],
        )?;
    }
    Ok(())
}

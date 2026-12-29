//! A conic in a sketch extrudes to its exact area.

use std::collections::BTreeMap;

use calibr_features::{EvaluatorConfig, evaluate_document};
use calibr_model::{BodyId, CstDocument};
use calibr_sketch::Sketch2d;

#[test]
fn a_parabola_closed_by_its_chord_extrudes_to_two_thirds_of_the_box()
-> Result<(), Box<dyn std::error::Error>> {
    let mut sketch = Sketch2d::xy();
    sketch.add_conic([0.0, 0.0], [5.0, 8.0], [10.0, 0.0], 0.5, false, false)?;
    sketch.add_line([10.0, 0.0], [0.0, 0.0], false, false)?;
    let sketches = BTreeMap::from([("s".to_owned(), sketch)]);
    let source = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"B\"\nfeature 1 extrude \"E\" body=1 { profile = \"s\", distance = 5 mm }\n";
    let part = evaluate_document(
        &CstDocument::parse(source)?,
        None,
        &sketches,
        &EvaluatorConfig::default(),
    )?;
    let body = part.bodies.get(&BodyId(1)).ok_or("missing body")?;
    body.solid.validate()?;
    let expected = 2.0 / 3.0 * 10.0 * 4.0 * 5.0;
    assert!(
        (body.mass.volume - expected).abs() < 1e-3,
        "{} {expected}",
        body.mass.volume
    );
    Ok(())
}

#[test]
fn the_sharpest_allowed_hyperbola_still_extrudes_to_its_area()
-> Result<(), Box<dyn std::error::Error>> {
    let mut sketch = Sketch2d::xy();
    let id = sketch.add_conic([0.0, 0.0], [3.0, 8.0], [10.0, 0.0], 0.8, false, false)?;
    sketch.add_line([10.0, 0.0], [0.0, 0.0], false, false)?;
    let kind = sketch.get_segment(id)?.kind.clone();
    let (mut area, mut last) = (0.0, kind.eval(0.0)?);
    for step in 1..=200_000 {
        let next = kind.eval(f64::from(step) / 200_000.0)?;
        area += 0.5 * (next[0] - last[0]) * (next[1] + last[1]);
        last = next;
    }
    let sketches = BTreeMap::from([("s".to_owned(), sketch)]);
    let source = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"B\"\nfeature 1 extrude \"E\" body=1 { profile = \"s\", distance = 5 mm }\n";
    let part = evaluate_document(
        &CstDocument::parse(source)?,
        None,
        &sketches,
        &EvaluatorConfig::default(),
    )?;
    let body = part.bodies.get(&BodyId(1)).ok_or("missing body")?;
    let expected = area.abs() * 5.0;
    assert!(
        (body.mass.volume / expected - 1.0).abs() < 1e-7,
        "{} {expected}",
        body.mass.volume
    );
    Ok(())
}

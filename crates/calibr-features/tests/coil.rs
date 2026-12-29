//! Coil feature volumes, placement and refusals.

use std::collections::BTreeMap;

use calibr_features::{EvaluatorConfig, PartEvaluation, evaluate_document};
use calibr_model::{BodyId, CstDocument};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const BASE: &str = "coil_diameter = 20 mm, pitch = 5 mm, turns = 5, section_diameter = 2 mm";

fn eval_part(features: &str) -> Result<PartEvaluation, Box<dyn std::error::Error>> {
    let source = format!("calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"B\"\n{features}");
    let doc = CstDocument::parse(&source)?;
    Ok(evaluate_document(
        &doc,
        None,
        &BTreeMap::new(),
        &EvaluatorConfig::default(),
    )?)
}

fn eval(params: &str) -> Result<PartEvaluation, Box<dyn std::error::Error>> {
    eval_part(&format!("feature 1 coil \"C\" body=1 {{ {params} }}\n"))
}

fn measure(params: &str) -> Result<(f64, f64, [f64; 3]), Box<dyn std::error::Error>> {
    let part = eval(params)?;
    let body = part.bodies.get(&BodyId(1)).ok_or("missing body 1")?;
    body.solid.validate()?;
    Ok((body.mass.volume, body.mass.surface_area, body.mass.centroid))
}

fn assert_refused(params: &str, word: &str) -> TestResult {
    let message = match eval(params) {
        Ok(_) => return Err(format!("{params}: built").into()),
        Err(err) => err.to_string(),
    };
    assert!(message.contains(word), "{params}: {message}");
    Ok(())
}

fn wire(diameter: f64, pitch: f64, turns: f64, section: f64) -> String {
    format!(
        "coil_diameter = {diameter} mm, pitch = {pitch} mm, turns = {turns}, section_diameter = {section} mm"
    )
}

#[test]
fn volume_and_area_match_the_closed_form() -> TestResult {
    for (params, volume, area) in [
        (wire(20.0, 5.0, 5.0, 2.0), 990.0805, 1986.4442),
        (wire(20.0, 5.0, 0.25, 2.0), 49.5040, 105.2912),
        (wire(10.0, 30.0, 1.0, 2.0), 136.4681, 279.2195),
        (wire(10.0, 8.5, 3.0, 8.0), 4907.7478, 2554.4049),
    ] {
        let got = measure(&params)?;
        assert!((got.0 / volume - 1.0).abs() < 2e-5, "{params}: {got:?}");
        assert!((got.1 / area - 1.0).abs() < 1e-4, "{params}: {got:?}");
    }
    Ok(())
}

#[test]
fn the_coil_advances_along_its_axis_from_its_center() -> TestResult {
    let straight = measure(BASE)?;
    assert!((straight.2[2] - 12.5).abs() < 1e-3, "{straight:?}");
    let tilted = measure(&format!(
        "{BASE}, center = [10 mm, 20 mm, 30 mm], axis = [0, 3, 4]"
    ))?;
    for (got, want) in tilted.2.iter().zip([10.0, 27.5, 40.0]) {
        assert!((got - want).abs() < 1e-3, "{tilted:?}");
    }
    assert!((tilted.0 - straight.0).abs() < 1e-3);
    Ok(())
}

#[test]
fn right_handed_turns_counterclockwise_about_the_axis() -> TestResult {
    let turn = |turns: f64, right: bool| {
        measure(&format!(
            "{}, right_handed = {right}",
            wire(20.0, 5.0, turns, 2.0)
        ))
    };
    for (right, sign) in [(true, 1.0), (false, -1.0)] {
        let quarter = turn(0.25, right)?.2;
        let half = turn(0.5, right)?.2;
        let cross = quarter[0] * half[1] - quarter[1] * half[0];
        assert!(cross * sign > 1.0, "{right}: {quarter:?} {half:?}");
    }
    Ok(())
}

#[test]
fn turns_closer_than_the_wire_are_refused() -> TestResult {
    measure(&wire(20.0, 2.005, 3.0, 2.0))?;
    measure(&wire(20.0, 0.5, 0.96, 2.0))?;
    measure(&wire(10.0, 8.3, 3.0, 8.0))?;
    for params in [
        wire(20.0, 2.004, 3.0, 2.0),
        wire(20.0, 0.5, 0.97, 2.0),
        wire(10.0, 8.277, 3.0, 8.0),
        wire(10.0, 10.436, 3.0, 9.9),
    ] {
        assert_refused(&params, "between turns")?;
    }
    Ok(())
}

#[test]
fn impossible_and_unknown_parameters_are_refused() -> TestResult {
    for (params, word) in [
        (wire(0.0, 5.0, 5.0, 2.0), "coil_diameter"),
        (wire(20.0, -1.0, 5.0, 2.0), "pitch"),
        (wire(20.0, 5.0, 0.0, 2.0), "turns"),
        (wire(20.0, 5.0, 100.001, 2.0), "turns"),
        (wire(20.0, 5.0, 5.0, 20.0), "section_diameter"),
        (format!("{BASE}, axis = [0, 0, 0]"), "axis"),
        (format!("{BASE}, merge = true"), "merge"),
        (
            "coil_diameter = 20 mm, pitch = 5 mm, turns = nan, section_diameter = 2 mm".to_string(),
            "`turns`",
        ),
        (format!("{BASE}, cut = true"), "cut"),
        (
            "coil_diameter = 20 mm, pitch = 5 mm, turns = 5 mm, section_diameter = 2 mm"
                .to_string(),
            "turns",
        ),
        (
            "coil_diameter = 20 mm, pitch = 5 mm, turns = 5".to_string(),
            "section_diameter",
        ),
    ] {
        assert_refused(&params, word)?;
    }
    Ok(())
}

#[test]
fn a_coil_does_not_join_or_replace_a_body() -> TestResult {
    let features = format!(
        "feature 1 box \"Box\" body=1 {{ width = 30 mm, depth = 30 mm, height = 15 mm }}\nfeature 2 coil \"C\" body=1 deps=1 {{ {BASE} }}\n"
    );
    let message = match eval_part(&features) {
        Ok(_) => return Err("built".into()),
        Err(err) => err.to_string(),
    };
    assert!(message.contains("body of its own"), "{message}");
    Ok(())
}

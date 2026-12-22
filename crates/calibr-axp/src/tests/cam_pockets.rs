use super::support::*;
use calibr::cam::{BrepPocketFeature, extract_brep_machining_features};
use calibr::features::{EvaluatorConfig, PartEvaluation, evaluate_document};
use serde_json::json;
use std::collections::BTreeMap;

const HEADER: &str = "calibr 1\nunits mm\nlifecycle in_work\n\nbody 1 \"P\"\n\n";

fn block(id: u32, origin: [f64; 3], size: [f64; 3]) -> String {
    let deps = match id {
        1 => String::new(),
        _ => format!(" deps={}", id - 1),
    };
    let ([x, y, z], [w, d, h]) = (origin, size);
    format!(
        "feature {id} box \"b{id}\" body=1{deps} {{\n    origin = [{x} mm, {y} mm, {z} mm]\n    width = {w} mm\n    depth = {d} mm\n    height = {h} mm\n}}\n\n"
    )
}

fn cut(plane: &str, distance: f64) -> String {
    format!(
        "feature 2 cut \"c\" body=1 deps=1 {{\n    plane = \"{plane}\"\n    origin_uv = [10 mm, 10 mm]\n    width = 20 mm\n    height = 20 mm\n    distance = {distance} mm\n}}\n"
    )
}

fn evaluate(body: &str) -> Result<PartEvaluation, Box<dyn std::error::Error>> {
    let doc = CstDocument::parse(&format!("{HEADER}{body}"))?;
    Ok(evaluate_document(
        &doc,
        None,
        &BTreeMap::new(),
        &EvaluatorConfig::default(),
    )?)
}

fn pockets(body: &str) -> Result<Vec<BrepPocketFeature>, Box<dyn std::error::Error>> {
    let eval = evaluate(body)?;
    let part = eval.bodies.values().next().ok_or("no body")?;
    Ok(extract_brep_machining_features(&part.solid.model, part.solid.solid)?.pockets)
}

fn depths(found: &[BrepPocketFeature]) -> Vec<(f64, f64)> {
    found.iter().map(|p| (p.top_z_mm, p.bottom_z_mm)).collect()
}

fn walled_boss() -> String {
    [
        block(1, [0.0, 0.0, 0.0], [40.0, 40.0, 5.0]),
        block(2, [0.0, 0.0, 5.0], [40.0, 8.0, 5.0]),
        block(3, [0.0, 32.0, 5.0], [40.0, 8.0, 5.0]),
        block(4, [0.0, 8.0, 5.0], [8.0, 24.0, 5.0]),
        block(5, [32.0, 8.0, 5.0], [8.0, 24.0, 5.0]),
        block(6, [16.0, 16.0, 5.0], [8.0, 8.0, 5.0]),
    ]
    .concat()
}

#[test]
fn blind_pocket_is_reported_once_and_stops_at_its_floor() -> TestResult {
    let body = block(1, [0.0, 0.0, 0.0], [40.0, 40.0, 10.0]) + &cut("xy@5 mm", 5.0);
    assert_eq!(depths(&pockets(&body)?), [(10.0, 5.0)]);
    Ok(())
}

#[test]
fn through_pocket_reaches_the_part_bottom() -> TestResult {
    let body = block(1, [0.0, 0.0, 0.0], [40.0, 40.0, 10.0]) + &cut("xy", 10.0);
    assert_eq!(depths(&pockets(&body)?), [(10.0, 0.0)]);
    Ok(())
}

#[test]
fn boss_on_a_plate_is_not_a_pocket() -> TestResult {
    let body = block(1, [0.0, 0.0, 0.0], [40.0, 40.0, 5.0])
        + &block(2, [16.0, 16.0, 5.0], [8.0, 8.0, 5.0]);
    assert_eq!(depths(&pockets(&body)?), []);
    Ok(())
}

#[test]
fn boss_in_a_pocket_is_an_island_and_adaptive_clearing_skips_it() -> TestResult {
    let found = pockets(&walled_boss())?;
    assert_eq!(depths(&found), [(10.0, 5.0)]);
    assert_eq!(found[0].islands_xy.len(), 1);

    let data = crate::compute_cam_for_eval(
        &evaluate(&walled_boss())?,
        Some(3.0),
        Some(2.0),
        Some(500.0),
        None,
    )?;
    assert_eq!(
        data["skipped_operations"][0]["name"],
        json!("2.5D Adaptive Pocket 1")
    );
    Ok(())
}

fn side_cut(points: &str) -> String {
    format!(
        "feature 2 cut \"c\" body=1 deps=1 {{\n    plane = \"xz@30 mm\"\n    points = [{points}]\n    distance = 20 mm\n}}\n"
    )
}

#[test]
fn walls_that_a_straight_tool_would_cut_are_refused() -> TestResult {
    let tapered = "(14 mm, -1 mm), (26 mm, -1 mm), (30 mm, 11 mm), (10 mm, 11 mm)";
    let dovetail = "(10 mm, 5 mm), (30 mm, 5 mm), (26 mm, 11 mm), (14 mm, 11 mm)";
    for points in [tapered, dovetail] {
        let body = block(1, [0.0, 0.0, 0.0], [40.0, 40.0, 10.0]) + &side_cut(points);
        let data = crate::compute_cam_for_eval(
            &evaluate(&body)?,
            Some(3.0),
            Some(2.0),
            Some(500.0),
            None,
        )?;
        assert_eq!(data["pocket_count"], json!(1), "{points}");
        assert_eq!(
            data["skipped_operations"][0]["name"],
            json!("2.5D Adaptive Pocket 1"),
            "{points}"
        );
    }
    Ok(())
}

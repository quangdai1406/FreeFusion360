use super::support::*;
use calibr::cam::{BrepPocketFeature, extract_brep_machining_features};
use calibr::features::{EvaluatorConfig, PartEvaluation, evaluate_document};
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
fn boss_in_a_pocket_is_obstructed_and_adaptive_clearing_skips_it() -> TestResult {
    let found = pockets(&walled_boss())?;
    assert_eq!(depths(&found), [(10.0, 5.0)]);
    assert!(found[0].obstructed);

    let message = cam_refusal(&evaluate(&walled_boss())?, 3.0, 2.0, 500.0)?;
    assert!(
        message.contains("skipped 2.5D Adaptive Pocket 1"),
        "{message}"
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
        assert_eq!(pockets(&body)?.len(), 1, "{points}");
        let message = cam(&body)?;
        assert!(
            message.contains("skipped 2.5D Adaptive Pocket 1"),
            "{points}: {message}"
        );
    }
    Ok(())
}

fn rect_cut(id: u32, plane: &str, origin: [f64; 2], size: [f64; 2], distance: f64) -> String {
    let ([u, v], [w, h]) = (origin, size);
    format!(
        "feature {id} cut \"c{id}\" body=1 deps={} {{\n    plane = \"{plane}\"\n    origin_uv = [{u} mm, {v} mm]\n    width = {w} mm\n    height = {h} mm\n    distance = {distance} mm\n}}\n",
        id - 1
    )
}

fn plate() -> String {
    block(1, [0.0, 0.0, 0.0], [40.0, 40.0, 10.0])
}

fn cam(body: &str) -> Result<String, Box<dyn std::error::Error>> {
    cam_refusal(&evaluate(body)?, 3.0, 2.0, 500.0)
}

#[test]
fn pockets_with_material_above_their_floor_are_refused() -> TestResult {
    let ledge = plate()
        + &rect_cut(2, "xy", [10.0, 10.0], [10.0, 20.0], 10.0)
        + &rect_cut(3, "xy@5 mm", [20.0, 10.0], [10.0, 20.0], 5.0);
    let rib = plate()
        + &rect_cut(2, "xy", [10.0, 10.0], [20.0, 20.0], 10.0)
        + &block(3, [10.0, 18.0, 0.0], [20.0, 4.0, 3.0]);
    let roofed = plate() + &side_cut("(10 mm, 3 mm), (30 mm, 3 mm), (30 mm, 7 mm), (10 mm, 7 mm)");
    let t_slot = plate()
        + &side_cut(
            "(10 mm, 3 mm), (30 mm, 3 mm), (30 mm, 7 mm), (24 mm, 7 mm), (24 mm, 11 mm), (16 mm, 11 mm), (16 mm, 7 mm), (10 mm, 7 mm)",
        );
    let boss_in_recess = plate()
        + &rect_cut(2, "xy@5 mm", [10.0, 10.0], [20.0, 20.0], 5.0)
        + &rect_cut(3, "xy", [14.0, 14.0], [12.0, 12.0], 5.0)
        + &block(4, [13.0, 19.0, 0.0], [9.0, 2.0, 1.0])
        + &block(5, [18.0, 18.0, 0.0], [4.0, 4.0, 10.0]);
    for (name, body) in [
        ("ledge", ledge),
        ("rib", rib),
        ("roofed", roofed),
        ("t_slot", t_slot),
        ("boss_in_recess", boss_in_recess),
    ] {
        let message = cam(&body)?;
        assert!(
            message.contains("skipped 2.5D Adaptive Pocket"),
            "{name}: {message}"
        );
    }
    Ok(())
}

#[test]
fn open_stepped_pockets_are_refused_without_skipped_operations() -> TestResult {
    let counterbore = plate()
        + &rect_cut(2, "xy@5 mm", [10.0, 10.0], [20.0, 20.0], 5.0)
        + &rect_cut(3, "xy", [14.0, 14.0], [12.0, 12.0], 5.0);
    let two_pockets = plate()
        + &rect_cut(2, "xy@5 mm", [4.0, 10.0], [12.0, 20.0], 5.0)
        + &rect_cut(3, "xy@5 mm", [24.0, 10.0], [12.0, 20.0], 5.0);
    for (name, body) in [("counterbore", counterbore), ("two_pockets", two_pockets)] {
        assert_eq!(pockets(&body)?.len(), 2, "{name}");
        let message = cam(&body)?;
        assert!(message.contains("pockets or holes"), "{name}: {message}");
        assert!(!message.contains("skipped"), "{name}: {message}");
    }
    Ok(())
}

#[test]
fn pocket_shapes_the_clearing_path_would_leave_are_refused() -> TestResult {
    let notched = plate()
        + "feature 2 cut \"c2\" body=1 deps=1 {\n    plane = \"xy@5 mm\"\n    points = [(5 mm, 5 mm), (35 mm, 5 mm), (35 mm, 35 mm), (21 mm, 35 mm), (20 mm, 10 mm), (19 mm, 35 mm), (5 mm, 35 mm)]\n    distance = 5 mm\n}\n";
    let l_shape = plate()
        + "feature 2 cut \"c2\" body=1 deps=1 {\n    plane = \"xy@5 mm\"\n    points = [(3 mm, 3 mm), (37 mm, 3 mm), (37 mm, 12 mm), (12 mm, 12 mm), (12 mm, 37 mm), (3 mm, 37 mm)]\n    distance = 5 mm\n}\n";
    for (name, body) in [("notched", notched), ("l_shape", l_shape)] {
        let message = cam(&body)?;
        assert!(
            message.contains("leave the pocket outline"),
            "{name}: {message}"
        );
    }
    Ok(())
}

#[test]
fn machined_slot_ends_and_edge_notches_are_not_listed() -> TestResult {
    let slot = plate()
        + "feature 2 cut \"c2\" body=1 deps=1 {\n    plane = \"xy@10 mm\"\n    points = [(10 mm, 17 mm), (30 mm, 17 mm), (30 mm, 23 mm), (10 mm, 23 mm)]\n    distance = 10 mm\n}\nfeature 3 hole \"a\" body=1 deps=2 {\n    entry_point = [10 mm, 20 mm, 10 mm]\n    direction = -z\n    diameter = 6 mm\n    depth = 30 mm\n}\nfeature 4 hole \"b\" body=1 deps=3 {\n    entry_point = [30 mm, 20 mm, 10 mm]\n    direction = -z\n    diameter = 6 mm\n    depth = 30 mm\n}\n";
    let notch = plate()
        + "feature 2 hole \"n\" body=1 deps=1 {\n    entry_point = [20 mm, 40 mm, 10 mm]\n    direction = -z\n    diameter = 8 mm\n    depth = 30 mm\n}\n";
    for (name, body) in [("slot", slot), ("notch", notch)] {
        let message = cam(&body)?;
        if name == "notch" {
            assert_eq!(
                message,
                "invalid parameter: CAM refused, nothing written: parts with a curved face or edge (arc, circle, spline or fillet) are not supported, because the contour follows straight segments and could cut into the curve"
            );
        } else {
            assert!(message.contains("pockets or holes"), "{name}: {message}");
            for unwanted in ["Not machined", "skipped ", "uncut material", "gouge"] {
                assert!(!message.contains(unwanted), "{name}: {message}");
            }
        }
    }
    Ok(())
}

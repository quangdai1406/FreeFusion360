//! Drilling must not pass through material to reach a hole.

use super::support::*;
use calibr::cam::extract_brep_machining_features;
use calibr::features::{EvaluatorConfig, evaluate_document};
use std::collections::BTreeMap;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const PLATE: &str = "calibr 1\nunits mm\nlifecycle in_work\n\nbody 1 \"P\"\n\nfeature 1 box \"b\" body=1 {\n    origin = [0 mm, 0 mm, 0 mm]\n    width = 40 mm\n    depth = 40 mm\n    height = 20 mm\n}\n\n";

fn hole(entry_z: f64, direction: &str) -> String {
    format!(
        "feature 2 hole \"h\" body=1 deps=1 {{\n    entry_point = [20 mm, 20 mm, {entry_z} mm]\n    direction = {direction}\n    diameter = 6 mm\n    depth = 8 mm\n}}\n"
    )
}

#[test]
fn a_hole_opening_downward_is_not_drilled_from_the_top() -> TestResult {
    for (entry_z, direction, blocked) in [(20.0, "-z", false), (0.0, "+z", true)] {
        let doc = CstDocument::parse(&format!("{PLATE}{}", hole(entry_z, direction)))?;
        let eval = evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())?;
        let body = eval.bodies.values().next().ok_or("no body")?;
        let features = extract_brep_machining_features(&body.solid.model, body.solid.solid)?;
        assert_eq!(features.holes.len(), 1, "{direction}");
        assert_eq!(features.holes[0].obstructed, blocked, "{direction}");
        let cam = crate::compute_cam_for_eval(&eval, Some(3.0), Some(2.0), Some(500.0), None);
        let skipped = cam?["skipped_operations"].as_array().map_or(0, Vec::len);
        assert_eq!(skipped > 0, blocked, "{direction}");
    }
    Ok(())
}

#[test]
fn stacked_holes_stay_separate_and_rounded_corners_are_not_holes() -> TestResult {
    let stacked = format!(
        "{PLATE}{}{}",
        hole(20.0, "-z"),
        hole(0.0, "+z")
            .replace("feature 2", "feature 3")
            .replace("deps=1", "deps=2")
    );
    let doc = CstDocument::parse(&stacked)?;
    let eval = evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())?;
    let body = eval.bodies.values().next().ok_or("no body")?;
    let holes = extract_brep_machining_features(&body.solid.model, body.solid.solid)?.holes;
    let mut found: Vec<_> = holes.iter().map(|h| (h.depth_mm, h.obstructed)).collect();
    found.sort_by_key(|h| h.1);
    assert_eq!(found, [(8.0, false), (8.0, true)]);
    Ok(())
}

#[test]
fn counterbored_and_through_holes_are_drilled_and_a_flat_sided_bore_is_not() -> TestResult {
    let counterbored = hole(20.0, "-z").replace(
        "    depth = 8 mm\n",
        "    depth = 8 mm\n    cbore_diameter = 11 mm\n    cbore_depth = 4 mm\n",
    );
    let through = hole(20.0, "-z").replace("depth = 8 mm", "depth = 30 mm");
    let flat = format!(
        "{}feature 3 box \"f\" body=1 deps=2 {{\n    origin = [21 mm, 14 mm, 0 mm]\n    width = 8 mm\n    depth = 12 mm\n    height = 20 mm\n}}\n",
        hole(20.0, "-z").replace("depth = 8 mm", "depth = 30 mm")
    );
    for (name, body, blocked) in [
        ("cbore", counterbored, false),
        ("through", through, false),
        ("flat", flat, true),
    ] {
        let doc = CstDocument::parse(&format!("{PLATE}{body}"))?;
        let eval = evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())?;
        let part = eval.bodies.values().next().ok_or("no body")?;
        let holes = extract_brep_machining_features(&part.solid.model, part.solid.solid)?.holes;
        assert!(!holes.is_empty(), "{name}");
        assert_eq!(
            holes.iter().any(|h| h.obstructed),
            blocked,
            "{name}: {holes:?}"
        );
    }
    Ok(())
}

#[test]
fn cross_drilled_and_shallow_holes_are_still_drilled() -> TestResult {
    let through = hole(20.0, "-z").replace("depth = 8 mm", "depth = 30 mm");
    let cross = |diameter: f64| {
        format!(
            "{through}feature 3 hole \"x\" body=1 deps=2 {{\n    entry_point = [0 mm, 20 mm, 10 mm]\n    direction = +x\n    diameter = {diameter} mm\n    depth = 50 mm\n}}\n"
        )
    };
    let shallow = hole(20.0, "-z").replace("depth = 8 mm", "depth = 0.3 mm");
    for (name, body) in [("cross3", cross(3.0)), ("shallow", shallow)] {
        let doc = CstDocument::parse(&format!("{PLATE}{body}"))?;
        let eval = evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())?;
        let part = eval.bodies.values().next().ok_or("no body")?;
        let holes = extract_brep_machining_features(&part.solid.model, part.solid.solid)?.holes;
        assert!(!holes.is_empty(), "{name}");
        assert!(holes.iter().all(|h| !h.obstructed), "{name}: {holes:?}");
    }
    Ok(())
}

#[test]
fn a_wide_cross_drill_with_a_wrong_mesh_is_refused() -> TestResult {
    let cross = format!(
        "{PLATE}{}feature 3 hole \"x\" body=1 deps=2 {{\n    entry_point = [0 mm, 20 mm, 10 mm]\n    direction = +x\n    diameter = 6 mm\n    depth = 50 mm\n}}\n",
        hole(20.0, "-z").replace("depth = 8 mm", "depth = 30 mm")
    );
    let doc = CstDocument::parse(&cross)?;
    let eval = evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())?;
    let part = eval.bodies.values().next().ok_or("no body")?;
    let result = extract_brep_machining_features(&part.solid.model, part.solid.solid);
    let Err(err) = result else {
        return Err("features from a wrong mesh".into());
    };
    assert!(err.to_string().contains("differ by 1.79 %"), "{err}");
    Ok(())
}

#[test]
fn a_contour_that_would_cut_a_side_block_is_refused() -> TestResult {
    let body = "calibr 1\nunits mm\nlifecycle in_work\n\nbody 1 \"P\"\n\nfeature 1 box \"bar\" body=1 {\n    origin = [0 mm, 0 mm, 0 mm]\n    width = 4 mm\n    depth = 50 mm\n    height = 5 mm\n}\n\nfeature 2 box \"block\" body=1 deps=1 {\n    origin = [-5 mm, 20 mm, 3 mm]\n    width = 9 mm\n    depth = 9 mm\n    height = 17 mm\n}\n";
    let doc = CstDocument::parse(body)?;
    let eval = evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())?;
    let cam = crate::compute_cam_for_eval(&eval, Some(3.0), Some(2.0), Some(500.0), None);
    let data = cam?;
    let reason = data["skipped_operations"][0]["reason"]
        .as_str()
        .unwrap_or_default();
    assert!(reason.contains("extends past the outline"), "{reason}");
    Ok(())
}

#[test]
fn a_side_hole_is_listed_as_not_machined() -> TestResult {
    let header = PLATE;
    let side = "feature 2 hole \"s\" body=1 deps=1 {\n    entry_point = [0 mm, 20 mm, 10 mm]\n    direction = +x\n    diameter = 6 mm\n    depth = 10 mm\n}\n";
    for (body, expected) in [
        (format!("{header}{side}"), true),
        (header.to_owned(), false),
    ] {
        let doc = CstDocument::parse(&body)?;
        let eval = evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())?;
        let data = crate::compute_cam_for_eval(&eval, Some(3.0), Some(2.0), Some(500.0), None)?;
        let listed = data["skipped_operations"].as_array().is_some_and(|list| {
            list.iter()
                .filter_map(|entry| entry["reason"].as_str())
                .any(|reason| reason.contains("not near vertical"))
        });
        assert_eq!(listed, expected, "{}", data["skipped_operations"]);
    }
    Ok(())
}

#[test]
fn a_contour_that_would_cut_a_web_inside_an_edge_notch_is_refused() -> TestResult {
    let notch = |id: u32, z: u32, direction: &str| {
        format!(
            "feature {id} hole \"n{id}\" body=1 deps={} {{\n    entry_point = [20 mm, 40 mm, {z} mm]\n    direction = {direction}\n    diameter = 8 mm\n    depth = 6 mm\n}}\n",
            id - 1
        )
    };
    let body = format!("{PLATE}{}{}", notch(2, 20, "-z"), notch(3, 0, "+z"));
    let doc = CstDocument::parse(&body)?;
    let eval = evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())?;
    let part = eval.bodies.values().next().ok_or("no body")?;
    let features = extract_brep_machining_features(&part.solid.model, part.solid.solid)?;
    assert!(features.outer_obstructed);
    Ok(())
}

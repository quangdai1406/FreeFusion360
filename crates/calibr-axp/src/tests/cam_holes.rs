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

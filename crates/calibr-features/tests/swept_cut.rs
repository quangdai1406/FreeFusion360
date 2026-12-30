//! Holes and cut patterns on coil and pipe bodies must be refused.

use std::collections::BTreeMap;

use calibr_features::{
    EvaluatorConfig, PartEvaluation, evaluate_document, evaluate_document_with_store,
};
use calibr_model::{BodyId, CstDocument, ModelStore};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const BOX: &str = "width = 40 mm\ndepth = 40 mm\nheight = 10 mm";
const PIPE: &str =
    "start = [-10 mm, 20 mm, 5 mm]\nend = [100 mm, 20 mm, 5 mm]\nouter_diameter = 6 mm";
const FAR_PIPE: &str =
    "start = [0 mm, 200 mm, 0 mm]\nend = [100 mm, 200 mm, 0 mm]\nouter_diameter = 10 mm";
const COIL: &str = "coil_diameter = 20 mm\npitch = 5 mm\nturns = 2\nsection_diameter = 4 mm";
const BOX_HOLE: &str =
    "entry_point = [8 mm, 8 mm, 10 mm]\ndirection = [0, 0, -1]\ndiameter = 3 mm\ndepth = 4 mm";
const PIPE_HOLE: &str = "on_face = face:1:0:cap_end:0\ndiameter = 3 mm\ndepth = 4 mm";
const COPIES: &[(&str, &str)] = &[
    (
        "linear_pattern",
        "direction = [0, 1, 0]\nspacing = 40 mm\ncount = 2",
    ),
    (
        "circular_pattern",
        "axis = [0, 0, 1]\naxis_origin = [50 mm, 300 mm, 0 mm]\nangle = 360 deg\ncount = 2",
    ),
    (
        "mirror",
        "plane_origin = [0 mm, 250 mm, 0 mm]\nplane_normal = [0, 1, 0]",
    ),
];
const PATTERNS: &[(&str, &str)] = &[
    (
        "linear_pattern",
        "direction = [1, 0, 0]\nspacing = 10 mm\ncount = 2",
    ),
    (
        "circular_pattern",
        "axis = [0, 0, 1]\naxis_origin = [20 mm, 20 mm, 0 mm]\nangle = 360 deg\ncount = 3",
    ),
    (
        "mirror",
        "plane_origin = [20 mm, 0 mm, 0 mm]\nplane_normal = [1, 0, 0]",
    ),
];

fn feature(id: u32, kind: &str, body: u32, params: &str) -> String {
    format!("feature {id} {kind} \"F{id}\" body={body} {{\n{params}\n}}\n")
}

fn document(features: &str) -> String {
    let bodies: String = (1..=4).map(|id| format!("body {id} \"B{id}\"\n")).collect();
    format!("calibr 1\nunits mm\nlifecycle in_work\n{bodies}{features}")
}

fn evaluate(features: &str) -> Result<PartEvaluation, Box<dyn std::error::Error>> {
    let doc = CstDocument::parse(&document(features))?;
    Ok(evaluate_document(
        &doc,
        None,
        &BTreeMap::new(),
        &EvaluatorConfig::default(),
    )?)
}

fn assert_refused(features: &str, kind: &str, fid: u32, body: u64) -> TestResult {
    let expected = format!("{kind} feature {fid} cannot cut body {body} ");
    match evaluate(features) {
        Ok(_) => Err(format!("not refused: {features}").into()),
        Err(err) => {
            let text = err.to_string();
            assert!(
                text.contains(&expected) && text.contains("coil or pipe"),
                "{text}"
            );
            Ok(())
        }
    }
}

fn volume(part: &PartEvaluation, body: u64) -> Result<f64, Box<dyn std::error::Error>> {
    Ok(part
        .bodies
        .get(&BodyId(body))
        .ok_or("missing body")?
        .mass
        .volume)
}

#[test]
fn hole_on_a_coil_body_is_refused() -> TestResult {
    let features = feature(1, "coil", 1, COIL)
        + &feature(
            2,
            "hole",
            1,
            "entry_point = [12 mm, 0 mm, 0 mm]\ndirection = [-1, 0, 0]\ndiameter = 1 mm\ndepth = 2 mm",
        );
    assert_refused(&features, "hole", 2, 1)
}

#[test]
fn hole_on_a_pipe_body_is_refused() -> TestResult {
    let line = "start = [0 mm, 0 mm, 0 mm]\nend = [100 mm, 0 mm, 0 mm]\nouter_diameter = 10 mm";
    let hollow = format!("{line}\nwall_thickness = 1 mm");
    let arc = "start = [0 mm, 0 mm, 0 mm]\narc_center = [0 mm, 30 mm, 0 mm]\narc_axis = [0, 0, 1]\narc_angle = 90 deg\nouter_diameter = 10 mm";
    for pipe in [line, hollow.as_str(), arc] {
        let features = feature(1, "pipe", 1, pipe) + &feature(2, "hole", 1, PIPE_HOLE);
        assert_refused(&features, "hole", 2, 1)?;
    }
    Ok(())
}

#[test]
fn cut_pattern_on_a_pipe_body_is_refused() -> TestResult {
    let base = feature(1, "box", 1, BOX)
        + &feature(2, "pipe", 2, FAR_PIPE)
        + &feature(3, "hole", 1, BOX_HOLE);
    for (kind, params) in PATTERNS {
        let params = format!("source_features = 3\ntarget = 2\n{params}");
        assert_refused(&(base.clone() + &feature(4, kind, 2, &params)), kind, 4, 2)?;
    }
    Ok(())
}

#[test]
fn subtract_pattern_into_a_pipe_body_is_refused() -> TestResult {
    let base = feature(1, "box", 1, BOX) + &feature(2, "pipe", 2, FAR_PIPE);
    for (kind, params) in &PATTERNS[..2] {
        let params = format!("source = 1\ntarget = 2\nsubtract = true\nmerge = true\n{params}");
        assert_refused(&(base.clone() + &feature(3, kind, 2, &params)), kind, 3, 2)?;
    }
    Ok(())
}

#[test]
fn a_body_that_takes_in_a_pipe_is_refused() -> TestResult {
    let block = feature(1, "box", 1, BOX);
    let union = block.clone()
        + &feature(2, "pipe", 2, PIPE)
        + &feature(3, "boolean", 1, "target = 1\ntool = 2\nop = union")
        + &feature(4, "hole", 1, BOX_HOLE);
    assert_refused(&union, "hole", 4, 1)?;
    let merged = block.clone() + &feature(2, "pipe", 1, PIPE) + &feature(3, "hole", 1, BOX_HOLE);
    assert_refused(&merged, "hole", 3, 1)?;
    let grouped = block.clone()
        + &feature(2, "pipe", 2, PIPE)
        + &feature(3, "group", 3, "bodies = [1, 2]")
        + &feature(4, "hole", 3, BOX_HOLE);
    assert_refused(&grouped, "hole", 4, 3)?;
    let apart = block
        + &feature(2, "pipe", 2, FAR_PIPE)
        + &feature(3, "group", 3, "bodies = [1, 2]")
        + &feature(4, "hole", 3, BOX_HOLE);
    evaluate(&apart)?;
    let second = feature(
        1,
        "box",
        1,
        "origin = [200 mm, 0 mm, 0 mm]\nwidth = 5 mm\ndepth = 5 mm\nheight = 5 mm",
    ) + &feature(2, "box", 2, BOX)
        + &feature(3, "pipe", 3, PIPE)
        + &feature(4, "group", 4, "bodies = [1, 2, 3]")
        + &feature(5, "hole", 2, BOX_HOLE);
    assert_refused(&second, "hole", 5, 2)
}

#[test]
fn subtract_copies_are_judged_by_what_they_copy() -> TestResult {
    let pipe = feature(1, "pipe", 1, FAR_PIPE);
    for (kind, params) in &COPIES[..2] {
        let params = format!("source = 1\nsubtract = true\nmerge = true\ntarget = 2\n{params}");
        let features =
            pipe.clone() + &feature(2, kind, 2, &params) + &feature(3, "hole", 2, BOX_HOLE);
        assert_refused(&features, "hole", 3, 2)?;
    }
    let same_name = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"P\"\nbody 2 \"P\"\n"
        .to_string()
        + &feature(1, "box", 1, BOX)
        + &feature(2, "pipe", 2, FAR_PIPE)
        + &feature(
            3,
            "linear_pattern",
            1,
            "source = 1\nextra_bodies = 2\ndirection = [0, 1, 0]\nspacing = 60 mm\ncount = 2\nseparate_bodies = true",
        )
        + &feature(4, "hole", 1, BOX_HOLE);
    let doc = CstDocument::parse(&same_name)?;
    evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())?;
    Ok(())
}

#[test]
fn a_copy_or_scaled_pipe_is_refused() -> TestResult {
    let pipe = feature(1, "pipe", 1, FAR_PIPE);
    let scaled =
        pipe.clone() + &feature(2, "scale", 1, "factor = 2") + &feature(3, "hole", 1, PIPE_HOLE);
    assert_refused(&scaled, "hole", 3, 1)?;
    let copy = pipe.clone()
        + &feature(
            2,
            "linear_pattern",
            1,
            "source = 1\ndirection = [0, 1, 0]\nspacing = 40 mm\ncount = 2\nseparate_bodies = true",
        )
        + &feature(3, "group", 3, "bodies = [5]")
        + &feature(4, "hole", 3, BOX_HOLE);
    assert_refused(&copy, "hole", 4, 3)?;
    let elsewhere =
        pipe + &feature(
            2,
            "linear_pattern",
            2,
            "source = 1\ndirection = [0, 1, 0]\nspacing = 40 mm\ncount = 2",
        ) + &feature(3, "hole", 2, BOX_HOLE);
    assert_refused(&elsewhere, "hole", 3, 2)
}

#[test]
fn a_cached_result_is_still_refused() -> TestResult {
    let features = feature(1, "pipe", 1, FAR_PIPE) + &feature(2, "hole", 1, PIPE_HOLE);
    let doc = CstDocument::parse(&document(&features))?;
    let path = std::env::temp_dir().join(format!("calibr-swept-cut-{}.db", std::process::id()));
    let store = ModelStore::open(&path)?;
    for _ in 0..2 {
        let result = evaluate_document_with_store(
            &doc,
            None,
            &BTreeMap::new(),
            &store,
            &EvaluatorConfig::default(),
        );
        let text = result.err().ok_or("not refused")?.to_string();
        assert!(text.contains("hole feature 2 cannot cut body 1 "), "{text}");
    }
    drop(store);
    std::fs::remove_file(&path)?;
    Ok(())
}

#[test]
fn hole_on_a_box_still_works() -> TestResult {
    let features = feature(1, "box", 1, BOX)
        + &feature(2, "pipe", 2, FAR_PIPE)
        + &feature(3, "hole", 1, BOX_HOLE);
    let part = evaluate(&features)?;
    let removed = 40.0 * 40.0 * 10.0 - volume(&part, 1)?;
    assert!(
        (removed - std::f64::consts::PI * 9.0).abs() < 1e-3,
        "{removed}"
    );
    for (kind, params) in PATTERNS {
        let params = format!("source_features = 3\ntarget = 1\nsource = 2\n{params}");
        let cut = features.clone() + &feature(4, kind, 1, &params);
        assert!(volume(&evaluate(&cut)?, 1)? < volume(&part, 1)?, "{kind}");
    }
    Ok(())
}

#[test]
fn patterns_that_only_copy_a_pipe_still_work() -> TestResult {
    let base = feature(1, "box", 1, BOX) + &feature(2, "pipe", 2, FAR_PIPE);
    for (kind, params) in COPIES {
        for extra in ["", "\nsubtract = true", "\nseparate_bodies = true"] {
            let params = format!("source = 2\n{params}{extra}");
            evaluate(&(base.clone() + &feature(3, kind, 2, &params)))?;
        }
    }
    Ok(())
}

#[test]
fn a_reused_body_id_and_an_earlier_hole_still_work() -> TestResult {
    let reused = feature(1, "box", 1, BOX)
        + &feature(2, "pipe", 2, PIPE)
        + &feature(3, "boolean", 1, "target = 1\ntool = 2\nop = difference")
        + &feature(
            4,
            "box",
            2,
            "origin = [200 mm, 0 mm, 0 mm]\nwidth = 40 mm\ndepth = 40 mm\nheight = 10 mm",
        )
        + &feature(
            5,
            "hole",
            2,
            "entry_point = [220 mm, 20 mm, 10 mm]\ndirection = [0, 0, -1]\ndiameter = 3 mm\ndepth = 4 mm",
        );
    evaluate(&reused)?;
    let hole_first =
        feature(1, "box", 1, BOX) + &feature(2, "hole", 1, BOX_HOLE) + &feature(3, "pipe", 1, PIPE);
    evaluate(&hole_first)?;
    Ok(())
}

#[test]
fn a_mirrored_pipe_and_a_mixed_subtract_pattern_are_refused() -> TestResult {
    let mirrored = feature(1, "pipe", 1, FAR_PIPE)
        + &feature(
            2,
            "mirror",
            2,
            "source = 1\nmerge = false\nplane_origin = [0 mm, 250 mm, 0 mm]\nplane_normal = [0, 1, 0]",
        )
        + &feature(3, "hole", 2, BOX_HOLE);
    assert_refused(&mirrored, "hole", 3, 2)?;
    let boss =
        "plane = xy@10 mm\ncenter = [30 mm, 30 mm]\nradius = 2 mm\ndistance = 3 mm\nmode = merge";
    let mixed = feature(1, "box", 1, BOX)
        + &feature(2, "pipe", 2, FAR_PIPE)
        + &feature(3, "extrude", 1, boss)
        + &feature(
            4,
            "linear_pattern",
            2,
            "source_features = 3\ntarget = 2\nextra_bodies = 1\nsubtract = true\nmerge = true\ndirection = [1, 0, 0]\nspacing = 10 mm\ncount = 2",
        );
    assert_refused(&mixed, "linear_pattern", 4, 2)
}

#[test]
fn a_pipe_as_tool_or_copied_extra_body_does_not_block_a_box() -> TestResult {
    let base = feature(1, "box", 1, BOX) + &feature(2, "pipe", 2, PIPE);
    let tool = base.clone()
        + &feature(
            3,
            "linear_pattern",
            1,
            "source = 2\ntarget = 1\nsubtract = true\nmerge = true\ndirection = [0, 1, 0]\nspacing = 10 mm\ncount = 1",
        );
    assert!(volume(&evaluate(&tool)?, 1)? < 40.0 * 40.0 * 10.0);
    let extra = base
        + &feature(3, "hole", 1, BOX_HOLE)
        + &feature(
            4,
            "linear_pattern",
            1,
            "source_features = 3\ntarget = 1\nextra_bodies = 2\ndirection = [0, 1, 0]\nspacing = 10 mm\ncount = 2",
        )
        + &feature(
            5,
            "hole",
            1,
            "entry_point = [8 mm, 32 mm, 10 mm]\ndirection = [0, 0, -1]\ndiameter = 3 mm\ndepth = 4 mm",
        );
    evaluate(&extra)?;
    Ok(())
}

#[test]
fn a_copy_follows_the_body_it_was_copied_from() -> TestResult {
    let cut = feature(1, "box", 1, BOX)
        + &feature(2, "pipe", 2, FAR_PIPE)
        + &feature(3, "hole", 1, BOX_HOLE);
    let extras = "source_features = 3\ntarget = 1\nextra_bodies = [2, 1]\nseparate_bodies = true\ndirection = [1, 0, 0]\nspacing = 10 mm\ncount = 2";
    let pattern = cut + &feature(4, "linear_pattern", 1, extras);
    let box_copy = pattern.clone()
        + &feature(5, "group", 3, "bodies = [6]")
        + &feature(
            6,
            "hole",
            3,
            "entry_point = [30 mm, 8 mm, 10 mm]\ndirection = [0, 0, -1]\ndiameter = 3 mm\ndepth = 4 mm",
        );
    evaluate(&box_copy)?;
    let pipe_copy =
        pattern + &feature(5, "group", 3, "bodies = [5]") + &feature(6, "hole", 3, BOX_HOLE);
    assert_refused(&pipe_copy, "hole", 6, 3)?;
    let merged_then_copied = feature(1, "box", 1, BOX)
        + &feature(2, "pipe", 2, PIPE)
        + &feature(
            3,
            "linear_pattern",
            1,
            "source = 2\ntarget = 1\nmerge = true\nextra_bodies = 1\nseparate_bodies = true\ndirection = [0, 1, 0]\nspacing = 10 mm\ncount = 2",
        )
        + &feature(4, "group", 3, "bodies = [5]")
        + &feature(5, "hole", 3, BOX_HOLE);
    assert_refused(&merged_then_copied, "hole", 5, 3)
}

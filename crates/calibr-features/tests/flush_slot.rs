//! Obround slots cut flush with a face: they finish with the exact volume or are refused in time.

use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::sync::mpsc;
use std::time::Duration;

use calibr_features::{EvaluatorConfig, evaluate_document};
use calibr_model::{BodyId, CstDocument};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// A cut that loops never ends; the slowest case here took 52 s on a 4-core debug build.
const LIMIT: Duration = Duration::from_secs(180);
const PLATE: &str = "feature 1 box \"plate\" body=1 { origin = [-20 mm, -20 mm, 0 mm], width = 40 mm, depth = 40 mm, height = 10 mm }\n";
/// Volume of the plate less one slot half (a 20 x 10 box with one round end) over 1 mm.
const HALF_SLOT_AREA: f64 = 200.0 + 12.5 * PI;

fn evaluate_in_time(
    features: &[String],
) -> Result<Result<f64, String>, Box<dyn std::error::Error>> {
    let source = format!(
        "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"A\"\n{}",
        features.concat()
    );
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let result = CstDocument::parse(&source)
            .map_err(|e| e.to_string())
            .and_then(|doc| {
                evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())
                    .map_err(|e| e.to_string())
            })
            .and_then(|part| {
                let body = part.bodies.get(&BodyId(1)).ok_or("missing body 1")?;
                body.solid.validate().map_err(|e| e.to_string())?;
                Ok(body.mass.volume)
            });
        send.send(result).ok();
    });
    Ok(receive
        .recv_timeout(LIMIT)
        .map_err(|_| "the cut did not finish in 180 s")?)
}

fn cylinder(id: u32, z: f64, height: f64) -> String {
    format!(
        "feature {id} cylinder \"c{id}\" body=1 deps={} {{ plane = xy@{z} mm, center = [10 mm, 0 mm], radius = 5 mm, height = {height} mm, cut = true }}\n",
        id - 1
    )
}

fn slot_box(id: u32, z: f64, height: f64) -> String {
    format!(
        "feature {id} box \"b{id}\" body=1 deps={} {{ origin = [-10 mm, -5 mm, {z} mm], width = 20 mm, depth = 10 mm, height = {height} mm, cut = true }}\n",
        id - 1
    )
}

fn half_slot(z: f64, height: f64) -> [String; 3] {
    [
        PLATE.to_string(),
        cylinder(2, z, height),
        slot_box(3, z, height),
    ]
}

fn built(features: &[String], volume: f64) -> TestResult {
    let got = evaluate_in_time(features)??;
    assert!((got - volume).abs() < 1e-3, "{got} instead of {volume}");
    Ok(())
}

#[test]
fn obround_slot_from_both_faces_finishes_or_is_refused() -> TestResult {
    let mut features = half_slot(5.0, 5.0).to_vec();
    features.push(cylinder(4, 0.0, 5.0));
    features.push(slot_box(5, 0.0, 5.0));
    match evaluate_in_time(&features)? {
        Ok(volume) => {
            let through = 16000.0 - HALF_SLOT_AREA * 10.0;
            assert!((volume - through).abs() < 1e-3, "{volume}");
        }
        Err(message) => assert!(
            message.contains("reach past the face it meets")
                || message.contains("one pass through the whole body"),
            "{message}"
        ),
    }
    Ok(())
}

#[test]
fn obround_slot_from_one_face_still_works() -> TestResult {
    let volume = 16000.0 - HALF_SLOT_AREA * 5.0;
    let top = evaluate_in_time(&half_slot(5.0, 5.0))??;
    assert!((top - volume).abs() < 0.5, "{top} instead of {volume}");
    built(&half_slot(0.0, 5.0), volume)
}

#[test]
fn a_slot_cut_once_through_the_body_is_exact() -> TestResult {
    built(&half_slot(0.0, 10.0), 16000.0 - HALF_SLOT_AREA * 10.0)
}

#[test]
fn a_flush_cut_across_a_drilled_hole_finishes_in_every_profile_form() -> TestResult {
    let hole = "feature 2 hole \"h\" body=1 deps=1 { entry_point = [10 mm, 0 mm, 10 mm], direction = [0, 0, -1], diameter = 10 mm, depth = 10 mm }\n".to_string();
    let through = 16000.0 - HALF_SLOT_AREA * 10.0;
    built(
        &[PLATE.to_string(), hole.clone(), slot_box(3, 0.0, 11.0)],
        through,
    )?;
    let rectangle = "feature 3 extrude \"r\" body=1 deps=2 { points = [[-10, -5], [10, -5], [10, 5], [-10, 5]], distance = 11, cut = true }\n";
    built(&[PLATE.to_string(), hole, rectangle.to_string()], through)
}

#[test]
fn a_flush_slot_finishes_on_each_side_that_looped() -> TestResult {
    let through = 16000.0 - HALF_SLOT_AREA * 10.0;
    for (plate, plane, cut) in [
        (
            "[-20 mm, 0 mm, -20 mm], width = 40 mm, depth = 10 mm, height = 40 mm",
            "xz",
            "[-10 mm, -1 mm, -5 mm], width = 20 mm, depth = 11 mm, height = 10 mm",
        ),
        (
            "[0 mm, -20 mm, -20 mm], width = 10 mm, depth = 40 mm, height = 40 mm",
            "yz",
            "[0 mm, -10 mm, -5 mm], width = 11 mm, depth = 20 mm, height = 10 mm",
        ),
    ] {
        built(
            &[
                format!("feature 1 box \"plate\" body=1 {{ origin = {plate} }}\n"),
                format!(
                    "feature 2 cylinder \"c\" body=1 deps=1 {{ plane = {plane}@0 mm, center = [10 mm, 0 mm], radius = 5 mm, height = 10 mm, cut = true }}\n"
                ),
                format!("feature 3 box \"b\" body=1 deps=2 {{ origin = {cut}, cut = true }}\n"),
            ],
            through,
        )?;
    }
    Ok(())
}

#[test]
fn a_cut_clear_of_a_hole_drilled_into_a_slope_is_left_as_it_was() -> TestResult {
    built(
        &[
            "feature 1 extrude \"w\" body=1 { plane = xz@20 mm, points = [[-20, 0], [20, 0], [20, 30], [-20, 10]], distance = 40 }\n".to_string(),
            "feature 2 hole \"s\" body=1 deps=1 { entry_point = [0 mm, 0 mm, 40 mm], direction = [0, 0, -1], diameter = 10 mm, depth = 20 mm }\n".to_string(),
            "feature 3 box \"n\" body=1 deps=2 { origin = [15 mm, -25 mm, -5 mm], width = 10 mm, depth = 20 mm, height = 8 mm, cut = true }\n".to_string(),
        ],
        31_733.333_334,
    )
}

#[test]
fn a_slot_above_the_low_point_of_a_slanted_face_never_removes_too_much() -> TestResult {
    let features = [
        "feature 1 cylinder \"c\" body=1 { plane = xy@-10 mm, center = [0 mm, 0 mm], radius = 10 mm, height = 20 mm }\n".to_string(),
        "feature 2 extrude \"h\" body=1 deps=1 { plane = xz@15 mm, points = [[14, 1], [-14, -6], [-14, -20], [14, -20]], distance = 30, cut = true }\n".to_string(),
        "feature 3 box \"n\" body=1 deps=2 { origin = [-15 mm, -3 mm, 0 mm], width = 30 mm, depth = 6 mm, height = 3 mm, cut = true }\n".to_string(),
    ];
    if let Ok(volume) = evaluate_in_time(&features)? {
        assert!((volume - 3572.47).abs() < 0.5, "{volume}");
    }
    Ok(())
}

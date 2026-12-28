//! Circular `pipe` feature: exact volumes, topology and refusals.

use std::collections::BTreeMap;
use std::f64::consts::PI;

use calibr_features::{EvaluatorConfig, PartEvaluation, evaluate_document_with_ops};
use calibr_model::{BodyId, CstDocument};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn eval(params: &str) -> Result<PartEvaluation, Box<dyn std::error::Error>> {
    let source = format!(
        "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"P\"\nfeature 1 pipe \"P\" body=1 {{\n{params}\n}}\n"
    );
    let doc = CstDocument::parse(&source)?;
    Ok(evaluate_document_with_ops(
        &doc,
        None,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &EvaluatorConfig::default(),
    )?)
}

fn check(params: &str, expected: f64, genus: u32) -> TestResult {
    let part = eval(params)?;
    let body = part.bodies.get(&BodyId(1)).ok_or("no body")?;
    let volume = body.mass.volume;
    assert!(
        ((volume - expected) / expected).abs() <= 1e-5,
        "{params}: {volume} expected {expected}"
    );
    let report = body
        .solid
        .model
        .check_manifold_and_euler(body.solid.solid)?;
    assert_eq!(u32::try_from(report.genus)?, genus, "{params}");
    Ok(())
}

fn solid_and_hollow(params: &str, solid: f64, hollow: f64) -> TestResult {
    check(&format!("{params}\nouter_diameter = 10 mm"), solid, 0)?;
    check(
        &format!("{params}\nouter_diameter = 10 mm\nwall_thickness = 1 mm"),
        hollow,
        1,
    )
}

const ARC: &str =
    "start = [0 mm, 0 mm, 0 mm]\narc_center = [0 mm, 30 mm, 0 mm]\narc_axis = [0, 0, 1]";

#[test]
fn pipe_line_volume() -> TestResult {
    solid_and_hollow(
        "start = [0 mm, 0 mm, 0 mm]\nend = [100 mm, 0 mm, 0 mm]",
        2500.0 * PI,
        900.0 * PI,
    )?;
    for end in ["[31 mm, 42 mm, 123 mm]", "[-29 mm, -38 mm, -117 mm]"] {
        check(
            &format!("start = [1 mm, 2 mm, 3 mm]\nend = {end}\nouter_diameter = 10 mm"),
            3250.0 * PI,
            0,
        )?;
    }
    for end in [
        "[0 mm, 100 mm, 0 mm]",
        "[0 mm, 0 mm, 100 mm]",
        "[-100 mm, 0 mm, 0 mm]",
    ] {
        solid_and_hollow(
            &format!("start = [0 mm, 0 mm, 0 mm]\nend = {end}"),
            2500.0 * PI,
            900.0 * PI,
        )?;
    }
    Ok(())
}

#[test]
fn pipe_arc_volume_and_end_point() -> TestResult {
    solid_and_hollow(
        &format!("{ARC}\narc_angle = 90 deg"),
        375.0 * PI * PI,
        135.0 * PI * PI,
    )?;
    solid_and_hollow(
        &format!("{ARC}\narc_angle = 270"),
        1125.0 * PI * PI,
        405.0 * PI * PI,
    )?;
    solid_and_hollow(
        &format!("{ARC}\narc_angle = 359 deg"),
        25.0 * PI * 30.0 * 359f64.to_radians(),
        9.0 * PI * 30.0 * 359f64.to_radians(),
    )?;
    let part = eval(&format!(
        "{ARC}\narc_angle = 90 deg\nouter_diameter = 10 mm"
    ))?;
    let body = part.bodies.get(&BodyId(1)).ok_or("no body")?;
    let end_cap = body
        .solid
        .face_ids()
        .into_iter()
        .next_back()
        .ok_or("no face")?;
    let centroid = body.solid.face_signature(end_cap)?.centroid;
    for (actual, expected) in centroid.iter().zip([30.0, 30.0, 0.0]) {
        assert!((actual - expected).abs() < 1e-6, "{centroid:?}");
    }
    Ok(())
}

#[test]
fn pipe_arc_outside_xy_and_tight_bend() -> TestResult {
    let params = "start = [30 mm, 0 mm, 0 mm]\narc_center = [0 mm, 0 mm, 0 mm]\narc_axis = [0, -1, 0]\narc_angle = 90 deg\nouter_diameter = 10 mm";
    check(params, 375.0 * PI * PI, 0)?;
    let part = eval(params)?;
    let body = part.bodies.get(&BodyId(1)).ok_or("no body")?;
    let end_cap = body
        .solid
        .face_ids()
        .into_iter()
        .next_back()
        .ok_or("no face")?;
    let centroid = body.solid.face_signature(end_cap)?.centroid;
    for (actual, expected) in centroid.iter().zip([0.0, 0.0, 30.0]) {
        assert!((actual - expected).abs() < 1e-6, "{centroid:?}");
    }
    check(
        "start = [0 mm, 0 mm, 0 mm]\narc_center = [0 mm, 6 mm, 0 mm]\narc_axis = z\narc_angle = 90 deg\nouter_diameter = 10 mm",
        75.0 * PI * PI,
        0,
    )
}

fn refused(params: &str, name: &str) -> TestResult {
    match eval(params) {
        Ok(_) => Err(format!("accepted: {params}").into()),
        Err(err) if err.to_string().contains(name) => Ok(()),
        Err(err) => Err(format!("{params}: `{name}` not named in: {err}").into()),
    }
}

#[test]
fn pipe_refuses_impossible_dimensions() -> TestResult {
    let line = "start = [0 mm, 0 mm, 0 mm]\nend = [100 mm, 0 mm, 0 mm]";
    for radius in ["5 mm", "4 mm", "0 mm"] {
        refused(
            &format!(
                "start = [0 mm, 0 mm, 0 mm]\narc_center = [0 mm, {radius}, 0 mm]\narc_axis = [0, 0, 1]\narc_angle = 90\nouter_diameter = 10 mm"
            ),
            "arc_center",
        )?;
    }
    for wall in ["5 mm", "6 mm", "0 mm", "-1 mm", "1 / 0"] {
        refused(
            &format!("{line}\nouter_diameter = 10 mm\nwall_thickness = {wall}"),
            "wall_thickness",
        )?;
    }
    for od in ["0 mm", "-10 mm", "1 / 0"] {
        refused(&format!("{line}\nouter_diameter = {od}"), "outer_diameter")?;
    }
    refused(
        "start = [1 / 0, 0, 0]\nend = [100 mm, 0 mm, 0 mm]\nouter_diameter = 10 mm",
        "start",
    )?;
    refused(
        "start = [0, 0, 0]\nend = [1 / 0, 0, 0]\nouter_diameter = 10 mm",
        "end",
    )?;
    refused(
        &format!("{ARC}\narc_angle = 1 / 0\nouter_diameter = 10 mm"),
        "arc_angle",
    )?;
    refused(
        "start = [0, 0, 0]\narc_center = [0, 30, 0]\narc_axis = [0, 0, 1 / 0]\narc_angle = 90\nouter_diameter = 10 mm",
        "arc_axis",
    )?;
    refused(
        "start = [0, 0, 0]\narc_center = [0, 1 / 0, 0]\narc_axis = z\narc_angle = 90\nouter_diameter = 10 mm",
        "arc_center",
    )
}

#[test]
fn pipe_refuses_bad_or_unsupported_parameters() -> TestResult {
    let od = "outer_diameter = 10 mm";
    let start = "start = [0 mm, 0 mm, 0 mm]";
    let end = "end = [100 mm, 0 mm, 0 mm]";
    let line = format!("{start}\n{end}\n{od}");
    for extra in [
        "arc_center = [0 mm, 30 mm, 0 mm]",
        "arc_axis = z",
        "arc_angle = 90",
    ] {
        refused(&format!("{line}\n{extra}"), "end")?;
    }
    refused(&format!("{start}\n{od}"), "end")?;
    let parts = [
        ("arc_center", "arc_center = [0 mm, 30 mm, 0 mm]"),
        ("arc_axis", "arc_axis = z"),
        ("arc_angle", "arc_angle = 90"),
    ];
    for (missing, _) in parts {
        let given: Vec<&str> = parts
            .iter()
            .filter(|(name, _)| *name != missing)
            .map(|(_, text)| *text)
            .collect();
        refused(&format!("{start}\n{od}\n{}", given.join("\n")), missing)?;
    }
    refused(&format!("{start}\nend = [0 mm, 0 mm, 0 mm]\n{od}"), "`end`")?;
    refused(
        &format!(
            "{start}\narc_center = [0 mm, 30 mm, 0 mm]\narc_axis = [0, 0, 0]\narc_angle = 90\n{od}"
        ),
        "arc_axis",
    )?;
    refused(
        &format!(
            "{start}\narc_center = [0 mm, 30 mm, 0 mm]\narc_axis = [0, 1, 1]\narc_angle = 90\n{od}"
        ),
        "arc_axis",
    )?;
    for angle in ["0", "-90", "360 deg", "400"] {
        refused(&format!("{ARC}\narc_angle = {angle}\n{od}"), "arc_angle")?;
    }
    refused(&format!("{end}\n{od}"), "start")?;
    refused(&format!("{start}\n{end}"), "outer_diameter")?;
    for (name, extra) in [
        ("path_sketches", "path_sketches = [S]"),
        ("points", "points = [[0, 0, 0], [1, 0, 0]]"),
        ("spine_points", "spine_points = [[0, 0, 0], [1, 0, 0]]"),
        ("cut", "cut = true"),
        ("cut", "cut = false"),
        ("mode", "mode = cut"),
    ] {
        refused(&format!("{line}\n{extra}"), name)?;
    }
    Ok(())
}

#[test]
fn pipe_save_load_round_trip() -> TestResult {
    let source = "calibr 1\nunits mm\nlifecycle in_work\nparam od = 10 mm\nparam wall = od / 10\nbody 1 \"Line\"\nbody 2 \"Bend\"\nfeature 1 pipe \"L\" body=1 {\n start = [0 mm, 0 mm, 0 mm]\n end = [100 mm, 0 mm, 0 mm]\n outer_diameter = od\n wall_thickness = wall\n}\nfeature 2 pipe \"A\" body=2 {\n start = [0 mm, 0 mm, 50 mm]\n arc_center = [0 mm, 30 mm, 50 mm]\n arc_axis = [0, 0, 1]\n arc_angle = 90 deg\n outer_diameter = od\n wall_thickness = wall\n}\n";
    let path = std::env::temp_dir().join(format!("calibr-pipe-{}.calibr", std::process::id()));
    std::fs::write(&path, CstDocument::parse(source)?.to_string())?;
    let saved = std::fs::read_to_string(&path);
    std::fs::remove_file(&path)?;
    let saved = saved?;
    assert_eq!(saved, source);
    let part = evaluate_document_with_ops(
        &CstDocument::parse(&saved)?,
        None,
        &BTreeMap::new(),
        &BTreeMap::new(),
        &EvaluatorConfig::default(),
    )?;
    for (id, expected) in [(1, 900.0 * PI), (2, 135.0 * PI * PI)] {
        let volume = part.bodies.get(&BodyId(id)).ok_or("no body")?.mass.volume;
        assert!(((volume - expected) / expected).abs() <= 1e-5, "{volume}");
    }
    Ok(())
}

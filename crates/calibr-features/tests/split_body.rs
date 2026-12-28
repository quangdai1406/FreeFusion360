//! Behaviour of the `split_body` feature.

use std::collections::BTreeMap;

use calibr_features::{
    EvaluatorConfig, KernelSolid, PartEvaluation, evaluate_document, evaluate_document_with_store,
    kernel_split,
};
use calibr_model::{BodyId, CstDocument, ModelStore};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const BOX: &str =
    "feature 1 box \"Base\" body=1 { width = 40 mm; depth = 30 mm; height = 20 mm }\n";

fn document(features: &str) -> String {
    format!("calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Block\"\n{features}")
}

fn split(origin: &str, normal: &str) -> String {
    format!(
        "feature 2 split_body \"Cut\" body=1 deps=1 {{\n    target = 1\n    new_body = 2\n    plane_origin = {origin}\n    plane_normal = {normal}\n}}\n"
    )
}

fn eval(source: &str) -> Result<PartEvaluation, Box<dyn std::error::Error>> {
    let doc = CstDocument::parse(source)?;
    Ok(evaluate_document(
        &doc,
        None,
        &BTreeMap::new(),
        &EvaluatorConfig::default(),
    )?)
}

fn box_split(origin: &str, normal: &str) -> Result<PartEvaluation, Box<dyn std::error::Error>> {
    eval(&document(&format!("{BOX}{}", split(origin, normal))))
}

fn refusal(features: &str) -> Result<String, Box<dyn std::error::Error>> {
    match eval(&document(features)) {
        Ok(_) => Err(format!("accepted: {features}").into()),
        Err(err) => Ok(err.to_string()),
    }
}

fn check_volumes(eval: &PartEvaluation, target: f64, new_body: f64) -> TestResult {
    assert_eq!(eval.bodies.len(), 2);
    for (id, expected) in [(1, target), (2, new_body)] {
        let body = eval.bodies.get(&BodyId(id)).ok_or("missing body")?;
        assert!(
            (body.mass.volume - expected).abs() <= 1e-6 * (target + new_body),
            "body {id}: {} != {expected}",
            body.mass.volume
        );
        body.solid.validate()?;
        assert!(body.volume_check().is_reliable());
    }
    Ok(())
}

#[test]
fn box_split_gives_two_six_faced_solids_and_the_normal_picks_the_side() -> TestResult {
    let part = box_split("[10 mm, 0 mm, 0 mm]", "[1, 0, 0]")?;
    check_volumes(&part, 18000.0, 6000.0)?;
    for body in part.bodies.values() {
        assert_eq!(body.solid.face_ids().len(), 6);
    }
    check_volumes(
        &box_split("[10 mm, 0 mm, 0 mm]", "[-1, 0, 0]")?,
        6000.0,
        18000.0,
    )
}

#[test]
fn oblique_plane_through_the_centre_halves_the_box() -> TestResult {
    let part = box_split("[20 mm, 15 mm, 10 mm]", "[1, 1, 1]")?;
    check_volumes(&part, 12000.0, 12000.0)
}

#[test]
fn unsupported_targets_say_why() -> TestResult {
    let cut = split("[1 mm, 1 mm, 1 mm]", "[1, 0, 0]");
    let drilled = "feature 3 hole \"Drill\" body=1 deps=1 { on_face = face:1:0:cap_end:0; diameter = 6 mm }\n";
    let drilled_cut = split("[10 mm, 0 mm, 0 mm]", "[1, 0, 0]").replace(
        "feature 2 split_body \"Cut\" body=1 deps=1",
        "feature 4 split_body \"Cut\" body=1 deps=3",
    );
    let cases = [
        (
            "feature 1 cylinder \"C\" body=1 { radius = 5 mm; height = 10 mm }\n".to_string()
                + &cut,
            "planar",
        ),
        (
            "feature 1 sphere \"S\" body=1 { radius = 5 mm }\n".to_string() + &cut,
            "planar",
        ),
        (format!("{BOX}{drilled}{drilled_cut}"), "split_body refused"),
        (
            BOX.replace("height = 20 mm", "height = 20 mm; role = hole") + &cut,
            "hole-role",
        ),
        (
            BOX.replace("height = 20 mm", "height = 20 mm; role = surface") + &cut,
            "open shell",
        ),
        (
            "feature 1 sheet_base_flange \"B\" body=1 { width = 40 mm; depth = 30 mm; thickness = 2 mm }\n".to_string() + &cut,
            "sheet-metal",
        ),
    ];
    for (features, reason) in cases {
        let message = refusal(&features)?;
        assert!(message.contains(reason), "{reason}: {message}");
    }
    Ok(())
}

#[test]
fn square_through_hole_and_open_model_are_refused() -> TestResult {
    let cut = split("[5 mm, 0 mm, 0 mm]", "[1, 0, 0]").replace(
        "feature 2 split_body \"Cut\" body=1 deps=1",
        "feature 3 split_body \"Cut\" body=1 deps=2",
    );
    let pocket = "feature 2 cut \"Slot\" body=1 deps=1 { origin_uv = [10 mm, 10 mm]; width = 10 mm; height = 10 mm; distance = 20 mm }\n";
    let message = refusal(&format!("{BOX}{pocket}{cut}"))?;
    assert!(message.contains("hole in a face"), "{message}");

    let part = eval(&document(BOX))?;
    let mut open: KernelSolid = part.bodies.get(&BodyId(1)).ok_or("body")?.solid.clone();
    let shell = open
        .model
        .solids
        .get(open.solid)
        .ok_or("solid")?
        .outer_shell;
    open.model.shells.get_mut(shell).ok_or("shell")?.faces.pop();
    assert!(kernel_split(&open, [10.0, 0.0, 0.0], [1.0, 0.0, 0.0]).is_err());
    Ok(())
}

#[test]
fn misses_touches_and_bad_inputs_are_refused_and_leave_the_body_alone() -> TestResult {
    let whole = eval(&document(BOX))?;
    let solid = &whole.bodies.get(&BodyId(1)).ok_or("body")?.solid;
    let before = solid.canonical_hash(1e-6)?;
    let planes = [
        ([50.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
        ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
        ([40.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
        ([40.0 - 1e-8, 0.0, 0.0], [1.0, 0.0, 0.0]),
        ([40.0, 30.0, 0.0], [1.0, 1.0, 0.0]),
        ([40.0, 30.0, 20.0], [1.0, 1.0, 1.0]),
        ([10.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
        ([10.0, 0.0, 0.0], [f64::NAN, 0.0, 0.0]),
        ([10.0, 0.0, 0.0], [f64::INFINITY, 0.0, 0.0]),
        ([f64::NAN, 0.0, 0.0], [1.0, 0.0, 0.0]),
    ];
    for (origin, normal) in planes {
        assert!(
            kernel_split(solid, origin, normal).is_err(),
            "{origin:?} {normal:?}"
        );
    }
    assert_eq!(solid.canonical_hash(1e-6)?, before);

    let good = split("[10 mm, 0 mm, 0 mm]", "[1, 0, 0]");
    for (bad, reason) in [
        (split("[50 mm, 0 mm, 0 mm]", "[1, 0, 0]"), "misses"),
        (split("[10 mm, 0 mm, 0 mm]", "[0, 0, 0]"), "normal"),
        (good.replace("target = 1", "target = 9"), "9"),
        (good.replace("    target = 1\n", ""), "target"),
        (good.replace("new_body = 2", "new_body = 1"), "new_body"),
        (good.replace("    new_body = 2\n", ""), "new_body"),
        (
            good.replace("    plane_origin = [10 mm, 0 mm, 0 mm]\n", ""),
            "plane_origin",
        ),
        (
            good.replace("    plane_normal = [1, 0, 0]\n", ""),
            "plane_normal",
        ),
    ] {
        let message = refusal(&format!("{BOX}{bad}"))?;
        assert!(message.contains(reason), "{reason}: {message}");
    }
    let other = "body 2 \"Other\"\nfeature 3 box \"Other\" body=2 { width = 1 mm; depth = 1 mm; height = 1 mm }\n";
    let after = good.replace(
        "feature 2 split_body \"Cut\" body=1 deps=1",
        "feature 4 split_body \"Cut\" body=1 deps=1,3",
    );
    let message = refusal(&format!("{BOX}{other}{after}"))?;
    assert!(message.contains("already exists"), "{message}");

    let rolled = document(&format!(
        "{BOX}{}",
        split("[50 mm, 0 mm, 0 mm]", "[1, 0, 0]")
    ))
    .replace("lifecycle in_work\n", "lifecycle in_work\nrollback 1\n");
    let kept = eval(&rolled)?;
    assert_eq!(kept.bodies.len(), 1);
    let kept = kept.bodies.get(&BodyId(1)).ok_or("body")?;
    assert!((kept.mass.volume - 24000.0).abs() < 1e-6);
    Ok(())
}

#[test]
fn a_side_in_two_pieces_is_refused() -> TestResult {
    let prism = "feature 1 extrude \"U\" body=1 { points = [[0 mm, 0 mm], [30 mm, 0 mm], [30 mm, 20 mm], [20 mm, 20 mm], [20 mm, 10 mm], [10 mm, 10 mm], [10 mm, 20 mm], [0 mm, 20 mm]]; distance = 10 mm }\n";
    let message = refusal(&format!(
        "{prism}{}",
        split("[0 mm, 15 mm, 0 mm]", "[0, 1, 0]")
    ))?;
    assert!(message.contains("2 pieces"), "{message}");
    let part = eval(&document(&format!(
        "{prism}{}",
        split("[0 mm, 5 mm, 0 mm]", "[0, 1, 0]")
    )))?;
    check_volumes(&part, 3500.0, 1500.0)
}

#[test]
fn repeat_serial_parallel_cached_and_union_agree() -> TestResult {
    let source = document(&format!(
        "{BOX}{}",
        split("[10 mm, 0 mm, 0 mm]", "[1, 0, 0]")
    ));
    let doc = CstDocument::parse(&source)?;
    let serial = EvaluatorConfig {
        parallel: false,
        ..EvaluatorConfig::default()
    };
    let first = eval(&source)?;
    let second = evaluate_document(&doc, None, &BTreeMap::new(), &serial)?;
    assert_eq!(first.digest, second.digest);
    let cache = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("split_body-{}.redb", std::process::id()));
    let store = ModelStore::open(&cache)?;
    for _ in 0..2 {
        let (cached, _) = evaluate_document_with_store(
            &doc,
            None,
            &BTreeMap::new(),
            &store,
            &EvaluatorConfig::default(),
        )?;
        assert_eq!(cached.digest, first.digest);
    }

    let union = "feature 3 boolean \"Join\" body=1 deps=2 { target = 1; tool = 2; op = union }\n";
    let joined = eval(&format!("{source}{union}"))?;
    assert_eq!(joined.bodies.len(), 1);
    let body = joined.bodies.get(&BodyId(1)).ok_or("body")?;
    assert!((body.mass.volume - 24000.0).abs() < 1e-6);
    Ok(())
}

#[test]
fn a_side_joined_only_along_an_edge_or_at_a_point_is_refused() -> TestResult {
    let ell = "feature 1 extrude \"L\" body=1 { points = [[0 mm, 0 mm], [30 mm, 0 mm], [30 mm, 10 mm], [10 mm, 10 mm], [10 mm, 20 mm], [0 mm, 20 mm]]; distance = 10 mm }\n";
    let notched = "feature 1 extrude \"U\" body=1 { points = [[0 mm, 0 mm], [30 mm, 0 mm], [30 mm, 20 mm], [20 mm, 20 mm], [20 mm, 10 mm], [10 mm, 10 mm], [10 mm, 20 mm], [0 mm, 20 mm]]; distance = 10 mm }\n";
    for (shape, origin, normal) in [
        (ell, "[10 mm, 10 mm, 0 mm]", "[1, 1, 0]"),
        (ell, "[10 mm, 10 mm, 0 mm]", "[-1, -1, 0]"),
        (notched, "[10 mm, 10 mm, 5 mm]", "[1, 2, 0]"),
        (ell, "[10 mm, 10 mm, 10 mm]", "[1, 1, 1]"),
        (ell, "[10 mm, 10 mm, 10 mm]", "[-1, -1, -1]"),
    ] {
        let message = refusal(&format!("{shape}{}", split(origin, normal)))?;
        assert!(
            message.contains("split_body refused"),
            "{origin} {normal}: {message}"
        );
    }
    for (shape, origin, normal) in [
        (ell, "[10 mm, 0 mm, 0 mm]", "[1, 0, 0]"),
        (ell, "[0 mm, 10 mm, 0 mm]", "[0, 1, 0]"),
        (ell, "[0 mm, 0 mm, 0 mm]", "[1, -1, 0]"),
        (ell, "[0 mm, 0 mm, 5 mm]", "[0, 0, 1]"),
        (notched, "[10 mm, 0 mm, 0 mm]", "[1, 0, 0]"),
        (notched, "[15 mm, 0 mm, 0 mm]", "[1, 0, 0]"),
        (notched, "[0 mm, 0 mm, 5 mm]", "[0, 0, 1]"),
    ] {
        let part = eval(&document(&format!("{shape}{}", split(origin, normal))))?;
        assert_eq!(part.bodies.len(), 2, "{origin} {normal}");
    }
    Ok(())
}

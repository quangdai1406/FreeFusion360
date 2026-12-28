//! Features that would silently discard a live body must be refused.

use std::collections::BTreeMap;

use calibr_features::{
    EvaluatorConfig, PartEvaluation, evaluate_document, evaluate_document_with_store,
};
use calibr_model::{BodyId, CstDocument, ModelStore, encode_payload};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const PRIMITIVES: &[(&str, &str)] = &[
    ("sphere", "radius = 3 mm"),
    ("cone", "radius = 3 mm, height = 4 mm"),
    ("frustum", "r1 = 3 mm, r2 = 1 mm, height = 4 mm"),
    ("torus", "major_radius = 6 mm, minor_radius = 1 mm"),
    ("wedge", "size_x = 3 mm, size_y = 4 mm, size_z = 5 mm"),
    ("prism", "radius = 3 mm, sides = 6, height = 4 mm"),
    ("polygon_prism", "radius = 3 mm, sides = 5, height = 4 mm"),
    ("text3d", "text = \"A\", height = 8 mm, depth = 2 mm"),
    ("text_3d", "text = \"A\", height = 8 mm, depth = 2 mm"),
    ("text", "text = \"A\", height = 8 mm, depth = 2 mm"),
];

const SHEETS: &[(&str, &str)] = &[
    (
        "sheet_base_flange",
        "width = 20 mm, depth = 10 mm, thickness = 1 mm",
    ),
    (
        "sheet_contour_flange",
        "points = [[0 mm, 0 mm], [20 mm, 0 mm], [20 mm, 15 mm]], thickness = 1 mm, width = 10 mm",
    ),
    (
        "contour_flange",
        "points = [[0 mm, 0 mm], [20 mm, 0 mm], [20 mm, 15 mm]], thickness = 1 mm, width = 10 mm",
    ),
];

const SURFACES: &[(&str, &str)] = &[
    (
        "loft_surface",
        "sections = \"[[0 mm, 0 mm, 0 mm], [10 mm, 0 mm, 0 mm]] | [[0 mm, 0 mm, 5 mm], [10 mm, 0 mm, 5 mm]]\"",
    ),
    (
        "sweep_surface",
        "profile_points = [[0 mm, 0 mm, 0 mm], [10 mm, 0 mm, 0 mm]], rail_points = [[0 mm, 0 mm, 0 mm], [0 mm, 0 mm, 8 mm]]",
    ),
];

const BOUNDARY: &str = "boundary_curves = \"[[0 mm, 0 mm, 0 mm], [10 mm, 0 mm, 0 mm]] | [[10 mm, 0 mm, 0 mm], [10 mm, 10 mm, 0 mm]] | [[10 mm, 10 mm, 0 mm], [0 mm, 10 mm, 0 mm]] | [[0 mm, 10 mm, 0 mm], [0 mm, 0 mm, 0 mm]]\"";

const BLOCK: &str = "width = 40 mm, depth = 40 mm, height = 10 mm";

fn block(id: u32, body: u32) -> String {
    format!("feature {id} box \"Block\" body={body} {{ {BLOCK} }}\n")
}

fn feature(id: u32, kind: &str, body: u32, params: &str) -> String {
    format!("feature {id} {kind} \"F{id}\" body={body} {{ {params} }}\n")
}

fn document(features: &str) -> String {
    let payload = features
        .contains(" import ")
        .then(step_payload)
        .flatten()
        .map(|text| format!("step_payload \"p\" \"{text}\"\n"))
        .unwrap_or_default();
    let bodies: String = (1..=9)
        .filter(|id| *id == 1 || features.contains(&format!("body={id} ")))
        .map(|id| format!("body {id} \"B{id}\"\n"))
        .collect();
    format!("calibr 1\nunits mm\nlifecycle in_work\n{bodies}{payload}{features}")
}

fn step_payload() -> Option<String> {
    use calibr_step::{StepBody, StepBodyKind, StepExportConfig, StepPlacement, export_step};
    let source = document(&block(1, 1));
    let part = evaluate(&source).ok()?;
    let body = part.bodies.get(&BodyId(1))?;
    let bodies = vec![StepBody {
        name: body.name.clone(),
        kind: StepBodyKind::ClosedSolid(body.solid.solid),
        color: None,
        face_colors: BTreeMap::new(),
        placement: StepPlacement::identity(),
    }];
    let text = export_step(&body.solid.model, &bodies, &StepExportConfig::default()).ok()?;
    Some(encode_payload(&text))
}

fn config(parallel: bool) -> EvaluatorConfig {
    EvaluatorConfig {
        parallel,
        ..EvaluatorConfig::default()
    }
}

fn evaluate(source: &str) -> Result<PartEvaluation, Box<dyn std::error::Error>> {
    let doc = CstDocument::parse(source)?;
    Ok(evaluate_document(
        &doc,
        None,
        &BTreeMap::new(),
        &config(true),
    )?)
}

fn refusal(source: &str) -> Result<String, Box<dyn std::error::Error>> {
    match evaluate(source) {
        Ok(_) => Err(format!("evaluated but should be refused:\n{source}").into()),
        Err(err) => Ok(err.to_string()),
    }
}

fn assert_discard(source: &str, kind: &str, fid: u32, body: u32) -> TestResult {
    let message = refusal(source)?;
    let expected = format!("{kind} feature {fid} would discard existing body {body};");
    assert!(message.contains(&expected), "{message}\n{source}");
    assert!(message.contains("`body="), "{message}");
    Ok(())
}

fn canonical(kind: &str) -> &str {
    match kind {
        "frustum" => "cone",
        "polygon_prism" => "prism",
        "text_3d" | "text" => "text3d",
        "contour_flange" => "sheet_contour_flange",
        other => other,
    }
}

fn discard_kinds() -> Vec<(&'static str, &'static str)> {
    let mut kinds: Vec<_> = PRIMITIVES.iter().chain(SHEETS).chain(SURFACES).collect();
    kinds.push(&("import", "payload = \"p\""));
    kinds.into_iter().copied().collect()
}

#[test]
fn c1_primitives_refuse_live_body() -> TestResult {
    for &(kind, params) in PRIMITIVES {
        for extra in ["", ", role = hole", ", merge = true", ", mode = new"] {
            let params = format!("{params}{extra}");
            let source = document(&(block(1, 1) + &feature(2, kind, 1, &params)));
            assert_discard(&source, canonical(kind), 2, 1)?;
        }
        let implicit = format!("feature 2 {kind} \"F\" {{ {params} }}\n");
        assert_discard(&document(&(block(1, 1) + &implicit)), canonical(kind), 2, 1)?;
    }
    Ok(())
}

#[test]
fn c2_cut_without_boolean_is_refused() -> TestResult {
    let mut kinds = discard_kinds();
    kinds.push(("surface_loft", SURFACES[0].1));
    kinds.push(("surface_sweep", SURFACES[1].1));
    kinds.push(("boundary_surface", BOUNDARY));
    kinds.push(("fill_surface", BOUNDARY));
    for (kind, params) in kinds {
        for cut in ["cut = true", "cut = 1", "cut = yes", "mode = cut"] {
            let source = document(&feature(1, kind, 1, &format!("{params}, {cut}")));
            let message = refusal(&source)?;
            assert!(message.contains("cannot cut"), "{kind} {cut}: {message}");
        }
        let source = document(&feature(1, kind, 1, &format!("{params}, cut = maybe")));
        let message = refusal(&source)?;
        assert!(message.contains("invalid boolean"), "{kind}: {message}");
        let plain = evaluate(&document(&feature(1, kind, 1, params)))?;
        let off = evaluate(&document(&feature(
            1,
            kind,
            1,
            &format!("{params}, cut = false"),
        )))?;
        assert_eq!(volumes(&plain), volumes(&off), "{kind}");
    }
    Ok(())
}

#[test]
fn c3_sheet_import_and_surfaces_refuse_live_body() -> TestResult {
    for &(kind, params) in SHEETS.iter().chain(SURFACES) {
        let source = document(&(block(1, 1) + &feature(2, kind, 1, params)));
        assert_discard(&source, canonical(kind), 2, 1)?;
    }
    let import = feature(2, "import", 1, "payload = \"p\"");
    assert_discard(&document(&(block(1, 1) + &import)), "import", 2, 1)?;
    let surface = feature(1, SURFACES[0].0, 1, SURFACES[0].1);
    assert_discard(&document(&(surface.clone() + &import)), "import", 2, 1)?;

    let edges = "section_edges = 1:near:[20 mm, 0 mm, 0 mm] | 1:near:[20 mm, 0 mm, 10 mm]";
    let elsewhere = document(&(block(1, 1) + &feature(2, "loft_surface", 2, edges)));
    assert_eq!(evaluate(&elsewhere)?.bodies.len(), 2);
    let from_own_edges = document(&(block(1, 1) + &feature(2, "loft_surface", 1, edges)));
    assert_discard(&from_own_edges, "loft_surface", 2, 1)?;
    let rail = "profile_points = [[0 mm, 0 mm, 0 mm], [5 mm, 0 mm, 0 mm]], rail_points = [[0 mm, 0 mm, 0 mm], [0 mm, 0 mm, 8 mm]]";
    assert_discard(
        &document(&(surface.clone() + &feature(2, "sweep_surface", 1, rail))),
        "sweep_surface",
        2,
        1,
    )?;

    let onto_solid = document(&(block(1, 1) + &feature(2, "boundary_surface", 1, BOUNDARY)));
    assert_discard(&onto_solid, "boundary_surface", 2, 1)?;
    let onto_surface = document(&(surface + &feature(2, "boundary_surface", 1, BOUNDARY)));
    assert_eq!(evaluate(&onto_surface)?.bodies.len(), 1);
    Ok(())
}

#[test]
fn c4_group_and_knit_refuse_foreign_output() -> TestResult {
    let solids = block(1, 1) + &block(2, 2) + &block(3, 3);
    let group = |body: u32| {
        document(&format!(
            "{solids}{}",
            feature(4, "group", body, "target_bodies = [1, 2]")
        ))
    };
    assert_discard(&group(3), "group", 4, 3)?;
    for body in [1, 2, 9] {
        assert!(
            evaluate(&group(body))?
                .bodies
                .contains_key(&BodyId(body.into()))
        );
    }

    let surfaces = feature(1, SURFACES[0].0, 1, SURFACES[0].1)
        + &feature(
            2,
            "loft_surface",
            2,
            "sections = \"[[10 mm, 0 mm, 0 mm], [20 mm, 0 mm, 0 mm]] | [[10 mm, 0 mm, 5 mm], [20 mm, 0 mm, 5 mm]]\"",
        )
        + &block(3, 3);
    for consume in ["true", "false"] {
        let knit = |body: u32| {
            document(&format!(
                "{surfaces}{}",
                feature(
                    4,
                    "surface_knit",
                    body,
                    &format!("source_bodies = [1, 2], consume_sources = {consume}")
                )
            ))
        };
        assert_discard(&knit(3), "surface_knit", 4, 3)?;
        for body in [1, 2, 9] {
            assert!(
                evaluate(&knit(body))?
                    .bodies
                    .contains_key(&BodyId(body.into()))
            );
        }
    }
    Ok(())
}

#[test]
fn c5_patterns_refuse_replacing_another_body() -> TestResult {
    let solids = block(1, 1)
        + &feature(
            2,
            "box",
            2,
            "origin = [100 mm, 0 mm, 0 mm], width = 5 mm, depth = 5 mm, height = 5 mm",
        );
    let patterns = [
        (
            "linear_pattern",
            "direction = [0, 1, 0], spacing = 60 mm, count = 2",
        ),
        (
            "circular_pattern",
            "axis = [0, 0, 1], axis_origin = [0 mm, 200 mm, 0 mm], angle = 360 deg, count = 3",
        ),
        (
            "mirror",
            "plane_origin = [0 mm, 100 mm, 0 mm], plane_normal = [0, 1, 0], merge = false",
        ),
    ];
    for (kind, params) in patterns {
        let run = |body: u32, extra: &str| {
            document(&format!(
                "{solids}{}",
                feature(3, kind, body, &format!("{params}{extra}"))
            ))
        };
        assert_discard(&run(2, ", source = 1"), kind, 3, 2)?;
        assert_discard(&run(1, ", source = 2"), kind, 3, 1)?;
        let in_place = evaluate(&run(1, ", source = 1, separate_bodies = true"))?;
        assert!(in_place.bodies.len() >= 2, "{kind}");
        let fresh = evaluate(&run(7, ", source = 1"))?;
        assert!(fresh.bodies.contains_key(&BodyId(7)), "{kind}");
        evaluate(&run(1, ", source = 1"))?;
    }
    let tab = feature(
        2,
        "box",
        2,
        "origin = [35 mm, 0 mm, 0 mm], width = 10 mm, depth = 10 mm, height = 10 mm",
    );
    let merged = |extra: &str| {
        let params = format!("direction = [0, 1, 0], spacing = 10 mm, count = 2, {extra}");
        document(&(block(1, 1) + &tab + &feature(3, "linear_pattern", 1, &params)))
    };
    let union = evaluate(&merged("source = 2, target = 1, merge = true"))?;
    assert_eq!(union.bodies.len(), 2);
    let cut = evaluate(&merged("source = 2, target = 1, subtract = true"))?;
    let block_volume = 40.0 * 40.0 * 10.0;
    assert!(cut.bodies[&BodyId(1)].mass.volume < block_volume);
    Ok(())
}

#[test]
fn c6_refusal_survives_checkpoints_and_scheduling() -> TestResult {
    for (kind, params) in discard_kinds() {
        let later = feature(2, kind, 1, params);
        let alone = CstDocument::parse(&document(&later))?;
        let both = document(&(block(1, 1) + &later));
        let both_doc = CstDocument::parse(&both)?;
        let path =
            std::env::temp_dir().join(format!("calibr-body-loss-{}-{kind}.db", std::process::id()));
        let store = ModelStore::open(&path)?;
        for parallel in [false, true] {
            evaluate_document_with_store(
                &alone,
                None,
                &BTreeMap::new(),
                &store,
                &config(parallel),
            )?;
            for _ in 0..2 {
                let cached = evaluate_document_with_store(
                    &both_doc,
                    None,
                    &BTreeMap::new(),
                    &store,
                    &config(parallel),
                );
                let message = cached.err().ok_or(kind)?.to_string();
                assert!(message.contains("would discard"), "{kind}: {message}");
            }
            let cold = evaluate_document(&both_doc, None, &BTreeMap::new(), &config(parallel));
            let message = cold.err().ok_or(kind)?.to_string();
            assert!(message.contains("would discard"), "{kind}: {message}");
        }
        drop(store);
        std::fs::remove_file(path)?;
    }
    Ok(())
}

fn volumes(part: &PartEvaluation) -> Vec<(u64, f64)> {
    part.bodies
        .iter()
        .map(|(id, body)| (id.0, body.mass.volume))
        .collect()
}

#[test]
fn c7_first_writers_and_booleans_are_unchanged() -> TestResult {
    for (kind, params) in discard_kinds() {
        evaluate(&document(&feature(1, kind, 1, params)))?;
        let distinct = document(&(block(1, 1) + &feature(2, kind, 5, params)));
        assert!(evaluate(&distinct)?.bodies.len() >= 2, "{kind}");
    }
    let hole = feature(2, "sphere", 2, "radius = 4 mm, role = hole");
    let group = feature(3, "group", 1, "target_bodies = [1, 2]");
    assert_eq!(
        evaluate(&document(&(block(1, 1) + &hole + &group)))?
            .bodies
            .len(),
        1
    );
    let freed = block(1, 1)
        + &block(2, 2)
        + &feature(3, "group", 1, "target_bodies = [1, 2]")
        + &feature(4, "sphere", 2, "radius = 4 mm");
    assert_eq!(evaluate(&document(&freed))?.bodies.len(), 2);

    let additive = [
        ("box", "width = 10 mm, depth = 10 mm, height = 20 mm"),
        ("cylinder", "radius = 5 mm, height = 20 mm"),
        (
            "extrude_rect",
            "width = 10 mm, height = 10 mm, distance = 20 mm",
        ),
    ];
    for (kind, params) in additive {
        for extra in ["", ", cut = true"] {
            let params = format!("{params}{extra}");
            let source = document(&(block(1, 1) + &feature(2, kind, 1, &params)));
            assert_eq!(evaluate(&source)?.bodies.len(), 1, "{kind}{extra}");
        }
        let refused = format!("{params}, merge = false");
        let source = document(&(block(1, 1) + &feature(2, kind, 1, &refused)));
        assert!(refusal(&source)?.contains("merge=false"), "{kind}");
    }
    let fillet = feature(
        2,
        "fillet",
        1,
        "edges = near:[0 mm, 0 mm, 5 mm], radius = 1 mm",
    );
    evaluate(&document(&(block(1, 1) + &fillet)))?;
    let surface = feature(1, SURFACES[0].0, 1, SURFACES[0].1);
    let thicken = feature(2, "thicken", 1, "thickness = 1 mm");
    evaluate(&document(&(surface + &thicken)))?;
    let base = feature(1, SHEETS[0].0, 1, SHEETS[0].1);
    let flange = feature(
        2,
        "sheet_edge_flange",
        1,
        "edge = left, length = 8 mm, angle = 90 deg, radius = 2 mm",
    );
    evaluate(&document(&(base + &flange)))?;
    Ok(())
}

#[test]
fn c7_later_feature_does_not_overtake_the_consumer_that_frees_its_body() -> TestResult {
    let source = document(
        &(block(1, 1)
            + &block(2, 2)
            + &feature(
                3,
                "fillet",
                2,
                "edges = near:[0 mm, 0 mm, 5 mm], radius = 1 mm",
            )
            + "feature 4 boolean \"U\" body=2 { operation = union, target = 2, tool = 1 }\n"
            + &feature(5, "sphere", 1, "radius = 4 mm")),
    );
    for parallel in [false, true] {
        let doc = CstDocument::parse(&source)?;
        let part = evaluate_document(&doc, None, &BTreeMap::new(), &config(parallel))?;
        assert_eq!(part.bodies.len(), 2);
        let sphere = 4.0 / 3.0 * std::f64::consts::PI * 64.0;
        assert!((part.bodies[&BodyId(1)].mass.volume - sphere).abs() < 1e-3 * sphere);
    }
    Ok(())
}

#[test]
fn c7_feature_waiting_on_deps_keeps_document_order() -> TestResult {
    let waiting = |id: u32, kind: &str, params: &str| {
        format!("feature {id} {kind} \"W\" body=2 deps=1 {{ {params} }}\n")
    };
    let valid = document(&(block(1, 1) + &waiting(2, "sphere", "radius = 4 mm") + &block(3, 2)));
    let refused = document(
        &(block(1, 1)
            + &waiting(2, "box", "width = 3 mm, depth = 3 mm, height = 3 mm")
            + &feature(3, "sphere", 2, "radius = 4 mm")),
    );
    for parallel in [false, true] {
        let doc = CstDocument::parse(&valid)?;
        let part = evaluate_document(&doc, None, &BTreeMap::new(), &config(parallel))?;
        assert_eq!(part.bodies.len(), 2);
        let doc = CstDocument::parse(&refused)?;
        let result = evaluate_document(&doc, None, &BTreeMap::new(), &config(parallel));
        let message = result.err().ok_or("accepted")?.to_string();
        assert!(
            message.contains("sphere feature 3 would discard existing body 2;"),
            "{message}"
        );
    }
    Ok(())
}

#[test]
fn c7_forward_and_cyclic_deps_do_not_deadlock() -> TestResult {
    let forward = document(
        &(format!("feature 1 box \"A\" body=2 deps=3 {{ {BLOCK} }}\n")
            + &block(2, 2)
            + &block(3, 1)),
    );
    assert_eq!(evaluate(&forward)?.bodies.len(), 2);
    let cyclic = document(
        &(format!("feature 1 box \"A\" body=1 deps=2 {{ {BLOCK} }}\n")
            + &format!("feature 2 box \"B\" body=1 deps=1 {{ {BLOCK} }}\n")),
    );
    assert!(refusal(&cyclic)?.contains("cycle"));
    Ok(())
}

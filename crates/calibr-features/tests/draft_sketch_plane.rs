//! Drafted extrudes measure their taper from the sketch plane.

use std::collections::{BTreeMap, BTreeSet};

use calibr_features::{EvaluatorConfig, PartEvaluation, evaluate_document};
use calibr_model::{BodyId, CstDocument};
use calibr_step::{StepBody, StepBodyKind, StepExportConfig, StepPlacement, export_step};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const BOX: &str = "feature 1 box \"B\" body=1 { width = 40 mm, depth = 30 mm, height = 20 mm }\n";
const CIRCLE: &str = "plane = xy, center = [20 mm, 15 mm], radius = 5 mm";
const RECT: &str = "plane = xy, origin_uv = [15 mm, 10 mm], width = 10 mm, height = 10 mm";
const BOTTOM: &str = "near:[20 mm, 15 mm, 0 mm]";
const TOP: &str = "near:[20 mm, 15 mm, 20 mm]";

fn eval(base: &str, params: &str) -> Result<PartEvaluation, Box<dyn std::error::Error>> {
    let source = format!(
        "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"B\"\n{base}feature 2 extrude \"E\" body=1 {{ {params} }}\n"
    );
    let doc = CstDocument::parse(&source)?;
    Ok(evaluate_document(
        &doc,
        None,
        &BTreeMap::new(),
        &EvaluatorConfig::default(),
    )?)
}

fn measure(base: &str, params: &str) -> Result<(f64, f64, f64), Box<dyn std::error::Error>> {
    let part = eval(base, params)?;
    let body = part.bodies.get(&BodyId(1)).ok_or("missing body 1")?;
    body.solid.validate()?;
    Ok((
        body.mass.volume,
        body.mass.surface_area,
        body.mass.centroid[2],
    ))
}

fn assert_volume(base: &str, params: &str, expected: f64) -> TestResult {
    let (volume, _, _) = measure(base, params)?;
    assert!(
        (volume - expected).abs() < 0.01,
        "{params}: volume {volume}, expected {expected}"
    );
    Ok(())
}

fn step_entity<'a>(entities: &BTreeMap<&str, &'a str>, key: &str) -> Option<&'a str> {
    entities.get(key).copied()
}

fn step_refs(text: &str) -> Vec<String> {
    text.split('#')
        .skip(1)
        .map(|part| {
            let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
            format!("#{digits}")
        })
        .collect()
}

fn step_circles(params: &str) -> Result<BTreeSet<(i64, i64)>, Box<dyn std::error::Error>> {
    let part = eval(BOX, params)?;
    let body = part.bodies.get(&BodyId(1)).ok_or("missing body 1")?;
    let bodies = [StepBody {
        name: body.name.clone(),
        kind: StepBodyKind::ClosedSolid(body.solid.solid),
        color: None,
        face_colors: BTreeMap::new(),
        placement: StepPlacement::identity(),
    }];
    let text = export_step(&body.solid.model, &bodies, &StepExportConfig::default())?;
    let entities: BTreeMap<&str, &str> = text
        .lines()
        .filter_map(|line| line.trim().split_once('='))
        .map(|(key, value)| (key.trim(), value.trim().trim_end_matches(';')))
        .collect();
    let mut circles = BTreeSet::new();
    for value in entities.values().filter(|v| v.starts_with("CIRCLE(")) {
        let placement = step_refs(value).first().cloned().ok_or("no placement")?;
        let placement = step_entity(&entities, &placement).ok_or("no placement entity")?;
        let point = step_refs(placement).first().cloned().ok_or("no point")?;
        let point = step_entity(&entities, &point).ok_or("no point entity")?;
        let z = point
            .trim_end_matches(')')
            .rsplit(',')
            .next()
            .ok_or("no z")?;
        let radius = value
            .trim_end_matches(')')
            .rsplit(',')
            .next()
            .ok_or("no radius")?;
        circles.insert((
            (z.trim().parse::<f64>()? * 1000.0).round() as i64,
            (radius.trim().parse::<f64>()? * 1000.0).round() as i64,
        ));
    }
    Ok(circles)
}

fn assert_circles(params: &str, expected: &[(i64, i64)]) -> TestResult {
    let found = step_circles(params)?;
    assert_eq!(found, expected.iter().copied().collect(), "{params}");
    Ok(())
}

#[test]
fn c1_blind_auto_flipped_cut_opens_at_the_sketch_radius() -> TestResult {
    let params = format!("{CIRCLE}, z = 20 mm, distance = 5 mm, draft = 10, cut = true");
    assert_circles(&params, &[(20000, 5000), (15000, 4118)])?;
    let (volume, area, z) = measure(BOX, &params)?;
    assert!((volume - 23672.475).abs() < 0.01, "{volume}");
    assert!((area - 5320.185).abs() < 0.01, "{area}");
    assert!((z - 9.894).abs() < 0.001, "{z}");
    Ok(())
}

#[test]
fn c2_negative_draft_widens_with_depth() -> TestResult {
    let params = format!("{CIRCLE}, z = 20 mm, distance = 5 mm, draft = -10, cut = true");
    assert_circles(&params, &[(20000, 5000), (15000, 5882)])?;
    assert_volume(BOX, &params, 23533.988)
}

#[test]
fn c3_backward_end_conditions_measure_from_the_sketch_plane() -> TestResult {
    let tail = "draft = 5, cut = true";
    let through = format!("{CIRCLE}, z = 20 mm, through_all = true, {tail}");
    assert_circles(&through, &[(20000, 5000), (0, 3250)])?;
    let face = format!("up_to_face = \"{BOTTOM}\", face_tol = 5 mm");
    for end in [
        "through_all = true".to_owned(),
        face.clone(),
        "up_to_vertex = \"near:[0 mm, 0 mm, 0 mm]\"".to_owned(),
        format!("{face}, direction2_distance = 0 mm"),
    ] {
        assert_volume(
            BOX,
            &format!("{CIRCLE}, z = 20 mm, {end}, {tail}"),
            22914.787,
        )?;
    }
    let offset = format!("{CIRCLE}, z = 20 mm, {face}, surface_offset = 5 mm, {tail}");
    assert_circles(&offset, &[(20000, 5000), (5000, 3688)])?;
    assert_volume(BOX, &offset, 23104.061)?;
    let next = format!("{CIRCLE}, z = 20 mm, up_to_next = true, {tail}");
    assert!(eval(BOX, &next).is_err());
    Ok(())
}

#[test]
fn c3_direction2_spans_measure_from_the_sketch_plane() -> TestResult {
    let primary = format!("{CIRCLE}, z = 10 mm, distance = 4 mm, cut = true");
    let second = format!("direction2_up_to_face = \"{TOP}\", face_tol = 8 mm");
    assert_volume(
        BOX,
        &format!("{primary}, draft = 5, {second}, direction2_draft = 5"),
        23344.013,
    )?;
    assert_volume(
        BOX,
        &format!("{primary}, {second}, direction2_draft = 5"),
        23322.538,
    )?;
    assert_volume(
        BOX,
        &format!(
            "{primary}, draft = 5, direction2_end_condition = \"up_to_next\", direction2_draft = 5"
        ),
        23051.329,
    )
}

#[test]
fn c3_direction2_nested_in_the_same_taper_is_the_longer_span() -> TestResult {
    let cut = format!(
        "{CIRCLE}, z = -2 mm, distance = 5 mm, draft = -30, cut = true, direction2_distance = 3 mm, direction2_draft = -30"
    );
    assert_volume(BOX, &cut, 23533.091)?;
    let boss = format!(
        "{CIRCLE}, z = 22 mm, up_to_face = \"{BOTTOM}\", face_tol = 8 mm, draft = 10, merge = true, direction2_distance = 3 mm, direction2_draft = 10"
    );
    assert_volume(BOX, &boss, 24146.261)
}

#[test]
fn c4_symmetric_through_all_is_one_taper_about_the_sketch_plane() -> TestResult {
    let params =
        format!("{CIRCLE}, z = 10 mm, through_all = true, symmetric = true, draft = 5, cut = true");
    assert_circles(&params, &[(0, 5875), (20000, 4125)])?;
    assert_volume(BOX, &params, 22413.173)
}

#[test]
fn c5_neg_depth_with_draft_is_refused() -> TestResult {
    for profile in [CIRCLE, RECT] {
        for cut in ["cut = true", "cut = false"] {
            let params =
                format!("{profile}, z = 0 mm, distance = 5 mm, neg_depth = 5 mm, draft = 5, {cut}");
            let Err(err) = eval(BOX, &params) else {
                return Err(format!("accepted {params}").into());
            };
            let message = err.to_string();
            for word in ["neg_depth", "draft", "direction2_draft"] {
                assert!(message.contains(word), "{message}");
            }
        }
    }
    let base = format!("{RECT}, z = 0 mm, distance = 5 mm");
    let drafted = measure("", &format!("{base}, draft = 5"))?;
    assert_eq!(
        measure("", &format!("{base}, draft = 5, neg_depth = 0 mm"))?,
        drafted
    );
    assert_volume("", &format!("{base}, neg_depth = 5 mm"), 1000.0)?;
    assert_volume("", &format!("{base}, neg_depth = 5 mm, draft = 0"), 1000.0)
}

#[test]
fn c6_forward_symmetric_and_undrafted_extrudes_are_unchanged() -> TestResult {
    let forward = format!("{CIRCLE}, z = 0 mm, distance = 5 mm, draft = 10, cut = true");
    let (volume, area, _) = measure(BOX, &forward)?;
    assert!((volume - 23672.475).abs() < 0.01, "{volume}");
    assert!((area - 5320.185).abs() < 0.01, "{area}");
    assert_volume(
        BOX,
        &format!("{CIRCLE}, z = 20 mm, distance = 5 mm, draft = 10, merge = true"),
        24327.525,
    )?;
    let symmetric =
        format!("{CIRCLE}, z = 10 mm, distance = 6 mm, symmetric = true, draft = 10, cut = true");
    let (volume, area, _) = measure(BOX, &symmetric)?;
    assert!((volume - 23527.003).abs() < 0.01, "{volume}");
    assert!((area - 5550.241).abs() < 0.01, "{area}");
    assert_volume(
        BOX,
        &format!("{CIRCLE}, z = 20 mm, distance = 5 mm, cut = true"),
        23607.301,
    )
}

#[test]
fn c8_drafted_rectangle_booleans_are_exact_or_refused() -> TestResult {
    let params = format!("{RECT}, z = 20 mm, distance = 5 mm, draft = 10, cut = true");
    if let Ok((volume, _, _)) = measure(BOX, &params) {
        assert!((volume - 23582.982).abs() < 0.01, "{volume}");
    }
    for end in [
        "through_all = true, draft = 5",
        "through_all = true, symmetric = true, draft = 5",
        "through_all = true, symmetric = true, draft = 30",
        "through_all = true, symmetric = true, draft = -40",
    ] {
        let params = format!("{RECT}, z = 10 mm, {end}, cut = true");
        assert!(eval(BOX, &params).is_err(), "{params}");
    }
    Ok(())
}

#[test]
fn a_drafted_cut_wider_than_the_body_still_cuts() -> TestResult {
    assert_volume(
        BOX,
        "plane = xy@22 mm, origin_uv = [-10 mm, -10 mm], width = 60 mm, height = 50 mm, distance = 5, draft = 2, cut = true",
        20400.0,
    )
}

#[test]
fn a_drafted_circle_cut_both_ways_from_mid_body_is_exact() -> TestResult {
    let params = format!(
        "plane = xy@18 mm, center = [20 mm, 15 mm], radius = 5 mm, up_to_face = \"{BOTTOM}\", draft = 2, direction2_up_to_face = \"{TOP}\", direction2_draft = 2, cut = true"
    );
    assert_volume(BOX, &params, 22601.665)
}

#[test]
fn nested_and_stepped_tapers_leave_no_sealed_pocket() -> TestResult {
    let deep = format!(
        "{CIRCLE}, z = 20 mm, distance = 5, draft = 5, direction2_distance = 10, direction2_draft = 2, cut = true"
    );
    let stepped = format!(
        "{CIRCLE}, z = 20 mm, distance = 5, draft = 2, direction2_distance = 10, direction2_draft = 5, cut = true"
    );
    for (params, volume, area) in [(deep, 23268.178, 5492.786), (stepped, 23324.212, 5474.089)] {
        let got = measure(BOX, &params)?;
        assert!(
            (got.0 - volume).abs() < 0.01 && (got.1 - area).abs() < 0.01,
            "{params}: {got:?}"
        );
    }
    Ok(())
}

#[test]
fn a_step_between_two_tapers_on_a_body_face_leaves_no_skin() -> TestResult {
    let through =
        format!("{CIRCLE}, z = 0 mm, distance = 20 mm, direction2_distance = 25 mm, cut = true");
    assert_volume(BOX, &format!("{through}, direction2_draft = 5"), 22429.204)?;
    let top = format!(
        "{CIRCLE}, z = 20 mm, distance = 20 mm, draft = -5, direction2_end_condition = \"through_all\", cut = true"
    );
    assert_volume(BOX, &top, 21815.372)?;
    let inside = format!(
        "plane = xy, center = [13 mm, 17 mm], radius = 8 mm, z = 3 mm, up_to_face = \"{BOTTOM}\", face_tol = 30 mm, direction2_distance = 10 mm, direction2_draft = 5, cut = true"
    );
    assert_volume(BOX, &inside, 23396.814)
}

#[test]
fn a_step_between_two_tapers_on_an_inner_floor_is_refused() -> TestResult {
    let pocket = format!(
        "{BOX}feature 3 extrude \"Pk\" body=1 deps=1 {{ plane = xy, origin_uv = [5 mm, 0 mm], width = 30 mm, height = 30 mm, z = 20 mm, distance = 10 mm, cut = true }}\n"
    );
    let params = format!(
        "{CIRCLE}, z = 20 mm, distance = 10 mm, draft = -5, direction2_distance = 15 mm, cut = true"
    );
    let source = format!(
        "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"B\"\n{pocket}feature 4 extrude \"E\" body=1 deps=3 {{ {params} }}\n"
    );
    let doc = CstDocument::parse(&source)?;
    let part = evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default());
    let message = format!("{:?}", part.map(|p| p.bodies.len()));
    assert!(message.contains("lies on a face of the body"), "{message}");
    Ok(())
}

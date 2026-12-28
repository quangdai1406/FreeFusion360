//! Inputs that would silently build other geometry than written.

use std::collections::BTreeMap;

use calibr_features::{EvaluatorConfig, PartEvaluation, evaluate_document};
use calibr_model::{BodyId, CstDocument};
use calibr_sketch::{Sketch2d, SketchPlane, fillet_corner};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const BOWTIE: &str = "[[0, 0], [10, 10], [10, 0], [0, 10]]";
const PINCHED: &str =
    "[[0, 0], [10, 0], [10, 10], [20, 10], [20, 20], [10, 20], [10, 10], [0, 10]]";

fn feature(id: u32, kind: &str, body: u32, params: &str) -> String {
    format!("feature {id} {kind} \"F{id}\" body={body} {{ {params} }}\n")
}

fn eval_with(
    features: &str,
    sketches: &BTreeMap<String, Sketch2d>,
) -> Result<PartEvaluation, Box<dyn std::error::Error>> {
    let source =
        format!("calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"B1\"\nbody 2 \"B2\"\n{features}");
    let doc = CstDocument::parse(&source)?;
    Ok(evaluate_document(
        &doc,
        None,
        sketches,
        &EvaluatorConfig::default(),
    )?)
}

fn eval(features: &str) -> Result<PartEvaluation, Box<dyn std::error::Error>> {
    eval_with(features, &BTreeMap::new())
}

fn refusal_with(
    features: &str,
    sketches: &BTreeMap<String, Sketch2d>,
) -> Result<String, Box<dyn std::error::Error>> {
    match eval_with(features, sketches) {
        Ok(_) => Err(format!("evaluated but should be refused:\n{features}").into()),
        Err(err) => Ok(err.to_string()),
    }
}

fn refusal(features: &str) -> Result<String, Box<dyn std::error::Error>> {
    refusal_with(features, &BTreeMap::new())
}

fn volume(part: &PartEvaluation) -> Result<f64, Box<dyn std::error::Error>> {
    Ok(part.bodies.get(&BodyId(1)).ok_or("no body 1")?.mass.volume)
}

fn assert_volume(features: &str, expected: f64) -> TestResult {
    let got = volume(&eval(features)?)?;
    assert!(
        (got - expected).abs() <= 0.005 * expected,
        "{got} != {expected}\n{features}"
    );
    Ok(())
}

#[test]
fn c1_cylinder_origin_is_base_center() -> TestResult {
    let cylinder = "radius = 5, height = 10, origin = [30, 10, 5]";
    let alone = eval(&feature(1, "cylinder", 1, cylinder))?;
    let body = alone.bodies.get(&BodyId(1)).ok_or("no body")?;
    let (lo, hi) = body.solid.bounding_box()?;
    for (got, want) in lo.iter().chain(&hi).zip([25.0, 5.0, 5.0, 35.0, 15.0, 15.0]) {
        assert!((got - want).abs() < 0.05, "{lo:?} {hi:?}");
    }
    let both = feature(1, "box", 1, "width = 60, depth = 40, height = 5")
        + &feature(2, "cylinder", 1, cylinder);
    assert_volume(&both, 12785.40)?;
    for extra in [
        "plane = xy",
        "plane_origin = [0, 0, 0]",
        "plane_offset = 1",
        "z = 1",
        "offset = 1",
        "center = [0, 0]",
        "center_uv = [0, 0]",
    ] {
        let message = refusal(&feature(1, "cylinder", 1, &format!("{cylinder}, {extra}")))?;
        let key = extra.split(' ').next().ok_or("key")?;
        assert!(
            message.contains("`origin`") && message.contains(&format!("`{key}`")),
            "{message}"
        );
    }
    Ok(())
}

#[test]
fn c2_unread_position_keys_are_refused() -> TestResult {
    let dims = "width = 10, depth = 10, height = 10";
    let cases = [
        ("box", dims.to_string(), "position"),
        ("box", dims.to_string(), "orgin"),
        ("box", dims.to_string(), "Origin"),
        ("sphere", "radius = 3".to_string(), "centre"),
        (
            "sphere",
            "radius = 3, center = [0, 0, 0]".to_string(),
            "origin",
        ),
        (
            "extrude",
            format!("points = {BOWTIE}, distance = 5"),
            "origin",
        ),
        (
            "extrude",
            "points = [[0, 0], [10, 0], [0, 10]], distance = 5".to_string(),
            "center",
        ),
        (
            "extrude_rect",
            "width = 5, height = 5, distance = 5".to_string(),
            "origin",
        ),
        (
            "extrude_rect",
            "width = 5, height = 5, distance = 5, plane = xy".to_string(),
            "plane_origin",
        ),
        (
            "cylinder",
            "radius = 3, height = 4".to_string(),
            "base_center",
        ),
    ];
    for (kind, params, key) in cases {
        let params = format!("{params}, {key} = [1, 2, 3]");
        let message = refusal(&feature(1, kind, 1, &params))?;
        assert!(
            message.contains(&format!("ignore position key `{key}`"))
                && message.contains("feature 1 `F1`")
                && message.contains("accepted position keys"),
            "{kind}: {message}"
        );
    }
    Ok(())
}

#[test]
fn c3_read_spellings_still_build() -> TestResult {
    let rows = [
        ("box", "width = 5, depth = 5, height = 5, min = [1, 1, 1]"),
        (
            "wedge",
            "size_x = 3, size_y = 4, size_z = 5, origin = [1, 1, 1]",
        ),
        ("sphere", "radius = 3, origin = [1, 1, 1]"),
        (
            "torus",
            "major_radius = 6, minor_radius = 1, center = [1, 1, 1]",
        ),
        (
            "prism",
            "radius = 3, sides = 6, height = 4, origin = [1, 1, 1]",
        ),
        ("cone", "radius = 3, height = 4, base_center = [1, 1, 1]"),
        (
            "text3d",
            "text = \"A\", height = 8, depth = 2, position = [1, 1, 1]",
        ),
        (
            "revolve",
            "radius = 2, center = [10, 0], axis_origin = [0, 0, 0]",
        ),
        ("extrude", "radius = 2, center = [10, 0], distance = 3"),
        (
            "extrude",
            "points = [[0, 0], [5, 0], [0, 5]], plane_origin = [0, 0, 2], distance = 3",
        ),
        (
            "extrude_rect",
            "width = 5, height = 5, center = [1, 1], distance = 3",
        ),
        (
            "extrude_rect",
            "width = 5, height = 5, origin_uv = [1, 1], distance = 3",
        ),
        (
            "cylinder",
            "radius = 2, height = 3, plane_origin = [1, 1, 1], center = [0, 0]",
        ),
    ];
    for (kind, params) in rows {
        eval(&feature(1, kind, 1, params)).map_err(|e| format!("{kind} {params}: {e}"))?;
    }
    Ok(())
}

#[test]
fn c4_self_intersecting_inline_polygons_are_refused() -> TestResult {
    let block = feature(1, "box", 1, "width = 40, depth = 40, height = 10");
    for points in [BOWTIE, PINCHED] {
        let rows = [
            feature(1, "extrude", 1, &format!("points = {points}, distance = 5")),
            block.clone() + &feature(2, "cut", 1, &format!("points = {points}, distance = 5")),
            feature(
                1,
                "revolve",
                1,
                &format!("points = {points}, axis_origin = [-20, 0, 0]"),
            ),
            feature(
                1,
                "extrude",
                1,
                &format!("points = {points}, distance = 5, thin_wall = 1"),
            ),
            format!("feature 1 sketch \"S\" {{ points = {points} }}\n")
                + &feature(2, "extrude", 1, "sketch = \"S\", distance = 5"),
        ];
        for row in rows {
            let message = refusal(&row)?;
            assert!(message.contains("self-intersecting"), "{message}\n{row}");
        }
    }
    Ok(())
}

fn drawn(lines: &[([f64; 2], [f64; 2])]) -> Result<Sketch2d, Box<dyn std::error::Error>> {
    let mut sketch = Sketch2d::new(SketchPlane::xy());
    for &(a, b) in lines {
        sketch.add_line(a, b, true, false)?;
    }
    Ok(sketch)
}

fn ring(points: &[[f64; 2]]) -> Vec<([f64; 2], [f64; 2])> {
    (0..points.len())
        .map(|i| (points[i], points[(i + 1) % points.len()]))
        .collect()
}

#[test]
fn c5_crossing_drawn_chain_is_refused_for_every_consumer() -> TestResult {
    let bowtie = ring(&[[1.0, 0.0], [11.0, 10.0], [11.0, 0.0], [1.0, 10.0]]);
    let map = BTreeMap::from([("S".to_string(), drawn(&bowtie)?)]);
    for (kind, params) in [
        ("extrude", "sketch = \"S\", distance = 5"),
        ("extrude", "sketch = \"S\", distance = 5, region_index = 1"),
        ("extrude", "sketch = \"S\", distance = 5, thin_wall = 1"),
        ("revolve", "sketch = \"S\""),
    ] {
        let message = refusal_with(&feature(1, kind, 1, params), &map)?;
        assert!(message.contains("self-intersecting"), "{kind}: {message}");
    }
    Ok(())
}

#[test]
fn c5_other_drawn_arrangements_still_build() -> TestResult {
    let square = |x: f64, y: f64, s: f64| ring(&[[x, y], [x + s, y], [x + s, y + s], [x, y + s]]);
    let overlap = [square(0.0, 0.0, 10.0), square(5.0, 5.0, 10.0)].concat();
    let nested = [square(0.0, 0.0, 10.0), square(2.0, 2.0, 4.0)].concat();
    let tail = [
        square(0.0, 0.0, 10.0),
        vec![([10.0, 5.0], [15.0, 5.0]), ([5.0, 0.0], [5.0, 10.0])],
    ]
    .concat();
    for lines in [overlap, nested, tail] {
        let map = BTreeMap::from([("S".to_string(), drawn(&lines)?)]);
        eval_with(
            &feature(1, "extrude", 1, "sketch = \"S\", distance = 5"),
            &map,
        )?;
    }
    Ok(())
}

#[test]
fn c5_tangent_joints_are_not_crossings() -> TestResult {
    for size in [1.0, 10.0, 97.3, 1000.0] {
        for radius in [0.07 * size, 0.31 * size] {
            let points = [
                [0.0, 0.0],
                [size, 0.0],
                [size, 0.7 * size],
                [0.0, 0.7 * size],
            ];
            let mut sketch = drawn(&ring(&points))?;
            let ids: Vec<_> = sketch.segments.keys().copied().collect();
            for k in 0..ids.len() {
                fillet_corner(&mut sketch, ids[k], ids[(k + 1) % ids.len()], radius)?;
            }
            let map = BTreeMap::from([("S".to_string(), sketch)]);
            eval_with(
                &feature(1, "extrude", 1, "sketch = \"S\", distance = 5"),
                &map,
            )
            .map_err(|e| format!("size {size} radius {radius}: {e}"))?;
        }
    }
    let mut slot = Sketch2d::new(SketchPlane::xy());
    slot.add_slot([3.1, 2.7], [41.9, 19.3], 5.3, false, false)?;
    let map = BTreeMap::from([("S".to_string(), slot)]);
    eval_with(
        &feature(1, "extrude", 1, "sketch = \"S\", distance = 5"),
        &map,
    )?;
    Ok(())
}

#[test]
fn c6_hole_loops_are_checked() -> TestResult {
    let outer = "points = [[0, 0], [20, 0], [20, 20], [0, 20]], distance = 10";
    for holes in [
        "hole_polygons = [[[5, 5], [10, 10], [10, 5], [5, 10]]]",
        "hole_circles = [[20, 10, 5]]",
        "hole_polygons = [[[15, 5], [25, 5], [25, 10], [15, 10]]]",
        "hole_circles = [[8, 10, 4], [12, 10, 4]]",
    ] {
        let message = refusal(&feature(1, "extrude", 1, &format!("{outer}, {holes}")))?;
        assert!(message.contains("self-intersecting"), "{message}");
    }
    assert_volume(
        &feature(
            1,
            "extrude",
            1,
            &format!("{outer}, hole_circles = [[10, 10, 5]]"),
        ),
        4000.0 - 250.0 * std::f64::consts::PI,
    )?;
    for points in [
        "[[0, 0], [10, 0], [10, 5], [5, 5], [5, 10], [0, 10]]",
        "[[0, 0], [0, 10], [10, 10], [10, 0]]",
        "[[0, 0], [5, 0], [10, 0], [10, 10], [0, 10]]",
    ] {
        eval(&feature(
            1,
            "extrude",
            1,
            &format!("points = {points}, distance = 2"),
        ))?;
    }
    Ok(())
}

#[test]
fn c7_crossing_section_loops_are_refused() -> TestResult {
    let xy = "[[0, 0, 0], [10, 10, 0], [10, 0, 0], [0, 10, 0]]";
    let xz = "[[0, 0, 0], [10, 0, 10], [10, 0, 0], [0, 0, 10]]";
    let closed = "[[0, 0, 0], [10, 10, 0], [10, 0, 0], [0, 10, 0], [0, 0, 0]]";
    let top = "[[0, 0, 20], [10, 0, 20], [10, 10, 20], [0, 10, 20]]";
    let spine = "spine_points = [[0, 0, 0], [0, 0, 20]]";
    let rows = [
        ("nurbs_sweep", format!("profile_points = {xy}, {spine}")),
        ("nurbs_sweep", format!("profile_points = {xz}, {spine}")),
        ("nurbs_loft", format!("sections = \"{xy} | {top}\"")),
        ("loft_surface", format!("sections = \"{closed} | {top}\"")),
        (
            "sweep_surface",
            format!("profile_points = {closed}, rail_points = [[0, 0, 0], [0, 0, 20]]"),
        ),
    ];
    for (kind, params) in rows {
        let message = refusal(&feature(1, kind, 1, &params))?;
        assert!(message.contains("self-intersecting"), "{kind}: {message}");
    }
    let bowtie = drawn(&ring(&[[0.0, 0.0], [10.0, 10.0], [10.0, 0.0], [0.0, 10.0]]))?;
    let map = BTreeMap::from([("S".to_string(), bowtie)]);
    for (kind, params) in [
        ("nurbs_sweep", format!("profile_sketch = \"S\", {spine}")),
        ("nurbs_loft", "section_sketches = \"S, S\"".to_string()),
        ("loft_surface", "section_sketches = \"S, S\"".to_string()),
        (
            "sweep_surface",
            "profile_sketch = \"S\", rail_points = [[0, 0, 0], [0, 0, 20]]".to_string(),
        ),
    ] {
        let message = refusal_with(&feature(1, kind, 1, &params), &map)?;
        assert!(message.contains("self-intersecting"), "{kind}: {message}");
    }
    Ok(())
}

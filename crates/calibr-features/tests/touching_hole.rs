//! A hole that touches the outline or another hole is refused, not built with a wrong volume.

use std::collections::BTreeMap;
use std::f64::consts::PI;

use calibr_features::{EvaluatorConfig, PartEvaluation, evaluate_document};
use calibr_model::{BodyId, CstDocument};
use calibr_sketch::{Sketch2d, SketchPlane, extract_profiles};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const DIAMOND: &str = "[[10, 0], [0, 10], [-10, 0], [0, -10]]";
const R60: &str = "width = 60, height = 40";

fn eval_with(
    features: &str,
    sketches: &BTreeMap<String, Sketch2d>,
) -> Result<PartEvaluation, Box<dyn std::error::Error>> {
    let source = format!("calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"B1\"\n{features}");
    let doc = CstDocument::parse(&source)?;
    Ok(evaluate_document(
        &doc,
        None,
        sketches,
        &EvaluatorConfig::default(),
    )?)
}

fn feature(kind: &str, params: &str) -> String {
    format!("feature 1 {kind} \"F\" body=1 {{ {params} }}\n")
}

fn volume(
    features: &str,
    sketches: &BTreeMap<String, Sketch2d>,
) -> Result<f64, Box<dyn std::error::Error>> {
    let part = eval_with(features, sketches)?;
    Ok(part.bodies.get(&BodyId(1)).ok_or("no body 1")?.mass.volume)
}

fn assert_touch_refused(features: &str, sketches: &BTreeMap<String, Sketch2d>) -> TestResult {
    match volume(features, sketches) {
        Ok(got) => Err(format!("built volume {got} instead of a refusal:\n{features}").into()),
        Err(err) => {
            let message = err.to_string();
            assert!(message.contains("touch"), "{message}\n{features}");
            Ok(())
        }
    }
}

fn assert_volume(
    features: &str,
    sketches: &BTreeMap<String, Sketch2d>,
    expected: f64,
) -> TestResult {
    let got = volume(features, sketches)?;
    assert!(
        (got - expected).abs() <= 1e-6 * expected,
        "{got} != {expected}\n{features}"
    );
    Ok(())
}

fn inline(params: &str) -> String {
    feature("extrude", &format!("{params}, distance = 10"))
}

fn none() -> BTreeMap<String, Sketch2d> {
    BTreeMap::new()
}

type Lines = Vec<([f64; 2], [f64; 2])>;

fn ring(points: &[[f64; 2]]) -> Lines {
    (0..points.len())
        .map(|i| (points[i], points[(i + 1) % points.len()]))
        .collect()
}

fn square(x: f64, y: f64, s: f64) -> Lines {
    ring(&[[x, y], [x + s, y], [x + s, y + s], [x, y + s]])
}

fn rect60() -> Lines {
    ring(&[[0.0, 0.0], [60.0, 0.0], [60.0, 40.0], [0.0, 40.0]])
}

fn drawn(
    lines: &[([f64; 2], [f64; 2])],
    circles: &[([f64; 2], f64)],
) -> Result<Sketch2d, Box<dyn std::error::Error>> {
    let mut sketch = Sketch2d::new(SketchPlane::xy());
    for &(a, b) in lines {
        sketch.add_line(a, b, true, false)?;
    }
    for &(center, radius) in circles {
        sketch.add_circle(center, radius, true, false)?;
    }
    Ok(sketch)
}

fn map(sketch: Sketch2d) -> BTreeMap<String, Sketch2d> {
    BTreeMap::from([("S".to_string(), sketch)])
}

fn drawn_extrude() -> String {
    feature("extrude", "sketch = \"S\", distance = 10")
}

fn diamond() -> Lines {
    ring(&[[10.0, 0.0], [0.0, 10.0], [-10.0, 0.0], [0.0, -10.0]])
}

#[test]
fn extrude_with_hole_touching_the_outer_loop_is_refused() -> TestResult {
    let rows = [
        format!("radius = 10, hole_polygons = [{DIAMOND}]"),
        format!("{R60}, hole_polygons = [[[0, 20], [10, 10], [10, 30]]]"),
        format!("{R60}, hole_polygons = [[[0, 0], [10, 5], [5, 10]]]"),
        format!("{R60}, hole_polygons = [[[0, 10], [10, 10], [10, 20], [0, 20]]]"),
        format!("{R60}, hole_polygons = [[[20, 0], [40, 0], [40, 40], [20, 40]]]"),
        format!("{R60}, hole_polygons = [[[0, 0], [60, 0], [60, 40], [0, 40]]]"),
        format!(
            "{R60}, hole_polygons = [[[0.000000005, 10], [10, 10], [10, 20], [0.000000005, 20]]]"
        ),
        format!("{R60}, hole_circles = [[5, 20, 5]]"),
        "radius = 10, hole_circles = [[5, 0, 5]]".to_string(),
        "radius = 10, hole_circles = [[0, 0, 10]]".to_string(),
    ];
    for params in rows {
        assert_touch_refused(&inline(&params), &none())?;
    }
    Ok(())
}

#[test]
fn two_holes_that_touch_are_refused() -> TestResult {
    let rows = [
        "hole_polygons = [[[10, 20], [20, 10], [20, 30]], [[20, 20], [30, 10], [30, 30]]]",
        "hole_polygons = [[[10, 10], [20, 10], [20, 20], [10, 20]], [[20, 10], [30, 10], [30, 20], [20, 20]]]",
        "hole_polygons = [[[10, 10], [20, 10], [20, 20], [10, 20]], [[10, 10], [20, 10], [20, 20], [10, 20]]]",
        "hole_circles = [[30, 20, 10], [35, 20, 5]]",
        "hole_circles = [[20, 20, 5], [30, 20, 5]]",
        "hole_circles = [[20, 20, 5], [20, 20, 5]]",
    ];
    for holes in rows {
        assert_touch_refused(&inline(&format!("{R60}, {holes}")), &none())?;
    }
    Ok(())
}

#[test]
fn hole_with_a_small_gap_has_the_exact_volume() -> TestResult {
    for gap in [0.001, 0.000_001] {
        let params = format!(
            "{R60}, hole_polygons = [[[{gap:.9}, 10], [10, 10], [10, 20], [{gap:.9}, 20]]]"
        );
        assert_volume(
            &inline(&params),
            &none(),
            (2400.0 - (10.0 - gap) * 10.0) * 10.0,
        )?;
    }
    let below_coarse_tolerance = format!(
        "{R60}, hole_polygons = [[[0.00000005, 10], [10, 10], [10, 20], [0.00000005, 20]]]"
    );
    volume(&inline(&below_coarse_tolerance), &none())?;
    for center in ["5.001", "5.000001"] {
        let params = format!("{R60}, hole_circles = [[{center}, 20, 5]]");
        assert_volume(&inline(&params), &none(), (2400.0 - PI * 25.0) * 10.0)?;
        let sketch = drawn(&rect60(), &[([center.parse()?, 20.0], 5.0)])?;
        assert_volume(&drawn_extrude(), &map(sketch), (2400.0 - PI * 25.0) * 10.0)?;
    }
    Ok(())
}

#[test]
fn holes_without_contact_keep_their_volume() -> TestResult {
    assert_volume(
        &inline(&format!(
            "{R60}, hole_circles = [[30, 20, 10], [30, 20, 5]]"
        )),
        &none(),
        20_858.407_346_410_207,
    )?;
    assert_volume(
        &inline(&format!("{R60}, hole_circles = [[80, 20, 5]]")),
        &none(),
        24_000.0,
    )?;
    let nested = drawn(&rect60(), &[([30.0, 20.0], 10.0), ([30.0, 20.0], 5.0)])?;
    assert_volume(&drawn_extrude(), &map(nested), 20_858.407_346_410_207)?;
    let twice = drawn(&[], &[([0.0, 0.0], 10.0), ([0.0, 0.0], 10.0)])?;
    assert_volume(&drawn_extrude(), &map(twice), 1000.0 * PI)?;
    let mut helper = drawn(&[], &[([0.0, 0.0], 10.0)])?;
    for (a, b) in diamond() {
        helper.add_line(a, b, true, true)?;
    }
    assert_volume(&drawn_extrude(), &map(helper), 1000.0 * PI)?;
    let outline_twice = drawn(&[rect60(), rect60()].concat(), &[])?;
    assert_volume(&drawn_extrude(), &map(outline_twice), 24_000.0)
}

#[test]
fn drawn_circle_with_touching_diamond_is_refused_for_every_region() -> TestResult {
    let sketch = map(drawn(&diamond(), &[([0.0, 0.0], 10.0)])?);
    for region in 0..5 {
        let params = format!("sketch = \"S\", distance = 10, region_index = {region}");
        assert_touch_refused(&feature("extrude", &params), &sketch)?;
    }
    assert_eq!(extract_profiles(&sketch["S"])?.len(), 5);
    Ok(())
}

#[test]
fn drawn_holes_that_share_points_or_edges_are_refused() -> TestResult {
    let outer = square(0.0, 0.0, 40.0);
    let midpoints = ring(&[[20.0, 0.0], [40.0, 20.0], [20.0, 40.0], [0.0, 20.0]]);
    let corner = ring(&[[0.0, 0.0], [30.0, 10.0], [10.0, 30.0]]);
    let three_corners = ring(&[[0.0, 0.0], [40.0, 0.0], [20.0, 40.0]]);
    let notch = square(0.0, 10.0, 10.0);
    let corner_notch = square(0.0, 0.0, 10.0);
    for inner in [midpoints, corner, three_corners, notch, corner_notch] {
        let lines = [outer.clone(), inner].concat();
        assert_touch_refused(&drawn_extrude(), &map(drawn(&lines, &[])?))?;
    }
    let adjacent = [rect60(), square(10.0, 10.0, 10.0), square(20.0, 20.0, 10.0)].concat();
    assert_touch_refused(&drawn_extrude(), &map(drawn(&adjacent, &[])?))?;
    let circles = drawn(&rect60(), &[([30.0, 20.0], 10.0), ([35.0, 20.0], 5.0)])?;
    assert_touch_refused(&drawn_extrude(), &map(circles))?;
    let tangent = drawn(&[], &[([0.0, 0.0], 10.0), ([5.0, 0.0], 5.0)])?;
    assert_touch_refused(&drawn_extrude(), &map(tangent))
}

#[test]
fn drawn_corner_touch_is_refused_in_any_draw_order() -> TestResult {
    let outer = square(0.0, 0.0, 40.0);
    let inner = ring(&[[0.0, 0.0], [30.0, 10.0], [10.0, 30.0]]);
    let flip = |(a, b): ([f64; 2], [f64; 2])| (b, a);
    let mixed = [
        outer[0],
        flip(inner[0]),
        outer[1],
        inner[1],
        flip(outer[2]),
        flip(inner[2]),
        outer[3],
    ];
    assert_touch_refused(&drawn_extrude(), &map(drawn(&mixed, &[])?))
}

#[test]
fn drawn_slot_ellipse_polygon_and_arc_holes_that_touch_are_refused() -> TestResult {
    let mut slot = drawn(&rect60(), &[])?;
    slot.add_slot([10.0, 5.0], [30.0, 5.0], 5.0, true, false)?;
    let mut ellipse = drawn(&rect60(), &[])?;
    ellipse.add_ellipse([30.0, 20.0], [60.0, 20.0], 10.0, true, false)?;
    let mut polygon = drawn(&rect60(), &[])?;
    polygon.add_polygon([30.0, 20.0], 20.0, 4, 0.0, true, false)?;
    let mut arc = drawn(&rect60(), &[])?;
    arc.add_line([10.0, 30.0], [10.0, 10.0], true, false)?;
    arc.add_arc([10.0, 20.0], 10.0, PI / 2.0, PI, true, false)?;
    for sketch in [slot, ellipse, polygon, arc] {
        assert_touch_refused(&drawn_extrude(), &map(sketch))?;
    }
    Ok(())
}

#[test]
fn other_solid_features_refuse_the_touching_hole() -> TestResult {
    let diamond_at_30 = ring(&[[40.0, 0.0], [30.0, 10.0], [20.0, 0.0], [30.0, -10.0]]);
    let sketch = map(drawn(&diamond_at_30, &[([30.0, 0.0], 10.0)])?);
    assert_touch_refused(
        &feature(
            "revolve",
            "radius = 10, center = [30, 0], hole_polygons = [[[40, 0], [30, 10], [20, 0], [30, -10]]], axis_dir = [0, 1, 0]",
        ),
        &none(),
    )?;
    let spine = "spine_points = [[30, 0, 0], [30, 0, 20]]";
    for (kind, params) in [
        (
            "revolve",
            "sketch = \"S\", axis_dir = [0, 1, 0]".to_string(),
        ),
        ("nurbs_sweep", format!("profile_sketch = \"S\", {spine}")),
        ("nurbs_loft", "section_sketches = \"S, S\"".to_string()),
        (
            "extrude",
            "sketch = \"S\", distance = 10, thin_wall = 1".to_string(),
        ),
    ] {
        assert_touch_refused(&feature(kind, &params), &sketch)?;
    }
    Ok(())
}

#[test]
fn drawn_shapes_that_are_not_holes_still_build() -> TestResult {
    let rect = |x0: f64, y0: f64, x1: f64, y1: f64| ring(&[[x0, y0], [x1, y0], [x1, y1], [x0, y1]]);
    let side_by_side = [square(0.0, 0.0, 10.0), square(10.0, 0.0, 10.0)].concat();
    let corner_to_corner = [
        square(0.0, 0.0, 10.0),
        ring(&[[10.0, 10.0], [20.0, 10.0], [10.0, 20.0]]),
    ]
    .concat();
    let crossing = [rect(0.0, 0.0, 20.0, 10.0), rect(5.0, 0.0, 15.0, 15.0)].concat();
    let overlap = [square(0.0, 0.0, 10.0), square(5.0, 5.0, 10.0)].concat();
    for lines in [side_by_side, corner_to_corner, crossing, overlap] {
        volume(&drawn_extrude(), &map(drawn(&lines, &[])?))?;
    }
    let split = [
        rect(0.0, 0.0, 20.0, 10.0),
        vec![([10.0, 0.0], [10.0, 10.0])],
    ]
    .concat();
    assert_volume(&drawn_extrude(), &map(drawn(&split, &[])?), 1000.0)?;
    let open_notch = [
        rect60(),
        vec![
            ([0.0, 10.0], [10.0, 10.0]),
            ([10.0, 10.0], [10.0, 20.0]),
            ([10.0, 20.0], [0.0, 20.0]),
        ],
    ]
    .concat();
    assert_volume(&drawn_extrude(), &map(drawn(&open_notch, &[])?), 23_000.0)?;
    let diagonal = [rect60(), vec![([0.0, 0.0], [60.0, 40.0])]].concat();
    assert_volume(&drawn_extrude(), &map(drawn(&diagonal, &[])?), 12_000.0)
}

#[test]
fn many_separate_holes_still_build() -> TestResult {
    let circles: Vec<_> = (0..20)
        .flat_map(|i| {
            (0..20).map(move |j| ([2.0 + 1.5 * f64::from(i), 2.0 + 1.5 * f64::from(j)], 0.5))
        })
        .collect();
    let sketch = map(drawn(&rect60(), &circles)?);
    assert_volume(
        &drawn_extrude(),
        &sketch,
        (2400.0 - 400.0 * PI * 0.25) * 10.0,
    )
}

#[test]
fn drawn_outline_with_overshoot_or_tail_still_refuses_the_touching_hole() -> TestResult {
    let overshoot = vec![
        ([-5.0, 0.0], [45.0, 0.0]),
        ([40.0, 0.0], [40.0, 40.0]),
        ([40.0, 40.0], [0.0, 40.0]),
        ([0.0, 40.0], [0.0, 0.0]),
    ];
    let midpoints = ring(&[[20.0, 0.0], [40.0, 20.0], [20.0, 40.0], [0.0, 20.0]]);
    let inscribed = drawn(&overshoot, &[([20.0, 20.0], 20.0)])?;
    assert_touch_refused(&drawn_extrude(), &map(inscribed))?;
    let with_square = [overshoot, midpoints.clone()].concat();
    assert_touch_refused(&drawn_extrude(), &map(drawn(&with_square, &[])?))?;
    let mut tail = square(0.0, 0.0, 40.0);
    tail.insert(2, ([40.0, 40.0], [50.0, 50.0]));
    tail.extend(midpoints);
    assert_touch_refused(&drawn_extrude(), &map(drawn(&tail, &[])?))
}

#[test]
fn drawn_islands_that_touch_only_each_other_still_build() -> TestResult {
    let expected = (2400.0 - PI * 225.0) * 10.0;
    for centers in [[25.0, 35.0], [27.0, 33.0]] {
        let circles = [
            ([30.0, 20.0], 15.0),
            ([centers[0], 20.0], 5.0),
            ([centers[1], 20.0], 5.0),
        ];
        assert_volume(
            &drawn_extrude(),
            &map(drawn(&rect60(), &circles)?),
            expected,
        )?;
    }
    for second in [square(30.0, 15.0, 8.0), square(30.0, 23.0, 8.0)] {
        let lines = [rect60(), square(22.0, 15.0, 8.0), second].concat();
        let sketch = drawn(&lines, &[([30.0, 20.0], 15.0)])?;
        assert_volume(&drawn_extrude(), &map(sketch), expected)?;
    }
    Ok(())
}

#[test]
fn outline_with_a_very_short_edge_still_builds() -> TestResult {
    let lines = ring(&[
        [0.0, 0.0],
        [60.0, 0.0],
        [60.0, 40.0],
        [0.000_000_025, 40.0],
        [0.0, 40.0],
    ]);
    assert_volume(&drawn_extrude(), &map(drawn(&lines, &[])?), 24_000.0)
}

#[test]
fn hole_in_an_outline_that_overshoots_onto_another_shape_is_refused() -> TestResult {
    let outline = vec![
        ([0.0, 0.0], [60.0, 0.0]),
        ([40.0, 0.0], [40.0, 40.0]),
        ([40.0, 40.0], [0.0, 40.0]),
        ([0.0, 40.0], [0.0, 0.0]),
    ];
    let beyond = drawn(&outline, &[([20.0, 20.0], 20.0), ([65.0, 0.0], 5.0)])?;
    assert_touch_refused(&drawn_extrude(), &map(beyond))?;
    let mut long = outline.clone();
    long[0] = ([-5.0, 0.0], [75.0, 0.0]);
    long.extend([
        ([60.0, 0.0], [60.0, 10.0]),
        ([60.0, 10.0], [70.0, 10.0]),
        ([70.0, 10.0], [70.0, 0.0]),
    ]);
    assert_touch_refused(
        &drawn_extrude(),
        &map(drawn(&long, &[([20.0, 20.0], 20.0)])?),
    )?;
    let midpoints = ring(&[[20.0, 0.0], [40.0, 20.0], [20.0, 40.0], [0.0, 20.0]]);
    let with_square = [outline, midpoints].concat();
    assert_touch_refused(
        &drawn_extrude(),
        &map(drawn(&with_square, &[([65.0, 0.0], 5.0)])?),
    )
}

#[test]
fn a_hole_drawn_twice_still_builds() -> TestResult {
    let hole = square(10.0, 10.0, 10.0);
    let twice = [rect60(), hole.clone(), hole.clone()].concat();
    assert_volume(&drawn_extrude(), &map(drawn(&twice, &[])?), 23_000.0)?;
    let both_twice = [rect60(), rect60(), hole.clone(), hole].concat();
    assert_volume(&drawn_extrude(), &map(drawn(&both_twice, &[])?), 23_000.0)
}

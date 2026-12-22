use super::support::*;
use calibr::cam::{BrepPocketFeature, extract_brep_machining_features};
use calibr::features::{EvaluatorConfig, PartEvaluation, evaluate_document};
use std::collections::BTreeMap;

const HEADER: &str = "calibr 1\nunits mm\nlifecycle in_work\n\nbody 1 \"P\"\n\n";

fn block(id: u32, origin: [f64; 3], size: [f64; 3]) -> String {
    let deps = match id {
        1 => String::new(),
        _ => format!(" deps={}", id - 1),
    };
    let ([x, y, z], [w, d, h]) = (origin, size);
    format!(
        "feature {id} box \"b{id}\" body=1{deps} {{\n    origin = [{x} mm, {y} mm, {z} mm]\n    width = {w} mm\n    depth = {d} mm\n    height = {h} mm\n}}\n\n"
    )
}

fn cut(plane: &str, distance: f64) -> String {
    format!(
        "feature 2 cut \"c\" body=1 deps=1 {{\n    plane = \"{plane}\"\n    origin_uv = [10 mm, 10 mm]\n    width = 20 mm\n    height = 20 mm\n    distance = {distance} mm\n}}\n"
    )
}

fn evaluate(body: &str) -> Result<PartEvaluation, Box<dyn std::error::Error>> {
    let doc = CstDocument::parse(&format!("{HEADER}{body}"))?;
    Ok(evaluate_document(
        &doc,
        None,
        &BTreeMap::new(),
        &EvaluatorConfig::default(),
    )?)
}

fn pockets(body: &str) -> Result<Vec<BrepPocketFeature>, Box<dyn std::error::Error>> {
    let eval = evaluate(body)?;
    let part = eval.bodies.values().next().ok_or("no body")?;
    Ok(extract_brep_machining_features(&part.solid.model, part.solid.solid)?.pockets)
}

fn depths(found: &[BrepPocketFeature]) -> Vec<(f64, f64)> {
    found.iter().map(|p| (p.top_z_mm, p.bottom_z_mm)).collect()
}

fn walled_boss() -> String {
    [
        block(1, [0.0, 0.0, 0.0], [40.0, 40.0, 5.0]),
        block(2, [0.0, 0.0, 5.0], [40.0, 8.0, 5.0]),
        block(3, [0.0, 32.0, 5.0], [40.0, 8.0, 5.0]),
        block(4, [0.0, 8.0, 5.0], [8.0, 24.0, 5.0]),
        block(5, [32.0, 8.0, 5.0], [8.0, 24.0, 5.0]),
        block(6, [16.0, 16.0, 5.0], [8.0, 8.0, 5.0]),
    ]
    .concat()
}

#[test]
fn blind_pocket_is_reported_once_and_stops_at_its_floor() -> TestResult {
    let body = block(1, [0.0, 0.0, 0.0], [40.0, 40.0, 10.0]) + &cut("xy@5 mm", 5.0);
    assert_eq!(depths(&pockets(&body)?), [(10.0, 5.0)]);
    Ok(())
}

#[test]
fn through_pocket_reaches_the_part_bottom() -> TestResult {
    let body = block(1, [0.0, 0.0, 0.0], [40.0, 40.0, 10.0]) + &cut("xy", 10.0);
    assert_eq!(depths(&pockets(&body)?), [(10.0, 0.0)]);
    Ok(())
}

#[test]
fn boss_on_a_plate_is_not_a_pocket() -> TestResult {
    let body = block(1, [0.0, 0.0, 0.0], [40.0, 40.0, 5.0])
        + &block(2, [16.0, 16.0, 5.0], [8.0, 8.0, 5.0]);
    assert_eq!(depths(&pockets(&body)?), []);
    Ok(())
}

#[test]
fn boss_in_a_pocket_makes_adaptive_clearing_refuse_it() -> TestResult {
    let found = pockets(&walled_boss())?;
    assert_eq!(depths(&found), [(10.0, 5.0)]);
    assert!(found[0].obstructed);

    let result = crate::compute_cam_for_eval(
        &evaluate(&walled_boss())?,
        Some(3.0),
        Some(2.0),
        Some(500.0),
        None,
    );
    assert!(result.is_err_and(|err| err.to_string().contains("above its floor")));
    Ok(())
}

fn side_cut(points: &str) -> String {
    format!(
        "feature 2 cut \"c\" body=1 deps=1 {{\n    plane = \"xz@30 mm\"\n    points = [{points}]\n    distance = 20 mm\n}}\n"
    )
}

#[test]
fn walls_that_a_straight_tool_would_cut_are_refused() -> TestResult {
    let tapered = "(14 mm, -1 mm), (26 mm, -1 mm), (30 mm, 11 mm), (10 mm, 11 mm)";
    let dovetail = "(10 mm, 5 mm), (30 mm, 5 mm), (26 mm, 11 mm), (14 mm, 11 mm)";
    for points in [tapered, dovetail] {
        let body = block(1, [0.0, 0.0, 0.0], [40.0, 40.0, 10.0]) + &side_cut(points);
        let result =
            crate::compute_cam_for_eval(&evaluate(&body)?, Some(3.0), Some(2.0), Some(500.0), None);
        assert!(
            result.is_err_and(|err| err.to_string().contains("above its floor")),
            "{points}"
        );
    }
    Ok(())
}

fn rect_cut(id: u32, plane: &str, origin: [f64; 2], size: [f64; 2], distance: f64) -> String {
    let ([u, v], [w, h]) = (origin, size);
    format!(
        "feature {id} cut \"c{id}\" body=1 deps={} {{\n    plane = \"{plane}\"\n    origin_uv = [{u} mm, {v} mm]\n    width = {w} mm\n    height = {h} mm\n    distance = {distance} mm\n}}\n",
        id - 1
    )
}

fn plate() -> String {
    block(1, [0.0, 0.0, 0.0], [40.0, 40.0, 10.0])
}

fn cam(body: &str) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    Ok(crate::compute_cam_for_eval(
        &evaluate(body)?,
        Some(3.0),
        Some(2.0),
        Some(500.0),
        None,
    )?)
}

#[test]
fn pockets_with_material_above_their_floor_are_refused() -> TestResult {
    let ledge = plate()
        + &rect_cut(2, "xy", [10.0, 10.0], [10.0, 20.0], 10.0)
        + &rect_cut(3, "xy@5 mm", [20.0, 10.0], [10.0, 20.0], 5.0);
    let rib = plate()
        + &rect_cut(2, "xy", [10.0, 10.0], [20.0, 20.0], 10.0)
        + &block(3, [10.0, 18.0, 0.0], [20.0, 4.0, 3.0]);
    let roofed = plate() + &side_cut("(10 mm, 3 mm), (30 mm, 3 mm), (30 mm, 7 mm), (10 mm, 7 mm)");
    let t_slot = plate()
        + &side_cut(
            "(10 mm, 3 mm), (30 mm, 3 mm), (30 mm, 7 mm), (24 mm, 7 mm), (24 mm, 11 mm), (16 mm, 11 mm), (16 mm, 7 mm), (10 mm, 7 mm)",
        );
    let boss_in_recess = plate()
        + &rect_cut(2, "xy@5 mm", [10.0, 10.0], [20.0, 20.0], 5.0)
        + &rect_cut(3, "xy", [14.0, 14.0], [12.0, 12.0], 5.0)
        + &block(4, [13.0, 19.0, 0.0], [9.0, 2.0, 1.0])
        + &block(5, [18.0, 18.0, 0.0], [4.0, 4.0, 10.0]);
    for (name, body) in [
        ("ledge", ledge),
        ("rib", rib),
        ("roofed", roofed),
        ("t_slot", t_slot),
        ("boss_in_recess", boss_in_recess),
    ] {
        let result = cam(&body);
        assert!(result.is_err(), "{name}: {:?}", pockets(&body)?);
    }
    Ok(())
}

#[test]
fn open_stepped_pockets_are_still_machined() -> TestResult {
    let counterbore = plate()
        + &rect_cut(2, "xy@5 mm", [10.0, 10.0], [20.0, 20.0], 5.0)
        + &rect_cut(3, "xy", [14.0, 14.0], [12.0, 12.0], 5.0);
    let two_pockets = plate()
        + &rect_cut(2, "xy@5 mm", [4.0, 10.0], [12.0, 20.0], 5.0)
        + &rect_cut(3, "xy@5 mm", [24.0, 10.0], [12.0, 20.0], 5.0);
    for (name, body) in [("counterbore", counterbore), ("two_pockets", two_pockets)] {
        let data = cam(&body).map_err(|err| format!("{name}: {err}"))?;
        assert_eq!(data["pocket_count"].as_u64(), Some(2), "{name}");
        assert!(data["operation_count"].as_u64() >= Some(3), "{name}");
    }
    Ok(())
}

fn sd(p: [f64; 2], o: &[[f64; 2]]) -> f64 {
    let n = o.len();
    let (mut d, mut inside) = (f64::INFINITY, false);
    for i in 0..n {
        let (a, b) = (o[i], o[(i + 1) % n]);
        let e = [b[0] - a[0], b[1] - a[1]];
        let t = (((p[0] - a[0]) * e[0] + (p[1] - a[1]) * e[1]) / (e[0] * e[0] + e[1] * e[1])).clamp(0.0, 1.0);
        d = d.min((p[0] - a[0] - t * e[0]).hypot(p[1] - a[1] - t * e[1]));
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * e[0] {
            inside = !inside;
        }
    }
    if inside { d } else { -d }
}

fn gouge(p: &BrepPocketFeature, tool_d: f64) -> String {
    use calibr::cam::*;
    let tool = ToolSpec::flat_endmill(1, tool_d, 30.0, 12000.0, 500.0, 200.0);
    let op = generate_adaptive_pocket(&tool, &AdaptivePocketConfig {
        name: "p".into(), boundary_xy: p.boundary_xy.clone(), top_z_mm: p.top_z_mm, bottom_z_mm: p.bottom_z_mm,
        safe_z_mm: p.top_z_mm + 10.0, stepover_mm: (tool_d * 0.45).max(0.25).min(tool_d), stepdown_mm: 2.0,
        stock_to_leave_mm: 0.1, trochoidal_pitch_mm: None });
    let op = match op { Ok(o) => o, Err(e) => return format!("gen err {e}") };
    let mut prev: Option<[f64; 3]> = None;
    let mut worst = (f64::NEG_INFINITY, [0.0; 3]);
    for m in &op.moves {
        let t = m.target();
        if let Some(a) = prev && !matches!(m, ToolMove::Rapid { .. }) {
            for k in 0..=200 {
                let f = f64::from(k) / 200.0;
                let q = [a[0] + f * (t[0] - a[0]), a[1] + f * (t[1] - a[1]), a[2] + f * (t[2] - a[2])];
                if q[2] < p.top_z_mm - 1e-6 {
                    let g = tool_d / 2.0 - sd([q[0], q[1]], &p.boundary_xy);
                    if g > worst.0 { worst = (g, q); }
                }
            }
        }
        prev = Some(t);
    }
    format!("worst gouge beyond outline {:.3} mm at {:?}", worst.0, worst.1)
}

fn pcut(id: u32, plane: &str, points: &str, distance: f64) -> String {
    format!("feature {id} cut \"c{id}\" body=1 deps={} {{\n    plane = \"{plane}\"\n    points = [{points}]\n    distance = {distance} mm\n}}\n", id - 1)
}
fn circ(id: u32, plane: &str, c: [f64; 2], r: f64, distance: f64) -> String {
    format!("feature {id} cut \"c{id}\" body=1 deps={} {{\n    plane = \"{plane}\"\n    center_uv = [{} mm, {} mm]\n    radius = {r} mm\n    distance = {distance} mm\n}}\n", id - 1, c[0], c[1])
}

fn report(name: &str, body: &str, tool_d: f64) {
    println!("=== {name}");
    match evaluate(body) {
        Err(e) => println!("eval err {e}"),
        Ok(ev) => {
            println!("bodies {}", ev.bodies.len());
            match pockets(body) {
                Err(e) => println!("pocket err {e}"),
                Ok(ps) => for p in &ps {
                    let pts: Vec<_> = p.boundary_xy.iter().take(8).collect();
                    println!("  z {}->{} obstructed {} n={} {:?}", p.top_z_mm, p.bottom_z_mm, p.obstructed, p.boundary_xy.len(), pts);
                    if !p.obstructed { println!("  {}", gouge(p, tool_d)); }
                }
            }
            match crate::compute_cam_for_eval(&ev, Some(tool_d), Some(2.0), Some(500.0), None) {
                Ok(d) => println!("  cam ok pockets {} ops {}", d["pocket_count"], d["operation_count"]),
                Err(e) => println!("  cam err {e}"),
            }
        }
    }
}

#[test]
fn zz_probe() {
    let pl = || block(1, [0.0, 0.0, 0.0], [60.0, 60.0, 10.0]);
    let pocket = || pl() + &rect_cut(2, "xy@5 mm", [10.0, 10.0], [40.0, 40.0], 5.0);
    report("body2 boss", &(pocket() + "feature 3 box \"o\" body=2 {\n    origin = [25 mm, 25 mm, 5 mm]\n    width = 8 mm\n    depth = 8 mm\n    height = 5 mm\n}\n\n"), 3.0);
    report("floating same body", &(pocket() + &block(3, [25.0, 25.0, 7.0], [8.0, 8.0, 2.0])), 3.0);
    for t in [0.08, 0.2] {
        report(&format!("rib {t}"), &(pocket() + &block(3, [10.0, 30.0, 5.0], [40.0, t, 4.0])), 3.0);
    }
    report("tiny boss", &(pocket() + &block(3, [30.0, 30.0, 5.0], [0.03, 0.03, 4.0])), 3.0);
    report("L", &(pl() + &pcut(2, "xy@5 mm", "(5 mm,5 mm),(55 mm,5 mm),(55 mm,15 mm),(15 mm,15 mm),(15 mm,55 mm),(5 mm,55 mm)", 5.0)), 3.0);
    report("U", &(pl() + &pcut(2, "xy@5 mm", "(5 mm,5 mm),(55 mm,5 mm),(55 mm,55 mm),(45 mm,55 mm),(45 mm,15 mm),(15 mm,15 mm),(15 mm,55 mm),(5 mm,55 mm)", 5.0)), 3.0);
    report("dumbbell", &(pl() + &pcut(2, "xy@5 mm", "(5 mm,10 mm),(25 mm,10 mm),(25 mm,29 mm),(35 mm,29 mm),(35 mm,10 mm),(55 mm,10 mm),(55 mm,50 mm),(35 mm,50 mm),(35 mm,31 mm),(25 mm,31 mm),(25 mm,50 mm),(5 mm,50 mm)", 5.0)), 6.0);
    report("notched", &(pl() + &pcut(2, "xy@5 mm", "(10 mm,10 mm),(50 mm,10 mm),(50 mm,50 mm),(31 mm,50 mm),(30 mm,15 mm),(29 mm,50 mm),(10 mm,50 mm)", 5.0)), 6.0);
    report("corner L step", &(block(1,[0.0,0.0,0.0],[60.0,60.0,5.0]) + &block(2,[20.0,20.0,5.0],[40.0,40.0,5.0])), 3.0);
    report("edge step", &(pl() + &rect_cut(2, "xy@5 mm", [0.0, 0.0], [20.0, 60.0], 5.0)), 3.0);
    for r in [3.0, 10.0, 25.0] {
        report(&format!("circle r{r}"), &(pl() + &circ(2, "xy@5 mm", [30.0, 30.0], r, 5.0)), 3.0);
    }
    report("circle through-floor hole", &(pocket() + &circ(3, "xy", [30.0, 30.0], 5.0, 5.0)), 3.0);
    for r in [50.0, 200.0, 800.0] {
        report(&format!("big circle r{r}"), &(block(1,[0.0,0.0,0.0],[2.0*r+20.0,2.0*r+20.0,10.0]) + &circ(2, "xy@5 mm", [r+10.0, r+10.0], r, 5.0)), 6.0);
    }
    report("cyl boss", &(pocket() + "feature 3 cylinder \"cy\" body=1 deps=2 {\n    origin = [30 mm, 30 mm, 5 mm]\n    radius = 5 mm\n    height = 5 mm\n}\n\n"), 3.0);
}

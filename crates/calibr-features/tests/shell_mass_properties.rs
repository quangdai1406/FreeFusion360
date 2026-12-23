//! Shelled cylinder and box mass properties against closed-form volumes and centroids.

use std::collections::BTreeMap;
use std::f64::consts::PI;

use calibr_features::{EvaluatorConfig, evaluate_document};
use calibr_model::CstDocument;

const VOL_REL_TOL: f64 = 1e-4;
const CENTROID_TOL_MM: f64 = 1e-3;

struct Case {
    label: String,
    src: String,
    exact_volume: f64,
    exact_centroid: [f64; 3],
}

fn document(feature_src: &str) -> String {
    format!("calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Part\"\n{feature_src}")
}

fn shelled_cylinder(radius: f64, height: f64, thickness: f64, open_top: bool) -> Case {
    let r_in = radius - thickness;
    let (exact_volume, exact_z, kind) = if open_top {
        let cavity = PI * r_in * r_in * (height - thickness);
        let v = PI * radius * radius * height - cavity;
        let cavity_z = (thickness + height) / 2.0;
        let z = (PI * radius * radius * height * height / 2.0 - cavity * cavity_z) / v;
        (v, z, "open")
    } else {
        let cavity = PI * r_in * r_in * (height - 2.0 * thickness);
        let v = PI * radius * radius * height - cavity;
        (v, height / 2.0, "closed")
    };
    let open = if open_top {
        "    open_faces = [1:1:cap_end]\n"
    } else {
        ""
    };
    let feature_src = format!(
        "feature 1 cylinder \"C\" body=1 {{\n    radius = {radius} mm\n    height = {height} mm\n}}\n\
         feature 2 shell \"S\" body=1 deps=1 {{\n    thickness = {thickness} mm\n{open}}}\n"
    );
    Case {
        label: format!("cyl R{radius} H{height} t{thickness} {kind}"),
        src: document(&feature_src),
        exact_volume,
        exact_centroid: [0.0, 0.0, exact_z],
    }
}

fn shelled_box(a: f64, b: f64, c: f64, thickness: f64, open_top: bool) -> Case {
    let (ia, ib) = (a - 2.0 * thickness, b - 2.0 * thickness);
    let (exact_volume, exact_z, kind) = if open_top {
        let cavity = ia * ib * (c - thickness);
        let v = a * b * c - cavity;
        let cavity_z = (thickness + c) / 2.0;
        let z = (a * b * c * c / 2.0 - cavity * cavity_z) / v;
        (v, z, "open")
    } else {
        let cavity = ia * ib * (c - 2.0 * thickness);
        (a * b * c - cavity, c / 2.0, "closed")
    };
    let open = if open_top {
        "    open_faces = [1:1:cap_end]\n"
    } else {
        ""
    };
    let feature_src = format!(
        "feature 1 box \"B\" body=1 {{\n    width = {a} mm\n    depth = {b} mm\n    height = {c} mm\n}}\n\
         feature 2 shell \"S\" body=1 deps=1 {{\n    thickness = {thickness} mm\n{open}}}\n"
    );
    Case {
        label: format!("box {a}x{b}x{c} t{thickness} {kind}"),
        src: document(&feature_src),
        exact_volume,
        exact_centroid: [a / 2.0, b / 2.0, exact_z],
    }
}

fn evaluate_volume(case: &Case) -> Result<f64, String> {
    let doc = CstDocument::parse(&case.src).map_err(|e| format!("{}: parse {e}", case.label))?;
    let eval = evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())
        .map_err(|e| format!("{}: evaluate {e}", case.label))?;
    let body = eval
        .bodies
        .values()
        .next()
        .ok_or_else(|| format!("{}: no body", case.label))?;
    Ok(body.mass.volume)
}

fn check_case(case: &Case) -> Result<(), String> {
    let doc = CstDocument::parse(&case.src).map_err(|e| format!("{}: parse {e}", case.label))?;
    let eval = evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())
        .map_err(|e| format!("{}: evaluate {e}", case.label))?;
    let body = eval
        .bodies
        .values()
        .next()
        .ok_or_else(|| format!("{}: no body", case.label))?;
    let mp = &body.mass;
    let rel = (mp.volume - case.exact_volume).abs() / case.exact_volume;
    if rel > VOL_REL_TOL {
        return Err(format!(
            "{}: volume {:.4} expected {:.4} (rel err {rel:.2e})",
            case.label, mp.volume, case.exact_volume
        ));
    }
    for axis in 0..3 {
        let err = (mp.centroid[axis] - case.exact_centroid[axis]).abs();
        if err > CENTROID_TOL_MM {
            return Err(format!(
                "{}: centroid[{axis}] {:.4} expected {:.4}",
                case.label, mp.centroid[axis], case.exact_centroid[axis]
            ));
        }
    }
    Ok(())
}

fn run_cases(cases: &[Case]) {
    let failures: Vec<String> = cases.iter().filter_map(|c| check_case(c).err()).collect();
    assert!(
        failures.is_empty(),
        "{} of {} cases failed:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

#[test]
fn shelled_cylinder_closed_volume_and_centroid() {
    let cases = [
        shelled_cylinder(2.0, 10.0, 1.0, false),
        shelled_cylinder(5.0, 10.0, 1.0, false),
        shelled_cylinder(5.0, 10.0, 2.0, false),
        shelled_cylinder(5.0, 20.0, 1.0, false),
        shelled_cylinder(10.0, 10.0, 2.0, false),
        shelled_cylinder(10.0, 20.0, 2.0, false),
    ];
    run_cases(&cases);
}

#[test]
fn shelled_cylinder_open_end_volume_and_centroid() {
    let cases = [
        shelled_cylinder(2.0, 10.0, 1.0, true),
        shelled_cylinder(5.0, 10.0, 1.0, true),
        shelled_cylinder(5.0, 10.0, 2.0, true),
        shelled_cylinder(10.0, 20.0, 2.0, true),
    ];
    run_cases(&cases);
}

#[test]
fn shelled_cylinder_sizes_cadr_rejects_fail_loudly() {
    let cases = [
        shelled_holed_cylinder(12.0, 12.0, 4.0, 0.5),
        shelled_holed_cylinder(12.0, 12.0, 4.0, 1.0),
        shelled_cylinder(5.0, 10.0, 0.5, false),
        shelled_cylinder(10.0, 10.0, 1.0, false),
        shelled_cylinder(10.0, 20.0, 1.0, false),
        shelled_cylinder(5.0, 20.0, 1.0, true),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|c| match evaluate_volume(c) {
            Ok(v) if (v - c.exact_volume).abs() / c.exact_volume <= VOL_REL_TOL => None,
            Ok(v) => Some(format!("{}: silent volume {v:.4}", c.label)),
            Err(_) => None,
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "silently wrong results:\n{}",
        wrong.join("\n")
    );
}

#[test]
fn shelled_box_control_volume_and_centroid() {
    let cases = [
        shelled_box(80.0, 40.0, 12.0, 1.0, false),
        shelled_box(80.0, 40.0, 12.0, 1.0, true),
    ];
    run_cases(&cases);
}

#[test]
fn offset_solid_cylinder_volume_and_centroid() {
    let mut cases = Vec::new();
    for (radius, height, distance) in [(5.0, 10.0, 1.0), (2.0, 10.0, 0.5), (10.0, 20.0, 2.0)] {
        let r_out = radius + distance;
        let h_out = height + 2.0 * distance;
        let feature_src = format!(
            "feature 1 cylinder \"C\" body=1 {{\n    radius = {radius} mm\n    height = {height} mm\n}}\n\
             feature 2 offset_solid \"G\" body=1 deps=1 {{\n    distance = {distance} mm\n}}\n"
        );
        cases.push(Case {
            label: format!("offset cyl R{radius} H{height} d{distance}"),
            src: document(&feature_src),
            exact_volume: PI * r_out * r_out * h_out,
            exact_centroid: [0.0, 0.0, height / 2.0],
        });
    }
    run_cases(&cases);
}

fn holed_cylinder_source(radius: f64, height: f64, hole_radius: f64) -> String {
    let dia = 2.0 * hole_radius;
    format!(
        "feature 1 cylinder \"C\" body=1 {{\n    radius = {radius} mm\n    height = {height} mm\n}}\n\
         feature 2 hole \"H\" body=1 deps=1 {{\n    on_face = face:1:0:cap_end:0\n    diameter = {dia} mm\n    depth = through\n}}\n"
    )
}

fn shelled_holed_cylinder(radius: f64, height: f64, hole_radius: f64, thickness: f64) -> Case {
    let cavity_outer = (radius - thickness).powi(2) - (hole_radius + thickness).powi(2);
    let exact_volume = PI * radius * radius * height
        - PI * hole_radius * hole_radius * height
        - PI * (height - 2.0 * thickness) * cavity_outer;
    let feature_src = format!(
        "{}feature 3 shell \"S\" body=1 deps=2 {{\n    thickness = {thickness} mm\n}}\n",
        holed_cylinder_source(radius, height, hole_radius)
    );
    Case {
        label: format!("shelled holed cyl R{radius} H{height} r{hole_radius} t{thickness}"),
        src: document(&feature_src),
        exact_volume,
        exact_centroid: [0.0, 0.0, height / 2.0],
    }
}

#[test]
fn shelled_holed_cylinder_volume_and_centroid() {
    let cases = [
        shelled_holed_cylinder(12.0, 12.0, 4.0, 2.0),
        shelled_holed_cylinder(10.0, 10.0, 3.0, 1.0),
    ];
    run_cases(&cases);
}

#[test]
fn offset_holed_cylinder_volume_and_centroid() {
    let mut cases = Vec::new();
    let (radius, height, hole_radius) = (12.0_f64, 12.0_f64, 4.0_f64);
    for distance in [1.0, -1.0] {
        let exact_volume = PI
            * (height + 2.0 * distance)
            * ((radius + distance).powi(2) - (hole_radius - distance).powi(2));
        let feature_src = format!(
            "{}feature 3 offset_solid \"G\" body=1 deps=2 {{\n    distance = {distance} mm\n}}\n",
            holed_cylinder_source(radius, height, hole_radius)
        );
        cases.push(Case {
            label: format!("offset holed cyl d{distance}"),
            src: document(&feature_src),
            exact_volume,
            exact_centroid: [0.0, 0.0, height / 2.0],
        });
    }
    run_cases(&cases);
}

#[test]
fn shelled_box_with_boss_volume_and_centroid() {
    let (a, b, c) = (30.0_f64, 30.0_f64, 8.0_f64);
    let (boss_r, boss_h, t) = (8.0_f64, 9.0_f64, 0.5_f64);
    let boss_void_r = boss_r - t;
    let boss_void_h = boss_h;
    let union_vol = a * b * c + PI * boss_r * boss_r * boss_h;
    let union_mz = a * b * c * c / 2.0 + PI * boss_r * boss_r * boss_h * (c + boss_h / 2.0);
    let void_box_vol = (a - 2.0 * t) * (b - 2.0 * t) * (c - 2.0 * t);
    let void_box_mz = void_box_vol * c / 2.0;
    let void_boss_vol = PI * boss_void_r * boss_void_r * boss_void_h;
    let void_boss_mz = void_boss_vol * (c - t + boss_void_h / 2.0);
    let exact_volume = union_vol - (void_box_vol + void_boss_vol);
    let exact_z = (union_mz - (void_box_mz + void_boss_mz)) / exact_volume;
    let feature_src = format!(
        "body 2 \"Boss\"\n\
         feature 1 box \"B\" body=1 {{\n    width = {a} mm\n    depth = {b} mm\n    height = {c} mm\n}}\n\
         feature 2 cylinder \"Boss\" body=2 {{\n    radius = {boss_r} mm\n    height = {boss_h} mm\n    plane = xy@{c} mm\n    center = [15 mm, 15 mm]\n}}\n\
         feature 3 boolean \"U\" body=1 deps=1,2 {{\n    op = union\n    target = 1\n    tool = 2\n}}\n\
         feature 4 shell \"S\" body=1 deps=3 {{\n    thickness = {t} mm\n}}\n"
    );
    run_cases(&[Case {
        label: "shelled box with boss".to_string(),
        src: document(&feature_src),
        exact_volume,
        exact_centroid: [15.0, 15.0, exact_z],
    }]);
}

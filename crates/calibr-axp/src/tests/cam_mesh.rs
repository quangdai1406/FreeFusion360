//! CAM output is refused for a solid whose mesh does not match it.

use super::support::*;
use cadr::brep::TessellationLod;
use calibr::cam::{TriangleSurface, extract_brep_machining_features};
use calibr::features::{EvaluatorConfig, PartEvaluation, evaluate_document};
use std::collections::BTreeMap;

const HEAD: &str = "calibr 1\nunits mm\nlifecycle in_work\n";

fn cylinder(id: u32, body: u32, radius: f64, extra: &str) -> String {
    format!(
        "feature {id} cylinder \"c{id}\" body={body} {{\n    radius = {radius} mm\n    height = 40 mm\n{extra}}}\n"
    )
}

fn cross_drilled() -> String {
    format!(
        "body 1 \"P\"\n{}feature 2 hole \"h\" body=1 deps=1 {{\n    entry_point = [-10 mm, 0 mm, 10 mm]\n    direction = +x\n    diameter = 3 mm\n    depth = 40 mm\n}}\n",
        cylinder(1, 1, 10.0, "")
    )
}

fn crossed(op: &str) -> String {
    format!(
        "body 1 \"A\"\nbody 2 \"B\"\n{}{}feature 3 boolean \"x\" body=1 deps=1,2 {{\n    op = {op}\n    tool = 2\n}}\n",
        cylinder(1, 1, 10.0, "    symmetric = true\n"),
        cylinder(2, 2, 5.0, "    plane = xz\n    symmetric = true\n")
    )
}

fn eval(body: &str) -> Result<PartEvaluation, Box<dyn std::error::Error>> {
    let doc = CstDocument::parse(&format!("{HEAD}{body}"))?;
    Ok(evaluate_document(
        &doc,
        None,
        &BTreeMap::new(),
        &EvaluatorConfig::default(),
    )?)
}

#[test]
fn cross_drilled_and_crossed_cylinders_write_no_gcode() -> TestResult {
    let dir = std::env::temp_dir().join(format!("calibr_axp_cam_mesh_{}", std::process::id()));
    let out = dir.join("bad.nc");
    for (name, body) in [
        ("cross-drilled", cross_drilled()),
        ("union", crossed("union")),
        ("subtract", crossed("difference")),
    ] {
        let eval = eval(&body)?;
        let result = crate::compute_cam_for_eval(&eval, None, None, None, Some(&out));
        let Err(err) = result else {
            return Err(format!("{name}: G-code was produced").into());
        };
        let message = err.to_string();
        assert!(message.contains("differ by"), "{name}: {message}");
        assert!(!out.exists(), "{name}");
    }
    Ok(())
}

#[test]
fn a_bad_second_body_is_refused_with_the_good_first_body() -> TestResult {
    let body = format!(
        "body 1 \"Good\"\nbody 2 \"Bad\"\nfeature 1 box \"b\" body=1 {{\n    width = 20 mm\n    depth = 20 mm\n    height = 10 mm\n}}\n{}feature 3 hole \"h\" body=2 deps=2 {{\n    entry_point = [-10 mm, 0 mm, 10 mm]\n    direction = +x\n    diameter = 3 mm\n    depth = 40 mm\n}}\n",
        cylinder(2, 2, 10.0, "")
    );
    let message = cam_refusal(&eval(&body)?, 6.0, 2.0, 800.0)?;
    assert!(message.contains("this part has 2"), "{message}");
    Ok(())
}

fn one(feature: &str) -> String {
    format!("body 1 \"P\"\n{feature}")
}

fn good_parts() -> Vec<(String, String)> {
    let mut parts = Vec::new();
    for size in [0.5, 500.0] {
        let minor = size * 0.25;
        for (name, feature) in [
            (
                "box",
                format!(
                    "box \"f\" body=1 {{\n    width = {size} mm\n    depth = {size} mm\n    height = {size} mm\n}}\n"
                ),
            ),
            (
                "cylinder",
                format!(
                    "cylinder \"f\" body=1 {{\n    radius = {size} mm\n    height = {size} mm\n}}\n"
                ),
            ),
            (
                "sphere",
                format!("sphere \"f\" body=1 {{\n    radius = {size} mm\n}}\n"),
            ),
            (
                "cone",
                format!(
                    "cone \"f\" body=1 {{\n    radius = {size} mm\n    height = {size} mm\n}}\n"
                ),
            ),
            (
                "torus",
                format!(
                    "torus \"f\" body=1 {{\n    major_radius = {size} mm\n    minor_radius = {minor} mm\n}}\n"
                ),
            ),
        ] {
            parts.push((
                format!("{name} {size}"),
                one(&format!("feature 1 {feature}")),
            ));
        }
    }
    let block = "feature 1 box \"b\" body=1 {\n    width = 20 mm\n    depth = 20 mm\n    height = 10 mm\n}\n";
    let tube = cylinder(1, 1, 5.0, "");
    for (name, body) in [
        ("shelled box", format!("{block}feature 2 shell \"s\" body=1 deps=1 {{\n    thickness = 0.05 mm\n}}\n")),
        ("thin tube", format!("{}feature 2 hole \"h\" body=1 deps=1 {{\n    entry_point = [0 mm, 0 mm, 40 mm]\n    direction = -z\n    diameter = 19.6 mm\n    depth = 50 mm\n}}\n", cylinder(1, 1, 10.0, ""))),
        ("small hole", format!("{block}feature 2 hole \"h\" body=1 deps=1 {{\n    entry_point = [10 mm, 10 mm, 10 mm]\n    direction = -z\n    diameter = 1 mm\n    depth = 5 mm\n}}\n")),
        ("fillet", format!("{block}feature 2 fillet \"f\" body=1 deps=1 {{\n    radius = 2 mm\n    edges = all\n}}\n")),
        ("chamfer", format!("{block}feature 2 chamfer \"f\" body=1 deps=1 {{\n    distance = 1 mm\n    edges = all\n}}\n")),
        ("far", "feature 1 sphere \"s\" body=1 {\n    center = [100000 mm, 100000 mm, 100000 mm]\n    radius = 5 mm\n}\n".to_owned()),
        ("loft", "feature 1 nurbs_loft \"l\" body=1 {\n    sections = \"circle([0 mm,0 mm,0 mm], 10 mm) | circle([0 mm,0 mm,30 mm], 4 mm)\"\n}\n".to_owned()),
        ("sweep", "feature 1 nurbs_sweep \"s\" body=1 {\n    profile_radius = 3 mm\n    spine_points = [[0 mm,0 mm,0 mm],[0 mm,0 mm,15 mm],[9 mm,0 mm,27 mm],[27 mm,0 mm,30 mm]]\n}\n".to_owned()),
        ("revolve", "feature 1 revolve \"r\" body=1 {\n    plane = xz\n    origin_uv = [10 mm, 0 mm]\n    width = 2 mm\n    height = 5 mm\n    axis_origin = [0 mm, 0 mm, 0 mm]\n    axis_dir = [0, 0, 1]\n}\n".to_owned()),
    ] {
        parts.push((name.to_owned(), one(&body)));
    }
    parts.push(("tube".to_owned(), one(&tube)));
    parts.push((
        "void".to_owned(),
        format!("body 1 \"A\"\nbody 2 \"B\"\n{block}feature 2 sphere \"s\" body=2 {{\n    center = [10 mm, 10 mm, 5 mm]\n    radius = 3 mm\n}}\nfeature 3 boolean \"x\" body=1 deps=1,2 {{\n    op = difference\n    tool = 2\n}}\n"),
    ));
    parts
}

#[test]
fn good_parts_are_not_refused() -> TestResult {
    for (name, body) in good_parts() {
        let eval = eval(&body)?;
        let part = eval.bodies.values().next().ok_or("no body")?;
        let (model, solid) = (&part.solid.model, part.solid.solid);
        TriangleSurface::from_brep_solid(model, solid, TessellationLod::Fine)
            .map_err(|err| format!("{name}: {err}"))?;
        if let Err(err) = extract_brep_machining_features(model, solid) {
            assert!(
                !err.to_string().contains("mesh does not match"),
                "{name}: {err}"
            );
        }
    }
    Ok(())
}

#[test]
fn an_open_surface_body_keeps_the_kernel_message() -> TestResult {
    let eval = eval(&one(
        "feature 1 sweep_surface \"s\" body=1 {\n    profile_points = [[0 mm, 0 mm, 0 mm], [10 mm, 0 mm, 0 mm]]\n    rail1 = [[0 mm, 0 mm, 0 mm], [0 mm, 20 mm, 0 mm]]\n    rail2 = [[10 mm, 0 mm, 0 mm], [10 mm, 20 mm, 0 mm]]\n}\n",
    ))?;
    let part = eval.bodies.values().next().ok_or("no body")?;
    let (model, solid) = (&part.solid.model, part.solid.solid);
    let result = TriangleSurface::from_brep_solid(model, solid, TessellationLod::Fine);
    let Err(err) = result else {
        return Err("open surface was meshed".into());
    };
    assert!(err.to_string().contains("boundary edge"), "{err}");
    Ok(())
}

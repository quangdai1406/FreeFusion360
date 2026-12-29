//! `offset_face` on curved faces is exact or refused.

use std::collections::BTreeMap;

use cadr::brep::{FaceId, OriginFeature, SurfaceKind};
use calibr_features::{
    BoundaryContinuitySpec, EvaluatorConfig, FeatureError, KernelSolid, LoftSurfaceSpec,
    NurbsLoftEndCondition, SurfaceKnitSpec, ThickenSpec, evaluate_document, kernel_loft_surface,
    kernel_offset_curved_face, kernel_surface_knit, kernel_thicken,
};
use calibr_model::{BodyId, CstDocument};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn run(features: &str) -> Result<Result<f64, FeatureError>, Box<dyn std::error::Error>> {
    let source = format!("calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"P\"\n{features}");
    let doc = CstDocument::parse(&source)?;
    let config = EvaluatorConfig::default();
    let eval = match evaluate_document(&doc, None, &BTreeMap::new(), &config) {
        Ok(eval) => eval,
        Err(err) => return Ok(Err(err)),
    };
    let body = eval.bodies.get(&BodyId(1)).ok_or("missing body")?;
    body.solid.validate()?;
    Ok(Ok(body.mass.volume))
}

fn revolve(points: &str, extra: &str) -> String {
    let points: Vec<String> = points
        .split(' ')
        .map(|p| format!("[{} mm]", p.replace(',', " mm,")))
        .collect();
    format!(
        "feature 1 revolve \"R\" body=1 {{\n plane = xz\n points = [{}]\n axis_dir = [0,0,1]\n{extra}}}\n",
        points.join(",")
    )
}

fn offset(id: u32, target: &str, distance: f64) -> String {
    format!(
        "feature {id} offset_face \"O\" {{\n target = \"{target}\"\n distance = {distance} mm\n}}\n"
    )
}

fn frustum() -> String {
    "feature 1 cone \"C\" body=1 {\n bottom_radius = 10 mm\n top_radius = 5 mm\n height = 10 mm\n}\n".into()
}

fn cylinder() -> String {
    "feature 1 cylinder \"C\" body=1 {\n radius = 5 mm\n height = 10 mm\n}\n".into()
}

fn sphere() -> String {
    "feature 1 sphere \"S\" body=1 {\n radius = 10 mm\n}\n".into()
}

fn torus(minor: f64) -> String {
    format!(
        "feature 1 torus \"T\" body=1 {{\n major_radius = 10 mm\n minor_radius = {minor} mm\n}}\n"
    )
}

fn hole(depth: &str) -> String {
    format!(
        "feature 1 box \"B\" body=1 {{\n width = 30 mm\n depth = 30 mm\n height = 10 mm\n}}\nfeature 2 hole \"H\" body=1 deps=1 {{\n on_face = face:1:0:cap_end:0\n diameter = 8 mm\n depth = {depth}\n}}\n"
    )
}

fn stepped() -> String {
    revolve("0,0 15,0 15,10 4,10 4,15 0,15", "")
}

fn tip() -> String {
    revolve("0,0 5,0 5,10 0,15", "")
}

fn filleted() -> String {
    "feature 1 extrude \"E\" body=1 {\n width = 20 mm\n height = 20 mm\n distance = 10 mm\n}\nfeature 2 fillet \"F\" {\n edges = \"near:(20 mm, 20 mm, 5 mm)\"\n radius = 4 mm\n}\n".into()
}

fn exact(base: &str, id: u32, target: &str, distance: f64, volume: f64) -> TestResult {
    let got = run(&format!("{base}{}", offset(id, target, distance)))??;
    assert!(
        (got - volume).abs() < 1.0,
        "{target} {distance}: {got} != {volume}"
    );
    Ok(())
}

fn refused(base: &str, id: u32, target: &str, distance: f64) -> TestResult {
    run(base)??;
    match run(&format!("{base}{}", offset(id, target, distance)))? {
        Ok(volume) => Err(format!("{target} {distance} accepted with {volume}").into()),
        Err(FeatureError::UnsupportedFeature(why)) if why.starts_with("OffsetFace refused: ") => {
            Ok(())
        }
        Err(other) => Err(format!("{target} {distance}: {other}").into()),
    }
}

#[test]
fn c1_cone_faces_outside_a_plain_frustum_are_refused() -> TestResult {
    refused(&tip(), 2, "face:1:0:side:2", 1.0)?;
    let dent = revolve("0,0 5,0 5,10 0,5", "");
    refused(&dent, 2, "face:1:0:side:2", 0.5)?;
    refused(&frustum(), 2, "face:1:0:side:1", -5.0)?;
    let pointed = revolve("0,0 5,0 0,10", "");
    refused(&pointed, 2, "face:1:0:side:1", 1.0)
}

#[test]
fn c2_whole_primitives_offset_exactly() -> TestResult {
    exact(&frustum(), 2, "face:1:0:side:1", 1.0, 2398.7)?;
    exact(&frustum(), 2, "face:1:0:side:1", -1.0, 1345.0)?;
    exact(&cylinder(), 2, "face:1:0:side:0", 1.0, 1131.0)?;
    exact(&cylinder(), 2, "face:1:0:side:0", -1.0, 502.7)?;
    exact(&sphere(), 2, "face:1:0:body:0", 1.0, 5575.3)?;
    exact(&torus(3.0), 2, "face:1:0:body:0", 1.0, 3158.3)
}

#[test]
fn c3_partial_cylinders_are_refused() -> TestResult {
    let quarter = revolve("0,0 10,0 10,10 0,10", " angle = 90 deg\n");
    for distance in [1.0, -1.0] {
        refused(&quarter, 2, "face:1:0:side:1", distance)?;
        refused(&filleted(), 3, "face:2:0:blend:0", distance)?;
    }
    Ok(())
}

#[test]
fn c4_inexact_cylinder_booleans_are_refused() -> TestResult {
    refused(&tip(), 2, "face:1:0:side:1", 1.0)?;
    refused(&tip(), 2, "face:1:0:side:1", -1.0)?;
    refused(&hole("5 mm"), 3, "face:2:0:hole_wall", 1.0)?;
    refused(&stepped(), 2, "face:1:0:side:1", -12.0)?;
    refused(&stepped(), 2, "face:1:0:side:3", 12.0)
}

fn lipped_bore(radius: f64, lip: f64) -> String {
    let (wide, outer) = (radius * 1.4, radius * 1.5);
    revolve(
        &format!(
            "{radius},0 {outer},0 {outer},12 {lip},12 {lip},10.5 {wide},10.5 {wide},10 {radius},10"
        ),
        "",
    )
}

fn lipped_boss(radius: f64, lip: f64, thick: f64) -> String {
    let (base, pocket, top) = (radius * 1.2, radius * 1.18, 16.0 + thick);
    revolve(
        &format!(
            "0,0 {base},0 {base},{top} {lip},{top} {lip},16 {pocket},16 {pocket},10 {radius},10 {radius},20 0,20"
        ),
        "",
    )
}

#[test]
fn c4_cuts_into_a_nearby_lip_are_refused() -> TestResult {
    refused(&lipped_boss(500.0, 500.1, 1.0), 2, "face:1:0:side:7", -1.0)?;
    refused(&lipped_boss(100.0, 100.4, 0.5), 2, "face:1:0:side:7", -1.0)?;
    refused(&lipped_bore(100.0, 101.35), 2, "face:1:0:side:7", 1.5)
}

#[test]
fn c5_cylinders_between_flat_faces_offset_exactly() -> TestResult {
    exact(&hole("through"), 3, "face:2:0:hole_wall", 1.5, 8049.7)?;
    exact(&stepped(), 2, "face:1:0:side:3", 1.0, 7461.3)?;
    exact(&stepped(), 2, "face:1:0:side:3", -1.0, 7210.0)?;
    exact(&stepped(), 2, "face:1:0:side:1", 1.0, 8294.0)?;
    exact(&hole("5 mm"), 3, "face:2:0:hole_wall", -1.0, 8858.6)
}

fn sheet(x0: f64, x1: f64, feature: u64) -> Result<KernelSolid, FeatureError> {
    let section = |y: f64| vec![[x0, y, 0.0], [(x0 + x1) / 2.0, y, 3.0], [x1, y, 0.0]];
    let spec = LoftSurfaceSpec {
        body: BodyId(1),
        sections: vec![section(-10.0), section(10.0)],
        section_sketches: Vec::new(),
        section_edges: Vec::new(),
        start_condition: NurbsLoftEndCondition::Free,
        end_condition: NurbsLoftEndCondition::Free,
        guides: Vec::new(),
        guide_sketches: Vec::new(),
        guide_edges: Vec::new(),
        continuity: BoundaryContinuitySpec::default(),
    };
    Ok(kernel_loft_surface(&spec, OriginFeature::new(feature, 0))?.0)
}

fn first_face(body: &KernelSolid, kind: SurfaceKind) -> Result<FaceId, Box<dyn std::error::Error>> {
    body.face_ids()
        .into_iter()
        .find(|&f| body.face_surface_kind(f).ok() == Some(kind))
        .ok_or_else(|| format!("no {kind:?} face").into())
}

fn refused_face(body: &KernelSolid, kind: SurfaceKind) -> TestResult {
    let face = first_face(body, kind)?;
    match kernel_offset_curved_face(body, &[], face, 0.5, OriginFeature::new(9, 0)) {
        Err(FeatureError::UnsupportedFeature(why)) if why.starts_with("OffsetFace refused: ") => {
            Ok(())
        }
        other => Err(format!("{kind:?} not refused: {:?}", other.map(|_| ())).into()),
    }
}

#[test]
fn c6_single_untrimmed_open_nurbs_face_still_offsets() -> TestResult {
    let open = sheet(-10.0, 10.0, 1)?;
    let face = first_face(&open, SurfaceKind::Nurbs)?;
    let (out, _) = kernel_offset_curved_face(&open, &[], face, 0.5, OriginFeature::new(9, 0))?;
    assert_eq!(out.face_ids().len(), 1);
    Ok(())
}

#[test]
fn c6_multi_face_open_surface_and_nurbs_solid_are_refused() -> TestResult {
    let knit = SurfaceKnitSpec {
        body: BodyId(1),
        source_bodies: vec![BodyId(1)],
        tolerance_mm: 0.01,
        fill_holes: false,
        consume_sources: true,
    };
    let (two, _, _) = kernel_surface_knit(
        &[&sheet(-10.0, 0.0, 1)?, &sheet(0.0, 10.0, 2)?],
        &knit,
        OriginFeature::new(3, 0),
    )?;
    refused_face(&two, SurfaceKind::Nurbs)?;
    let thick = ThickenSpec {
        body: BodyId(1),
        thickness_mm: 1.0,
        symmetric: false,
        tolerance_mm: 0.01,
    };
    let (solid, _) = kernel_thicken(&sheet(-10.0, 10.0, 1)?, &thick, OriginFeature::new(4, 0))?;
    solid.validate()?;
    refused_face(&solid, SurfaceKind::Nurbs)
}

#[test]
fn c6_torus_face_of_a_filleted_cylinder_is_refused() -> TestResult {
    let base = format!(
        "{}feature 2 fillet \"F\" {{\n edges = \"near:(5 mm, 0 mm, 10 mm)\"\n radius = 1 mm\n}}\n",
        cylinder()
    );
    refused(&base, 3, "face:2:0:blend:0", 0.5)
}

#[test]
fn c7_existing_errors_are_kept() -> TestResult {
    let spindle = run(&format!(
        "{}{}",
        torus(2.0),
        offset(2, "face:1:0:body:0", 9.0)
    ))?;
    assert!(
        matches!(spindle, Err(FeatureError::Kernel(_))),
        "{spindle:?}"
    );
    let gone = run(&format!(
        "{}{}",
        cylinder(),
        offset(2, "face:1:0:side:0", -6.0)
    ))?;
    assert!(matches!(gone, Err(FeatureError::InvalidParameter(_))));
    Ok(())
}

#[test]
fn c8_planar_offset_is_unchanged() -> TestResult {
    exact(&filleted(), 3, "face:1:0:cap_end:0", 2.0, 4758.8)
}

#[test]
fn press_pull_moves_a_face_as_offset_face_does() -> TestResult {
    let pulled = |distance: f64| {
        run(&format!(
            "{}feature 2 press_pull \"P\" body=1 deps=1 {{\n face = \"face:1:0:side:0\"\n distance = {distance} mm\n}}\n",
            cylinder()
        ))
    };
    for distance in [1.0, -1.0] {
        let want = run(&format!(
            "{}{}",
            cylinder(),
            offset(2, "face:1:0:side:0", distance)
        ))??;
        let got = pulled(distance)??;
        assert!((got - want).abs() < 1e-9, "{got} {want}");
    }
    Ok(())
}

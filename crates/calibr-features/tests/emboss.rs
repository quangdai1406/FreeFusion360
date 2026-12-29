//! Emboss patches on cylindrical faces: exact volumes, positions and refusals.

use std::collections::BTreeMap;
use std::f64::consts::PI;

use calibr_features::{EvaluatorConfig, PartEvaluation, evaluate_document};
use calibr_model::{BodyId, CstDocument};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const CYLINDER: &str = "feature 1 cylinder \"C\" body=1 { radius = 10 mm, height = 30 mm }\n";

fn eval(features: &str) -> Result<PartEvaluation, Box<dyn std::error::Error>> {
    let source = format!(
        "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"B\"\nbody 2 \"Plate\"\n{features}"
    );
    let doc = CstDocument::parse(&source)?;
    Ok(evaluate_document(
        &doc,
        None,
        &BTreeMap::new(),
        &EvaluatorConfig::default(),
    )?)
}

fn patch(id: u32, degrees: f64, z: f64, more: &str) -> String {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (x, y) = (10.0 * cos, 10.0 * sin);
    format!(
        "feature {id} emboss \"E{id}\" body=1 deps={} {{ face = \"face:1:0:side:0\", at = [{x:.9} mm, {y:.9} mm, {z} mm], width = {:.9} mm, height = 8 mm, depth = 1 mm{more} }}\n",
        id - 1,
        10.0 * PI / 3.0
    )
}

fn volume(features: &str) -> Result<(f64, [f64; 3]), Box<dyn std::error::Error>> {
    let part = eval(features)?;
    let body = part.bodies.get(&BodyId(1)).ok_or("missing body 1")?;
    body.solid.validate()?;
    assert!(body.volume_check().is_reliable());
    Ok((body.mass.volume, body.mass.centroid))
}

fn refused(features: &str, word: &str) -> TestResult {
    let message = match eval(features) {
        Ok(_) => return Err(format!("built: {features}").into()),
        Err(err) => err.to_string(),
    };
    assert!(message.contains(word), "{message}");
    Ok(())
}

#[test]
fn a_raised_patch_adds_its_ring_sector_where_it_is_asked() -> TestResult {
    let ring = PI / 6.0 * 21.0 * 8.0;
    for degrees in [90.0, 200.0, 325.0] {
        let (got, centre) = volume(&format!("{CYLINDER}{}", patch(2, degrees, 15.0, "")))?;
        assert!(
            (got - (3000.0 * PI + ring)).abs() < 1e-3,
            "{degrees}: {got}"
        );
        let (sin, cos) = f64::to_radians(degrees).sin_cos();
        assert!(
            centre[0] * cos + centre[1] * sin > 0.05,
            "{degrees}: {centre:?}"
        );
        assert!(
            (centre[0] * sin - centre[1] * cos).abs() < 1e-6,
            "{centre:?}"
        );
    }
    Ok(())
}

#[test]
fn a_sunk_patch_removes_its_ring_sector() -> TestResult {
    let ring = PI / 6.0 * 19.0 * 8.0;
    let (got, centre) = volume(&format!(
        "{CYLINDER}{}",
        patch(2, 90.0, 15.0, ", cut = true")
    ))?;
    assert!((got - (3000.0 * PI - ring)).abs() < 1e-3, "{got}");
    assert!(centre[1] < -0.05, "{centre:?}");
    Ok(())
}

#[test]
fn two_patches_one_above_the_other_are_exact() -> TestResult {
    let (got, _) = volume(&format!(
        "{CYLINDER}{}{}",
        patch(2, 90.0, 8.0, ""),
        patch(3, 90.0, 22.0, "")
    ))?;
    assert!((got - (3000.0 * PI + 2.0 * PI / 6.0 * 21.0 * 8.0)).abs() < 1e-3);
    Ok(())
}

#[test]
fn patches_that_cannot_be_exact_are_refused() -> TestResult {
    let at_seam = format!("{CYLINDER}{}", patch(2, 10.0, 15.0, ""));
    refused(&at_seam, "seam")?;
    refused(
        &format!("{CYLINDER}{}", patch(2, 90.0, 28.0, "")),
        "does not fit",
    )?;
    let side_by_side = format!(
        "{CYLINDER}{}{}",
        patch(2, 90.0, 15.0, ""),
        patch(3, 220.0, 15.0, "")
    );
    refused(&side_by_side, "does not fit")?;
    let flush = format!("{CYLINDER}{}", patch(2, 90.0, 26.0, ""));
    refused(&flush, "does not fit")?;
    let flat = patch(2, 90.0, 15.0, "").replace("side:0", "cap_end:0");
    refused(&format!("{CYLINDER}{flat}"), "cylindrical")?;
    for bad in [
        "depth = 0 mm",
        "depth = -1 mm",
        "depth = nan",
        "depth = 1e308 mm",
    ] {
        let text = patch(2, 90.0, 15.0, "").replace("depth = 1 mm", bad);
        refused(&format!("{CYLINDER}{text}"), "depth")?;
    }
    let extra = patch(2, 90.0, 15.0, ", angle = 3");
    refused(&format!("{CYLINDER}{extra}"), "angle")?;
    Ok(())
}

#[test]
fn a_patch_over_a_small_hole_in_a_large_body_is_refused() -> TestResult {
    let features = "feature 1 cylinder \"C1\" body=1 { radius = 50 mm, height = 60 mm }\nfeature 2 box \"Pl\" body=2 { width = 1000 mm, depth = 1000 mm, height = 20 mm, origin = [-500 mm, -500 mm, -20 mm] }\nfeature 3 boolean \"U\" body=1 deps=1,2 { operation = union, target = 1, tool = 2 }\nfeature 4 hole \"Oil\" body=1 deps=3 { entry_point = [0 mm, 50 mm, 30 mm], direction = -y, diameter = 1 mm }\nfeature 5 emboss \"E5\" body=1 deps=4 { face = \"face:1:0:side:0\", at = [0 mm, 50 mm, 30 mm], width = 30 mm, height = 20 mm, depth = 0.5 mm }\n";
    refused(features, "emboss")
}

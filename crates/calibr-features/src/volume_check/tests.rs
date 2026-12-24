use std::collections::BTreeMap;
use std::error::Error;

use calibr_model::{BodyId, CstDocument};

use super::*;
use crate::evaluator::{EvaluatorConfig, PartEvaluation, evaluate_document};

const HEAD: &str = "calibr 1\nunits mm\nlifecycle in_work\n";

fn eval(body: &str) -> Result<PartEvaluation, Box<dyn Error>> {
    let doc = CstDocument::parse(&format!("{HEAD}{body}"))?;
    Ok(evaluate_document(
        &doc,
        None,
        &BTreeMap::new(),
        &EvaluatorConfig::default(),
    )?)
}

fn shelled_cylinder_beside_big_box() -> Result<PartEvaluation, Box<dyn Error>> {
    eval(
        "body 1 \"B1\"\nbody 2 \"B2\"\n\
         feature 1 box \"F1\" body=1 {\n    origin = [0 mm, 0 mm, 0 mm]\n    width = 200 mm\n    depth = 200 mm\n    height = 200 mm\n}\n\
         feature 2 cylinder \"F2\" body=2 {\n    radius = 5 mm\n    height = 10 mm\n}\n\
         feature 3 shell \"F3\" body=2 deps=2 {\n    thickness = 1 mm\n}\n",
    )
}

#[test]
fn one_percent_is_the_limit_against_the_kernel_volume() {
    assert_eq!(compare_volumes(100.0, Some(101.0)), VolumeStatus::Reliable);
    assert_eq!(compare_volumes(100.0, Some(99.0)), VolumeStatus::Reliable);
    assert_eq!(
        compare_volumes(100.0, Some(101.01)),
        VolumeStatus::NotReliable
    );
    assert_eq!(
        compare_volumes(100.0, Some(98.99)),
        VolumeStatus::NotReliable
    );
}

#[test]
fn missing_or_zero_volumes_are_not_checked() {
    assert_eq!(compare_volumes(100.0, None), VolumeStatus::NotChecked);
    assert_eq!(compare_volumes(0.0, Some(0.0)), VolumeStatus::NotChecked);
    assert_eq!(compare_volumes(-1.0, Some(1.0)), VolumeStatus::NotChecked);
    assert_eq!(
        compare_volumes(f64::NAN, Some(1.0)),
        VolumeStatus::NotChecked
    );
    assert_eq!(
        compare_volumes(1.0, Some(f64::NAN)),
        VolumeStatus::NotChecked
    );
    assert_eq!(compare_volumes(1.0, Some(0.0)), VolumeStatus::NotChecked);
}

#[test]
fn each_body_is_tested_and_the_total_carries_the_warning() -> Result<(), Box<dyn Error>> {
    let ev = shelled_cylinder_beside_big_box()?;
    let good = ev.bodies[&BodyId(1)].volume_check();
    let bad = ev.bodies[&BodyId(2)].volume_check();
    assert!(good.warning().is_none());
    let warning = bad.warning().ok_or("shelled cylinder must warn")?;
    assert_eq!(warning.label, NOT_RELIABLE);
    assert_eq!(warning.detail.as_deref(), Some(NOT_RELIABLE_REASON));
    assert!((warning.mesh_volume_mm3.ok_or("mesh")? - 383.127).abs() < 1.0);
    let body = &ev.bodies[&BodyId(2)].mass;
    let mesh_mass = warning.mesh_mass_kg.ok_or("mesh mass")?;
    assert!(mesh_mass > 3.0 * body.mass);
    let total = ev.volume_check();
    assert_eq!(total.status, VolumeStatus::NotReliable);
    let total_mesh = total.mesh_volume_mm3.ok_or("total mesh")?;
    assert!((total_mesh - 8_000_383.127).abs() < 1.0);
    Ok(())
}

#[test]
fn curved_bodies_at_small_and_large_size_are_reliable() -> Result<(), Box<dyn Error>> {
    for feature in [
        "sphere \"F1\" body=1 {\n    radius = 0.05 mm\n}",
        "sphere \"F1\" body=1 {\n    radius = 1000 mm\n}",
        "cylinder \"F1\" body=1 {\n    radius = 0.01 mm\n    height = 0.04 mm\n}",
        "torus \"F1\" body=1 {\n    major_radius = 500 mm\n    minor_radius = 100 mm\n}",
    ] {
        let ev = eval(&format!("body 1 \"B1\"\nfeature 1 {feature}\n"))?;
        assert_eq!(
            ev.volume_check().status,
            VolumeStatus::Reliable,
            "{feature}"
        );
    }
    Ok(())
}

#[test]
fn an_open_surface_body_is_not_checked() {
    let check = VolumeCheck::from_volumes(0.0, 0.0, None);
    assert_eq!(check.status, VolumeStatus::NotChecked);
    let warning = check.warning();
    assert_eq!(warning.map(|w| w.label), Some(NOT_CHECKED.to_owned()));
}

#[test]
fn combining_keeps_the_worst_status_and_drops_partial_mesh_totals() {
    let good = VolumeCheck::from_volumes(10.0, 1.0, Some(10.0));
    let bad = VolumeCheck::from_volumes(10.0, 1.0, Some(20.0));
    let open = VolumeCheck::from_volumes(10.0, 1.0, None);
    assert_eq!(
        VolumeCheck::combine([good, open]).status,
        VolumeStatus::NotChecked
    );
    let mixed = VolumeCheck::combine([good, open, bad]);
    assert_eq!(mixed.status, VolumeStatus::NotReliable);
    assert_eq!(mixed.mesh_volume_mm3, None);
    assert_eq!(
        VolumeCheck::combine([good, bad]).mesh_volume_mm3,
        Some(30.0)
    );
    assert_eq!(VolumeCheck::combine([good, bad]).mesh_mass_kg, Some(3.0));
}

#[test]
fn a_thin_boolean_tube_is_reliable() -> Result<(), Box<dyn Error>> {
    let ev = eval(
        "body 1 \"B1\"\nbody 2 \"B2\"\n\
         feature 1 cylinder \"F1\" body=1 {\n    radius = 10 mm\n    height = 20 mm\n}\n\
         feature 2 cylinder \"F2\" body=2 {\n    radius = 9.5 mm\n    height = 20 mm\n}\n\
         feature 3 boolean \"B\" body=1 deps=1,2 {\n    op = difference\n    tool = 2\n}\n",
    )?;
    assert_eq!(ev.volume_check().status, VolumeStatus::Reliable);
    Ok(())
}

#[test]
fn a_delta_keeps_the_warning_and_subtracts_mesh_values() {
    let old = VolumeCheck::from_volumes(10.0, 1.0, Some(20.0));
    let new = VolumeCheck::from_volumes(30.0, 3.0, Some(30.0));
    let delta = VolumeCheck::delta(old, new);
    assert_eq!(delta.status, VolumeStatus::NotReliable);
    assert_eq!(delta.mesh_volume_mm3, Some(10.0));
    assert_eq!(delta.mesh_mass_kg, Some(1.0));
    assert!(VolumeCheck::delta(new, new).is_reliable());
}

#[test]
fn written_triangles_give_the_percent_or_cannot_be_compared() {
    let positions = [
        [0.0, 0.0, 0.0],
        [6.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
    ];
    let closed = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];
    assert_eq!(ExportMismatch::check("a", 1.0, &positions, &closed), None);
    let bad = ExportMismatch::check("a", 2.0, &positions, &closed);
    assert_eq!(bad.and_then(|row| row.percent), Some(50.0));
    let open = ExportMismatch::check("a", 1.0, &positions, &closed[..3]);
    assert_eq!(
        open.map(|row| row.line()),
        Some("a: volume cannot be compared".to_owned())
    );
    let no_kernel_volume = ExportMismatch::check("a", 0.0, &positions, &closed);
    assert!(no_kernel_volume.is_some_and(|row| row.percent.is_none()));
}

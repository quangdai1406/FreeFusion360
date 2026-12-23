//! Saved native STEP files keep their references: each file reopens with its history and regenerates to the analytic volume.

use std::collections::BTreeMap;
use std::error::Error;
use std::f64::consts::PI;

use calibr_features::{EvaluatorConfig, Opened, evaluate_document, open_step};

type TestResult = Result<(), Box<dyn Error>>;

const HOLE: &str = include_str!("fixtures/native/hole_on_import.step");
const FILLET: &str = include_str!("fixtures/native/fillet_on_import.step");
const SHELL: &str = include_str!("fixtures/native/shell_on_import.step");

fn regenerated_volume(text: &str) -> Result<f64, Box<dyn Error>> {
    let doc = match open_step(text)? {
        Opened::History(doc) => doc,
        Opened::GeometryOnly { reason, .. } => {
            return Err(format!("expected history, got geometry only: {reason}").into());
        }
    };
    let eval = evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())?;
    let mass = eval.combined_mass.ok_or("no combined mass")?;
    Ok(mass.volume)
}

fn assert_volume(name: &str, text: &str, expected: f64) -> TestResult {
    let volume = regenerated_volume(text)?;
    if (volume - expected).abs() > 1e-3 {
        return Err(format!("{name}: volume {volume}, expected {expected}").into());
    }
    Ok(())
}

#[test]
fn saved_files_regenerate_to_the_same_volume() -> TestResult {
    let box_volume = 20.0 * 20.0 * 10.0;
    assert_volume("hole", HOLE, box_volume - PI * 3.0 * 3.0 * 10.0)?;
    let fillet_loss = (1.0 - PI / 4.0) * 2.0 * 2.0 * 10.0;
    assert_volume("fillet", FILLET, box_volume - fillet_loss)?;
    let cavity = 18.0 * 18.0 * 9.0;
    assert_volume("shell", SHELL, box_volume - cavity)?;
    Ok(())
}

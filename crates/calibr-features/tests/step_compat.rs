//! Saved native STEP files keep their references: each file reopens with its history and regenerates to the analytic volume and centroid.

use std::collections::BTreeMap;
use std::error::Error;
use std::f64::consts::PI;

use calibr_features::{EvaluatorConfig, Opened, evaluate_document, open_step};

type TestResult = Result<(), Box<dyn Error>>;

const HOLE: &str = include_str!("fixtures/native/hole_on_import.step");
const FILLET: &str = include_str!("fixtures/native/fillet_on_import.step");
const SHELL: &str = include_str!("fixtures/native/shell_on_import.step");

const BLOCK_VOLUME: f64 = 30.0 * 20.0 * 10.0;
const BLOCK_CENTROID: [f64; 3] = [15.0, 10.0, 5.0];

/// Volume and centroid left after removing `removed_volume` centred at `removed_centroid` from the block.
fn remaining(removed_volume: f64, removed_centroid: [f64; 3]) -> (f64, [f64; 3]) {
    let volume = BLOCK_VOLUME - removed_volume;
    let centroid = std::array::from_fn(|i| {
        (BLOCK_VOLUME * BLOCK_CENTROID[i] - removed_volume * removed_centroid[i]) / volume
    });
    (volume, centroid)
}

fn regenerated_mass(text: &str) -> Result<(f64, [f64; 3]), Box<dyn Error>> {
    let doc = match open_step(text)? {
        Opened::History(doc) => doc,
        Opened::GeometryOnly { reason, .. } => {
            return Err(format!("expected history, got geometry only: {reason}").into());
        }
    };
    let eval = evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())?;
    let mass = eval.combined_mass.ok_or("no combined mass")?;
    Ok((mass.volume, mass.centroid))
}

fn assert_mass(name: &str, text: &str, expected: (f64, [f64; 3])) -> TestResult {
    let (volume, centroid) = regenerated_mass(text)?;
    let (expected_volume, expected_centroid) = expected;
    let off = (volume - expected_volume).abs() > 1e-3
        || (0..3).any(|i| (centroid[i] - expected_centroid[i]).abs() > 1e-3);
    if off {
        return Err(format!(
            "{name}: volume {volume} centroid {centroid:?}, expected {expected_volume} {expected_centroid:?}"
        )
        .into());
    }
    Ok(())
}

#[test]
fn saved_files_regenerate_to_the_same_volume() -> TestResult {
    let hole_centre = [8.0, 6.0, 5.0];
    assert_mass("hole", HOLE, remaining(PI * 3.0 * 3.0 * 10.0, hole_centre))?;
    let fillet_removed = (4.0 - PI) * 10.0;
    let quarter_disk_offset = 8.0 / (3.0 * PI);
    let quarter_disk = [28.0 + quarter_disk_offset, 2.0 - quarter_disk_offset];
    let square_area = 4.0;
    let removed_xy = [
        (square_area * 29.0 - PI * quarter_disk[0]) / (square_area - PI),
        (square_area * 1.0 - PI * quarter_disk[1]) / (square_area - PI),
    ];
    assert_mass(
        "fillet",
        FILLET,
        remaining(fillet_removed, [removed_xy[0], removed_xy[1], 5.0]),
    )?;
    let cavity = 29.0 * 18.0 * 8.0;
    assert_mass("shell", SHELL, remaining(cavity, [15.5, 10.0, 5.0]))?;
    Ok(())
}

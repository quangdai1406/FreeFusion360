//! A saved part with pipes reloads and regenerates through the `calibr` command.

use std::process::Command;

use serde_json::Value;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const PART: &str = "calibr 1\nunits mm\nlifecycle in_work\nparam od = 10 mm\nparam wall = od / 10\nbody 1 \"Line\"\nbody 2 \"Bend\"\nfeature 1 pipe \"L\" body=1 {\n start = [0 mm, 0 mm, 0 mm]\n end = [100 mm, 0 mm, 0 mm]\n outer_diameter = od\n wall_thickness = wall\n}\nfeature 2 pipe \"A\" body=2 {\n start = [0 mm, 0 mm, 50 mm]\n arc_center = [0 mm, 30 mm, 50 mm]\n arc_axis = [0, 0, 1]\n arc_angle = 90 deg\n outer_diameter = od\n wall_thickness = wall\n}\n";

#[test]
fn pipe_regen_reports_volumes_and_a_stable_digest() -> TestResult {
    let dir = std::env::temp_dir().join(format!("calibr-pipe-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("pipe.calibr");
    std::fs::write(&path, PART)?;
    let regen = || {
        Command::new(env!("CARGO_BIN_EXE_calibr"))
            .arg("regen")
            .arg(&path)
            .arg("--json")
            .output()
    };
    let first = regen();
    let second = regen();
    std::fs::remove_dir_all(&dir)?;
    let (first, second) = (first?, second?);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let report: Value = serde_json::from_slice(&first.stdout)?;
    let again: Value = serde_json::from_slice(&second.stdout)?;
    assert!(report["digest"].is_string(), "{report}");
    assert_eq!(report["digest"], again["digest"]);
    let bodies = report["bodies"].as_array().ok_or("no bodies")?;
    assert_eq!(bodies.len(), 2, "{report}");
    let pi = std::f64::consts::PI;
    for (body, expected) in bodies.iter().zip([900.0 * pi, 135.0 * pi * pi]) {
        assert!(body.get("volume_warning").is_none(), "{body}");
        let volume = body["volume_mm3"].as_f64().ok_or("no volume")?;
        assert!(((volume - expected) / expected).abs() <= 1e-5, "{volume}");
    }
    Ok(())
}

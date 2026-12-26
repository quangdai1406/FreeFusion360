//! The `calibr check` command warns about an unreliable volume and still passes.

use std::process::{Command, Output};

use serde_json::Value;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const WARNING: &str = "volume not reliable";

const BOX: &str = "feature 1 box \"B\" body=1 {\n origin = [0 mm, 0 mm, 0 mm]\n dx = 20 mm\n dy = 10 mm\n dz = 5 mm\n}\n";

fn calibr(name: &str, features: &str, extra: &[&str]) -> std::io::Result<Output> {
    let dir = std::env::temp_dir().join(format!("calibr-check-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let part = dir.join("part.calibr");
    std::fs::write(
        &part,
        format!("calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Part\"\n{features}"),
    )?;
    let out = Command::new(env!("CARGO_BIN_EXE_calibr"))
        .arg("check")
        .arg(&part)
        .args(extra)
        .output();
    std::fs::remove_dir_all(&dir)?;
    out
}

fn run(name: &str, features: &str) -> Result<(String, Value), Box<dyn std::error::Error>> {
    let text = calibr(name, features, &[])?;
    let json = calibr(name, features, &["--json"])?;
    for out in [&text, &json] {
        assert!(
            out.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let report: Value = serde_json::from_slice(&json.stdout)?;
    assert_eq!(report["passed"], Value::Bool(true), "{name}");
    Ok((String::from_utf8(text.stdout)?, report))
}

fn warns(name: &str, features: &str) -> TestResult {
    let (text, report) = run(name, features)?;
    assert!(text.contains(WARNING), "{name}: {text}");
    assert!(text.contains("\"Part\""), "{name}: {text}");
    assert!(!text.contains("check OK"), "{name}: {text}");
    assert_eq!(report["bodies"][0]["volume_warning"]["label"], WARNING);
    Ok(())
}

fn stays_ok(name: &str, features: &str, volume: f64) -> TestResult {
    let (text, report) = run(name, features)?;
    assert!(text.starts_with("check OK: "), "{name}: {text}");
    assert!(!text.contains(WARNING), "{name}: {text}");
    let mut found = 0.0;
    for body in report["bodies"].as_array().ok_or("no bodies")? {
        assert!(body.get("volume_warning").is_none(), "{name}: {body}");
        found += body["volume_mm3"].as_f64().ok_or("no volume")?;
    }
    assert!((found - volume).abs() < 0.01, "{name}: {found}");
    Ok(())
}

fn cylinder_shell(height: u32, faces: &str) -> String {
    format!(
        "feature 1 cylinder \"C\" body=1 {{\n radius = 5 mm\n height = {height} mm\n}}\nfeature 2 shell \"S\" body=1 deps=1 {{\n thickness = 1 mm\n{faces}}}\n"
    )
}

#[test]
fn closed_cylinder_shell_warns() -> TestResult {
    warns("c1", &cylinder_shell(10, ""))
}

#[test]
fn open_cylinder_shell_warns() -> TestResult {
    warns(
        "c2",
        &cylinder_shell(10, " faces = near:[0 mm, 0 mm, 10 mm]\n"),
    )
}

#[test]
fn tall_closed_cylinder_shell_warns() -> TestResult {
    warns("c3", &cylinder_shell(20, ""))
}

#[test]
fn box_and_box_shells_stay_ok() -> TestResult {
    stays_ok("c4-box", BOX, 1000.0)?;
    let shell = "feature 2 shell \"S\" body=1 deps=1 {\n thickness = 1 mm\n";
    stays_ok("c4-closed", &format!("{BOX}{shell}}}\n"), 568.0)?;
    let open = format!("{BOX}{shell} faces = near:[10 mm, 5 mm, 5 mm]\n}}\n");
    stays_ok("c4-open", &open, 424.0)
}

#[test]
fn cylinder_and_hole_pattern_stay_ok() -> TestResult {
    stays_ok(
        "c5-cylinder",
        "feature 1 cylinder \"A\" body=1 {\n radius = 3 mm\n height = 20 mm\n symmetric = true\n}\n",
        565.4867,
    )?;
    stays_ok(
        "c5-holes",
        "feature 1 box \"B\" body=1 {\n origin = [0 mm, 0 mm, 0 mm]\n dx = 40 mm\n dy = 20 mm\n dz = 5 mm\n}\nfeature 2 hole \"H0\" body=1 deps=1 {\n entry_point = [5 mm, 5 mm, 5 mm]\n direction = -z\n diameter = 4 mm\n depth = through\n}\nfeature 3 linear_pattern \"P\" body=1 deps=2 {\n source_features = 2\n direction = x\n spacing = 10 mm\n count = 4\n}\n",
        3748.6726,
    )
}

#[test]
fn mirror_fillet_and_chamfer_stay_ok() -> TestResult {
    stays_ok(
        "c6-mirror",
        "feature 1 box \"B\" body=1 {\n origin = [0 mm, 0 mm, 0 mm]\n dx = 10 mm\n dy = 10 mm\n dz = 10 mm\n}\nfeature 2 mirror \"M\" body=1 deps=1 {\n plane_origin = [15 mm, 0 mm, 0 mm]\n plane_normal = x\n}\n",
        2000.0,
    )?;
    let edge = "body=1 deps=1 {\n edges = near:[0 mm, 0 mm, 2.5 mm]\n";
    let fillet = format!("{BOX}feature 2 fillet \"F\" {edge} radius = 2 mm\n}}\n");
    stays_ok("c6-fillet", &fillet, 995.708)?;
    let chamfer = format!("{BOX}feature 2 chamfer \"C\" {edge} distance = 2 mm\n}}\n");
    stays_ok("c6-chamfer", &chamfer, 990.0)
}

#[test]
fn cross_hole_warns() -> TestResult {
    warns(
        "c7",
        "feature 1 box \"B\" body=1 {\n origin = [0 mm, 0 mm, 0 mm]\n dx = 20 mm\n dy = 20 mm\n dz = 10 mm\n}\nfeature 2 hole \"Zh\" body=1 deps=1 {\n entry_point = [10 mm, 10 mm, 10 mm]\n direction = -z\n diameter = 6 mm\n depth = through\n}\nfeature 3 hole \"Xh\" body=1 deps=2 {\n entry_point = [20 mm, 10 mm, 5 mm]\n direction = -x\n diameter = 6 mm\n depth = through\n}\n",
    )
}

#[test]
fn crossed_cylinders_warn() -> TestResult {
    warns(
        "c8",
        "feature 1 cylinder \"A\" body=1 {\n radius = 3 mm\n height = 20 mm\n symmetric = true\n}\nfeature 2 cylinder \"B\" body=1 deps=1 {\n radius = 3 mm\n height = 20 mm\n plane = yz\n symmetric = true\n}\n",
    )
}

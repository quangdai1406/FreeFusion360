//! Flush cuts that need the shifted-tool fallback leave no micron skin.

use std::process::Command;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const BOX: &str = concat!(
    "calibr 1\n",
    "units mm\n",
    "lifecycle in_work\n",
    "body 1 \"P\"\n",
    "feature 1 box \"b\" body=1 {\n",
    " origin = [-20 mm, -20 mm, 0 mm]\n",
    " width = 40 mm\n",
    " depth = 40 mm\n",
    " height = 10 mm\n",
    "}\n"
);

fn ring(z: f64, height: f64, angle: u32) -> String {
    format!(
        "feature 2 revolve \"r\" body=1 deps=1 {{\n plane = xz\n origin_uv = [10 mm, {z} mm]\n width = 5 mm\n height = {height} mm\n axis_origin = [0 mm, 0 mm, 0 mm]\n axis_dir = [0, 0, 1]\n angle = {angle} deg\n cut = true\n}}\n"
    )
}

fn pocket(id: u32, x: i32) -> String {
    format!(
        "feature {id} cylinder \"c{id}\" body=1 deps={} {{\n plane = xy@5 mm\n center = [{x} mm, 0 mm]\n radius = 5 mm\n height = 5 mm\n cut = true\n}}\n",
        id - 1
    )
}

fn mass(name: &str, features: &str) -> Result<(bool, String), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join(format!(
        "calibr-cli-flush-{name}-{}.calibr",
        std::process::id()
    ));
    std::fs::write(&path, format!("{BOX}{features}"))?;
    let out = Command::new(env!("CARGO_BIN_EXE_calibr"))
        .arg("mass")
        .arg(&path)
        .output()?;
    std::fs::remove_file(&path)?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Ok((out.status.success(), text))
}

fn assert_area(text: &str, expected: f64) -> TestResult {
    let tail = text.split("combined:").nth(1).ok_or("no combined line")?;
    let area = tail.split("area=").nth(1).ok_or("no area")?;
    let area: f64 = area.split(' ').next().ok_or("no area value")?.parse()?;
    assert!((area - expected).abs() <= 0.25, "{text}");
    Ok(())
}

#[test]
fn a_flush_ring_cut_leaves_no_lid() -> TestResult {
    let (ok, text) = mass("lid", &ring(5.0, 5.0, 90))?;
    assert!(ok, "{text}");
    assert_area(&text, 5046.35)
}

#[test]
fn a_flush_obround_slot_leaves_no_lid() -> TestResult {
    let slot = "feature 4 box \"s\" body=1 deps=3 {\n origin = [-10 mm, -5 mm, 5 mm]\n width = 20 mm\n depth = 10 mm\n height = 5 mm\n cut = true\n}\n";
    let (ok, text) = mass(
        "slot",
        &format!("{}{}{slot}", pocket(2, -10), pocket(3, 10)),
    )?;
    assert!(ok, "{text}");
    assert_area(&text, 5157.08)
}

#[test]
fn a_cut_that_can_only_keep_a_skin_is_refused() -> TestResult {
    let (ok, text) = mass("core", &ring(0.0, 10.0, 360))?;
    assert!(!ok, "{text}");
    assert!(text.contains("0.0029 mm or less"), "{text}");
    Ok(())
}

#[test]
fn a_designed_thin_lid_is_kept() -> TestResult {
    let (ok, text) = mass("thin", &ring(5.0, 4.99, 90))?;
    assert!(ok, "{text}");
    assert_area(&text, 5242.21)
}

#[test]
fn a_hole_under_a_flush_slot_never_keeps_a_micron_lid() -> TestResult {
    let slot = "feature 4 box \"s\" body=1 deps=3 {\n origin = [-10 mm, -5 mm, 5 mm]\n width = 20 mm\n depth = 10 mm\n height = 5 mm\n cut = true\n}\n";
    let hole = "feature 5 hole \"h\" body=1 deps=4 {\n entry_point = [0 mm, 0 mm, 0 mm]\n direction = z\n diameter = 4 mm\n depth = 5 mm\n}\n";
    let (ok, text) = mass(
        "hole",
        &format!("{}{}{slot}{hole}", pocket(2, -10), pocket(3, 10)),
    )?;
    if ok {
        assert_area(&text, 5166.24)
    } else {
        assert!(text.contains("0.0029 mm or less"), "{text}");
        Ok(())
    }
}

#[test]
fn a_shrunk_cylinder_keeps_no_skin_on_its_ends() -> TestResult {
    let path = std::env::temp_dir().join(format!(
        "calibr-cli-flush-shrink-{}.calibr",
        std::process::id()
    ));
    std::fs::write(
        &path,
        "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"P\"\nfeature 1 cylinder \"C\" body=1 {\n radius = 5 mm\n height = 10 mm\n}\nfeature 2 offset_face \"O\" {\n target = \"face:1:0:side:0\"\n distance = -1 mm\n}\n",
    )?;
    let out = Command::new(env!("CARGO_BIN_EXE_calibr"))
        .arg("mass")
        .arg(&path)
        .output()?;
    std::fs::remove_file(&path)?;
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{text}");
    assert_area(&text, 351.86)
}

#[test]
fn a_typed_micron_floor_is_refused_not_cut_through() -> TestResult {
    let cut = "feature 2 box \"c\" body=1 deps=1 {\n origin = [-5 mm, -5 mm, 0.001 mm]\n width = 10 mm\n depth = 10 mm\n height = 12 mm\n cut = true\n}\n";
    let (ok, text) = mass("floor", cut)?;
    assert!(!ok, "{text}");
    assert!(text.contains("0.0029 mm or less"), "{text}");
    Ok(())
}

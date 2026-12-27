//! The `calibr cam` command refuses programs that leave material uncut.

use std::path::PathBuf;
use std::process::{Command, Output};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const PLAIN: &str =
    "feature 1 box \"B\" body=1 {\n width = 90 mm\n depth = 60 mm\n height = 16 mm\n}\n";

struct Run {
    out: Output,
    nc: PathBuf,
    sheet: PathBuf,
}

fn run(name: &str, features: &str, extra: &[&str]) -> Result<Run, Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("calibr-uncut-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let part = dir.join("part.calibr");
    std::fs::write(
        &part,
        format!("calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"P\"\n{features}"),
    )?;
    let nc = dir.join("part.nc");
    let sheet = dir.join("part.txt");
    let out = Command::new(env!("CARGO_BIN_EXE_calibr"))
        .arg("cam")
        .arg(&part)
        .arg("--output")
        .arg(&nc)
        .args(extra)
        .args(
            if extra.contains(&"--indexed") {
                None
            } else {
                Some([String::from("--setup-sheet"), sheet.display().to_string()])
            }
            .into_iter()
            .flatten(),
        )
        .output()?;
    Ok(Run { out, nc, sheet })
}

fn refused(name: &str, features: &str, words: &[&str]) -> TestResult {
    let run = run(name, features, &[])?;
    let err = String::from_utf8_lossy(&run.out.stderr).into_owned();
    assert!(!run.out.status.success(), "{name} was accepted");
    assert!(
        !run.nc.exists() && !run.sheet.exists(),
        "{name}: a file was written"
    );
    for word in words {
        assert!(err.contains(word), "{name}: {err}");
    }
    Ok(())
}

fn accepted(name: &str, features: &str, extra: &[&str]) -> TestResult {
    let run = run(name, features, extra)?;
    let text = String::from_utf8_lossy(&run.out.stdout).into_owned();
    assert!(
        run.out.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&run.out.stderr)
    );
    assert!(run.nc.exists() && run.sheet.exists());
    assert!(text.contains("uncut material: passed"), "{text}");
    let sheet = std::fs::read_to_string(&run.sheet)?;
    assert!(sheet.contains("Uncut material check: PASSED"), "{sheet}");
    assert!(sheet.contains("All software gates: PASSED"), "{sheet}");
    Ok(())
}

fn with(extra: &str) -> String {
    format!("{PLAIN}{extra}")
}

fn cut(origin: &str, size: [u32; 3], plane: &str) -> String {
    format!(
        "feature 2 cut \"C\" body=1 deps=1 {{\n width = {} mm\n height = {} mm\n depth = {} mm\n origin_uv = [{origin}]\n plane = {plane}\n}}\n",
        size[0], size[1], size[2]
    )
}

fn hole(body: &str) -> String {
    format!("feature 2 hole \"H\" body=1 deps=1 {{\n{body}\n}}\n")
}

#[test]
fn a_plain_box_passes_and_reports_the_gate() -> TestResult {
    accepted("box", PLAIN, &[])
}

#[test]
fn a_box_with_a_12_mm_library_tool_passes() -> TestResult {
    let tools = std::env::temp_dir().join(format!("calibr-uncut-{}.tools", std::process::id()));
    let tool = calibr::cam::ToolSpec::flat_endmill(4, 12.0, 30.0, 8000.0, 600.0, 200.0);
    std::fs::write(&tools, calibr::cam::ToolLibrary::new(vec![tool])?.to_text())?;
    let path = tools.display().to_string();
    let part = "feature 1 box \"B\" body=1 {\n width = 80 mm\n depth = 40 mm\n height = 12 mm\n}\n";
    accepted("box12", part, &["--tools", &path, "--tool-id", "4"])
}

#[test]
fn a_missed_top_pocket_is_refused() -> TestResult {
    let part = with(&cut("20 mm, 15 mm", [50, 30, 10], "xy@6mm"));
    refused("pocket", &part, &["uncut material", "nothing written"])
}

#[test]
fn a_missed_through_window_is_refused() -> TestResult {
    let part = with(&cut("20 mm, 15 mm", [50, 30, 30], "xy@-5mm"));
    refused("window", &part, &["uncut material"])
}

#[test]
fn a_missed_tapped_hole_is_refused() -> TestResult {
    let part = with(&hole(
        " on_face = face:1:0:cap_end:0\n entry_point = [30 mm, 20 mm, 16 mm]\n kind = tapped\n size = M8\n depth = 12 mm",
    ));
    refused("tapped", &part, &["uncut material"])
}

#[test]
fn a_missed_through_hole_is_refused() -> TestResult {
    let part = with(&hole(
        " on_face = face:1:0:cap_end:0\n entry_point = [30 mm, 20 mm, 16 mm]\n kind = simple\n diameter = 8 mm\n depth = through",
    ));
    refused("through", &part, &["uncut material"])
}

#[test]
fn a_round_part_cut_as_a_square_is_refused() -> TestResult {
    let part = "feature 1 cylinder \"C\" body=1 {\n radius = 30 mm\n height = 16 mm\n}\n";
    refused("cylinder", part, &["uncut material"])
}

#[test]
fn a_missed_corner_notch_is_refused() -> TestResult {
    let part = with(&cut("70 mm, 40 mm", [20, 20, 10], "xy@11mm"));
    refused("corner", &part, &["uncut material"])
}

#[test]
fn a_notch_under_a_roof_is_not_checked() -> TestResult {
    let part = with(&cut("0 mm, 0 mm", [20, 5, 10], "xy@0mm"));
    refused("roof", &part, &["uncut material not checked", "faces down"])
}

#[test]
fn a_side_hole_is_not_checked() -> TestResult {
    let part = with(&hole(
        " entry_point = [0 mm, 30 mm, 8 mm]\n direction = +x\n diameter = 6 mm\n depth = 20 mm",
    ));
    refused("side", &part, &["uncut material not checked", "faces down"])
}

#[test]
fn a_chamfer_is_not_checked() -> TestResult {
    let part = with(
        "feature 2 chamfer \"E\" body=1 deps=1 {\n distance = 2 mm\n edges = \"near:[45 mm, 0 mm, 16 mm]\"\n}\n",
    );
    refused("chamfer", &part, &["uncut material not checked", "sloped"])
}

#[test]
fn a_pocket_in_the_bottom_face_is_not_checked() -> TestResult {
    let part = with(&cut("20 mm, 15 mm", [50, 30, 5], "xy@0mm"));
    refused(
        "bottom",
        &part,
        &["uncut material not checked", "faces down"],
    )
}

#[test]
fn indexed_output_is_written_and_marked_unchecked() -> TestResult {
    let run = run("indexed", PLAIN, &["--indexed"])?;
    assert!(
        run.out.status.success(),
        "{}",
        String::from_utf8_lossy(&run.out.stderr)
    );
    assert!(run.nc.exists());
    let text = String::from_utf8_lossy(&run.out.stdout).into_owned();
    assert!(text.contains("uncut material: not checked"), "{text}");
    Ok(())
}

#[test]
fn two_bodies_are_refused_three_axis_and_tilted() -> TestResult {
    let part = format!(
        "body 2 \"Q\"\n{PLAIN}feature 2 box \"C\" body=2 {{\n origin = [120 mm, 0 mm, 0 mm]\n width = 20 mm\n depth = 20 mm\n height = 16 mm\n}}\n"
    );
    let modes: [&[&str]; 2] = [&[], &["--indexed", "--tilt-a", "30"]];
    for extra in modes {
        let run = run("bodies", &part, extra)?;
        let err = String::from_utf8_lossy(&run.out.stderr).into_owned();
        assert!(!run.out.status.success(), "{extra:?} was accepted");
        assert!(
            err.contains("one body and this part has 2, nothing written"),
            "{extra:?}: {err}"
        );
        assert!(!run.nc.exists() && !run.sheet.exists(), "{extra:?}");
    }
    Ok(())
}

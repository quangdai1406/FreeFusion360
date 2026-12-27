//! `calibr heal` refuses output that Calibr cannot re-import.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use cadr::brep::OriginFeature;
use calibr::features::kernel::kernel_import_step_bodies;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const REASON: &str = "assembly instances";

const TWO_BOX_DOC: &str = concat!(
    "calibr 1\n",
    "units mm\n",
    "lifecycle in_work\n",
    "body 1 \"A\"\n",
    "body 2 \"B\"\n",
    "feature 1 box \"A\" body=1 {\n",
    "    width = 10 mm\n",
    "    depth = 10 mm\n",
    "    height = 10 mm\n",
    "}\n",
    "feature 2 box \"B\" body=2 {\n",
    "    width = 5 mm\n",
    "    depth = 5 mm\n",
    "    height = 5 mm\n",
    "}\n"
);

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../calibr-step/tests/fixtures")
        .join(name)
}

fn scratch(name: &str) -> std::io::Result<PathBuf> {
    let dir = std::env::temp_dir().join(format!("calibr-cli-heal-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn calibr(args: &[&str]) -> std::io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_calibr"))
        .args(args)
        .output()
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

fn two_open_surfaces(dir: &Path) -> std::io::Result<PathBuf> {
    let source = std::fs::read_to_string(fixture("box_and_open_face.step"))?
        .replace("\r\n", "\n")
        .replace(
            "CLOSED_SHELL('', (#43, #73, #88, #100, #112, #121))",
            "OPEN_SHELL('', (#43, #73, #88, #100, #112))",
        )
        .replace("#121 = ADVANCED_FACE('', (#118), #120, .T.);\n", "")
        .replace(
            "MANIFOLD_SOLID_BREP('Part', #122)",
            "SHELL_BASED_SURFACE_MODEL('Part', (#122))",
        )
        .replace(
            "ADVANCED_BREP_SHAPE_REPRESENTATION",
            "MANIFOLD_SURFACE_SHAPE_REPRESENTATION",
        );
    let path = dir.join("two_open.step");
    std::fs::write(&path, source)?;
    Ok(path)
}

fn assert_refused(input: &Path, name: &str, counts: &str, extra: &[&str]) -> TestResult {
    let dir = scratch(name)?;
    let output = dir.join("healed.step");
    let (input, output) = (text(input), text(&output));
    let mut args = vec!["heal", input.as_str(), output.as_str()];
    args.extend_from_slice(extra);
    let out = calibr(&args)?;
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "heal succeeded: {err}");
    assert!(err.contains(counts), "{err}");
    assert!(err.contains("cannot re-import"), "{err}");
    assert!(err.contains(REASON), "{err}");
    assert!(out.stdout.is_empty(), "a report was printed");
    assert_eq!(std::fs::read_dir(&dir)?.count(), 0, "something was written");
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

fn heal(input: &Path, output: &Path) -> TestResult {
    let out = calibr(&["heal", &text(input), &text(output)])?;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(())
}

#[test]
fn solid_and_open_shell_is_refused() -> TestResult {
    let input = fixture("box_and_open_face.step");
    assert_refused(&input, "c1", "1 closed solid(s), 1 open surface(s)", &[])
}

#[test]
fn json_refusal_prints_no_report() -> TestResult {
    let input = fixture("box_and_open_face.step");
    assert_refused(
        &input,
        "c2",
        "1 closed solid(s), 1 open surface(s)",
        &["--json"],
    )
}

#[test]
fn refusal_leaves_an_existing_output_alone() -> TestResult {
    let dir = scratch("c3")?;
    let output = dir.join("healed.step");
    let original = std::fs::read(fixture("open_face.step"))?;
    std::fs::write(&output, &original)?;
    let input = text(&fixture("box_and_open_face.step"));
    let out = calibr(&["heal", &input, &text(&output)])?;
    assert!(!out.status.success());
    assert_eq!(std::fs::read(&output)?, original);
    assert_eq!(std::fs::read_dir(&dir)?.count(), 1);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn two_solids_are_refused() -> TestResult {
    let input = fixture("two_boxes.step");
    assert_refused(&input, "c4", "2 closed solid(s), 0 open surface(s)", &[])
}

#[test]
fn two_open_surfaces_are_refused() -> TestResult {
    let dir = scratch("c5-input")?;
    let input = two_open_surfaces(&dir)?;
    assert_refused(&input, "c5", "0 closed solid(s), 2 open surface(s)", &[])?;
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn one_closed_solid_is_written_and_passes_check() -> TestResult {
    let dir = scratch("c6")?;
    let doc = dir.join("one.calibr");
    std::fs::write(
        &doc,
        TWO_BOX_DOC
            .replace("body 2 \"B\"\n", "")
            .split("feature 2")
            .next()
            .unwrap_or_default(),
    )?;
    let plain = dir.join("plain.step");
    let export = calibr(&["export", "--geometry-only", &text(&doc), &text(&plain)])?;
    assert!(export.status.success());
    let healed = dir.join("healed.step");
    heal(&plain, &healed)?;
    let check = calibr(&["check", &text(&healed)])?;
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn one_open_shell_is_written_and_imports_as_a_surface() -> TestResult {
    let dir = scratch("c8")?;
    let healed = dir.join("healed.step");
    heal(&fixture("open_face.step"), &healed)?;
    let source = std::fs::read_to_string(&healed)?;
    let imported = kernel_import_step_bodies(&source, OriginFeature::new(0, 0))?;
    assert!(imported.solid.is_none());
    assert!(imported.surfaces.is_some());
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn two_bodies_with_history_are_written() -> TestResult {
    let dir = scratch("c9")?;
    let doc = dir.join("two.calibr");
    std::fs::write(&doc, TWO_BOX_DOC)?;
    let step = dir.join("two.step");
    let converted = calibr(&["convert", &text(&doc), &text(&step)])?;
    assert!(converted.status.success());
    let healed = dir.join("healed.step");
    heal(&step, &healed)?;
    assert!(std::fs::read_to_string(&healed)?.contains("/* CALIBR1 "));
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

fn with_history(dir: &Path, source: &Path) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let doc = dir.join("history.calibr");
    let step = dir.join("history.step");
    for (from, to) in [(source, &doc), (&doc, &step)] {
        let out = calibr(&["convert", &text(from), &text(to)])?;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    assert!(std::fs::read_to_string(&step)?.contains("/* CALIBR1 "));
    Ok(step)
}

#[test]
fn history_solid_and_open_shell_is_refused() -> TestResult {
    let dir = scratch("h1-input")?;
    let input = with_history(&dir, &fixture("box_and_open_face.step"))?;
    let counts = "1 closed solid(s), 1 open surface(s)";
    assert_refused(&input, "h1", counts, &[])?;
    assert_refused(&input, "h2", counts, &["--json"])?;
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn history_refusal_leaves_an_existing_output_alone() -> TestResult {
    let inputs = scratch("h3-input")?;
    let input = with_history(&inputs, &fixture("box_and_open_face.step"))?;
    let dir = scratch("h3")?;
    let output = dir.join("healed.step");
    let original = std::fs::read(fixture("open_face.step"))?;
    std::fs::write(&output, &original)?;
    let out = calibr(&["heal", &text(&input), &text(&output)])?;
    assert!(!out.status.success());
    assert_eq!(std::fs::read(&output)?, original);
    assert_eq!(std::fs::read_dir(&dir)?.count(), 1);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&inputs);
    Ok(())
}

#[test]
fn history_two_open_surfaces_are_refused() -> TestResult {
    let dir = scratch("h4-input")?;
    let input = with_history(&dir, &two_open_surfaces(&dir)?)?;
    assert_refused(&input, "h4", "0 closed solid(s), 2 open surface(s)", &[])?;
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn history_single_open_shell_is_written() -> TestResult {
    let dir = scratch("h5")?;
    let input = with_history(&dir, &fixture("open_face.step"))?;
    let healed = dir.join("healed.step");
    heal(&input, &healed)?;
    assert!(std::fs::read_to_string(&healed)?.contains("/* CALIBR1 "));
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

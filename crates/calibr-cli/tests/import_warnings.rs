//! Import warnings and body counts from the `calibr` binary.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const WARNING: &str = "open/unclosed shell";

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../calibr-step/tests/fixtures")
        .join(name)
}

fn scratch(name: &str) -> std::io::Result<PathBuf> {
    let dir = std::env::temp_dir().join(format!("calibr-cli-warn-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn calibr(args: &[&str]) -> std::io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_calibr"))
        .args(args)
        .output()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn json(out: &Output) -> Result<Value, serde_json::Error> {
    serde_json::from_slice(&out.stdout)
}

fn text(path: &Path) -> String {
    path.display().to_string()
}

#[test]
fn regen_prints_and_lists_the_warning() -> TestResult {
    let step = text(&fixture("open_face.step"));
    let out = calibr(&["regen", &step, "--json"])?;
    assert!(out.status.success());
    assert!(stderr(&out).contains(WARNING), "{}", stderr(&out));
    let report = json(&out)?;
    assert!(report["warnings"].to_string().contains(WARNING), "{report}");
    Ok(())
}

#[test]
fn every_evaluating_command_prints_the_warning() -> TestResult {
    let dir = scratch("commands")?;
    let step = text(&fixture("box_and_open_face.step"));
    let calibr_doc = text(&dir.join("doc.calibr"));
    let plain = text(&dir.join("plain.step"));
    let again = text(&dir.join("again.step"));
    let iges = text(&dir.join("out.igs"));
    let mut silent = Vec::new();
    for args in [
        vec!["convert", &step, &calibr_doc],
        vec!["convert", &step, &again],
        vec!["convert", &calibr_doc, &iges],
        vec!["check", &step],
        vec!["export", "--geometry-only", &calibr_doc, &plain],
    ] {
        let out = calibr(&args)?;
        let refused = args.contains(&again.as_str()) || args.contains(&plain.as_str());
        let expected = args[0] != "check" && !refused;
        assert_eq!(out.status.success(), expected, "{args:?}: {}", stderr(&out));
        if !stderr(&out).contains(WARNING) {
            silent.push(format!("{args:?}"));
        }
    }
    assert!(silent.is_empty(), "{silent:#?}");
    assert!(!dir.join("again.step").exists());
    assert!(!dir.join("plain.step").exists());
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn convert_to_calibr_counts_the_evaluated_bodies() -> TestResult {
    let dir = scratch("count")?;
    let step = text(&fixture("box_and_open_face.step"));
    let out = calibr(&["convert", &step, &text(&dir.join("doc.calibr")), "--json"])?;
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(json(&out)?["bodies"], Value::from(2));
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn a_clean_step_has_no_warning_line_or_field() -> TestResult {
    let dir = scratch("clean")?;
    let step = text(&fixture("seamless_rounded_puck.step"));
    let regen = calibr(&["regen", &step, "--json"])?;
    assert!(regen.status.success());
    assert!(json(&regen)?.get("warnings").is_none());
    let convert = calibr(&["convert", &step, &text(&dir.join("doc.calibr")), "--json"])?;
    assert_eq!(json(&convert)?["bodies"], Value::from(1));
    for out in [regen, convert] {
        assert!(!stderr(&out).contains("warning:"), "{}", stderr(&out));
    }
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

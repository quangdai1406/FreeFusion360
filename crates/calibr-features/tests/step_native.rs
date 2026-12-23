//! Native STEP file: the Calibr history comment round trips, and files without a usable history open as geometry.

use std::collections::BTreeMap;
use std::error::Error;

use calibr_features::{EvaluatorConfig, Opened, evaluate_document, open_step, save_step};
use calibr_model::{CstDocument, encode_payload};
use calibr_step::{StepImportConfig, import_step};

type TestResult = Result<(), Box<dyn Error>>;

const HEADER: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Part\"\n";

fn parse(features: &str) -> Result<CstDocument, Box<dyn Error>> {
    Ok(CstDocument::parse(&format!("{HEADER}{features}"))?)
}

fn box_doc(dx: &str) -> Result<CstDocument, Box<dyn Error>> {
    parse(&format!(
        "feature 1 box \"Box\" body=1 {{\n    dx = {dx} mm\n    dy = 20 mm\n    dz = 30 mm\n}}\n"
    ))
}

fn round_trip(doc: &CstDocument) -> Result<CstDocument, Box<dyn Error>> {
    let text = save_step(doc, "part")?;
    match open_step(&text)? {
        Opened::History(back) => Ok(back),
        Opened::GeometryOnly { reason, .. } => {
            Err(format!("expected history, got geometry only: {reason}").into())
        }
    }
}

fn history_line(text: &str) -> Result<&str, Box<dyn Error>> {
    text.lines()
        .find(|line| line.starts_with("/* CALIBR1 "))
        .ok_or_else(|| "no CALIBR1 comment".into())
}

fn reason_of(text: &str) -> Result<String, Box<dyn Error>> {
    match open_step(text)? {
        Opened::GeometryOnly { reason, .. } => Ok(reason),
        Opened::History(_) => Err("expected geometry only".into()),
    }
}

#[test]
fn history_round_trips_text_that_looks_like_a_comment() -> TestResult {
    let payload = encode_payload("note */ /* 100% \n end");
    let doc = parse(&format!(
        "step_payload \"note\" \"{payload}\"\nfeature 1 box \"Box\" body=1 {{\n    dx = 12.5 mm\n    dy = 20 mm\n    dz = 30 mm\n}}\n"
    ))?;
    let back = round_trip(&doc)?;
    assert_eq!(back, doc);
    assert_eq!(
        back.step_payloads().first().map(|p| p.payload.as_str()),
        Some(payload.as_str())
    );
    let text = save_step(&doc, "part")?;
    let line = history_line(&text)?;
    let inner = line
        .strip_prefix("/* ")
        .and_then(|rest| rest.strip_suffix(" */"))
        .ok_or("comment is not /* ... */")?;
    assert!(!inner.contains("*/") && !inner.contains("/*"));
    Ok(())
}

#[test]
fn another_tool_reads_the_geometry() -> TestResult {
    let text = save_step(&box_doc("12.5")?, "part")?;
    let step = import_step(&text, &StepImportConfig::default())?;
    assert_eq!(step.bodies.len(), 1);
    Ok(())
}

#[test]
fn sketch_only_document_round_trips() -> TestResult {
    let doc = parse("feature 1 sketch \"PlateSketch\" body=1\n")?;
    assert_eq!(round_trip(&doc)?, doc);
    Ok(())
}

#[test]
fn document_with_a_failing_feature_round_trips() -> TestResult {
    let doc = parse("feature 1 import \"Missing\" body=1 payload=\"nope\"\n")?;
    assert!(evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default()).is_err());
    assert_eq!(round_trip(&doc)?, doc);
    Ok(())
}

#[test]
fn document_whose_first_feature_is_an_import_round_trips() -> TestResult {
    let source_step = save_step(&box_doc("12.5")?, "part")?;
    let doc = parse(&format!(
        "step_payload \"geometry\" \"{}\"\nfeature 1 import \"Imported\" body=1 payload=\"geometry\"\n",
        encode_payload(&source_step)
    ))?;
    assert_eq!(round_trip(&doc)?, doc);
    Ok(())
}

#[test]
fn file_without_a_comment_opens_as_geometry() -> TestResult {
    let saved = save_step(&box_doc("12.5")?, "part")?;
    let plain: String = saved
        .lines()
        .filter(|line| !line.starts_with("/* CALIBR1 "))
        .map(|line| format!("{line}\n"))
        .collect();
    match open_step(&plain)? {
        Opened::GeometryOnly { doc, reason } => {
            assert!(!reason.is_empty());
            let eval =
                evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())?;
            assert_eq!(eval.bodies.len(), 1);
        }
        Opened::History(_) => {
            return Err("a file without a comment must not open as history".into());
        }
    }
    Ok(())
}

#[test]
fn geometry_changed_outside_calibr_reports_a_mismatch() -> TestResult {
    let saved = save_step(&box_doc("12.5")?, "part")?;
    let line = history_line(&saved)?;
    let at = saved.find(line).ok_or("comment not found")? + line.len();
    let (head, tail) = saved.split_at(at);
    let edited = format!("{head}{}", tail.replacen("12.5", "13.5", 1));
    assert_ne!(edited, saved);
    let reason = reason_of(&edited)?;
    assert!(reason.contains("changed outside Calibr"), "{reason}");
    Ok(())
}

#[test]
fn unreadable_history_falls_back_to_geometry() -> TestResult {
    let saved = save_step(&box_doc("12.5")?, "part")?;
    let line = history_line(&saved)?;
    let hash = line
        .split(' ')
        .nth(2)
        .ok_or("comment has no geometry hash")?;
    let broken = format!("/* CALIBR1 {hash} %ZZ */");
    let reason = reason_of(&saved.replacen(line, &broken, 1))?;
    assert!(reason.contains("unreadable"), "{reason}");
    Ok(())
}

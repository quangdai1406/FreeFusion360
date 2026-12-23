//! Native STEP file: the Calibr history comment round trips, and files without a usable history open as geometry.

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::PathBuf;

use calibr_features::{
    EvaluatorConfig, Opened, evaluate_document, open_step, save_step, save_step_file,
};
use calibr_model::{
    ContentHash, CstDocument, decode_history, decode_payload, encode_history, encode_payload,
    history_comment, parse_history_comment,
};
use calibr_step::{StepBodyKind, StepImportConfig, import_step};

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

fn saved_text(doc: &CstDocument) -> Result<String, Box<dyn Error>> {
    Ok(save_step(doc, "part")?.text)
}

fn round_trip(doc: &CstDocument) -> Result<CstDocument, Box<dyn Error>> {
    let text = saved_text(doc)?;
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

fn geometry_only_doc(text: &str) -> Result<CstDocument, Box<dyn Error>> {
    match open_step(text)? {
        Opened::GeometryOnly { doc, .. } => Ok(doc),
        Opened::History(_) => Err("expected geometry only".into()),
    }
}

fn without_history_comments(text: &str) -> String {
    text.lines()
        .filter(|line| !line.starts_with("/* CALIBR1 "))
        .map(|line| format!("{line}\n"))
        .collect()
}

fn foreign_step() -> Result<String, Box<dyn Error>> {
    let saved = saved_text(&box_doc("12.5")?)?;
    let plain = without_history_comments(&saved);
    Ok(plain.replacen(
        "ENDSEC;\nDATA;\n",
        "ENDSEC;\nDATA;\n/* exported by another tool */\n",
        1,
    ))
}

fn geometry_edited(saved: &str) -> Result<String, Box<dyn Error>> {
    let line = history_line(saved)?;
    let at = saved.find(line).ok_or("comment not found")? + line.len();
    let (head, tail) = saved.split_at(at);
    let edited = format!("{head}{}", tail.replacen("12.5", "13.5", 1));
    assert_ne!(edited, saved);
    Ok(edited)
}

fn scratch_dir(test: &str) -> Result<PathBuf, Box<dyn Error>> {
    let dir =
        std::env::temp_dir().join(format!("calibr_step_native_{}_{test}", std::process::id()));
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    fs::create_dir_all(&dir)?;
    Ok(dir)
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
    let text = saved_text(&doc)?;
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
    let text = saved_text(&box_doc("12.5")?)?;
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
    assert!(save_step(&doc, "part")?.warning.is_some());
    assert_eq!(round_trip(&doc)?, doc);
    Ok(())
}

#[test]
fn document_whose_first_feature_is_an_import_round_trips() -> TestResult {
    let source_step = without_history_comments(&saved_text(&box_doc("12.5")?)?);
    let doc = parse(&format!(
        "step_payload \"geometry\" \"{}\"\nfeature 1 import \"Imported\" body=1 payload=\"geometry\"\n",
        encode_payload(&source_step)
    ))?;
    assert_eq!(round_trip(&doc)?, doc);
    Ok(())
}

#[test]
fn file_without_a_comment_opens_as_geometry() -> TestResult {
    let plain = without_history_comments(&saved_text(&box_doc("12.5")?)?);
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
    let reason = reason_of(&geometry_edited(&saved_text(&box_doc("12.5")?)?)?)?;
    assert!(reason.contains("changed outside Calibr"), "{reason}");
    Ok(())
}

#[test]
fn unreadable_history_falls_back_to_geometry() -> TestResult {
    let saved = saved_text(&box_doc("12.5")?)?;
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

#[test]
fn mismatched_history_is_not_read() -> TestResult {
    let saved = saved_text(&box_doc("12.5")?)?;
    let line = history_line(&saved)?;
    let hash = line
        .split(' ')
        .nth(2)
        .ok_or("comment has no geometry hash")?;
    let broken = format!("/* CALIBR1 {hash} %ZZ */");
    let edited = geometry_edited(&saved.replacen(line, &broken, 1))?;
    let reason = reason_of(&edited)?;
    assert!(reason.contains("changed outside Calibr"), "{reason}");
    Ok(())
}

#[test]
fn saving_an_unedited_import_keeps_the_original_bytes() -> TestResult {
    let original = foreign_step()?;
    let doc = geometry_only_doc(&original)?;
    let saved = save_step(&doc, "part")?;
    assert_eq!(without_history_comments(&saved.text), original);
    assert_eq!(saved.text.matches("/* CALIBR1 ").count(), 1);
    assert!(saved.warning.is_none());
    Ok(())
}

#[test]
fn changed_geometry_drops_stale_history() -> TestResult {
    let edited = geometry_edited(&saved_text(&box_doc("12.5")?)?)?;
    let Opened::GeometryOnly { doc, reason } = open_step(&edited)? else {
        return Err("changed geometry must not open as history".into());
    };
    assert!(reason.contains("changed outside Calibr"), "{reason}");
    assert_ne!(doc, box_doc("12.5")?);
    Ok(())
}

#[test]
fn outside_edit_keeps_the_old_history() -> TestResult {
    let original = saved_text(&box_doc("12.5")?)?;
    let old_line = history_line(&original)?.to_string();
    let doc = geometry_only_doc(&geometry_edited(&original)?)?;
    let resaved = saved_text(&doc)?;
    let kept = old_line.replacen("CALIBR1 ", "CALIBR1-OLD ", 1);
    assert!(
        resaved.lines().any(|line| line == kept),
        "old history was dropped"
    );
    assert_eq!(resaved.matches("/* CALIBR1 ").count(), 1);
    assert!(matches!(open_step(&resaved)?, Opened::History(_)));
    Ok(())
}

#[test]
fn edited_import_keeps_the_old_history_comment() -> TestResult {
    let original = saved_text(&box_doc("12.5")?)?;
    let old_line = history_line(&original)?.to_string();
    let doc = geometry_only_doc(&geometry_edited(&original)?)?;
    let edited = CstDocument::parse(&format!(
        "{}feature 2 sketch \"Note\" body=1\n",
        doc.to_text()
    ))?;
    let saved = save_step(&edited, "part")?;
    let kept = old_line.replacen("CALIBR1 ", "CALIBR1-OLD ", 1);
    assert!(
        saved.text.lines().any(|line| line == kept),
        "old history was dropped"
    );
    Ok(())
}

#[test]
fn failing_feature_keeps_the_last_good_geometry() -> TestResult {
    let doc = parse(
        "feature 1 box \"Box\" body=1 {\n    dx = 12.5 mm\n    dy = 20 mm\n    dz = 30 mm\n}\nfeature 2 import \"Missing\" body=1 payload=\"nope\"\n",
    )?;
    let saved = save_step(&doc, "part")?;
    let warning = saved
        .warning
        .ok_or("a failing document must give a warning")?;
    assert!(!warning.is_empty());
    let step = import_step(&saved.text, &StepImportConfig::default())?;
    assert_eq!(step.bodies.len(), 1);
    assert!(matches!(open_step(&saved.text)?, Opened::History(back) if back == doc));
    Ok(())
}

#[test]
fn first_overwrite_writes_a_backup() -> TestResult {
    let dir = scratch_dir("first_overwrite")?;
    let path = dir.join("part.step");
    let foreign = foreign_step()?;
    fs::write(&path, &foreign)?;
    let warning = save_step_file(&path, &box_doc("20")?)?;
    assert!(warning.is_none());
    assert_eq!(fs::read_to_string(dir.join("part.step.bak"))?, foreign);
    assert!(matches!(
        open_step(&fs::read_to_string(&path)?)?,
        Opened::History(_)
    ));
    Ok(())
}

#[test]
fn existing_backup_is_never_overwritten() -> TestResult {
    let dir = scratch_dir("existing_backup")?;
    let path = dir.join("part.step");
    let foreign = foreign_step()?;
    fs::write(&path, &foreign)?;
    fs::write(dir.join("part.step.bak"), "older copy")?;
    save_step_file(&path, &box_doc("20")?)?;
    assert_eq!(fs::read_to_string(dir.join("part.step.bak"))?, "older copy");
    assert_eq!(fs::read_to_string(dir.join("part.step.bak.1"))?, foreign);
    Ok(())
}

#[test]
fn calibr_written_file_gets_no_backup() -> TestResult {
    let dir = scratch_dir("no_backup")?;
    let path = dir.join("part.step");
    save_step_file(&path, &box_doc("20")?)?;
    save_step_file(&path, &box_doc("30")?)?;
    assert!(!dir.join("part.step.bak").exists());
    Ok(())
}

#[test]
fn history_keeps_trailing_spaces_after_a_newline() -> TestResult {
    let doc = parse("feature 1 sketch \"PlateSketch\" body=1\n \n   ")?;
    assert!(doc.to_text().ends_with("   "), "{:?}", doc.to_text());
    assert_eq!(round_trip(&doc)?, doc);
    Ok(())
}

#[test]
fn history_keeps_trailing_spaces_on_the_last_line() -> TestResult {
    let doc = parse("feature 1 sketch \"PlateSketch\" body=1   ")?;
    assert_eq!(round_trip(&doc)?, doc);
    Ok(())
}

fn edit_step_data(text: &str, from: &str, to: &str) -> Result<String, Box<dyn Error>> {
    let data_start = text.rfind("*/").map_or(0, |at| at + 2);
    let at = text[data_start..]
        .find(from)
        .ok_or("value not found in the STEP data")?
        + data_start;
    Ok(format!("{}{to}{}", &text[..at], &text[at + from.len()..]))
}

#[test]
fn embedded_copy_of_an_outside_edit_has_no_calibr_comments() -> TestResult {
    let edited = edit_step_data(&saved_text(&box_doc("12.5")?)?, "12.5", "13.5")?;
    let doc = geometry_only_doc(&edited)?;
    let embedded = doc
        .step_payloads()
        .into_iter()
        .find(|payload| payload.id == "geometry")
        .ok_or("no embedded geometry")?;
    let text = decode_payload(&embedded.payload)?;
    assert!(!text.contains("CALIBR1"), "embedded copy kept a history");
    Ok(())
}

#[test]
fn repeated_outside_edits_keep_every_history_and_grow_linearly() -> TestResult {
    let values = ["12.5", "13.5", "14.5", "15.5", "16.5", "17.5", "18.5"];
    let mut text = saved_text(&box_doc(values[0])?)?;
    let mut sizes = Vec::new();
    for (cycle, pair) in values.windows(2).enumerate() {
        let edited = edit_step_data(&text, pair[0], pair[1])?;
        text = saved_text(&geometry_only_doc(&edited)?)?;
        let olds = cycle + 1;
        assert_eq!(
            text.matches("/* CALIBR1-OLD ").count(),
            olds,
            "cycle {cycle}"
        );
        assert_eq!(text.matches("CALIBR1").count(), olds + 1, "cycle {cycle}");
        sizes.push(text.len());
    }
    let deltas: Vec<usize> = sizes.windows(2).map(|w| w[1] - w[0]).collect();
    let (min, max) = (
        deltas.iter().copied().min().ok_or("no deltas")?,
        deltas.iter().copied().max().ok_or("no deltas")?,
    );
    assert!(max <= 2 * min, "growth is not linear: {deltas:?}");
    Ok(())
}

const SHELLED_BOX: &str = "feature 1 box \"Shell\" body=1 {\n    dx = 20 mm\n    dy = 20 mm\n    dz = 20 mm\n}\nfeature 2 shell \"Hollow\" body=1 {\n    thickness = 2 mm\n}\n";

#[test]
fn a_shelled_box_reimports_as_one_closed_solid_with_twelve_faces() -> TestResult {
    let text = saved_text(&parse(SHELLED_BOX)?)?;
    assert_eq!(text.matches("BREP_WITH_VOIDS").count(), 1);
    let step = import_step(&text, &StepImportConfig::default())?;
    assert_eq!(step.bodies.len(), 1);
    assert!(matches!(step.bodies[0].kind, StepBodyKind::ClosedSolid(_)));
    assert_eq!(step.model.faces.len(), 12);
    Ok(())
}

#[test]
fn two_bodies_keep_the_cavity_of_a_shelled_body() -> TestResult {
    let doc = parse(&format!(
        "body 2 \"Second\"\n{SHELLED_BOX}feature 3 box \"Other\" body=2 {{\n    dx = 5 mm\n    dy = 5 mm\n    dz = 5 mm\n}}\n"
    ))?;
    let text = saved_text(&doc)?;
    assert_eq!(text.matches("BREP_WITH_VOIDS").count(), 1);
    let step = import_step(&text, &StepImportConfig::default())?;
    assert_eq!(step.bodies.len(), 2);
    Ok(())
}

fn with_history_source(saved: &str, from: &str, to: &str) -> Result<String, Box<dyn Error>> {
    let line = history_line(saved)?;
    let body = line.trim_start_matches("/* ").trim_end_matches(" */");
    let (hash_hex, encoded) = parse_history_comment(body).ok_or("no history comment")?;
    let source = decode_history(encoded)?;
    let edited = source.replacen(from, to, 1);
    assert_ne!(edited, source);
    let hash = ContentHash::from_hex(hash_hex).map_err(|err| format!("{err:?}"))?;
    let comment = history_comment(&hash, &encode_history(&edited));
    Ok(saved.replacen(line, &format!("/* {comment} */"), 1))
}

#[test]
fn deeply_nested_history_expression_falls_back_to_geometry() -> TestResult {
    let saved = saved_text(&parse("param x = 1\n")?)?;
    let deep = format!("{}1{}", "(".repeat(20_000), ")".repeat(20_000));
    let text = with_history_source(&saved, "param x = 1", &format!("param x = {deep}"))?;
    let reason = reason_of(&text)?;
    assert!(reason.contains("unreadable"), "{reason}");
    Ok(())
}

#[test]
fn comment_opener_inside_a_string_does_not_hide_the_history() -> TestResult {
    let saved = saved_text(&box_doc("12.5")?)?;
    let noted = saved.replacen(
        "FILE_DESCRIPTION(('STEP AP242')",
        "FILE_DESCRIPTION(('see /* note')",
        1,
    );
    assert_ne!(noted, saved);
    let doc = geometry_only_doc(&geometry_edited(&noted)?)?;
    let resaved = save_step(&doc, "part")?.text;
    assert_eq!(resaved.matches("/* CALIBR1 ").count(), 1, "{resaved}");
    assert_eq!(resaved.matches("CALIBR1-OLD ").count(), 1, "{resaved}");
    assert!(matches!(open_step(&resaved)?, Opened::History(_)));
    Ok(())
}

#[test]
fn minified_data_section_can_be_saved() -> TestResult {
    let plain = without_history_comments(&saved_text(&box_doc("12.5")?)?);
    let minified = plain.replacen("ENDSEC;\nDATA;\n", "ENDSEC;DATA;", 1);
    assert_ne!(minified, plain);
    let doc = geometry_only_doc(&minified)?;
    let text = saved_text(&doc)?;
    assert!(matches!(open_step(&text)?, Opened::History(_)));
    Ok(())
}

#[test]
fn header_comment_with_a_data_line_does_not_break_the_save() -> TestResult {
    let plain = without_history_comments(&saved_text(&box_doc("12.5")?)?);
    let noted = plain.replacen("HEADER;\n", "HEADER;\n/* exported\nDATA;\n by hand */\n", 1);
    let doc = geometry_only_doc(&noted)?;
    let text = saved_text(&doc)?;
    assert!(text.contains("/* exported\nDATA;\n by hand */"), "{text}");
    assert!(matches!(open_step(&text)?, Opened::History(_)));
    Ok(())
}

#[test]
fn data_keyword_may_be_followed_by_space_or_comment_before_the_semicolon() -> TestResult {
    let plain = without_history_comments(&saved_text(&box_doc("12.5")?)?);
    for data in ["DATA ;", "DATA/*x*/;", "DATA\n;"] {
        let edited = plain.replacen("DATA;\n", &format!("{data}\n"), 1);
        assert_ne!(edited, plain);
        let doc = geometry_only_doc(&edited)?;
        let text = saved_text(&doc)?;
        assert!(matches!(open_step(&text)?, Opened::History(_)), "{data}");
    }
    Ok(())
}

//! Native STEP document: AP242 geometry plus one `CALIBR1` Part 21 comment that holds the Calibr history.

use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::fs;
#[cfg(not(target_arch = "wasm32"))]
use std::io::ErrorKind;
use std::ops::Range;
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};

use cadr::brep::BrepModel;
use calibr_model::step_native::HISTORY_TAG;
use calibr_model::{
    ContentHash, CstDocument, CstItem, FeatureId, decode_history, decode_payload, encode_history,
    encode_payload, history_comment, parse_history_comment,
};
#[cfg(not(target_arch = "wasm32"))]
use calibr_model::{write_atomic, write_atomic_str};
use calibr_step::{
    P21Entity, P21File, P21Header, StepBody, StepBodyKind, StepError, StepExportConfig,
    StepPlacement, export_step, parse_p21, write_p21,
};

use crate::error::FeatureError;
use crate::evaluator::{BodyState, EvaluatorConfig, PartEvaluation, evaluate_document};
use crate::kernel::{copy_body_faces_into_model, copy_solid_keeping_voids};

const GEOMETRY_ONLY_HEADER: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Part\"\n";
const DATA_MARKER: &str = "ENDSEC;\nDATA;\n";
const OLD_HISTORY_TAG: &str = "CALIBR1-OLD";
const RETIRED_PAYLOAD: &str = "retired";

/// Result of opening a STEP file as a Calibr document.
#[derive(Debug, Clone, PartialEq)]
pub enum Opened {
    /// The file carries a history whose geometry hash matches the geometry in the file.
    History(CstDocument),
    /// The file is plain geometry; `doc` imports it, and `reason` says why no history was used.
    GeometryOnly {
        /// Document that imports the file's geometry through an `import` feature.
        doc: CstDocument,
        /// Why the stored history was not used.
        reason: String,
    },
}

/// STEP text from [`save_step`], with the evaluation error when the geometry is not the whole document.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedStep {
    /// STEP text to write.
    pub text: String,
    /// Set when the document does not evaluate; the geometry is then from the last feature that does.
    pub warning: Option<String>,
}

/// Opens STEP text as a Calibr document, using the embedded history when it matches the geometry.
pub fn open_step(text: &str) -> Result<Opened, FeatureError> {
    let file = parse_p21(text)?;
    let histories: Vec<(&str, &str)> = file
        .comments
        .iter()
        .filter_map(|comment| parse_history_comment(comment))
        .collect();
    let retired: Vec<String> = file
        .comments
        .iter()
        .filter(|comment| comment.starts_with(&format!("{OLD_HISTORY_TAG} ")))
        .cloned()
        .collect();
    let (hash_hex, encoded) = match histories.as_slice() {
        [] => return geometry_only(text, "no Calibr history in this file"),
        [only] => *only,
        _ => return geometry_only(text, "more than one Calibr history comment in this file"),
    };
    let Ok(stored) = ContentHash::from_hex(hash_hex) else {
        return geometry_only(text, "history comment has a malformed geometry hash");
    };
    if stored != geometry_hash(&file.entities) {
        return geometry_only(
            text,
            "the geometry was changed outside Calibr; the stored history was not applied",
        );
    }
    match decode_history(encoded).and_then(|source| CstDocument::parse(&source)) {
        Ok(doc) => Ok(Opened::History(with_retired(doc, &retired)?)),
        Err(err) => geometry_only(text, &format!("history is unreadable: {err}")),
    }
}

/// Writes `doc` as STEP text: the geometry, then the history and each retired history as a comment.
pub fn save_step(doc: &CstDocument, name: &str) -> Result<SavedStep, FeatureError> {
    let mut retired = retired_bodies(doc)?;
    let mut core = without_retired(doc)?;
    let (geometry, warning) = match unedited_import(&core)? {
        Some(original) => {
            let (plain, found) = strip_calibr_comments(&original);
            if !found.is_empty() {
                core = geometry_only_document(&plain)?;
                retired.extend(found);
            }
            (plain, None)
        }
        None => geometry_for_save(&core, name)?,
    };
    let parsed = parse_p21(&geometry)?;
    let encoded = encode_history(&core.to_text());
    let mut comments = vec![history_comment(&geometry_hash(&parsed.entities), &encoded)];
    comments.extend(retired);
    Ok(SavedStep {
        text: insert_comments(&geometry, &comments)?,
        warning,
    })
}

#[cfg(not(target_arch = "wasm32"))]
/// Saves `doc` to `path` with [`save_step`] atomically, first backing up a file Calibr did not write.
pub fn save_step_file(path: &Path, doc: &CstDocument) -> Result<Option<String>, FeatureError> {
    let name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .ok_or_else(|| FeatureError::InvalidParameter("STEP file name is not UTF-8".to_string()))?;
    let saved = save_step(doc, name)?;
    if let Some(existing) = read_existing(path)?
        && !is_calibr_file(&existing)
    {
        write_backup(path, &existing)?;
    }
    write_atomic_str(path, &saved.text)?;
    Ok(saved.warning)
}

/// Plain AP242 geometry of the evaluated bodies of `doc`, with no Calibr history, and the import warnings; fails when no solid evaluates.
pub fn export_geometry_only(
    doc: &CstDocument,
    name: &str,
) -> Result<(String, Vec<String>), FeatureError> {
    let eval = evaluate_document(doc, None, &BTreeMap::new(), &EvaluatorConfig::default())?;
    if eval.bodies.is_empty() {
        return Err(FeatureError::InvalidParameter(
            "the document has no solid bodies to export".to_string(),
        ));
    }
    Ok((export_bodies(&eval, name)?, eval.warnings))
}

#[cfg(not(target_arch = "wasm32"))]
/// Saves `doc` to `path` with [`save_step`], keeping a copy of the file already there when its bytes differ.
pub fn save_step_file_with_copy(
    path: &Path,
    doc: &CstDocument,
) -> Result<Option<String>, FeatureError> {
    let saved = save_step(doc, step_name(path)?)?;
    write_keeping_copy(path, saved.text.as_bytes())?;
    Ok(saved.warning)
}

#[cfg(not(target_arch = "wasm32"))]
/// Writes `bytes` to `path` atomically, first copying the file already there when its bytes differ.
pub fn write_keeping_copy(path: &Path, bytes: &[u8]) -> Result<(), FeatureError> {
    if let Some(existing) = read_existing(path)?
        && existing.as_slice() != bytes
    {
        write_backup(path, &existing)?;
    }
    write_atomic(path, bytes)?;
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
/// Writes STEP text that carries no history to `path`, keeping a copy of the file already there when its bytes differ.
pub fn write_plain_step_file(path: &Path, text: &str) -> Result<(), FeatureError> {
    write_keeping_copy(path, text.as_bytes())
}

/// `output` STEP text with the retired histories of `input` carried in as `CALIBR1-OLD` comments.
pub fn carry_retired_history(input: &str, output: &str) -> Result<String, FeatureError> {
    let (_, retired) = strip_calibr_comments(input);
    if retired.is_empty() {
        return Ok(output.to_string());
    }
    insert_comments(output, &retired)
}

#[cfg(not(target_arch = "wasm32"))]
fn step_name(path: &Path) -> Result<&str, FeatureError> {
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .ok_or_else(|| FeatureError::InvalidParameter("STEP file name is not UTF-8".to_string()))
}

fn geometry_only(step: &str, reason: &str) -> Result<Opened, FeatureError> {
    let (plain, retired) = strip_calibr_comments(step);
    Ok(Opened::GeometryOnly {
        doc: with_retired(geometry_only_document(&plain)?, &retired)?,
        reason: reason.to_string(),
    })
}

fn geometry_only_document(step: &str) -> Result<CstDocument, FeatureError> {
    let source = format!(
        "{GEOMETRY_ONLY_HEADER}step_payload \"geometry\" \"{}\"\nfeature 1 import \"Imported\" body=1 payload=\"geometry\"\n",
        encode_payload(step)
    );
    Ok(CstDocument::parse(&source)?)
}

fn unedited_import(core: &CstDocument) -> Result<Option<String>, FeatureError> {
    let payloads = core.step_payloads();
    let [payload] = payloads.as_slice() else {
        return Ok(None);
    };
    let original = decode_payload(&payload.payload)?;
    let expected = geometry_only_document(&original)?;
    Ok((expected == *core).then_some(original))
}

/// Removes the Calibr history comments from `step`, returning the rest of the text and the retired bodies.
fn strip_calibr_comments(step: &str) -> (String, Vec<String>) {
    let mut plain = String::with_capacity(step.len());
    let mut retired = Vec::new();
    let mut copied = 0;
    for (kind, span) in lex_spans(step) {
        if kind != Lex::Comment {
            continue;
        }
        let Some(body) = step[span.clone()]
            .strip_prefix("/*")
            .and_then(|rest| rest.strip_suffix("*/"))
        else {
            continue;
        };
        let Some(old) = retired_body(body) else {
            continue;
        };
        plain.push_str(&step[copied..span.start]);
        retired.push(old);
        copied = span.end;
        if step[copied..].starts_with('\n') {
            copied += 1;
        }
    }
    plain.push_str(&step[copied..]);
    (plain, retired)
}

/// Kind of a span of STEP text: code, a `'...'` string, or a `/* ... */` comment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lex {
    Code,
    Text,
    Comment,
}

/// Splits `step` into consecutive spans that cover all of it, telling strings and comments apart from code.
fn lex_spans(step: &str) -> Vec<(Lex, Range<usize>)> {
    let bytes = step.as_bytes();
    let mut spans = Vec::new();
    let mut start = 0;
    let mut at = 0;
    while at < bytes.len() {
        let (kind, end) = match bytes[at] {
            b'\'' => (Lex::Text, string_end(bytes, at)),
            b'/' if bytes.get(at + 1) == Some(&b'*') => (Lex::Comment, comment_end(bytes, at)),
            _ => {
                at += 1;
                continue;
            }
        };
        if start < at {
            spans.push((Lex::Code, start..at));
        }
        spans.push((kind, at..end));
        start = end;
        at = end;
    }
    if start < bytes.len() {
        spans.push((Lex::Code, start..bytes.len()));
    }
    spans
}

/// End of the `'...'` string that starts at `start`; a doubled quote inside is an escaped quote.
fn string_end(bytes: &[u8], start: usize) -> usize {
    let mut at = start + 1;
    while at < bytes.len() {
        if bytes[at] == b'\'' {
            if bytes.get(at + 1) == Some(&b'\'') {
                at += 2;
                continue;
            }
            return at + 1;
        }
        at += 1;
    }
    bytes.len()
}

/// End of the `/* ... */` comment that starts at `start`; an unterminated comment runs to the end.
fn comment_end(bytes: &[u8], start: usize) -> usize {
    bytes[start + 2..]
        .windows(2)
        .position(|pair| pair == b"*/")
        .map_or(bytes.len(), |found| start + 2 + found + 2)
}

fn retired_body(comment: &str) -> Option<String> {
    let body = comment.trim();
    if let Some(rest) = body
        .strip_prefix(HISTORY_TAG)
        .and_then(|rest| rest.strip_prefix(' '))
    {
        return Some(format!("{OLD_HISTORY_TAG} {rest}"));
    }
    body.starts_with(&format!("{OLD_HISTORY_TAG} "))
        .then(|| body.to_string())
}

/// Retired histories carried by `doc`, as `CALIBR1-OLD` comment bodies.
fn retired_bodies(doc: &CstDocument) -> Result<Vec<String>, FeatureError> {
    let Some(payload) = doc
        .step_payloads()
        .into_iter()
        .find(|payload| payload.id == RETIRED_PAYLOAD)
    else {
        return Ok(Vec::new());
    };
    decode_payload(&payload.payload)?
        .split('\n')
        .filter(|line| !line.is_empty())
        .map(decode_payload)
        .collect::<Result<Vec<_>, _>>()
        .map_err(FeatureError::from)
}

/// Adds the retired histories to `doc` as a `retired` payload, which is never written into a history.
fn with_retired(doc: CstDocument, bodies: &[String]) -> Result<CstDocument, FeatureError> {
    if bodies.is_empty() {
        return Ok(doc);
    }
    let lines: Vec<String> = bodies.iter().map(|body| encode_payload(body)).collect();
    let value = encode_payload(&lines.join("\n"));
    let mut text = doc.to_text();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!("step_payload \"{RETIRED_PAYLOAD}\" \"{value}\"\n"));
    Ok(CstDocument::parse(&text)?)
}

/// `doc` without its `retired` payload, which is stored as comments instead of inside the history.
fn without_retired(doc: &CstDocument) -> Result<CstDocument, FeatureError> {
    let mut text = String::new();
    for item in doc.items() {
        if let CstItem::StepPayload(payload) = item
            && payload.id == RETIRED_PAYLOAD
        {
            continue;
        }
        text.push_str(item.raw_text());
    }
    Ok(CstDocument::parse(&text)?)
}

fn geometry_for_save(
    doc: &CstDocument,
    name: &str,
) -> Result<(String, Option<String>), FeatureError> {
    match evaluate_document(doc, None, &BTreeMap::new(), &EvaluatorConfig::default()) {
        Ok(eval) => Ok((export_or_empty(&eval, name)?, None)),
        Err(err) => {
            let warning = format!(
                "the document does not evaluate; the STEP geometry is from the last feature that does: {err}"
            );
            Ok((last_good_geometry(doc, name)?, Some(warning)))
        }
    }
}

fn last_good_geometry(doc: &CstDocument, name: &str) -> Result<String, FeatureError> {
    let features = doc.features();
    for feature in features.iter().rev() {
        let prefix = with_rollback(doc, feature.id)?;
        let Ok(eval) =
            evaluate_document(&prefix, None, &BTreeMap::new(), &EvaluatorConfig::default())
        else {
            continue;
        };
        if has_faces(&eval) {
            return export_bodies(&eval, name);
        }
    }
    Ok(empty_step(name))
}

fn with_rollback(doc: &CstDocument, feature: FeatureId) -> Result<CstDocument, FeatureError> {
    let mut headers = String::new();
    let mut body = String::new();
    for item in doc.items() {
        match item {
            CstItem::Header(_) if item.raw_text().trim_start().starts_with("rollback ") => {}
            CstItem::Header(_) => headers.push_str(item.raw_text()),
            _ => body.push_str(item.raw_text()),
        }
    }
    let text = format!("{headers}rollback {feature}\n{body}");
    Ok(CstDocument::parse(&text)?)
}

fn export_or_empty(eval: &PartEvaluation, name: &str) -> Result<String, FeatureError> {
    if !has_faces(eval) {
        return Ok(empty_step(name));
    }
    export_bodies(eval, name)
}

fn has_faces(eval: &PartEvaluation) -> bool {
    eval.bodies
        .values()
        .any(|b| !b.solid.model.faces.is_empty())
}

fn empty_step(name: &str) -> String {
    write_p21(&P21File {
        header: P21Header {
            name: name.to_string(),
            ..P21Header::default()
        },
        entities: BTreeMap::new(),
        comments: Vec::new(),
    })
}

fn export_bodies(eval: &PartEvaluation, name: &str) -> Result<String, FeatureError> {
    let cfg = StepExportConfig {
        name: name.to_string(),
        ..StepExportConfig::default()
    };
    if eval.bodies.len() == 1
        && let Some(body) = eval.bodies.values().next()
    {
        let kind = single_body_kind(body)?;
        let bodies = [step_body(body, kind)];
        return Ok(export_step(&body.solid.model, &bodies, &cfg)?);
    }
    let mut model = BrepModel::new();
    let mut bodies = Vec::with_capacity(eval.bodies.len());
    for body in eval.bodies.values() {
        let kind = if body.open_shell.is_some() {
            let (_, shell) = model.create_solid_shell();
            copy_body_faces_into_model(&body.solid, &mut model, shell)?;
            StepBodyKind::OpenSurface(shell)
        } else {
            StepBodyKind::ClosedSolid(copy_solid_keeping_voids(&body.solid, &mut model)?)
        };
        bodies.push(step_body(body, kind));
    }
    Ok(export_step(&model, &bodies, &cfg)?)
}

fn single_body_kind(body: &BodyState) -> Result<StepBodyKind, FeatureError> {
    if body.open_shell.is_none() {
        return Ok(StepBodyKind::ClosedSolid(body.solid.solid));
    }
    let shell = body
        .solid
        .model
        .solids
        .get(body.solid.solid)
        .ok_or(FeatureError::MissingBody(body.id))?
        .outer_shell;
    Ok(StepBodyKind::OpenSurface(shell))
}

fn step_body(body: &BodyState, kind: StepBodyKind) -> StepBody {
    StepBody {
        name: body.name.clone(),
        kind,
        color: None,
        face_colors: BTreeMap::new(),
        placement: StepPlacement::identity(),
    }
}

fn insert_comments(step: &str, comments: &[String]) -> Result<String, FeatureError> {
    let at = data_section_start(step)
        .ok_or_else(|| StepError::Export("STEP output has no DATA section".to_string()))?;
    let (head, tail) = step.split_at(at);
    let mut out = String::with_capacity(step.len() + 64 * comments.len());
    out.push_str(head);
    if !head.ends_with('\n') {
        out.push('\n');
    }
    for comment in comments {
        out.push_str("/* ");
        out.push_str(comment);
        out.push_str(" */\n");
    }
    out.push_str(tail);
    Ok(out)
}

/// Offset just past the `DATA;` keyword and its line end, found outside strings and comments.
fn data_section_start(step: &str) -> Option<usize> {
    lex_spans(step).into_iter().find_map(|(kind, span)| {
        if kind != Lex::Code {
            return None;
        }
        let code = &step[span.clone()];
        let semicolon = code
            .match_indices("DATA")
            .map(|(found, _)| span.start + found)
            .find_map(|at| {
                let starts_word = step[..at]
                    .chars()
                    .next_back()
                    .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
                if starts_word {
                    semicolon_after(step, at + "DATA".len())
                } else {
                    None
                }
            })?;
        let mut end = semicolon + 1;
        if step[end..].starts_with('\n') {
            end += 1;
        }
        Some(end)
    })
}

/// Offset of the `;` that follows `from`, skipping whitespace and `/* ... */` comments.
fn semicolon_after(step: &str, from: usize) -> Option<usize> {
    let mut at = from;
    loop {
        let rest = &step[at..];
        let trimmed = rest.trim_start();
        at += rest.len() - trimmed.len();
        if trimmed.starts_with(';') {
            return Some(at);
        }
        let body = trimmed.strip_prefix("/*")?;
        at += 2 + body.find("*/")? + 2;
    }
}

fn geometry_hash(entities: &BTreeMap<u64, P21Entity>) -> ContentHash {
    let data_only = P21File {
        header: P21Header::default(),
        entities: entities.clone(),
        comments: Vec::new(),
    };
    let text = write_p21(&data_only);
    let data = text.find(DATA_MARKER).map_or("", |at| &text[at..]);
    ContentHash::of_bytes(data.as_bytes())
}

#[cfg(not(target_arch = "wasm32"))]
fn read_existing(path: &Path) -> Result<Option<Vec<u8>>, FeatureError> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn is_calibr_file(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    matches!(open_step(text), Ok(Opened::History(_)))
}

#[cfg(not(target_arch = "wasm32"))]
fn write_backup(path: &Path, bytes: &[u8]) -> Result<(), FeatureError> {
    let mut backup = backup_path(path, "");
    let mut number = 1u32;
    while backup.try_exists()? {
        backup = backup_path(path, &format!(".{number}"));
        number += 1;
    }
    write_atomic(&backup, bytes)?;
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn backup_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".bak");
    name.push(suffix);
    PathBuf::from(name)
}

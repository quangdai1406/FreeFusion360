//! Native STEP document: AP242 geometry plus one `CALIBR1` Part 21 comment that holds the Calibr history.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use cadr::brep::BrepModel;
use calibr_model::step_native::HISTORY_TAG;
use calibr_model::{
    ContentHash, CstDocument, CstItem, FeatureId, decode_history, decode_payload, encode_history,
    encode_payload, history_comment, parse_history_comment, write_atomic, write_atomic_str,
};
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

/// Writes `doc` as STEP text. An unedited import keeps its own bytes; otherwise the geometry is the
/// evaluated document, or the last feature that evaluates. The history is always written, and retired
/// histories are kept once each as top-level `CALIBR1-OLD` comments.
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

/// Saves `doc` to `path` with [`save_step`], replacing the file atomically. The first save over a file
/// Calibr did not write first copies that file to `<name>.step.bak`, or `.bak.1`, `.bak.2`, ... when
/// the name is taken. Returns the warning from [`save_step`].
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

/// Removes every Calibr history comment from `step`, returning the rest of the text and the retired
/// histories, each as a `CALIBR1-OLD` comment body.
fn strip_calibr_comments(step: &str) -> (String, Vec<String>) {
    let mut plain = String::with_capacity(step.len());
    let mut retired = Vec::new();
    let mut rest = step;
    while let Some(open) = rest.find("/*") {
        let Some(close) = rest[open + 2..].find("*/") else {
            break;
        };
        let end = open + 2 + close + 2;
        match retired_body(&rest[open + 2..open + 2 + close]) {
            Some(body) => {
                plain.push_str(&rest[..open]);
                retired.push(body);
                let tail = &rest[end..];
                rest = tail.strip_prefix('\n').unwrap_or(tail);
            }
            None => {
                plain.push_str(&rest[..end]);
                rest = &rest[end..];
            }
        }
    }
    plain.push_str(rest);
    (plain, retired)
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

/// Adds the retired histories to `doc` as a `retired` payload. The payload is never part of the
/// history text, so a history never contains another history.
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
        if !eval.bodies.is_empty() {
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
    if eval.bodies.is_empty() {
        return Ok(empty_step(name));
    }
    export_bodies(eval, name)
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
    let mut offset = 0;
    let mut at = None;
    for line in step.split_inclusive('\n') {
        offset += line.len();
        if line.trim() == "DATA;" {
            at = Some(offset);
            break;
        }
    }
    let at = at.ok_or_else(|| StepError::Export("STEP output has no DATA section".to_string()))?;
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

fn read_existing(path: &Path) -> Result<Option<Vec<u8>>, FeatureError> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

fn is_calibr_file(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    matches!(open_step(text), Ok(Opened::History(_)))
}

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

fn backup_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".bak");
    name.push(suffix);
    PathBuf::from(name)
}

//! Native STEP document: AP242 geometry plus one `CALIBR1` Part 21 comment that holds the Calibr history.

use std::collections::BTreeMap;

use cadr::brep::BrepModel;
use calibr_model::{
    ContentHash, CstDocument, decode_history, encode_history, encode_payload, history_comment,
    parse_history_comment,
};
use calibr_step::{
    P21Entity, P21File, P21Header, StepBody, StepBodyKind, StepError, StepExportConfig,
    StepPlacement, export_step, parse_p21, write_p21,
};

use crate::error::FeatureError;
use crate::evaluator::{BodyState, EvaluatorConfig, PartEvaluation, evaluate_document};
use crate::kernel::copy_body_faces_into_model;

const GEOMETRY_ONLY_HEADER: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Part\"\n";
const DATA_MARKER: &str = "ENDSEC;\nDATA;\n";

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

/// Opens STEP text as a Calibr document, using the embedded history when it matches the geometry.
pub fn open_step(text: &str) -> Result<Opened, FeatureError> {
    let file = parse_p21(text)?;
    let histories: Vec<(&str, &str)> = file
        .comments
        .iter()
        .filter_map(|comment| parse_history_comment(comment))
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
        Ok(doc) => Ok(Opened::History(doc)),
        Err(err) => geometry_only(text, &format!("history is unreadable: {err}")),
    }
}

/// Writes `doc` as STEP text: evaluated geometry when there is any, and the history always.
pub fn save_step(doc: &CstDocument, name: &str) -> Result<String, FeatureError> {
    let encoded = encode_history(&doc.to_text());
    let Some(geometry) = evaluated_step(doc, name)? else {
        let comment = history_comment(&geometry_hash(&BTreeMap::new()), &encoded);
        let file = P21File {
            header: P21Header {
                name: name.to_string(),
                ..P21Header::default()
            },
            entities: BTreeMap::new(),
            comments: vec![comment],
        };
        return Ok(write_p21(&file));
    };
    let parsed = parse_p21(&geometry)?;
    let comment = history_comment(&geometry_hash(&parsed.entities), &encoded);
    insert_comment(&geometry, &comment)
}

fn geometry_only(step: &str, reason: &str) -> Result<Opened, FeatureError> {
    let source = format!(
        "{GEOMETRY_ONLY_HEADER}step_payload \"geometry\" \"{}\"\nfeature 1 import \"Imported\" body=1 payload=\"geometry\"\n",
        encode_payload(step)
    );
    Ok(Opened::GeometryOnly {
        doc: CstDocument::parse(&source)?,
        reason: reason.to_string(),
    })
}

fn evaluated_step(doc: &CstDocument, name: &str) -> Result<Option<String>, FeatureError> {
    let Ok(eval) = evaluate_document(doc, None, &BTreeMap::new(), &EvaluatorConfig::default())
    else {
        return Ok(None);
    };
    if eval.bodies.is_empty() {
        return Ok(None);
    }
    export_bodies(&eval, name).map(Some)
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
        let (solid, shell) = model.create_solid_shell();
        copy_body_faces_into_model(&body.solid, &mut model, shell)?;
        let kind = if body.open_shell.is_some() {
            StepBodyKind::OpenSurface(shell)
        } else {
            StepBodyKind::ClosedSolid(solid)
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

fn insert_comment(step: &str, comment: &str) -> Result<String, FeatureError> {
    let at = step
        .find(DATA_MARKER)
        .map(|found| found + DATA_MARKER.len())
        .ok_or_else(|| StepError::Export("STEP output has no DATA section".to_string()))?;
    let (head, tail) = step.split_at(at);
    Ok(format!("{head}/* {comment} */\n{tail}"))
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

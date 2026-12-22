use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use cadr::brep::{EvolutionHistory, FaceId};
use cadr::hlr::HlrConfig;
use calibr::draw::{
    DrawingAnchor, HlrFilter, OrthoDirection, ProjectedView, ProjectionStandard, ResolvedAnchor2d,
    ViewSpec, project_view, resolve_anchor,
};
use calibr::features::{BodyState, EvaluatorConfig, PartEvaluation, evaluate_document};
use calibr::model::{CstDocument, EntityAnchor};

const VIEW_ID: u32 = 1;

fn evaluate(path: &Path) -> Result<PartEvaluation, String> {
    let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let raw = std::fs::read_to_string(path).map_err(|e| fail(&e))?;
    let doc = CstDocument::parse(&raw).map_err(|e| fail(&e))?;
    evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())
        .map_err(|e| fail(&e))
}

fn single_body(eval: &PartEvaluation) -> Result<&BodyState, String> {
    let mut bodies = eval.bodies.values();
    match (bodies.next(), bodies.next()) {
        (Some(body), None) => Ok(body),
        _ => Err(format!(
            "dimensions need a part with exactly 1 body, got {}",
            eval.bodies.len()
        )),
    }
}

fn view(
    body: &BodyState,
    direction: &str,
    origin_mm: [f64; 2],
    scale: f64,
) -> Result<ProjectedView, String> {
    let dir = match direction {
        "front" => OrthoDirection::Front,
        "top" => OrthoDirection::Top,
        "right" => OrthoDirection::Right,
        other => return Err(format!("unknown view direction {other}")),
    };
    project_view(
        VIEW_ID,
        direction,
        &body.solid.model,
        &[body.solid.solid],
        ViewSpec::Orthographic {
            dir,
            standard: ProjectionStandard::AsmeThirdAngle,
        },
        &HlrFilter::default(),
        origin_mm,
        scale,
        &HlrConfig::default(),
    )
    .map_err(|e| e.to_string())
}

fn face_ids(body: &BodyState) -> BTreeSet<FaceId> {
    let model = &body.solid.model;
    let Some(solid) = model.solids.get(body.solid.solid) else {
        return BTreeSet::new();
    };
    std::iter::once(solid.outer_shell)
        .chain(solid.inner_shells.iter().copied())
        .filter_map(|id| model.shells.get(id))
        .flat_map(|shell| shell.faces.iter().copied())
        .collect()
}

fn anchors_of_faces(body: &BodyState) -> Result<Vec<(EntityAnchor, ResolvedAnchor2d)>, String> {
    let view = view(body, "top", [0.0, 0.0], 1.0)?;
    let history: &[EvolutionHistory] = &body.history;
    let mut out = Vec::new();
    for face in face_ids(body) {
        let Some(reference) = history.iter().rev().find_map(|h| h.face_result_ref(face)) else {
            continue;
        };
        let anchor = EntityAnchor::from_persistent_ref(reference);
        let drawing = DrawingAnchor::new(VIEW_ID, anchor.clone());
        if let Ok(resolved) = resolve_anchor(&drawing, &body.solid.model, history, &view) {
            out.push((anchor, resolved));
        }
    }
    Ok(out)
}

pub fn face_points(path: &Path) -> Result<String, String> {
    let eval = evaluate(path)?;
    let faces: Vec<_> = anchors_of_faces(single_body(&eval)?)?
        .into_iter()
        .map(|(_, r)| serde_json::json!({ "point": r.point_3d, "radius_mm": r.radius_mm }))
        .collect();
    Ok(serde_json::Value::from(faces).to_string())
}

pub fn anchor_at(path: &Path, point: [f64; 3], tol_mm: f64) -> Result<String, String> {
    if !(tol_mm.is_finite() && tol_mm > 0.0) {
        return Err(format!("tol_mm must be finite and positive, got {tol_mm}"));
    }
    let eval = evaluate(path)?;
    let mut hits: Vec<EntityAnchor> = anchors_of_faces(single_body(&eval)?)?
        .into_iter()
        .filter(|(_, r)| {
            let [a, b, c] = r.point_3d;
            (a - point[0]).hypot(b - point[1]).hypot(c - point[2]) <= tol_mm
        })
        .map(|(anchor, _)| anchor)
        .collect();
    match (hits.pop(), hits.len()) {
        (Some(anchor), 0) => serde_json::to_string(&anchor).map_err(|e| e.to_string()),
        (Some(_), more) => Err(format!(
            "{} faces within {tol_mm} mm of {point:?}",
            more + 1
        )),
        (None, _) => Err(format!("no face within {tol_mm} mm of {point:?}")),
    }
}

pub fn resolve_anchors(
    path: &Path,
    direction: &str,
    origin_mm: [f64; 2],
    scale: f64,
    anchors: &str,
) -> Result<String, String> {
    let anchors: Vec<EntityAnchor> =
        serde_json::from_str(anchors).map_err(|e| format!("anchors: {e}"))?;
    let eval = evaluate(path)?;
    let body = single_body(&eval)?;
    let view = view(body, direction, origin_mm, scale)?;
    let points = anchors
        .into_iter()
        .map(|anchor| {
            resolve_anchor(
                &DrawingAnchor::new(VIEW_ID, anchor),
                &body.solid.model,
                &body.history,
                &view,
            )
            .map(|r| r.point_2d)
            .map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    serde_json::to_string(&points).map_err(|e| e.to_string())
}

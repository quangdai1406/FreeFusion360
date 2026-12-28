//! Evaluation of the `split_body` feature.

use cadr::brep::OriginFeature;

use crate::error::FeatureError;
use crate::kernel::{HistoryRoleKind, enrich_step_history, kernel_split};
use crate::spec::{BodyRole, SplitBodyOp};

use super::types::{EvalOutput, UpdatedBody, WaveEvalCtx};

pub(super) fn eval_split_body_feature(
    fid: calibr_model::FeatureId,
    split: &SplitBodyOp,
    ctx: &WaveEvalCtx<'_>,
) -> Result<EvalOutput, FeatureError> {
    let (target_id, new_id) = (split.target_body, split.new_body);
    let slot = ctx
        .slots
        .get(&target_id)
        .ok_or(FeatureError::MissingBody(target_id))?;
    if new_id == target_id || ctx.slots.contains_key(&new_id) {
        return Err(FeatureError::InvalidParameter(format!(
            "split_body feature {fid} needs an unused new_body, body {new_id} already exists"
        )));
    }
    let refusal = match slot.role {
        BodyRole::Hole => Some("a hole-role body"),
        BodyRole::Surface => Some("an open shell"),
        BodyRole::Solid => (ctx.sheet_models.contains_key(&target_id)
            || ctx.chained_sheets.contains_key(&target_id)
            || ctx.contour_sheets.contains_key(&target_id))
        .then_some("a sheet-metal body"),
    };
    if let Some(what) = refusal {
        return Err(FeatureError::UnsupportedFeature(format!(
            "split_body refused: body {target_id} is {what}"
        )));
    }

    let sides = kernel_split(&slot.solid, split.plane_origin_mm, split.plane_normal)?;
    let mut out = EvalOutput::empty(fid);
    for (step, (id, (solid, mut history))) in
        (0u32..).zip([target_id, new_id].into_iter().zip(sides))
    {
        enrich_step_history(
            Some((&slot.solid, &slot.history)),
            None,
            &solid,
            OriginFeature::new(fid.0, step),
            HistoryRoleKind::Boolean,
            &mut history,
        )?;
        let mut chain = slot.history.clone();
        chain.push(history.clone());
        out.emitted_histories.push(history);
        out.updated_bodies.push(UpdatedBody {
            id,
            name: None,
            role: Some(BodyRole::Solid),
            solid,
            history: chain,
        });
    }
    Ok(out)
}

//! Curvature constraint: joint lookup, end curvature equations and the fold-back check.

use std::collections::BTreeSet;

use cadr::constraints::ConstraintStatus;
use cadr::nurbs::NurbsCurve2d;

use super::{
    CircleExpr, CompiledEquation, CompiledSketchSystem, EquationKind, ExprBuilder, PointExpr,
    ScalarExpr, SegmentVarSpan, SketchConstraint,
};
use crate::error::SketchError;
use crate::geometry::{DEGEN_LEN_TOL, Sketch2d, SketchSegmentKind, dist2};
use crate::ids::{PointHandle, SketchSegmentId};

/// Which end of `a` and of `b` an active coincident constraint joins (`true` is the far end).
pub(super) fn curvature_joint(
    sketch: &Sketch2d,
    a: SketchSegmentId,
    b: SketchSegmentId,
) -> Result<(bool, bool), SketchError> {
    let end_of = |h: PointHandle, id: SketchSegmentId| match h {
        PointHandle::SegmentStart(s) if s == id => Some(false),
        PointHandle::SegmentEnd(s) if s == id => Some(true),
        _ => None,
    };
    let mut joints = BTreeSet::new();
    for entry in sketch.constraints.values() {
        let SketchConstraint::Coincident(p, q) = entry.constraint else {
            continue;
        };
        if !entry.enabled || entry.driven {
            continue;
        }
        for (x, y) in [(p, q), (q, p)] {
            if let (Some(ea), Some(eb)) = (end_of(x, a), end_of(y, b)) {
                joints.insert((ea, eb));
            }
        }
    }
    let mut found = joints.into_iter();
    match (found.next(), found.next()) {
        (Some(joint), None) => Ok(joint),
        (None, _) => Err(SketchError::InvalidOperation(format!(
            "curvature constraint needs a coincident constraint between an end of {a} and an end of {b}"
        ))),
        _ => Err(SketchError::InvalidOperation(format!(
            "curvature constraint cannot tell which end is meant: {a} and {b} are joined twice"
        ))),
    }
}

/// The three control point indices counted from one end of a clamped spline, and the factor that turns their area and first leg into the end curvature.
pub(super) fn spline_end(
    nc: &NurbsCurve2d,
    id: SketchSegmentId,
    at_end: bool,
) -> Result<([usize; 3], f64), SketchError> {
    let refuse = |why: &str| SketchError::InvalidOperation(format!("spline {id} {why}"));
    let p = nc.degree();
    let ctrl = nc.control_points();
    let knots = nc.knots();
    let n = ctrl.len();
    if p < 2 || n < 3 || knots.len() != n + p + 1 {
        return Err(refuse("needs degree 2 or more for a curvature constraint"));
    }
    let last = knots.len() - 1;
    if knots[0] != knots[p] || knots[last] != knots[last - p] {
        return Err(refuse("does not end on its end control points"));
    }
    let (ids, near, far) = if at_end {
        (
            [n - 1, n - 2, n - 3],
            knots[last] - knots[last - p - 1],
            knots[last] - knots[last - p - 2],
        )
    } else {
        ([0, 1, 2], knots[p + 1] - knots[0], knots[p + 2] - knots[0])
    };
    let [w0, w1, w2] = ids.map(|i| ctrl[i][2]);
    let factor = (p - 1) as f64 / p as f64 * (near / far) * w0 * w2 / (w1 * w1);
    if !factor.is_finite() || factor <= 0.0 {
        return Err(refuse("has no usable curvature at that end"));
    }
    let xy = |i: usize| [ctrl[i][0] / ctrl[i][2], ctrl[i][1] / ctrl[i][2]];
    let leg = dist2(xy(ids[0]), xy(ids[1]));
    if !leg.is_finite() || leg <= DEGEN_LEN_TOL {
        return Err(SketchError::DegenerateGeometry(format!(
            "spline {id} has two equal control points at that end"
        )));
    }
    Ok((ids, factor))
}

/// Signed curvature of one curve, travelling away from the joint.
#[derive(Debug, Clone, Copy)]
pub(super) enum CurvatureExpr {
    Zero,
    Arc {
        r: ScalarExpr,
        sign: f64,
    },
    Spline {
        p: [[ScalarExpr; 2]; 3],
        factor: f64,
    },
}

impl CurvatureExpr {
    pub(super) fn collect_vars(self, out: &mut BTreeSet<usize>) {
        match self {
            Self::Zero => {}
            Self::Arc { r, .. } => r.push_var(out),
            Self::Spline { p, .. } => p.iter().flatten().for_each(|v| v.push_var(out)),
        }
    }

    pub(super) fn eval_and_grad(
        self,
        vars: &[f64],
        w: f64,
        row: &mut Option<&mut Vec<(usize, f64)>>,
    ) -> f64 {
        match self {
            Self::Zero => 0.0,
            Self::Arc { r, sign } => {
                let rad = r.eval(vars);
                r.add_grad(row, -w * sign / (rad * rad));
                sign / rad
            }
            Self::Spline { p, factor } => {
                let [p0, p1, p2] = p.map(|[x, y]| [x.eval(vars), y.eval(vars)]);
                let (ax, ay) = (p1[0] - p0[0], p1[1] - p0[1]);
                let (bx, by) = (p2[0] - p0[0], p2[1] - p0[1]);
                let len = ax.hypot(ay).max(DEGEN_LEN_TOL);
                let c = ax * by - ay * bx;
                let k = factor / (len * len * len);
                let skew = 3.0 * c / (len * len);
                let gax = w * k * (by - skew * ax);
                let gay = w * k * (-bx - skew * ay);
                let gbx = w * k * -ay;
                let gby = w * k * ax;
                let grads = [[-gax - gbx, -gay - gby], [gax, gay], [gbx, gby]];
                for (point, grad) in p.iter().zip(grads) {
                    for (scalar, g) in point.iter().zip(grad) {
                        scalar.add_grad(row, g);
                    }
                }
                k * c
            }
        }
    }
}

impl ExprBuilder<'_> {
    fn curvature_side(
        &self,
        sid: SketchSegmentId,
        at_end: bool,
    ) -> Result<(CurvatureExpr, f64), SketchError> {
        match &self.sketch.get_segment(sid)?.kind {
            SketchSegmentKind::Nurbs(nc) => {
                let (ids, factor) = spline_end(nc, sid, at_end)?;
                let ctrl = nc.control_points();
                let span = self
                    .seg_spans
                    .get(&sid)
                    .ok_or_else(|| SketchError::UnknownEntity(format!("{sid}")))?;
                let point = |i: usize| match span {
                    SegmentVarSpan::Nurbs { base, .. } => [
                        ScalarExpr::Var(base + 2 * i),
                        ScalarExpr::Var(base + 2 * i + 1),
                    ],
                    _ => [
                        ScalarExpr::Const(ctrl[i][0] / ctrl[i][2]),
                        ScalarExpr::Const(ctrl[i][1] / ctrl[i][2]),
                    ],
                };
                let p = ids.map(point);
                let [p0, p1, _] = p.map(|[x, y]| [x.eval(self.vars), y.eval(self.vars)]);
                let leg = dist2(p0, p1);
                Ok((CurvatureExpr::Spline { p, factor }, leg * leg))
            }
            SketchSegmentKind::Arc { sweep, .. } => {
                let CircleExpr::Values { r, .. } = self.circle_expr(sid)?;
                let turn = if at_end { -sweep } else { *sweep };
                Ok((
                    CurvatureExpr::Arc {
                        r,
                        sign: turn.signum(),
                    },
                    0.0,
                ))
            }
            _ => Ok((CurvatureExpr::Zero, 0.0)),
        }
    }

    pub(super) fn compile_curvature(
        &self,
        a: SketchSegmentId,
        b: SketchSegmentId,
        out: &mut Vec<CompiledEquation>,
    ) -> Result<(), SketchError> {
        let (a_end, b_end) = curvature_joint(self.sketch, a, b)?;
        let spline_is_a = matches!(
            self.sketch.get_segment(a)?.kind,
            SketchSegmentKind::Nurbs(_)
        );
        let (spline, s_end, other, o_end) = if spline_is_a {
            (a, a_end, b, b_end)
        } else {
            (b, b_end, a, a_end)
        };
        let leg = self.nurbs_endpoint_tangent_pair(spline, s_end)?;
        let (other_leg, perpendicular) = match &self.sketch.get_segment(other)?.kind {
            SketchSegmentKind::Arc { .. } => {
                let CircleExpr::Values { cx, cy, .. } = self.circle_expr(other)?;
                let radius = (
                    PointExpr::Cartesian { x: cx, y: cy },
                    self.segment_endpoint(other, o_end)?,
                );
                (radius, true)
            }
            SketchSegmentKind::Line { .. } => (self.line_endpoints(other)?, false),
            _ => (self.nurbs_endpoint_tangent_pair(other, o_end)?, false),
        };
        let [from, to] = [other_leg.0, other_leg.1].map(|pt| pt.eval(self.vars));
        out.push(CompiledEquation::new(EquationKind::Aligned {
            l1: leg,
            l2: other_leg,
            perpendicular,
            weight: 1.0 / dist2(from, to).max(DEGEN_LEN_TOL),
        }));
        let (ka, scale_a) = self.curvature_side(a, a_end)?;
        let (kb, scale_b) = self.curvature_side(b, b_end)?;
        out.push(CompiledEquation::new(EquationKind::Curvature {
            a: ka,
            b: kb,
            scale: scale_a.max(scale_b),
        }));
        Ok(())
    }
}

impl CompiledSketchSystem {
    /// Errors before writeback when an active curvature constraint is unmet or solved into curves that fold back.
    pub(crate) fn reject_bad_curvature(
        &self,
        sketch: &Sketch2d,
        status: &ConstraintStatus,
    ) -> Result<(), SketchError> {
        let active = sketch.constraints.values().any(|e| {
            e.enabled && !e.driven && matches!(e.constraint, SketchConstraint::Curvature(..))
        });
        if active && *status == ConstraintStatus::Inconsistent {
            return Err(SketchError::Inconsistent(
                "the curvature constraint did not solve and nothing was moved; bring the control points closer to a smooth shape and try again".to_string(),
            ));
        }
        let mut solved = sketch.clone();
        self.writeback(&mut solved)?;
        for entry in sketch.constraints.values() {
            let SketchConstraint::Curvature(a, b) = entry.constraint else {
                continue;
            };
            if !entry.enabled || entry.driven {
                continue;
            }
            let (a_end, b_end) = curvature_joint(sketch, a, b)?;
            let leaving = |id: SketchSegmentId, at_end: bool| -> Result<[f64; 2], SketchError> {
                let t =
                    solved
                        .get_segment(id)?
                        .kind
                        .unit_tangent(if at_end { 1.0 } else { 0.0 })?;
                Ok(if at_end { [-t[0], -t[1]] } else { t })
            };
            let (ta, tb) = (leaving(a, a_end)?, leaving(b, b_end)?);
            if ta[0] * tb[0] + ta[1] * tb[1] >= 0.0 {
                return Err(SketchError::InvalidOperation(format!(
                    "curvature solve would fold {a} back onto {b}; move the control points first"
                )));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;

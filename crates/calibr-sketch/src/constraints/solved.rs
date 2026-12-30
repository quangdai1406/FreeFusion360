//! Refusal of solves that leave a driving constraint unmet.

use std::collections::BTreeMap;

use super::{CircleExpr, CompiledEquation, CompiledSketchSystem, EquationKind, PointExpr};
use crate::error::SketchError;
use crate::geometry::{DEGEN_LEN_TOL, Sketch2d, dist2};

#[cfg(test)]
mod tests;

fn span(line: (PointExpr, PointExpr), vars: &[f64]) -> f64 {
    dist2(line.0.eval(vars), line.1.eval(vars))
}

fn centre_and_radius(c: CircleExpr, vars: &[f64]) -> ([f64; 2], f64) {
    let CircleExpr::Values { cx, cy, r } = c;
    ([cx.eval(vars), cy.eval(vars)], r.eval(vars))
}

impl CompiledEquation {
    /// How far `vars` miss this equation, as a length in millimetres (radians for arc sweeps),
    /// so that one tolerance holds for geometry of any size.
    fn miss(&self, vars: &[f64]) -> f64 {
        let raw = self.eval_residual(vars).abs();
        let per = |length: f64| {
            if length <= DEGEN_LEN_TOL {
                raw
            } else {
                raw / length
            }
        };
        match &self.kind {
            EquationKind::DistanceSq { p1, p2, dist_sq } => {
                (dist2(p1.eval(vars), p2.eval(vars)) - dist_sq.sqrt()).abs()
            }
            EquationKind::Parallel { l1, l2 }
            | EquationKind::Perpendicular { l1, l2 }
            | EquationKind::Angle { l1, l2, .. } => per(span(*l1, vars).max(span(*l2, vars))),
            EquationKind::SymmetricMidOnAxis { axis, .. }
            | EquationKind::SymmetricChordPerp { axis, .. } => per(span(*axis, vars)),
            EquationKind::PointOnLine { p, l } => {
                let length = span(*l, vars);
                if length <= DEGEN_LEN_TOL {
                    dist2(p.eval(vars), l.0.eval(vars))
                } else {
                    raw / length
                }
            }
            EquationKind::PointOnCircle { p, c } => {
                let (centre, radius) = centre_and_radius(*c, vars);
                (dist2(p.eval(vars), centre) - radius).abs()
            }
            EquationKind::TangentLineCircle { l, c } => {
                let (centre, radius) = centre_and_radius(*c, vars);
                let (from, to) = (l.0.eval(vars), l.1.eval(vars));
                let length = dist2(from, to);
                let away = if length <= DEGEN_LEN_TOL {
                    dist2(centre, from)
                } else {
                    let cross = (centre[0] - from[0]) * (to[1] - from[1])
                        - (centre[1] - from[1]) * (to[0] - from[0]);
                    cross.abs() / length
                };
                (away - radius).abs()
            }
            EquationKind::TangentCircleCircle { c1, c2, external } => {
                let (a, ra) = centre_and_radius(*c1, vars);
                let (b, rb) = centre_and_radius(*c2, vars);
                let wanted = if *external { ra + rb } else { (ra - rb).abs() };
                (dist2(a, b) - wanted).abs()
            }
            EquationKind::EqualLength { a, b } => {
                let la = a.eval_and_grad(vars, 1.0, &mut None);
                let lb = b.eval_and_grad(vars, 1.0, &mut None);
                (la.sqrt() - lb.sqrt()).abs()
            }
            _ => raw,
        }
    }
}

impl CompiledSketchSystem {
    /// Takes the values that `Fixed` constraints hold from `original`, because a compile of a
    /// solved sketch would read them from wherever the geometry ended up.
    pub(crate) fn hold_fixed_from(&mut self, original: &Self) {
        let held: BTreeMap<usize, f64> = original
            .equations
            .iter()
            .filter_map(|equation| match equation.kind {
                EquationKind::FixedScalar { var, target } => Some((var, target)),
                _ => None,
            })
            .collect();
        for equation in &mut self.equations {
            if let EquationKind::FixedScalar { var, target } = &mut equation.kind
                && let Some(&wanted) = held.get(var)
            {
                *target = wanted;
            }
        }
    }

    /// Scales every row by one over its current gradient, so a row in mm^4 such as a tangent
    /// no longer hides a row in mm such as the joint it touches.
    pub(crate) fn level_rows(&mut self) {
        let mut row = Vec::new();
        self.row_weights = self
            .equations
            .iter()
            .map(|equation| {
                equation.eval_into(&self.vars, &mut row);
                let slope = row.iter().map(|&(_, g)| g * g).sum::<f64>().sqrt();
                if slope.is_finite() && slope > DEGEN_LEN_TOL {
                    slope.recip()
                } else {
                    1.0
                }
            })
            .collect();
    }

    /// Errors when the current variables miss a constraint by more than `tol`, naming the newest
    /// such constraint, which is normally the one just added or edited.
    pub(crate) fn reject_unmet(&self, sketch: &Sketch2d, tol: f64) -> Result<(), SketchError> {
        let newest = self
            .equations
            .iter()
            .zip(&self.eq_to_constraint)
            .filter(|(equation, _)| {
                let miss = equation.miss(&self.vars);
                miss.is_nan() || miss > tol
            })
            .map(|(_, &id)| id)
            .max();
        let Some(id) = newest else {
            return Ok(());
        };
        let debug = format!("{:?}", sketch.get_constraint(id)?.constraint);
        let name = debug.split('(').next().unwrap_or_default();
        Err(SketchError::Inconsistent(format!(
            "the {name} constraint (#{}) did not solve and nothing was moved",
            id.0
        )))
    }
}

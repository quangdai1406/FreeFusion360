//! Picks which bound of a STEP face is its outline.

use crate::import::{BoundCoedge, DecodedBound};
use crate::math::norm3;
use crate::math::sub3;
use cadr::brep::{BrepModel, Surface};

/// The marked outer bound, else the seamed loop, else the widest loop.
pub(crate) fn outer_loop_position(
    model: &BrepModel,
    surface: &Surface,
    decoded_bounds: &[DecodedBound],
) -> usize {
    decoded_bounds
        .iter()
        .position(|(is_outer, _)| *is_outer)
        .or_else(|| {
            decoded_bounds
                .iter()
                .position(|(_, ces)| uses_an_edge_twice(ces))
                .filter(|_| !matches!(surface, Surface::Plane { .. }))
        })
        .unwrap_or_else(|| pick_largest_loop_index(model, decoded_bounds))
}

fn uses_an_edge_twice(coedges: &[BoundCoedge]) -> bool {
    coedges.iter().enumerate().any(|(i, (edge, _, _))| {
        coedges
            .iter()
            .skip(i + 1)
            .any(|(other, _, _)| other == edge)
    })
}

fn pick_largest_loop_index(model: &BrepModel, bounds: &[DecodedBound]) -> usize {
    let mut best_idx = 0usize;
    let mut best_diag = -1.0_f64;
    for (idx, (_, ces)) in bounds.iter().enumerate() {
        let mut min_p = [f64::INFINITY; 3];
        let mut max_p = [f64::NEG_INFINITY; 3];
        for &(eid, _, _) in ces {
            let Some(e) = model.edges.get(eid) else {
                continue;
            };
            let (t0, t1) = e.t_range;
            for k in 0..=8 {
                let Ok(point) = e.curve.try_eval(t0 + (t1 - t0) * f64::from(k) / 8.0) else {
                    continue;
                };
                for axis in 0..3 {
                    min_p[axis] = min_p[axis].min(point[axis]);
                    max_p[axis] = max_p[axis].max(point[axis]);
                }
            }
        }
        let diag = if min_p[0].is_finite() {
            norm3(sub3(max_p, min_p))
        } else {
            0.0
        };
        if diag > best_diag {
            best_diag = diag;
            best_idx = idx;
        }
    }
    best_idx
}

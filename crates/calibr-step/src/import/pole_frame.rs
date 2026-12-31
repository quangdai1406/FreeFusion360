//! Picks a new polar axis for a sphere face whose boundary passes through a pole of its frame.

use std::collections::BTreeSet;

use cadr::brep::{BrepModel, Surface};

use super::DecodedBound;
use crate::math::{cross3, dot3, norm3, scale3, sub3};

/// A boundary point closer than this angle (radians) to a pole makes the face re-framed.
const NEAR_POLE: f64 = 1e-2;
/// A new axis is taken only when every boundary point is at least this angle (radians) from its poles.
const CLEAR_POLE: f64 = 0.1;
/// Samples taken along each boundary edge.
const SAMPLES: usize = 32;

/// Returns the same sphere in a frame with no pole on the face boundary, or `None` to keep the file frame.
///
/// A face with a seam edge (one edge used twice in its loops) keeps its frame, because its seam
/// belongs to the file frame.
pub(super) fn reframe_pole_sphere(
    model: &BrepModel,
    surface: &Surface,
    bounds: &[DecodedBound],
) -> Option<Surface> {
    let Surface::Sphere {
        center,
        axis,
        ref_dir,
        radius,
    } = surface
    else {
        return None;
    };
    let mut seen = BTreeSet::new();
    let edges: Vec<_> = bounds
        .iter()
        .flat_map(|(_, ces)| ces.iter().map(|ce| ce.0))
        .collect();
    if edges.iter().any(|&e| !seen.insert(e)) {
        return None;
    }
    let mut dirs = Vec::new();
    for edge in edges.iter().filter_map(|&e| model.edges.get(e)) {
        let (t0, t1) = edge.t_range;
        for k in 0..=SAMPLES {
            let t = t0 + (t1 - t0) * (k as f64) / (SAMPLES as f64);
            let p = edge.curve.try_eval(t).ok()?;
            let d = sub3(p, *center);
            let n = norm3(d);
            if !(n.is_finite() && n > 0.0) {
                return None;
            }
            dirs.push(scale3(d, 1.0 / n));
        }
    }
    let clearance = |a: [f64; 3]| {
        dirs.iter()
            .map(|d| dot3(*d, a).abs().min(1.0).acos())
            .fold(std::f64::consts::FRAC_PI_2, f64::min)
    };
    if dirs.is_empty() || clearance(*axis) >= NEAR_POLE {
        return None;
    }
    let mut candidates = vec![newell_normal(&dirs), *ref_dir, cross3(*axis, *ref_dir)];
    candidates.extend([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
    let (best, best_clear) = candidates
        .into_iter()
        .filter_map(unit)
        .map(|a| (a, clearance(a)))
        .fold(None, |acc: Option<([f64; 3], f64)>, cur| match acc {
            Some(prev) if prev.1 >= cur.1 => Some(prev),
            _ => Some(cur),
        })?;
    if best_clear < CLEAR_POLE {
        return None;
    }
    let along = sub3(*axis, scale3(best, dot3(*axis, best)));
    let new_ref = unit(along).or_else(|| unit(cross3(best, *ref_dir)))?;
    Surface::sphere(*center, best, Some(new_ref), *radius).ok()
}

fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let n = norm3(v);
    (n.is_finite() && n > 1e-9).then(|| scale3(v, 1.0 / n))
}

fn newell_normal(points: &[[f64; 3]]) -> [f64; 3] {
    let mut n = [0.0; 3];
    for (p, q) in points.iter().zip(points.iter().cycle().skip(1)) {
        n[0] += (p[1] - q[1]) * (p[2] + q[2]);
        n[1] += (p[2] - q[2]) * (p[0] + q[0]);
        n[2] += (p[0] - q[0]) * (p[1] + q[1]);
    }
    n
}

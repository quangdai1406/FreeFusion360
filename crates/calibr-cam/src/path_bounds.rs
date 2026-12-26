//! Checks that a cutting path keeps the cutter on its side of a boundary.

use crate::error::CamError;
use crate::toolpath::ToolMove;

const TOLERANCE_MM: f64 = 0.01;
const ARC_STEPS: u32 = 72;

/// Fails when a move below `top_z` brings a cutter of `radius` past `outline`.
pub(crate) fn check_inside(
    moves: &[ToolMove],
    outline: &[[f64; 2]],
    top_z: f64,
    radius: f64,
) -> Result<(), CamError> {
    if stays_clear(moves, outline, top_z, radius, true) {
        return Ok(());
    }
    Err(CamError::Toolpath(
        "the clearing path would leave the pocket outline; this pocket shape is not supported"
            .to_owned(),
    ))
}

/// Fails when a move below `top_z` brings a cutter of `radius` into `outline`.
pub(crate) fn check_outside(
    moves: &[ToolMove],
    outline: &[[f64; 2]],
    top_z: f64,
    radius: f64,
) -> Result<(), CamError> {
    if stays_clear(moves, outline, top_z, radius, false) {
        return Ok(());
    }
    Err(CamError::Toolpath(
        "the contour path would cut into the part; this outline is not supported with this tool"
            .to_owned(),
    ))
}

fn stays_clear(
    moves: &[ToolMove],
    outline: &[[f64; 2]],
    top_z: f64,
    radius: f64,
    inside: bool,
) -> bool {
    let mut from: Option<[f64; 3]> = None;
    for step in moves {
        if let Some(start) = from {
            let points = path_points(start, step);
            for pair in points.windows(2) {
                if let Some((p, q)) = below(pair[0], pair[1], top_z - 1.0e-6)
                    && !keeps_clear(outline, p, q, radius - TOLERANCE_MM, inside)
                {
                    return false;
                }
            }
        }
        from = Some(step.target());
    }
    true
}

fn path_points(start: [f64; 3], step: &ToolMove) -> Vec<[f64; 3]> {
    let (to, offset, turn) = match *step {
        ToolMove::ArcCw {
            target,
            center_offset,
            ..
        } => (target, center_offset, -1.0),
        ToolMove::ArcCcw {
            target,
            center_offset,
            ..
        } => (target, center_offset, 1.0),
        _ => return vec![start, step.target()],
    };
    let center = [start[0] + offset[0], start[1] + offset[1]];
    let radius = offset[0].hypot(offset[1]);
    let first = (start[1] - center[1]).atan2(start[0] - center[0]);
    let last = (to[1] - center[1]).atan2(to[0] - center[0]);
    let mut sweep = (turn * (last - first)).rem_euclid(std::f64::consts::TAU);
    if sweep < 1.0e-9 {
        sweep = std::f64::consts::TAU;
    }
    (0..=ARC_STEPS)
        .map(|i| {
            let f = f64::from(i) / f64::from(ARC_STEPS);
            let angle = first + turn * sweep * f;
            [
                center[0] + radius * angle.cos(),
                center[1] + radius * angle.sin(),
                start[2] + f * (to[2] - start[2]),
            ]
        })
        .collect()
}

fn below(p: [f64; 3], q: [f64; 3], z: f64) -> Option<([f64; 2], [f64; 2])> {
    if p[2] >= z && q[2] >= z {
        return None;
    }
    let at = |t: f64| [p[0] + t * (q[0] - p[0]), p[1] + t * (q[1] - p[1])];
    let t = (z - p[2]) / (q[2] - p[2]);
    let first = if p[2] >= z { at(t) } else { at(0.0) };
    let last = if q[2] >= z { at(t) } else { at(1.0) };
    Some((first, last))
}

fn keeps_clear(outline: &[[f64; 2]], p: [f64; 2], q: [f64; 2], radius: f64, wanted: bool) -> bool {
    let mut inside = false;
    let next = outline.iter().cycle().skip(1);
    for (&a, &b) in outline.iter().zip(next) {
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
        {
            inside = !inside;
        }
        if segment_distance(p, q, a, b) < radius {
            return false;
        }
    }
    inside == wanted
}

pub(crate) fn segment_distance(p: [f64; 2], q: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let side = |o: [f64; 2], u: [f64; 2], v: [f64; 2]| {
        (u[0] - o[0]) * (v[1] - o[1]) - (u[1] - o[1]) * (v[0] - o[0])
    };
    if side(p, q, a) * side(p, q, b) < 0.0 && side(a, b, p) * side(a, b, q) < 0.0 {
        return 0.0;
    }
    point_distance(p, a, b)
        .min(point_distance(q, a, b))
        .min(point_distance(a, p, q))
        .min(point_distance(b, p, q))
}

pub(crate) fn point_distance(point: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let e = [b[0] - a[0], b[1] - a[1]];
    let length = e[0] * e[0] + e[1] * e[1];
    let t = if length > 0.0 {
        (((point[0] - a[0]) * e[0] + (point[1] - a[1]) * e[1]) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (point[0] - a[0] - t * e[0]).hypot(point[1] - a[1] - t * e[1])
}

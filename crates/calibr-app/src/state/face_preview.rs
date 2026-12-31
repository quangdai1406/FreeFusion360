//! Face-move preview: shifts one face of a mesh along its normals for the live push/pull drag.

use std::collections::BTreeMap;

use cadr::brep::FaceId;
use calibr::view::SceneBody;

/// Relative tolerance for deciding that a curved face is concave (its normals point to its axis).
const CONCAVE_TOL: f64 = 1e-9;

/// Extent tolerance in mm when comparing the kernel result with a fast preview.
const AGREE_MM: f64 = 0.01;

/// Relative volume tolerance when comparing the kernel result with a planar fast preview.
const AGREE_REL: f64 = 1e-3;

/// Relative tolerance of the first-order volume check for curved faces; the second-order term of a
/// radial move is about half the move divided by the radius, so this admits moves up to half a radius.
const CURVED_VOLUME_TOL: f64 = 0.25;

/// Moves every point used by `face` by `delta_mm` along its corner normals and returns the moved body.
///
/// Concave curved faces (holes) move against their stored normals so `+delta` grows the hole.
/// Curved faces (cylinder walls, holes) move radially with their rim points kept on the neighbouring
/// planar caps; only a planar face's volume change is checked against area times distance.
/// Returns `None` when the face has no triangles, when `delta_mm` is not finite, when a neighbour
/// is not planar, or when a planar volume change does not match; the kernel rebuild then shows the move.
#[must_use]
pub(crate) fn offset_face_preview(
    body: &SceneBody,
    face: FaceId,
    delta_mm: f64,
    eye: [f64; 3],
) -> Option<SceneBody> {
    if !delta_mm.is_finite() {
        return None;
    }
    let mesh = &body.mesh;
    let mut dirs: BTreeMap<usize, [f64; 3]> = BTreeMap::new();
    for (t, tri) in mesh.welded_triangles.iter().enumerate() {
        if mesh.triangle_faces.get(t) != Some(&face) {
            continue;
        }
        let Some(corners) = mesh.face_normals.get(t) else {
            continue;
        };
        for (k, &vi) in tri.iter().enumerate() {
            let acc = dirs.entry(vi).or_insert([0.0; 3]);
            for (a, n) in acc.iter_mut().zip(corners[k]) {
                *a += n;
            }
        }
    }
    if dirs.is_empty() {
        return None;
    }
    if !neighbours_stay_flat(body, face, &dirs) {
        return None;
    }
    for d in dirs.values_mut() {
        *d = normalized(*d);
    }
    let sign = if is_concave(&mesh.welded_positions, &dirs) {
        -1.0
    } else {
        1.0
    };
    let mut out = body.clone();
    let mut moved: Vec<([f64; 3], [f64; 3])> = Vec::with_capacity(dirs.len());
    for (&vi, d) in &dirs {
        let Some(p) = out.mesh.welded_positions.get_mut(vi) else {
            continue;
        };
        let old = *p;
        for (c, dc) in p.iter_mut().zip(d) {
            *c += sign * delta_mm * dc;
        }
        moved.push((old, *p));
    }
    for (a, b) in &mut out.open_boundary_edges {
        for end in [a, b] {
            if let Some((_, new)) = moved.iter().find(|(old, _)| same_point(old, end)) {
                *end = *new;
            }
        }
    }
    let expected = sign * delta_mm * volume_rate(body, &dirs);
    let change = out.mesh.signed_volume() - body.mesh.signed_volume();
    let tolerance = if planar_normal(body, face).is_some() {
        1e-6 * expected.abs().max(1.0)
    } else {
        CURVED_VOLUME_TOL * expected.abs() + 1e-6
    };
    if (change - expected).abs() > tolerance {
        return None;
    }
    out.render_mesh = out.mesh.to_render_buffers(eye);
    out.mark_geometry_dirty();
    Some(out)
}

/// Returns the first-order change of the signed volume per unit move of the points in `dirs`.
fn volume_rate(body: &SceneBody, dirs: &BTreeMap<usize, [f64; 3]>) -> f64 {
    let mesh = &body.mesh;
    let at = |i: usize| mesh.welded_positions.get(i).copied().unwrap_or([0.0; 3]);
    let mut rate = 0.0;
    for &[a, b, c] in &mesh.welded_triangles {
        for (i, j, k) in [(a, b, c), (b, c, a), (c, a, b)] {
            let Some(d) = dirs.get(&i) else {
                continue;
            };
            let (p, q) = (at(j), at(k));
            let grad = [
                p[1] * q[2] - p[2] * q[1],
                p[2] * q[0] - p[0] * q[2],
                p[0] * q[1] - p[1] * q[0],
            ];
            rate += (d[0] * grad[0] + d[1] * grad[1] + d[2] * grad[2]) / 6.0;
        }
    }
    rate
}

/// Returns `v` scaled to unit length, or the zero vector when `v` is degenerate.
fn normalized(v: [f64; 3]) -> [f64; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len > 1e-12 {
        [v[0] / len, v[1] / len, v[2] / len]
    } else {
        [0.0; 3]
    }
}

/// Returns `true` when the face's normals point towards its own centre, as a hole's walls do.
fn is_concave(positions: &[[f64; 3]], dirs: &BTreeMap<usize, [f64; 3]>) -> bool {
    let count = dirs.len() as f64;
    let mut centre = [0.0; 3];
    for &vi in dirs.keys() {
        if let Some(p) = positions.get(vi) {
            for (c, pc) in centre.iter_mut().zip(p) {
                *c += pc / count;
            }
        }
    }
    let mut score = 0.0;
    for (&vi, d) in dirs {
        if let Some(p) = positions.get(vi) {
            score += (0..3).map(|k| (p[k] - centre[k]) * d[k]).sum::<f64>();
        }
    }
    score < -CONCAVE_TOL * count
}

/// Returns the planar normal of `face` when all its corner normals agree, else `None`.
fn planar_normal(body: &SceneBody, face: FaceId) -> Option<[f64; 3]> {
    let mesh = &body.mesh;
    let mut first: Option<[f64; 3]> = None;
    for (t, corners) in mesh.face_normals.iter().enumerate() {
        if mesh.triangle_faces.get(t) != Some(&face) {
            continue;
        }
        for n in corners {
            match first {
                None => first = Some(*n),
                Some(f) if (0..3).any(|k| (f[k] - n[k]).abs() > 1e-6) => return None,
                Some(_) => {}
            }
        }
    }
    first
}

/// Returns `true` when every neighbour of the moved face stays flat under the move.
///
/// A planar neighbour stays flat only when the moved points slide along it, so each moved point
/// must be perpendicular to the neighbour's normal. A curved neighbour is never flat under a move.
fn neighbours_stay_flat(body: &SceneBody, face: FaceId, dirs: &BTreeMap<usize, [f64; 3]>) -> bool {
    let mesh = &body.mesh;
    let touching = || {
        mesh.welded_triangles
            .iter()
            .enumerate()
            .filter(|(_, tri)| tri.iter().any(|vi| dirs.contains_key(vi)))
            .filter_map(|(t, _)| mesh.triangle_faces.get(t).copied())
            .filter(|other| *other != face)
    };
    let normals: BTreeMap<FaceId, Option<[f64; 3]>> = touching()
        .map(|other| (other, planar_normal(body, other)))
        .collect();
    mesh.welded_triangles.iter().enumerate().all(|(t, tri)| {
        let Some(other) = mesh.triangle_faces.get(t).copied() else {
            return true;
        };
        if other == face || !tri.iter().any(|vi| dirs.contains_key(vi)) {
            return true;
        }
        match normals.get(&other).copied().flatten() {
            None => false,
            Some(n) => tri.iter().all(|vi| {
                dirs.get(vi)
                    .is_none_or(|d| (d[0] * n[0] + d[1] * n[1] + d[2] * n[2]).abs() < 1e-6)
            }),
        }
    })
}

/// Returns `true` when `face` of `body` is planar (all corner normals agree).
pub(crate) fn face_is_planar(body: &SceneBody, face: FaceId) -> bool {
    planar_normal(body, face).is_some()
}

/// Returns `true` when the kernel's `kernel` body and the fast `fast` preview have the same extent,
/// and, for a planar face, the same signed volume. A mismatch means the fast preview moved a
/// different face from the one the kernel commits.
pub(crate) fn shapes_agree(kernel: &SceneBody, fast: &SceneBody, planar: bool) -> bool {
    let extent_agrees = match (kernel.local_aabb, fast.local_aabb) {
        (Some((kl, kh)), Some((fl, fh))) => {
            (0..3).all(|k| (kl[k] - fl[k]).abs() <= AGREE_MM && (kh[k] - fh[k]).abs() <= AGREE_MM)
        }
        (None, None) => true,
        _ => false,
    };
    if !extent_agrees {
        return false;
    }
    !planar || {
        let (k, f) = (kernel.mesh.signed_volume(), fast.mesh.signed_volume());
        (k - f).abs() <= AGREE_REL * f.abs().max(1.0)
    }
}

/// Returns `true` when two points coincide within the mesh tolerance.
fn same_point(a: &[f64; 3], b: &[f64; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
}

/// Returns the body shown for a face drag of `delta_mm`, which is `base` itself below 1e-3 mm.
#[must_use]
pub(crate) fn face_drag_body(
    base: &SceneBody,
    face: FaceId,
    delta_mm: f64,
    eye: [f64; 3],
) -> Option<SceneBody> {
    if delta_mm.abs() < 1e-3 {
        return Some(base.clone());
    }
    offset_face_preview(base, face, delta_mm, eye)
}

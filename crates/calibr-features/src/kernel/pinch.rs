//! Geometric test that a planar solid's boundary does not touch itself.

use std::collections::{BTreeMap, BTreeSet};

use cadr::brep::Surface;

use crate::error::FeatureError;

use super::helpers::{add3, cross3, dot3, norm3, normalize3, scale3, sub3};
use super::solid::KernelSolid;

const CONTACT_MM: f64 = 1e-6;

type Segment = (usize, usize);

struct Face {
    origin: [f64; 3],
    normal: [f64; 3],
    rings: Vec<Vec<usize>>,
}

fn broken() -> FeatureError {
    FeatureError::NonManifold("split produced missing topology".to_string())
}

fn key(a: usize, b: usize) -> Segment {
    (a.min(b), a.max(b))
}

fn root(parent: &mut BTreeMap<usize, usize>, mut node: usize) -> usize {
    while let Some(&up) = parent.get(&node) {
        if up == node {
            break;
        }
        node = up;
    }
    node
}

fn one_group(links: impl IntoIterator<Item = (usize, usize)>) -> bool {
    let mut parent = BTreeMap::new();
    for (a, b) in links {
        parent.entry(a).or_insert(a);
        parent.entry(b).or_insert(b);
        let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
        parent.insert(ra, rb);
    }
    let nodes: Vec<usize> = parent.keys().copied().collect();
    let roots: BTreeSet<usize> = nodes.into_iter().map(|n| root(&mut parent, n)).collect();
    roots.len() <= 1
}

fn distance_to_segment(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> (f64, f64) {
    let ab = sub3(b, a);
    let length = dot3(ab, ab);
    let t = if length > 0.0 {
        (dot3(sub3(p, a), ab) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (norm3(sub3(p, add3(a, scale3(ab, t)))), t)
}

fn segments_cross(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]) -> bool {
    let (u, v, w) = (sub3(b, a), sub3(d, c), sub3(a, c));
    let (uu, uv, vv) = (dot3(u, u), dot3(u, v), dot3(v, v));
    let denominator = uu * vv - uv * uv;
    if denominator <= 1e-12 * uu * vv {
        return false;
    }
    let (uw, vw) = (dot3(u, w), dot3(v, w));
    let s = (uv * vw - vv * uw) / denominator;
    let t = (uu * vw - uv * uw) / denominator;
    (0.0..=1.0).contains(&s)
        && (0.0..=1.0).contains(&t)
        && norm3(sub3(add3(a, scale3(u, s)), add3(c, scale3(v, t)))) <= CONTACT_MM
}

fn on_plane(face: &Face, p: [f64; 3]) -> bool {
    dot3(sub3(p, face.origin), face.normal).abs() <= CONTACT_MM
}

fn inside(face: &Face, points: &[[f64; 3]], p: [f64; 3]) -> bool {
    let n = face.normal;
    if !on_plane(face, p) {
        return false;
    }
    let drop = (0..3)
        .max_by(|&i, &j| n[i].abs().total_cmp(&n[j].abs()))
        .unwrap_or(2);
    let (x, y) = ((drop + 1) % 3, (drop + 2) % 3);
    let mut odd = false;
    for ring in &face.rings {
        for (&i, &j) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            let (a, b) = (points[i], points[j]);
            if (a[y] > p[y]) != (b[y] > p[y])
                && p[x] < a[x] + (p[y] - a[y]) / (b[y] - a[y]) * (b[x] - a[x])
            {
                odd = !odd;
            }
        }
    }
    odd
}

fn merged_faces(solid: &KernelSolid) -> Result<(Vec<[f64; 3]>, Vec<Face>), FeatureError> {
    let model = &solid.model;
    let mut points: Vec<[f64; 3]> = Vec::new();
    let mut merged = BTreeMap::new();
    for id in solid.vertex_ids() {
        let p = model.vertices.get(id).ok_or_else(broken)?.point;
        let found = points.iter().position(|&q| norm3(sub3(p, q)) <= CONTACT_MM);
        let index = found.unwrap_or_else(|| {
            points.push(p);
            points.len() - 1
        });
        merged.insert(id, index);
    }
    let mut faces = Vec::new();
    for id in solid.face_ids() {
        let face = model.faces.get(id).ok_or_else(broken)?;
        let Surface::Plane { origin, .. } = face.surface else {
            return Err(broken());
        };
        let normal = normalize3(face.face_normal_at(0.0, 0.0), "split face normal")?;
        let mut rings = Vec::new();
        for lid in std::iter::once(face.outer_loop).chain(face.inner_loops.iter().copied()) {
            let mut ring = Vec::new();
            for cid in model.loop_coedges(lid)? {
                let coedge = model.coedges.get(cid).ok_or_else(broken)?;
                let edge = model.edges.get(coedge.edge).ok_or_else(broken)?;
                let start = if coedge.sense { edge.start } else { edge.end };
                ring.push(*merged.get(&start).ok_or_else(broken)?);
            }
            ring.dedup();
            if ring.len() > 1 && ring.first() == ring.last() {
                ring.pop();
            }
            if has_area(&ring, &points) {
                rings.push(split_at_vertices(&ring, &points));
            }
        }
        faces.push(Face {
            origin,
            normal,
            rings,
        });
    }
    Ok((points, faces))
}

fn has_area(ring: &[usize], points: &[[f64; 3]]) -> bool {
    let mut twice_area = [0.0; 3];
    let mut perimeter = 0.0;
    for (&a, &b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
        let (p, q) = (
            sub3(points[a], points[ring[0]]),
            sub3(points[b], points[ring[0]]),
        );
        twice_area = add3(twice_area, cross3(p, q));
        perimeter += norm3(sub3(q, p));
    }
    norm3(twice_area) > CONTACT_MM * perimeter
}

fn split_at_vertices(ring: &[usize], points: &[[f64; 3]]) -> Vec<usize> {
    let mut out = Vec::with_capacity(ring.len());
    for (&a, &b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
        out.push(a);
        let mut on_edge: Vec<(f64, usize)> = points
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != a && i != b)
            .filter_map(|(i, &p)| {
                let (distance, t) = distance_to_segment(p, points[a], points[b]);
                (distance <= CONTACT_MM).then_some((t, i))
            })
            .collect();
        on_edge.sort_by(|l, r| l.0.total_cmp(&r.0));
        out.extend(on_edge.into_iter().map(|(_, i)| i));
    }
    out
}

/// Whether the boundary of a planar `solid` meets itself or falls apart, judged by position.
pub(super) fn touches_itself(solid: &KernelSolid) -> Result<bool, FeatureError> {
    let (points, faces) = merged_faces(solid)?;
    let mut uses: BTreeMap<Segment, Vec<usize>> = BTreeMap::new();
    let mut fans: Vec<Vec<(usize, usize)>> = vec![Vec::new(); points.len()];
    for (index, face) in faces.iter().enumerate() {
        let mut seen = BTreeSet::new();
        for ring in &face.rings {
            let count = ring.len();
            for (k, &v) in ring.iter().enumerate() {
                if !seen.insert(v) {
                    return Ok(true);
                }
                let (previous, next) = (ring[(k + count - 1) % count], ring[(k + 1) % count]);
                fans[v].push((previous, next));
                uses.entry(key(v, next)).or_default().push(index);
            }
        }
        for (v, &p) in points.iter().enumerate() {
            if !seen.contains(&v) && inside(face, &points, p) {
                return Ok(true);
            }
        }
    }
    if uses.values().any(|faces| faces.len() != 2) || fans.into_iter().any(|fan| !one_group(fan)) {
        return Ok(true);
    }
    if !one_group(uses.values().map(|faces| (faces[0], faces[1]))) {
        return Ok(true);
    }
    for (&(a, b), owners) in &uses {
        let middle = scale3(add3(points[a], points[b]), 0.5);
        let lies_on_a_face = faces.iter().enumerate().any(|(index, face)| {
            !owners.contains(&index)
                && on_plane(face, points[a])
                && on_plane(face, points[b])
                && inside(face, &points, middle)
        });
        if lies_on_a_face {
            return Ok(true);
        }
    }
    let segments: Vec<Segment> = uses.into_keys().collect();
    for (k, &(a, b)) in segments.iter().enumerate() {
        for &(c, d) in &segments[k + 1..] {
            if a != c
                && a != d
                && b != c
                && b != d
                && segments_cross(points[a], points[b], points[c], points[d])
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

//! Finds micron walls and slits that a shifted boolean tool can leave between flush faces.

use std::collections::BTreeMap;
use std::f64::consts::TAU;

use cadr::brep::{FaceId, Surface, TessellationLod};

use super::helpers::{add3, cross3, dot3, norm3, scale3, sub3};
use super::solid::KernelSolid;
use crate::error::FeatureError;

/// Walls and slits up to this thickness (mm) come from shifted boolean tools, not from design.
/// Two shifts of about 1 um in opposite directions can leave just under 3 um.
const SLIVER_MM: f64 = 2.9e-3;
/// Faces of an input wall keep their surfaces through a boolean to within this (mm).
const SAME_MM: f64 = 1e-7;
/// Fixed radius (mm) that turns a cone angle into a length, so both faces share one scale.
const CONE_SCALE_MM: f64 = 10.0;
/// Two faces must overlap by more than this (mm) to bound a wall or a slit.
const OVERLAP_MM: f64 = 5e-3;

type Triangle = [[f64; 3]; 3];

struct Patch {
    surface: Surface,
    side: f64,
    normal: [f64; 3],
    triangles: Vec<Triangle>,
    min: [f64; 3],
    max: [f64; 3],
}

fn radial(point: [f64; 3], origin: [f64; 3], axis: [f64; 3]) -> [f64; 3] {
    let rel = sub3(point, origin);
    sub3(rel, scale3(axis, dot3(rel, axis)))
}

fn surface_side(surface: &Surface, point: [f64; 3], normal: [f64; 3]) -> f64 {
    let reference = match surface {
        Surface::Cylinder { origin, axis, .. } => radial(point, *origin, *axis),
        Surface::Cone { apex, axis, .. } => radial(point, *apex, *axis),
        Surface::Sphere { center, .. } => sub3(point, *center),
        Surface::Torus {
            center,
            axis,
            major_radius,
            ..
        } => {
            let ring = radial(point, *center, *axis);
            let len = norm3(ring).max(f64::MIN_POSITIVE);
            sub3(sub3(point, *center), scale3(ring, *major_radius / len))
        }
        _ => normal,
    };
    dot3(reference, normal).signum()
}

fn patches(solid: &KernelSolid) -> Option<Vec<Patch>> {
    let mesh = solid
        .model
        .tessellate_solid(solid.solid, TessellationLod::Fine)
        .ok()?;
    let mut by_face: BTreeMap<FaceId, Patch> = BTreeMap::new();
    for (index, &[ia, ib, ic]) in mesh.welded_triangles.iter().enumerate() {
        let face = *mesh.triangle_faces.get(index)?;
        let triangle = [
            *mesh.welded_positions.get(ia)?,
            *mesh.welded_positions.get(ib)?,
            *mesh.welded_positions.get(ic)?,
        ];
        let patch = match by_face.entry(face) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let surface = solid.model.faces.get(face)?.surface.clone();
                let normals = mesh.face_normals.get(index)?;
                let normal = scale3(add3(add3(normals[0], normals[1]), normals[2]), 1.0 / 3.0);
                let centroid = scale3(add3(add3(triangle[0], triangle[1]), triangle[2]), 1.0 / 3.0);
                let side = surface_side(&surface, centroid, normal);
                entry.insert(Patch {
                    surface,
                    side,
                    normal,
                    triangles: Vec::new(),
                    min: [f64::INFINITY; 3],
                    max: [f64::NEG_INFINITY; 3],
                })
            }
        };
        for point in triangle {
            for (axis, value) in point.iter().enumerate() {
                patch.min[axis] = patch.min[axis].min(*value);
                patch.max[axis] = patch.max[axis].max(*value);
            }
        }
        patch.triangles.push(triangle);
    }
    Some(by_face.into_values().collect())
}

fn parallel(a: [f64; 3], b: [f64; 3]) -> bool {
    norm3(cross3(a, b)) <= 1e-5
}

/// Distance between the surfaces of two faces that are of one kind and parallel.
fn surface_gap(a: &Patch, b: &Patch) -> Option<f64> {
    let gap = match (&a.surface, &b.surface) {
        (Surface::Plane { .. }, Surface::Plane { .. }) if parallel(a.normal, b.normal) => {
            let (first, other) = (a.triangles.first()?, b.triangles.first()?);
            dot3(a.normal, sub3(other[0], first[0])).abs()
        }
        (
            Surface::Cylinder {
                origin: o1,
                axis: a1,
                radius: r1,
                ..
            },
            Surface::Cylinder {
                origin: o2,
                axis: a2,
                radius: r2,
                ..
            },
        ) if parallel(*a1, *a2) => norm3(radial(*o2, *o1, *a1)) + (r1 - r2).abs(),
        (
            Surface::Cone {
                apex: p1,
                axis: a1,
                half_angle: h1,
                ..
            },
            Surface::Cone {
                apex: p2,
                axis: a2,
                half_angle: h2,
                ..
            },
        ) if parallel(*a1, *a2) && dot3(*a1, *a2) > 0.0 && (h1 - h2).abs() <= 1e-6 => {
            norm3(sub3(*p1, *p2))
        }
        (
            Surface::Sphere {
                center: c1,
                radius: r1,
                ..
            },
            Surface::Sphere {
                center: c2,
                radius: r2,
                ..
            },
        ) => norm3(sub3(*c1, *c2)) + (r1 - r2).abs(),
        (
            Surface::Torus {
                center: c1,
                axis: a1,
                major_radius: big1,
                minor_radius: small1,
                ..
            },
            Surface::Torus {
                center: c2,
                axis: a2,
                major_radius: big2,
                minor_radius: small2,
                ..
            },
        ) if parallel(*a1, *a2) => {
            norm3(sub3(*c1, *c2)) + (big1 - big2).abs() + (small1 - small2).abs()
        }
        _ => return None,
    };
    Some(gap)
}

fn facing(a: &Patch, b: &Patch) -> f64 {
    if matches!(a.surface, Surface::Plane { .. }) {
        dot3(a.normal, b.normal).signum()
    } else {
        a.side * b.side
    }
}

/// True when the two faces lie on almost the same surface and face opposite ways.
fn close_and_opposed(a: &Patch, b: &Patch) -> bool {
    facing(a, b) < 0.0 && surface_gap(a, b).is_some_and(|gap| gap <= SLIVER_MM)
}

/// True when both faces lie on one surface and face the same way.
fn same_surface(a: &Patch, b: &Patch) -> bool {
    facing(a, b) > 0.0 && surface_gap(a, b).is_some_and(|gap| gap <= SAME_MM)
}

/// Surface coordinates in millimetres of `point`, and the wrap length of each coordinate.
fn flatten(surface: &Surface, point: [f64; 3]) -> Option<([f64; 2], [f64; 2])> {
    let angle = |rel: [f64; 3], axis: [f64; 3], reference: [f64; 3]| {
        dot3(rel, cross3(axis, reference)).atan2(dot3(rel, reference))
    };
    match surface {
        Surface::Plane {
            origin,
            u_axis,
            v_axis,
            ..
        } => {
            let rel = sub3(point, *origin);
            Some(([dot3(rel, *u_axis), dot3(rel, *v_axis)], [0.0, 0.0]))
        }
        Surface::Cylinder {
            origin,
            axis,
            ref_dir,
            radius,
        } => {
            let rel = sub3(point, *origin);
            Some((
                [angle(rel, *axis, *ref_dir) * radius, dot3(rel, *axis)],
                [TAU * radius, 0.0],
            ))
        }
        Surface::Cone {
            apex,
            axis,
            ref_dir,
            half_angle,
        } => {
            let rel = sub3(point, *apex);
            let slant = dot3(rel, *axis) / half_angle.cos();
            Some((
                [angle(rel, *axis, *ref_dir) * CONE_SCALE_MM, slant],
                [TAU * CONE_SCALE_MM, 0.0],
            ))
        }
        Surface::Sphere {
            center,
            axis,
            ref_dir,
            radius,
        } => {
            let rel = sub3(point, *center);
            let lat = (dot3(rel, *axis) / radius).clamp(-1.0, 1.0).asin();
            Some((
                [angle(rel, *axis, *ref_dir) * radius, lat * radius],
                [TAU * radius, 0.0],
            ))
        }
        Surface::Torus {
            center,
            axis,
            ref_dir,
            major_radius,
            minor_radius,
        } => {
            let rel = sub3(point, *center);
            let height = dot3(rel, *axis);
            let out = norm3(radial(point, *center, *axis)) - major_radius;
            Some((
                [
                    angle(rel, *axis, *ref_dir) * major_radius,
                    height.atan2(out) * minor_radius,
                ],
                [TAU * major_radius, TAU * minor_radius],
            ))
        }
        _ => None,
    }
}

fn flatten_triangle(surface: &Surface, triangle: &Triangle) -> Option<([[f64; 2]; 3], [f64; 2])> {
    let (first, period) = flatten(surface, triangle[0])?;
    let mut flat = [first; 3];
    for (slot, point) in flat.iter_mut().zip(triangle).skip(1) {
        let (mut uv, _) = flatten(surface, *point)?;
        for k in 0..2 {
            if period[k] > 0.0 {
                uv[k] -= ((uv[k] - first[k]) / period[k]).round() * period[k];
            }
        }
        *slot = uv;
    }
    Some((flat, period))
}

fn triangles_overlap(a: &[[f64; 2]; 3], b: &[[f64; 2]; 3]) -> bool {
    for tri in [a, b] {
        for i in 0..3 {
            let edge = [
                tri[(i + 1) % 3][0] - tri[i][0],
                tri[(i + 1) % 3][1] - tri[i][1],
            ];
            let len = edge[0].hypot(edge[1]);
            if len <= 1e-9 {
                continue;
            }
            let normal = [-edge[1] / len, edge[0] / len];
            let span = |t: &[[f64; 2]; 3]| {
                t.iter()
                    .map(|p| p[0] * normal[0] + p[1] * normal[1])
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                        (lo.min(v), hi.max(v))
                    })
            };
            let (a_lo, a_hi) = span(a);
            let (b_lo, b_hi) = span(b);
            if a_hi.min(b_hi) - a_lo.max(b_lo) <= OVERLAP_MM {
                return false;
            }
        }
    }
    true
}

fn faces_overlap(a: &Patch, b: &Patch) -> bool {
    if (0..3).any(|k| a.min[k] > b.max[k] + SLIVER_MM || b.min[k] > a.max[k] + SLIVER_MM) {
        return false;
    }
    let flat = |triangles: &[Triangle]| -> Vec<([[f64; 2]; 3], [f64; 2])> {
        triangles
            .iter()
            .filter_map(|t| flatten_triangle(&a.surface, t))
            .collect()
    };
    let others = flat(&b.triangles);
    flat(&a.triangles).iter().any(|(first, period)| {
        others.iter().any(|(second, _)| {
            let mut moved = *second;
            for k in 0..2 {
                if period[k] > 0.0 {
                    let turns = ((second[0][k] - first[0][k]) / period[k]).round();
                    for point in &mut moved {
                        point[k] -= turns * period[k];
                    }
                }
            }
            triangles_overlap(first, &moved)
        })
    })
}

/// The error for a cut or join that could only be built with a micron wall or slit.
pub(crate) fn sliver_refusal() -> FeatureError {
    FeatureError::UnsupportedFeature(
        "this would leave a wall or slit of 0.0029 mm or less; make the cutting or joining \
         body reach past the face it meets"
            .to_string(),
    )
}

/// Pairs of overlapping faces that bound a wall or slit up to `SLIVER_MM`.
fn slivers(patches: &[Patch]) -> impl Iterator<Item = (&Patch, &Patch)> {
    patches.iter().enumerate().flat_map(move |(i, a)| {
        patches
            .iter()
            .skip(i + 1)
            .filter(move |b| close_and_opposed(a, b) && faces_overlap(a, b))
            .map(move |b| (a, b))
    })
}

/// True when `result` has a micron wall or slit that neither input of the boolean had.
pub(crate) fn has_new_sliver(result: &KernelSolid, inputs: [&KernelSolid; 2]) -> bool {
    let Some(faces) = patches(result) else {
        return false;
    };
    let mut found = slivers(&faces).peekable();
    if found.peek().is_none() {
        return false;
    }
    let before: Vec<Vec<Patch>> = inputs.iter().filter_map(|s| patches(s)).collect();
    let old: Vec<(&Patch, &Patch)> = before.iter().flat_map(|p| slivers(p)).collect();
    found.any(|(a, b)| {
        !old.iter().any(|(c, d)| {
            (same_surface(a, c) && same_surface(b, d)) || (same_surface(a, d) && same_surface(b, c))
        })
    })
}

/// True when a flat face of `tool` through `point`, square to `axis`, lies on a flat face of
/// `body` there.
pub(crate) fn flat_faces_meet(
    tool: &KernelSolid,
    body: &KernelSolid,
    point: [f64; 3],
    axis: [f64; 3],
) -> bool {
    let there = |patch: &&Patch| {
        matches!(patch.surface, Surface::Plane { .. })
            && parallel(patch.normal, axis)
            && patch
                .triangles
                .first()
                .is_some_and(|t| dot3(axis, sub3(t[0], point)).abs() <= SLIVER_MM)
    };
    let (Some(tool), Some(body)) = (patches(tool), patches(body)) else {
        return false;
    };
    tool.iter()
        .filter(there)
        .any(|a| body.iter().filter(there).any(|b| faces_overlap(a, b)))
}

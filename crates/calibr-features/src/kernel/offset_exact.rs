//! Proofs that a curved-face offset is exact; everything unproven is refused.

use std::collections::BTreeSet;
use std::f64::consts::TAU;

use cadr::brep::{BrepError, Curve, Edge, EdgeId, FaceId, SurfaceKind};
use calibr_model::BodyId;

use crate::error::FeatureError;
use crate::spec::{BodyRole, ConeSpec};

use super::helpers::{add3, dot3, norm3, normalize3, scale3, sub3};
use super::solid::KernelSolid;

const LEN_TOL: f64 = 1e-6;
const ANGLE_TOL: f64 = 1e-6;
const CURVE_SAMPLES: u32 = 720;

/// Builds the error for an `OffsetFace` that cannot be proven exact.
pub(crate) fn offset_refusal(reason: impl std::fmt::Display) -> FeatureError {
    FeatureError::UnsupportedFeature(format!("OffsetFace refused: {reason}"))
}

struct Rim {
    station: f64,
    radius: f64,
    span: f64,
    edges: Vec<EdgeId>,
}

#[derive(Clone, Copy)]
struct Axis {
    origin: [f64; 3],
    dir: [f64; 3],
}

impl Axis {
    fn station(self, point: [f64; 3]) -> f64 {
        dot3(sub3(point, self.origin), self.dir)
    }

    fn radial(self, point: [f64; 3]) -> [f64; 3] {
        let rel = sub3(point, self.origin);
        sub3(rel, scale3(self.dir, dot3(rel, self.dir)))
    }

    fn is_parallel(self, other: [f64; 3]) -> bool {
        (dot3(self.dir, other).abs() - norm3(other)).abs() <= ANGLE_TOL
    }
}

fn edge_of(body: &KernelSolid, id: EdgeId) -> Result<&Edge, FeatureError> {
    body.model
        .edges
        .get(id)
        .ok_or_else(|| BrepError::InvalidEntityId(format!("missing edge {id:?}")).into())
}

fn faces_on_edge(body: &KernelSolid, edge: EdgeId) -> Result<Vec<FaceId>, FeatureError> {
    let mut faces = Vec::new();
    for ce_id in body.model.edge_coedges(edge)? {
        let ce = body
            .model
            .coedges
            .get(ce_id)
            .ok_or_else(|| BrepError::InvalidEntityId(format!("missing coedge {ce_id:?}")))?;
        let lp = body.model.loops.get(ce.face_loop).ok_or_else(|| {
            BrepError::InvalidEntityId(format!("missing loop {:?}", ce.face_loop))
        })?;
        faces.push(lp.face);
    }
    Ok(faces)
}

fn full_rims(body: &KernelSolid, face: FaceId, axis: Axis) -> Result<[Rim; 2], FeatureError> {
    let mut rims: Vec<Rim> = Vec::new();
    for id in body.face_edge_ids(face)? {
        let edge = edge_of(body, id)?;
        match edge.curve {
            Curve::Circle {
                center,
                axis: normal,
                radius,
                ..
            } if axis.is_parallel(normal) && norm3(axis.radial(center)) <= LEN_TOL => {
                let station = axis.station(center);
                let span = (edge.t_range.1 - edge.t_range.0).abs();
                match rims.iter_mut().find(|r| {
                    (r.station - station).abs() <= LEN_TOL && (r.radius - radius).abs() <= LEN_TOL
                }) {
                    Some(rim) => {
                        rim.span += span;
                        rim.edges.push(id);
                    }
                    None => rims.push(Rim {
                        station,
                        radius,
                        span,
                        edges: vec![id],
                    }),
                }
            }
            Curve::Line { .. } if faces_on_edge(body, id)? == [face, face] => {}
            _ => {
                return Err(offset_refusal(
                    "the face is trimmed by more than two circles normal to its axis",
                ));
            }
        }
    }
    rims.sort_by(|a, b| a.station.total_cmp(&b.station));
    let rims: [Rim; 2] = rims
        .try_into()
        .map_err(|_| offset_refusal("the face does not end in exactly two coaxial circles"))?;
    if rims.iter().any(|r| (r.span - TAU).abs() > ANGLE_TOL) {
        return Err(offset_refusal("the face does not wrap a full 360 degrees"));
    }
    Ok(rims)
}

fn flat_neighbours(
    body: &KernelSolid,
    face: FaceId,
    rim: &Rim,
    axis: Axis,
) -> Result<BTreeSet<FaceId>, FeatureError> {
    let mut found = BTreeSet::new();
    for &edge in &rim.edges {
        for other in faces_on_edge(body, edge)? {
            if other == face {
                continue;
            }
            if body.face_surface_kind(other)? != SurfaceKind::Plane
                || !axis.is_parallel(body.face_plane_info(other)?.1)
            {
                return Err(offset_refusal(
                    "an adjacent face is not a flat face normal to the axis",
                ));
            }
            found.insert(other);
        }
    }
    if found.is_empty() {
        return Err(offset_refusal("the face has no adjacent flat face"));
    }
    Ok(found)
}

fn radial_range(body: &KernelSolid, id: EdgeId, axis: Axis) -> Result<(f64, f64), FeatureError> {
    let edge = edge_of(body, id)?;
    let (t0, t1) = edge.t_range;
    if matches!(edge.curve, Curve::Line { .. }) {
        let a = axis.radial(edge.curve.try_eval(t0)?);
        let b = axis.radial(edge.curve.try_eval(t1)?);
        let ab = sub3(b, a);
        let len2 = dot3(ab, ab);
        let t = if len2 > 0.0 {
            (-dot3(a, ab) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        return Ok((norm3(add3(a, scale3(ab, t))), norm3(a).max(norm3(b))));
    }
    let mut range = (f64::INFINITY, 0.0_f64);
    for i in 0..=CURVE_SAMPLES {
        let t = t0 + (t1 - t0) * f64::from(i) / f64::from(CURVE_SAMPLES);
        let r = norm3(axis.radial(edge.curve.try_eval(t)?));
        range = (range.0.min(r), range.1.max(r));
    }
    Ok(range)
}

/// Checks that `face` is a full cylinder between flat faces whose other edges `new_radius` misses.
pub(crate) fn ensure_exact_cylinder_offset(
    body: &KernelSolid,
    face: FaceId,
    new_radius: f64,
) -> Result<(), FeatureError> {
    let info = body.face_cylinder_info(face)?;
    let axis = Axis {
        origin: info.origin,
        dir: info.axis,
    };
    let own: BTreeSet<EdgeId> = body.face_edge_ids(face)?.into_iter().collect();
    for rim in full_rims(body, face, axis)? {
        if (rim.radius - info.radius).abs() > LEN_TOL {
            return Err(offset_refusal("an end circle does not match the radius"));
        }
        for flat in flat_neighbours(body, face, &rim, axis)? {
            for edge in body.face_edge_ids(flat)? {
                if own.contains(&edge) {
                    continue;
                }
                let (min, max) = radial_range(body, edge, axis)?;
                let clear_outside = min > info.radius + LEN_TOL && new_radius < min - LEN_TOL;
                let clear_inside = max < info.radius - LEN_TOL && new_radius > max + LEN_TOL;
                if !(clear_outside || clear_inside) {
                    return Err(offset_refusal(
                        "the new radius reaches another edge of an adjacent flat face",
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Returns the offset frustum of a body made of one full cone face and two flat circular caps.
pub(crate) fn exact_frustum_offset(
    body: &KernelSolid,
    face: FaceId,
    apex: [f64; 3],
    cone_axis: [f64; 3],
    distance: f64,
) -> Result<ConeSpec, FeatureError> {
    let axis = Axis {
        origin: apex,
        dir: normalize3(cone_axis, "cone axis")?,
    };
    let outward = body.model.faces.get(face).is_some_and(|f| f.sense);
    if body.face_ids().len() != 3 || !outward || body.validate().is_err() {
        return Err(offset_refusal(
            "a cone face is only supported on a frustum with two flat circular caps",
        ));
    }
    let rims = full_rims(body, face, axis)?;
    for rim in &rims {
        let own: BTreeSet<EdgeId> = rim.edges.iter().copied().collect();
        for cap in flat_neighbours(body, face, rim, axis)? {
            if body.face_edge_ids(cap)?.iter().any(|e| !own.contains(e)) {
                return Err(offset_refusal("a cone cap is not a plain circular disk"));
            }
        }
    }
    let [low, high] = rims;
    let height = high.station - low.station;
    if height <= LEN_TOL {
        return Err(offset_refusal("the cone face has no axial length"));
    }
    let shift = distance * height.hypot(high.radius - low.radius) / height;
    let bottom_radius = low.radius + shift;
    let top_radius = high.radius + shift;
    if bottom_radius.min(top_radius) <= LEN_TOL {
        return Err(offset_refusal(format!(
            "the offset cone would have radii {bottom_radius} and {top_radius}, both must be positive"
        )));
    }
    Ok(ConeSpec {
        body: BodyId(0),
        base_center: add3(axis.origin, scale3(axis.dir, low.station)),
        axis: axis.dir,
        bottom_radius,
        top_radius,
        height,
        role: BodyRole::Solid,
    })
}

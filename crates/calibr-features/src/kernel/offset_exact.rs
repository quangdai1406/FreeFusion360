//! Proofs that a curved-face offset is exact; everything unproven is refused.

use std::collections::BTreeSet;
use std::f64::consts::TAU;

use cadr::brep::{BrepError, Curve, Edge, EdgeId, FaceId, Surface, SurfaceKind};
use calibr_model::BodyId;

use crate::error::FeatureError;
use crate::spec::{BodyRole, ConeSpec};

use super::helpers::{add3, dot3, norm3, normalize3, orthonormal_basis_from_normal, scale3, sub3};
use super::solid::KernelSolid;

const LEN_TOL: f64 = 1e-6;
const ANGLE_TOL: f64 = 1e-6;
const CURVE_SAMPLES: u32 = 720;
const RAY_ANGLE: f64 = 0.734_512;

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

/// The solid of revolution a cylinder edit's boolean tool occupies, in the face's axial frame.
pub(crate) struct SweptBand {
    /// Inner radius, or `None` for a solid tool.
    pub inner: Option<f64>,
    /// Outer radius.
    pub outer: f64,
    /// Lower axial station.
    pub low: f64,
    /// Upper axial station.
    pub high: f64,
}

/// Whether the low and the high end of the full cylinder `face` close with a cap inside its rim.
pub(crate) fn cylinder_cap_ends(
    body: &KernelSolid,
    face: FaceId,
) -> Result<(bool, bool), FeatureError> {
    let info = body.face_cylinder_info(face)?;
    let axis = Axis {
        origin: info.origin,
        dir: info.axis,
    };
    let middle = 0.5 * (info.s_min + info.s_max);
    let mut ends = (false, false);
    for rim in full_rims(body, face, axis)? {
        let mut capped = true;
        for flat in flat_neighbours(body, face, &rim, axis)? {
            capped &= face_bounds(body, flat, axis)?.radial.1 <= info.radius + LEN_TOL;
        }
        if rim.station < middle {
            ends.0 = capped;
        } else {
            ends.1 = capped;
        }
    }
    Ok(ends)
}

/// Checks that `face` is a full cylinder between flat faces and that `band` meets no other face.
pub(crate) fn ensure_exact_cylinder_offset(
    body: &KernelSolid,
    face: FaceId,
    new_radius: f64,
    band: &SweptBand,
) -> Result<(), FeatureError> {
    let info = body.face_cylinder_info(face)?;
    let axis = Axis {
        origin: info.origin,
        dir: info.axis,
    };
    let enlarges_bore = !info.is_exterior_boss && new_radius > info.radius;
    let own: BTreeSet<EdgeId> = body.face_edge_ids(face)?.into_iter().collect();
    let mut ends = BTreeSet::from([face]);
    for rim in full_rims(body, face, axis)? {
        if (rim.radius - info.radius).abs() > LEN_TOL {
            return Err(offset_refusal("an end circle does not match the radius"));
        }
        let mut open = false;
        for flat in flat_neighbours(body, face, &rim, axis)? {
            for edge in body.face_edge_ids(flat)? {
                if own.contains(&edge) {
                    continue;
                }
                let (min, max) = radial_range(body, edge, axis)?;
                let clear_outside = min > info.radius + LEN_TOL && new_radius < min - LEN_TOL;
                let clear_inside = max < info.radius - LEN_TOL && new_radius > max + LEN_TOL;
                if !(clear_outside || (clear_inside && !enlarges_bore)) {
                    return Err(offset_refusal(
                        "the new radius reaches another edge of an adjacent flat face",
                    ));
                }
                open |= clear_outside;
            }
            ends.insert(flat);
        }
        if enlarges_bore && !open {
            return Err(offset_refusal("the bore ends in a floor"));
        }
    }
    for other in body.face_ids() {
        if !ends.contains(&other) && band.meets(&face_bounds(body, other, axis)?) {
            return Err(offset_refusal(
                "other geometry lies in or too near the space swept by the edit",
            ));
        }
    }
    Ok(())
}

struct Bounds {
    radial: (f64, f64),
    axial: (f64, f64),
}

impl SweptBand {
    fn meets(&self, face: &Bounds) -> bool {
        let radial = face.radial.0 < self.outer + LEN_TOL
            && self
                .inner
                .is_none_or(|inner| face.radial.1 > inner - LEN_TOL);
        let (min, max) = face.axial;
        let axial = if max - min <= LEN_TOL {
            max >= self.low - LEN_TOL && min <= self.high + LEN_TOL
        } else {
            min < self.high - LEN_TOL && max > self.low + LEN_TOL
        };
        radial && axial
    }
}

struct Samples {
    points: Vec<[f64; 3]>,
    segments: Vec<([f64; 3], [f64; 3])>,
    radial_margin: f64,
    axial_margin: f64,
}

fn face_samples(body: &KernelSolid, face: FaceId, axis: Axis) -> Result<Samples, FeatureError> {
    let data = body
        .model
        .faces
        .get(face)
        .ok_or_else(|| BrepError::InvalidEntityId(format!("missing face {face:?}")))?;
    let mut out = Samples {
        points: Vec::new(),
        segments: Vec::new(),
        radial_margin: 0.0,
        axial_margin: 0.0,
    };
    for lid in std::iter::once(data.outer_loop).chain(data.inner_loops.iter().copied()) {
        for ce_id in body.model.loop_coedges(lid)? {
            let ce =
                body.model.coedges.get(ce_id).ok_or_else(|| {
                    BrepError::InvalidEntityId(format!("missing coedge {ce_id:?}"))
                })?;
            let edge = edge_of(body, ce.edge)?;
            let (t0, t1) = edge.t_range;
            let steps = if matches!(edge.curve, Curve::Line { .. }) {
                1
            } else {
                CURVE_SAMPLES
            };
            let (inexact_radial, inexact_axial) = match edge.curve {
                Curve::Line { .. } => (false, false),
                Curve::Circle {
                    center,
                    axis: normal,
                    ..
                } if axis.is_parallel(normal) => (norm3(axis.radial(center)) > LEN_TOL, false),
                _ => (true, true),
            };
            let mut previous = edge.curve.try_eval(t0)?;
            out.points.push(previous);
            for i in 1..=steps {
                let t = t0 + (t1 - t0) * f64::from(i) / f64::from(steps);
                let point = edge.curve.try_eval(t)?;
                let half_chord = norm3(sub3(point, previous)) / 2.0;
                if inexact_radial {
                    out.radial_margin = out.radial_margin.max(half_chord);
                }
                if inexact_axial {
                    out.axial_margin = out.axial_margin.max(half_chord);
                }
                out.segments.push((previous, point));
                out.points.push(point);
                previous = point;
            }
        }
    }
    if out.points.is_empty() {
        return Err(offset_refusal("a face has no boundary to bound it by"));
    }
    Ok(out)
}

fn extent(values: impl Iterator<Item = f64>) -> (f64, f64) {
    values.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
        (lo.min(v), hi.max(v))
    })
}

fn segment_distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    let ab = sub3(b, a);
    let len2 = dot3(ab, ab);
    let t = if len2 > 0.0 {
        (-dot3(a, ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    norm3(add3(a, scale3(ab, t)))
}

fn face_bounds(body: &KernelSolid, face: FaceId, axis: Axis) -> Result<Bounds, FeatureError> {
    let surface = &body
        .model
        .faces
        .get(face)
        .ok_or_else(|| BrepError::InvalidEntityId(format!("missing face {face:?}")))?
        .surface;
    match *surface {
        Surface::Plane { origin, normal, .. } => {
            let samples = face_samples(body, face, axis)?;
            if axis.is_parallel(normal) {
                Ok(level_plane_bounds(&samples, axis, axis.station(origin))?)
            } else {
                let margins = (samples.radial_margin, samples.axial_margin);
                Ok(box_bounds(&samples.points, margins, axis)?)
            }
        }
        Surface::Cylinder {
            origin,
            axis: own,
            radius,
            ..
        } => ruled_bounds(body, face, axis, origin, own, Some(radius)),
        Surface::Cone {
            apex, axis: own, ..
        } => ruled_bounds(body, face, axis, apex, own, None),
        Surface::Sphere { center, radius, .. } => Ok(ball_bounds(axis, center, radius)),
        Surface::Torus {
            center,
            axis: own,
            major_radius,
            minor_radius,
            ..
        } => {
            if !axis.is_parallel(own) {
                return Ok(ball_bounds(axis, center, major_radius + minor_radius));
            }
            let off = norm3(axis.radial(center));
            let outer = major_radius + minor_radius;
            let hole = major_radius - minor_radius;
            let station = axis.station(center);
            Ok(Bounds {
                radial: ((off - outer).max(hole - off).max(0.0), off + outer),
                axial: (station - minor_radius, station + minor_radius),
            })
        }
        Surface::Nurbs(ref ns) => {
            let mut points = Vec::new();
            for &[x, y, z, w] in ns.control_points() {
                if w <= 0.0 {
                    return Err(offset_refusal("a NURBS face cannot be bounded"));
                }
                points.push([x / w, y / w, z / w]);
            }
            box_bounds(&points, (0.0, 0.0), axis)
        }
    }
}

fn ball_bounds(axis: Axis, center: [f64; 3], radius: f64) -> Bounds {
    let off = norm3(axis.radial(center));
    let station = axis.station(center);
    Bounds {
        radial: ((off - radius).max(0.0), off + radius),
        axial: (station - radius, station + radius),
    }
}

fn frame(axis: Axis) -> Result<([f64; 3], [f64; 3]), FeatureError> {
    orthonormal_basis_from_normal(axis.dir)
}

fn box_bounds(
    points: &[[f64; 3]],
    margins: (f64, f64),
    axis: Axis,
) -> Result<Bounds, FeatureError> {
    let (u, v) = frame(axis)?;
    let across = |dir: [f64; 3]| extent(points.iter().map(|&p| dot3(sub3(p, axis.origin), dir)));
    let (u0, u1) = across(u);
    let (v0, v1) = across(v);
    let (s0, s1) = across(axis.dir);
    let (margin, axial_margin) = margins;
    let near = |lo: f64, hi: f64| (lo - margin).max(-hi - margin).max(0.0);
    let far = |lo: f64, hi: f64| lo.abs().max(hi.abs()) + margin;
    Ok(Bounds {
        radial: (
            near(u0, u1).hypot(near(v0, v1)),
            far(u0, u1).hypot(far(v0, v1)),
        ),
        axial: (s0 - axial_margin, s1 + axial_margin),
    })
}

fn level_plane_bounds(samples: &Samples, axis: Axis, station: f64) -> Result<Bounds, FeatureError> {
    let (u, v) = frame(axis)?;
    let (sin, cos) = RAY_ANGLE.sin_cos();
    let flat = |p: [f64; 3]| {
        let rel = sub3(p, axis.origin);
        let (x, y) = (dot3(rel, u), dot3(rel, v));
        [cos * x - sin * y, sin * x + cos * y, 0.0]
    };
    let mut near = f64::INFINITY;
    let mut far = 0.0_f64;
    let mut covers_axis = false;
    for &(a, b) in &samples.segments {
        let (a, b) = (flat(a), flat(b));
        near = near.min(segment_distance(a, b));
        far = far.max(norm3(a)).max(norm3(b));
        if (a[1] > 0.0) != (b[1] > 0.0) && a[0] - a[1] * (b[0] - a[0]) / (b[1] - a[1]) > 0.0 {
            covers_axis = !covers_axis;
        }
    }
    let near = if covers_axis {
        0.0
    } else {
        (near - samples.radial_margin).max(0.0)
    };
    Ok(Bounds {
        radial: (near, far + samples.radial_margin),
        axial: (station, station),
    })
}

fn ruled_bounds(
    body: &KernelSolid,
    face: FaceId,
    axis: Axis,
    base: [f64; 3],
    direction: [f64; 3],
    radius: Option<f64>,
) -> Result<Bounds, FeatureError> {
    let samples = face_samples(body, face, axis)?;
    let own = Axis {
        origin: base,
        dir: normalize3(direction, "face axis")?,
    };
    let margin = samples.radial_margin;
    let along = if axis.is_parallel(own.dir) {
        samples.axial_margin
    } else {
        samples.axial_margin.max(margin)
    };
    let (t0, t1) = extent(samples.points.iter().map(|&p| own.station(p)));
    let (thin, wide) = match radius {
        Some(r) => (r, r),
        None => {
            let (lo, hi) = extent(samples.points.iter().map(|&p| norm3(own.radial(p))));
            ((lo - margin).max(0.0), hi + margin)
        }
    };
    let ends = [t0 - along, t1 + along].map(|t| add3(own.origin, scale3(own.dir, t)));
    let stations = extent(ends.iter().map(|&p| axis.station(p)));
    if axis.is_parallel(own.dir) {
        let off = norm3(axis.radial(own.origin));
        return Ok(Bounds {
            radial: ((off - wide).max(thin - off).max(0.0), off + wide),
            axial: stations,
        });
    }
    let [a, b] = ends.map(|p| axis.radial(p));
    let tilt = norm3(axis.radial(own.dir));
    Ok(Bounds {
        radial: (
            (segment_distance(a, b) - wide).max(0.0),
            norm3(a).max(norm3(b)) + wide,
        ),
        axial: (stations.0 - wide * tilt, stations.1 + wide * tilt),
    })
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

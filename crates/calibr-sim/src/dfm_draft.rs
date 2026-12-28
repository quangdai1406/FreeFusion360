//! Shared signed draft and one-sided tool-access check used by [`crate::run_dfm_check`] and [`design_advice`].

use std::collections::BTreeMap;

use cadr::brep::{
    BrepModel, Face, FaceId, SolidId, Surface, TessellatedMesh, TessellationLod, tessellate_solid,
};

use crate::dfm::{
    DfmConfig, DfmFinding, DfmFindingKind, check_watertight, solid_face_ids, validate_dfm_config,
};
use crate::error::{SimError, add3, cross3, dot3, norm3, scale3, sub3};

const ANGLE_TOL_DEG: f64 = 1e-6;
const AXIAL_TOL: f64 = 1e-9;
const FACET_STEPS: usize = 16;
const NURBS_STEPS: usize = 64;
const SHADOW_SHIFT_MM: f64 = 1e-4;
const SHADOW_GAP_MM: f64 = 1e-3;

/// Draft and tool-access findings for every face of `solid`, identical to those of
/// [`crate::run_dfm_check`] under the same `cfg`.
pub fn design_advice(
    model: &BrepModel,
    solid: SolidId,
    cfg: &DfmConfig,
) -> Result<Vec<DfmFinding>, SimError> {
    validate_dfm_config(cfg)?;
    check_watertight(model, solid)?;
    let face_ids = solid_face_ids(model, solid)?;
    let tess = tessellate_solid(model, solid, TessellationLod::Drag)?;
    let mut findings = draft_findings(model, &face_ids, &tess, cfg)?;
    findings.sort_by(|a, b| a.face.cmp(&b.face).then_with(|| a.kind.cmp(&b.kind)));
    Ok(findings)
}

/// Draft and tool-access findings of [`design_advice`] for a forming tool, with the caller's
/// `min_draft_deg` (degrees, finite, in `[0, 90)`) and `pull_direction`; a wall at the limit passes.
pub fn forming_draft_check(
    model: &BrepModel,
    solid: SolidId,
    min_draft_deg: f64,
    pull_direction: [f64; 3],
) -> Result<Vec<DfmFinding>, SimError> {
    let cfg = DfmConfig {
        min_draft_deg,
        pull_direction,
        five_axis: false,
        ..DfmConfig::default()
    };
    design_advice(model, solid, &cfg)
}

struct FaceDraft {
    wall_min: f64,
    front_min: f64,
    min: f64,
    positive: bool,
    negative: bool,
    axial_down: bool,
    sampled: bool,
}

impl FaceDraft {
    fn new() -> Self {
        Self {
            wall_min: f64::INFINITY,
            front_min: f64::INFINITY,
            min: f64::INFINITY,
            positive: false,
            negative: false,
            axial_down: true,
            sampled: false,
        }
    }

    fn add(&mut self, normal: [f64; 3], pull: [f64; 3]) {
        let dot = dot3(normal, pull);
        if !dot.is_finite() {
            return;
        }
        let deg = dot.clamp(-1.0, 1.0).asin().to_degrees();
        self.sampled = true;
        self.min = self.min.min(deg);
        self.positive |= deg > ANGLE_TOL_DEG;
        self.negative |= deg < -ANGLE_TOL_DEG;
        if dot > -1.0 + AXIAL_TOL {
            self.axial_down = false;
            self.wall_min = self.wall_min.min(deg);
            if deg >= -ANGLE_TOL_DEG {
                self.front_min = self.front_min.min(deg);
            }
        }
    }

    fn below(&self, limit: f64) -> Option<f64> {
        let front = if self.positive && self.negative {
            0.0
        } else {
            self.front_min
        };
        [front, self.wall_min]
            .into_iter()
            .find(|d| d + ANGLE_TOL_DEG < limit)
    }
}

pub(crate) fn draft_findings(
    model: &BrepModel,
    face_ids: &[FaceId],
    tess: &TessellatedMesh,
    cfg: &DfmConfig,
) -> Result<Vec<DfmFinding>, SimError> {
    let len = norm3(cfg.pull_direction);
    let pull = scale3(cfg.pull_direction, len.recip());
    let pts = &tess.welded_positions;
    let d_min = pts
        .iter()
        .map(|&p| dot3(p, pull))
        .fold(f64::INFINITY, f64::min);
    let d_max = pts
        .iter()
        .map(|&p| dot3(p, pull))
        .fold(f64::NEG_INFINITY, f64::max);
    let base_tol = 1e-6 * (d_max - d_min).max(1.0);

    let mut face_tris: BTreeMap<FaceId, Vec<usize>> = BTreeMap::new();
    for (ti, &fid) in tess.triangle_faces.iter().enumerate() {
        face_tris.entry(fid).or_default().push(ti);
    }

    let overhangs = if cfg.five_axis {
        Vec::new()
    } else {
        collect_overhangs(tess, pull)
    };

    let mut findings = Vec::new();
    for &fid in face_ids {
        let not_checked = || SimError::Dfm(format!("draft of face {fid:?} could not be checked"));
        let face = model.faces.get(fid).ok_or_else(not_checked)?;
        let tris = face_tris.get(&fid).ok_or_else(not_checked)?;
        let draft = sample_face(face, tess, tris, pull);
        if !draft.sampled {
            return Err(not_checked());
        }
        let at_base = tris.iter().all(|&ti| {
            tess.welded_triangles[ti]
                .iter()
                .all(|&vi| dot3(pts[vi], pull) - d_min <= base_tol)
        });
        if draft.axial_down && at_base {
            continue;
        }
        if let Some(measured) = draft.below(cfg.min_draft_deg) {
            findings.push(DfmFinding {
                kind: DfmFindingKind::InsufficientDraft,
                face: fid,
                measured,
                limit: cfg.min_draft_deg,
                message: format!(
                    "wall draft angle {measured:.2} deg is below minimum {:.2} deg",
                    cfg.min_draft_deg
                ),
            });
        }
        if cfg.five_axis {
            continue;
        }
        let message = if draft.negative {
            Some(format!(
                "face has negative draft {:.2} deg against the pull direction (undercut)",
                draft.min
            ))
        } else {
            tris.iter()
                .any(|&ti| shadowed(tess, ti, pull, &overhangs))
                .then(|| {
                    format!(
                        "face is hidden under an overhang along the pull direction (draft {:.2} deg)",
                        draft.min
                    )
                })
        };
        if let Some(message) = message {
            findings.push(DfmFinding {
                kind: DfmFindingKind::UndercutToolAccess,
                face: fid,
                measured: draft.min,
                limit: 0.0,
                message,
            });
        }
    }
    Ok(findings)
}

fn sample_face(face: &Face, tess: &TessellatedMesh, tris: &[usize], pull: [f64; 3]) -> FaceDraft {
    let mut draft = FaceDraft::new();
    for &ti in tris {
        for &n in &tess.face_normals[ti] {
            draft.add(n, pull);
        }
    }
    match &face.surface {
        Surface::Plane { .. } => {}
        Surface::Nurbs(ns) => {
            let (u0, u1) = ns.domain_u();
            let (v0, v1) = ns.domain_v();
            for iu in 0..=NURBS_STEPS {
                let u = u0 + (u1 - u0) * iu as f64 / NURBS_STEPS as f64;
                for iv in 0..=NURBS_STEPS {
                    let v = v0 + (v1 - v0) * iv as f64 / NURBS_STEPS as f64;
                    draft.add(face.face_normal_at(u, v), pull);
                }
            }
        }
        _ => {
            for &ti in tris {
                let [a, b, c] = tess.welded_triangles[ti].map(|vi| tess.welded_positions[vi]);
                for i in 0..=FACET_STEPS {
                    for j in 0..=(FACET_STEPS - i) {
                        let s = i as f64 / FACET_STEPS as f64;
                        let t = j as f64 / FACET_STEPS as f64;
                        let p = add3(a, add3(scale3(sub3(b, a), s), scale3(sub3(c, a), t)));
                        if let Some(n) = quadric_normal(face, p) {
                            draft.add(n, pull);
                        }
                    }
                }
            }
        }
    }
    draft
}

fn quadric_normal(face: &Face, p: [f64; 3]) -> Option<[f64; 3]> {
    let angle = |rel: [f64; 3], axis: [f64; 3], ref_dir: [f64; 3]| {
        let x = dot3(rel, ref_dir);
        let y = dot3(rel, cross3(axis, ref_dir));
        (x.hypot(y) > 1e-9).then(|| (y.atan2(x), x.hypot(y)))
    };
    let (u, v) = match &face.surface {
        Surface::Cylinder {
            origin,
            axis,
            ref_dir,
            ..
        } => (angle(sub3(p, *origin), *axis, *ref_dir)?.0, 0.0),
        Surface::Cone {
            apex,
            axis,
            ref_dir,
            ..
        } => {
            let rel = sub3(p, *apex);
            (angle(rel, *axis, *ref_dir)?.0, dot3(rel, *axis).signum())
        }
        Surface::Sphere {
            center,
            axis,
            ref_dir,
            ..
        } => {
            let rel = sub3(p, *center);
            let (u, radial) = angle(rel, *axis, *ref_dir).unwrap_or((0.0, 0.0));
            let z = dot3(rel, *axis);
            (z.hypot(radial) > 1e-9).then(|| (u, z.atan2(radial)))?
        }
        Surface::Torus {
            center,
            axis,
            ref_dir,
            major_radius,
            ..
        } => {
            let rel = sub3(p, *center);
            let (u, radial) = angle(rel, *axis, *ref_dir)?;
            (u, dot3(rel, *axis).atan2(radial - major_radius))
        }
        Surface::Plane { .. } | Surface::Nurbs(_) => return None,
    };
    Some(face.face_normal_at(u, v))
}

struct Overhang {
    corners: [[f64; 3]; 3],
    lo: [f64; 2],
    hi: [f64; 2],
    top: f64,
}

fn pull_basis(pull: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let hint = if pull[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let raw = cross3(pull, hint);
    let e1 = scale3(raw, norm3(raw).recip());
    (e1, cross3(pull, e1))
}

fn to_pull_frame(p: [f64; 3], pull: [f64; 3]) -> [f64; 3] {
    let (e1, e2) = pull_basis(pull);
    [dot3(p, e1), dot3(p, e2), dot3(p, pull)]
}

fn unit_normal(c: [[f64; 3]; 3]) -> Option<[f64; 3]> {
    let n = cross3(sub3(c[1], c[0]), sub3(c[2], c[0]));
    let len = norm3(n);
    (len > 1e-15).then(|| scale3(n, len.recip()))
}

fn collect_overhangs(tess: &TessellatedMesh, pull: [f64; 3]) -> Vec<Overhang> {
    tess.welded_triangles
        .iter()
        .filter_map(|tri| {
            let world = tri.map(|vi| tess.welded_positions[vi]);
            if dot3(unit_normal(world)?, pull) > -AXIAL_TOL {
                return None;
            }
            let c = world.map(|p| to_pull_frame(p, pull));
            if area2(&c).abs() <= 1e-12 {
                return None;
            }
            let corners = if area2(&c) > 0.0 {
                c
            } else {
                [c[0], c[2], c[1]]
            };
            let fold = |k: usize, f: fn(f64, f64) -> f64| f(f(c[0][k], c[1][k]), c[2][k]);
            Some(Overhang {
                corners,
                lo: [fold(0, f64::min), fold(1, f64::min)],
                hi: [fold(0, f64::max), fold(1, f64::max)],
                top: fold(2, f64::max),
            })
        })
        .collect()
}

fn area2(poly: &[[f64; 3]]) -> f64 {
    let mut sum = 0.0;
    for (i, a) in poly.iter().enumerate() {
        let b = poly[(i + 1) % poly.len()];
        sum += a[0] * b[1] - b[0] * a[1];
    }
    sum
}

fn clip(poly: Vec<[f64; 3]>, a: [f64; 3], b: [f64; 3]) -> Vec<[f64; 3]> {
    let edge = [b[0] - a[0], b[1] - a[1]];
    let len = edge[0].hypot(edge[1]);
    if len <= 1e-12 {
        return poly;
    }
    let side = |p: [f64; 3]| (edge[0] * (p[1] - a[1]) - edge[1] * (p[0] - a[0])) / len;
    let mut out = Vec::with_capacity(poly.len() + 1);
    for (i, &p) in poly.iter().enumerate() {
        let q = poly[(i + 1) % poly.len()];
        let (sp, sq) = (side(p), side(q));
        if sp >= 0.0 {
            out.push(p);
        }
        if (sp >= 0.0) != (sq >= 0.0) {
            let t = sp / (sp - sq);
            out.push(add3(p, scale3(sub3(q, p), t)));
        }
    }
    out
}

fn shadowed(tess: &TessellatedMesh, ti: usize, pull: [f64; 3], overhangs: &[Overhang]) -> bool {
    let world = tess.welded_triangles[ti].map(|vi| tess.welded_positions[vi]);
    let Some(normal) = unit_normal(world) else {
        return false;
    };
    let shift = scale3(normal, SHADOW_SHIFT_MM);
    let a = world.map(|p| to_pull_frame(add3(p, shift), pull));
    let flat = area2(&a).abs() > 1e-9;
    let low = a[0][2].min(a[1][2]).min(a[2][2]);
    overhangs.iter().any(|over| {
        if over.top <= low + SHADOW_GAP_MM
            || (0..2)
                .any(|k| a.iter().all(|p| p[k] < over.lo[k]) || a.iter().all(|p| p[k] > over.hi[k]))
        {
            return false;
        }
        let [p, q, r] = over.corners;
        let poly = clip(clip(clip(a.to_vec(), p, q), q, r), r, p);
        let extends = if flat {
            area2(&poly).abs() > 1e-9
        } else {
            poly.iter()
                .any(|s| poly.iter().any(|t| (s[0] - t[0]).hypot(s[1] - t[1]) > 1e-6))
        };
        let n = cross3(sub3(q, p), sub3(r, p));
        extends
            && poly.iter().any(|s| {
                let height = p[2] - (n[0] * (s[0] - p[0]) + n[1] * (s[1] - p[1])) / n[2];
                height - s[2] > SHADOW_GAP_MM
            })
    })
}

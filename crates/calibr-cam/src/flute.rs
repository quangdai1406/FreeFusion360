//! Flute length check for one tilted setup, computed from tool footprints and box stock faces.

use std::f64::consts::TAU;

use crate::error::CamError;
use crate::indexed::IndexedWorkPlane;
use crate::safety::FLUTE_TOL_MM;
use crate::toolpath::{MachiningPlane, ToolMove, ToolpathOperation, arc_sweep_rad};
use crate::tools::{StockSpec, ToolKind, ToolSpec};

/// Lateral margin in millimeters that footprint edges are resolved to.
const EDGE_MM: f64 = 1.0e-8;
/// Largest height step used where the tool tip height varies over one footprint.
const BAND_MM: f64 = 2.0e-3;
/// Largest height step for an earlier sloped move of a cutter with a corner radius.
const EARLIER_BAND_MM: f64 = 5.0e-3;

type Point = [f64; 2];

/// Half-plane `n[0] * u + n[1] * v + d >= 0`.
#[derive(Clone, Copy)]
struct HalfPlane {
    n: Point,
    d: f64,
}

impl HalfPlane {
    fn value(&self, p: Point) -> f64 {
        self.n[0] * p[0] + self.n[1] * p[1] + self.d
    }
}

/// Box stock seen along the tool axis of one setup.
struct Faces {
    upper: Vec<HalfPlane>,
    lower: Vec<HalfPlane>,
    sides: Vec<HalfPlane>,
}

impl Faces {
    fn new(stock: &StockSpec, workplane: &IndexedWorkPlane) -> Result<Self, CamError> {
        stock.validate()?;
        workplane.validate()?;
        let StockSpec::BoxStock { min_mm, max_mm } = *stock else {
            return Err(CamError::Simulation(
                "the tilted flute length check supports box stock only".to_string(),
            ));
        };
        let r = workplane.rotation_matrix();
        let mut faces = Self {
            upper: Vec::new(),
            lower: Vec::new(),
            sides: Vec::new(),
        };
        for (k, row) in r.iter().enumerate() {
            let low = min_mm[k] - workplane.origin_mm[k];
            let high = max_mm[k] - workplane.origin_mm[k];
            if row[2].abs() <= 1.0e-12 {
                faces.sides.push(HalfPlane {
                    n: [row[0], row[1]],
                    d: -low,
                });
                faces.sides.push(HalfPlane {
                    n: [-row[0], -row[1]],
                    d: high,
                });
                continue;
            }
            let plane = |limit: f64| HalfPlane {
                n: [-row[0] / row[2], -row[1] / row[2]],
                d: limit / row[2],
            };
            let (top, bottom) = if row[2] > 0.0 {
                (high, low)
            } else {
                (low, high)
            };
            faces.upper.push(plane(top));
            faces.lower.push(plane(bottom));
        }
        Ok(faces)
    }

    /// Where the stock, drawn in by twice the edge margin, stands above `level` and is taller than `height`.
    fn deeper_than(&self, level: f64, height: f64) -> Vec<HalfPlane> {
        let mut planes = self.sides.clone();
        for top in &self.upper {
            planes.push(HalfPlane {
                n: top.n,
                d: top.d - level,
            });
            for bottom in &self.lower {
                planes.push(HalfPlane {
                    n: [top.n[0] - bottom.n[0], top.n[1] - bottom.n[1]],
                    d: top.d - bottom.d - height,
                });
            }
        }
        for plane in &mut planes {
            plane.d -= 2.0 * EDGE_MM * plane.n[0].hypot(plane.n[1]);
        }
        planes
    }
}

/// Path of the tool axis across the setup plane.
#[derive(Clone, Copy, PartialEq)]
enum Core {
    Line {
        a: Point,
        b: Point,
    },
    Arc {
        center: Point,
        radius: f64,
        start: f64,
        sweep: f64,
    },
}

fn distance(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

impl Core {
    fn at(&self, t: f64) -> Point {
        match *self {
            Self::Line { a, b } => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t],
            Self::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                let angle = start + sweep * t;
                [
                    center[0] + radius * angle.cos(),
                    center[1] + radius * angle.sin(),
                ]
            }
        }
    }

    fn part(&self, t0: f64, t1: f64) -> Self {
        match *self {
            Self::Line { .. } => Self::Line {
                a: self.at(t0),
                b: self.at(t1),
            },
            Self::Arc {
                center,
                radius,
                start,
                sweep,
            } => Self::Arc {
                center,
                radius,
                start: start + sweep * t0,
                sweep: sweep * (t1 - t0),
            },
        }
    }

    fn distance(&self, p: Point) -> f64 {
        match *self {
            Self::Line { a, b } => {
                let d = [b[0] - a[0], b[1] - a[1]];
                let len2 = d[0] * d[0] + d[1] * d[1];
                let t = if len2 > 0.0 {
                    (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / len2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                distance(p, self.at(t))
            }
            Self::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                let angle = (p[1] - center[1]).atan2(p[0] - center[0]);
                let turned = ((angle - start) * sweep.signum()).rem_euclid(TAU);
                if turned <= sweep.abs() {
                    (distance(p, center) - radius).abs()
                } else {
                    distance(p, self.at(0.0)).min(distance(p, self.at(1.0)))
                }
            }
        }
    }

    fn bounds(&self, reach: f64) -> [f64; 4] {
        let (a, b, extra) = match *self {
            Self::Line { a, b } => (a, b, reach),
            Self::Arc { center, radius, .. } => (center, center, radius + reach),
        };
        [
            a[0].min(b[0]) - extra,
            a[1].min(b[1]) - extra,
            a[0].max(b[0]) + extra,
            a[1].max(b[1]) + extra,
        ]
    }

    /// Adds curves that include the whole boundary of the points within `reach` of this path.
    fn boundary(&self, reach: f64, curves: &mut Vec<Curve>, points: &mut Vec<Point>) {
        for end in [self.at(0.0), self.at(1.0)] {
            curves.push(Curve::Circle(end, reach));
        }
        match *self {
            Self::Line { a, b } => {
                let len = distance(a, b);
                if len > 0.0 {
                    let n = [-(b[1] - a[1]) / len * reach, (b[0] - a[0]) / len * reach];
                    for side in [1.0, -1.0] {
                        let p = [a[0] + side * n[0], a[1] + side * n[1]];
                        let q = [b[0] + side * n[0], b[1] + side * n[1]];
                        curves.push(Curve::Segment(p, q));
                        points.push(p);
                        points.push(q);
                    }
                }
            }
            Self::Arc { center, radius, .. } => {
                curves.push(Curve::Circle(center, radius + reach));
                curves.push(Curve::Circle(center, (radius - reach).abs()));
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Curve {
    Segment(Point, Point),
    Circle(Point, f64),
}

impl Curve {
    fn bounds(&self) -> [f64; 4] {
        let (a, b, extra) = match *self {
            Self::Segment(a, b) => (a, b, 1.0e-9),
            Self::Circle(c, radius) => (c, c, radius + 1.0e-9),
        };
        [
            a[0].min(b[0]) - extra,
            a[1].min(b[1]) - extra,
            a[0].max(b[0]) + extra,
            a[1].max(b[1]) + extra,
        ]
    }
}

fn overlap(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

fn intersect(first: &Curve, second: &Curve, out: &mut Vec<Point>) {
    match (*first, *second) {
        (Curve::Segment(a, b), Curve::Segment(c, d)) => {
            let r = [b[0] - a[0], b[1] - a[1]];
            let s = [d[0] - c[0], d[1] - c[1]];
            let cross = r[0] * s[1] - r[1] * s[0];
            if cross.abs() > 1.0e-12 {
                let t = ((c[0] - a[0]) * s[1] - (c[1] - a[1]) * s[0]) / cross;
                let u = ((c[0] - a[0]) * r[1] - (c[1] - a[1]) * r[0]) / cross;
                if (-1.0e-9..=1.0 + 1.0e-9).contains(&t) && (-1.0e-9..=1.0 + 1.0e-9).contains(&u) {
                    out.push([a[0] + r[0] * t, a[1] + r[1] * t]);
                }
            }
        }
        (Curve::Segment(a, b), Curve::Circle(c, radius))
        | (Curve::Circle(c, radius), Curve::Segment(a, b)) => {
            let len = distance(a, b);
            if len <= 0.0 {
                return;
            }
            let d = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
            let along = (c[0] - a[0]) * d[0] + (c[1] - a[1]) * d[1];
            let off = (c[0] - a[0]) * d[1] - (c[1] - a[1]) * d[0];
            if off.abs() > radius + 1.0e-9 {
                return;
            }
            let half = (radius * radius - off * off).max(0.0).sqrt();
            for s in [along - half, along + half] {
                if (-1.0e-9..=len + 1.0e-9).contains(&s) {
                    out.push([a[0] + d[0] * s, a[1] + d[1] * s]);
                }
            }
        }
        (Curve::Circle(a, ra), Curve::Circle(b, rb)) => {
            let gap = distance(a, b);
            if gap <= 1.0e-12 || gap > ra + rb + 1.0e-9 || gap < (ra - rb).abs() - 1.0e-9 {
                return;
            }
            let along = (ra * ra - rb * rb + gap * gap) / (2.0 * gap);
            let half = (ra * ra - along * along).max(0.0).sqrt();
            let d = [(b[0] - a[0]) / gap, (b[1] - a[1]) / gap];
            let mid = [a[0] + d[0] * along, a[1] + d[1] * along];
            out.push([mid[0] - d[1] * half, mid[1] + d[0] * half]);
            out.push([mid[0] + d[1] * half, mid[1] - d[0] * half]);
        }
    }
}

fn clip(polygon: &[Point], plane: &HalfPlane) -> Vec<Point> {
    let mut out = Vec::with_capacity(polygon.len() + 1);
    for (i, &p) in polygon.iter().enumerate() {
        let q = polygon[(i + 1) % polygon.len()];
        let (vp, vq) = (plane.value(p) + 1.0e-10, plane.value(q) + 1.0e-10);
        if vp >= 0.0 {
            out.push(p);
        }
        if (vp >= 0.0) != (vq >= 0.0) {
            let t = vp / (vp - vq);
            out.push([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]);
        }
    }
    out
}

/// Cutter profile of an end mill: radius and corner radius.
#[derive(Clone, Copy)]
struct Cutter {
    radius: f64,
    corner: f64,
}

impl Cutter {
    fn new(tool: &ToolSpec) -> Result<Self, CamError> {
        let radius = tool.radius_mm();
        let corner = match tool.kind {
            ToolKind::FlatEndMill => 0.0,
            ToolKind::BullNoseEndMill | ToolKind::BallEndMill => tool.corner_radius_mm.min(radius),
            other => {
                return Err(CamError::Simulation(format!(
                    "the tilted flute length check does not support {other:?}"
                )));
            }
        };
        Ok(Self { radius, corner })
    }

    /// Most that drawing the stock in by the edge margin can lower a depth at the cutter rim.
    fn rim_margin(&self) -> f64 {
        (8.0 * self.corner * EDGE_MM).sqrt()
    }

    /// Radius of the part of the cutter that lies no more than `height` above the tip.
    fn reach(&self, height: f64) -> f64 {
        if height >= self.corner {
            self.radius
        } else {
            let under = self.corner - height.max(0.0);
            self.radius - self.corner + (self.corner * self.corner - under * under).max(0.0).sqrt()
        }
    }
}

/// One cutting move in the setup frame, with the tip height linear along the path.
#[derive(Clone, Copy)]
struct Cut {
    core: Core,
    z0: f64,
    z1: f64,
    cutter: Cutter,
}

impl Cut {
    fn z(&self, t: f64) -> f64 {
        self.z0 + (self.z1 - self.z0) * t
    }

    /// Path range whose tip is at or below `level`.
    fn below(&self, level: f64) -> Option<(f64, f64)> {
        let (low, high) = (self.z0.min(self.z1), self.z0.max(self.z1));
        if low > level {
            None
        } else if high <= level {
            Some((0.0, 1.0))
        } else {
            let t = (level - self.z0) / (self.z1 - self.z0);
            Some(if self.z1 < self.z0 {
                (t, 1.0)
            } else {
                (0.0, t)
            })
        }
    }

    /// Adds footprints that this cut has certainly lowered to `level` or below.
    fn removed_below(&self, level: f64, band: f64, out: &mut Vec<(Core, f64)>) {
        let Some((from, to)) = self.below(level) else {
            return;
        };
        if self.cutter.corner <= 0.0 {
            out.push((self.core.part(from, to), self.cutter.radius));
            return;
        }
        let (mut from, mut to) = (from, to);
        if let Some((a, b)) = self.below(level - self.cutter.corner) {
            out.push((self.core.part(a, b), self.cutter.radius));
            if self.z1 < self.z0 {
                to = a;
            } else if self.z1 > self.z0 {
                from = b;
            } else {
                return;
            }
        }
        let rise = (self.z(to) - self.z(from)).abs();
        let steps = (rise / band).ceil().max(1.0) as usize;
        for i in 0..steps {
            let a = from + (to - from) * i as f64 / steps as f64;
            let b = from + (to - from) * (i + 1) as f64 / steps as f64;
            let reach = self.cutter.reach(level - self.z(a).max(self.z(b)));
            out.push((self.core.part(a, b), reach));
        }
    }
}

/// `true` when some point of the footprint inside `planes` is outside every `removed` footprint.
fn any_left(core: Core, reach: f64, planes: &[HalfPlane], removed: &[(Core, f64)]) -> bool {
    let inside = reach - 2.0 * EDGE_MM;
    if inside <= 0.0 {
        return false;
    }
    let [x0, y0, x1, y1] = core.bounds(inside);
    let mut region = vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    for plane in planes {
        region = clip(&region, plane);
        if region.is_empty() {
            return false;
        }
    }

    let mut covers: Vec<(Core, f64)> = Vec::new();
    for &(other, radius) in removed {
        let [a0, b0, a1, b1] = other.bounds(radius);
        if a0 > x1 || a1 < x0 || b0 > y1 || b1 < y0 {
            continue;
        }
        let holds_all = matches!(other, Core::Line { .. })
            && region
                .iter()
                .all(|&p| other.distance(p) < radius - 1.5 * EDGE_MM);
        if holds_all || (other == core && radius >= reach) {
            return false;
        }
        if !covers.contains(&(other, radius)) {
            covers.push((other, radius));
        }
    }

    let mut curves = Vec::new();
    let mut points = region.clone();
    for (i, &p) in region.iter().enumerate() {
        curves.push(Curve::Segment(p, region[(i + 1) % region.len()]));
    }
    core.boundary(inside, &mut curves, &mut points);
    for &(other, radius) in &covers {
        other.boundary(radius - EDGE_MM, &mut curves, &mut points);
    }
    let bounds: Vec<[f64; 4]> = curves.iter().map(Curve::bounds).collect();
    let near: Vec<usize> = (0..curves.len())
        .filter(|&i| overlap(bounds[i], [x0, y0, x1, y1]))
        .collect();
    for curve in &curves {
        if let Curve::Circle(c, radius) = *curve {
            points.push([c[0] - radius, c[1]]);
        }
    }

    let mut last = 0;
    let mut left = |p: Point| {
        if core.distance(p) > inside + 0.5 * EDGE_MM
            || planes.iter().any(|plane| plane.value(p) < -1.0e-9)
        {
            return false;
        }
        let covered = |&(other, radius): &(Core, f64)| other.distance(p) < radius - 1.5 * EDGE_MM;
        if covers.get(last).is_some_and(covered) {
            return false;
        }
        match covers.iter().position(covered) {
            Some(found) => {
                last = found;
                false
            }
            None => true,
        }
    };
    if points.iter().any(|&p| left(p)) {
        return true;
    }
    let mut found = Vec::new();
    for (n, &i) in near.iter().enumerate() {
        for &j in &near[n + 1..] {
            if !overlap(bounds[i], bounds[j]) {
                continue;
            }
            found.clear();
            intersect(&curves[i], &curves[j], &mut found);
            if found.iter().any(|&p| left(p)) {
                return true;
            }
        }
    }
    false
}

/// One check of a cutting move against the stock left by the earlier moves.
struct Query<'a> {
    faces: &'a Faces,
    earlier: &'a [Cut],
    cut: Cut,
    limit: f64,
}

impl Query<'_> {
    /// `true` when stock stands more than the limit above `floor` under the cutter on `path`.
    fn left_over(&self, path: (f64, f64), floor: f64, height: f64, step: f64) -> bool {
        let level = floor + self.limit;
        let mut removed = Vec::new();
        for cut in self.earlier {
            cut.removed_below(level, step, &mut removed);
        }
        let planes = self.faces.deeper_than(level, self.limit);
        let core = self.cut.core.part(path.0, path.1);
        any_left(core, self.cut.cutter.reach(height), &planes, &removed)
    }

    /// `true` when the path range and tip height band cut deeper than the limit.
    fn exceeds(&self, path: (f64, f64), band: (f64, f64)) -> bool {
        let (za, zb) = (self.cut.z(path.0), self.cut.z(path.1));
        let (slope, curve) = ((zb - za).abs(), band.1 - band.0);
        let step = (slope + curve).max(EARLIER_BAND_MM);
        if !self.left_over(path, za.min(zb) + band.0, band.1, step) {
            return false;
        }
        let mid = 0.5 * (path.0 + path.1);
        if slope + curve <= BAND_MM
            || self.left_over((mid, mid), self.cut.z(mid) + band.1, band.1, step)
        {
            true
        } else if slope > curve {
            self.exceeds((path.0, mid), band) || self.exceeds((mid, path.1), band)
        } else {
            let mid = 0.5 * (band.0 + band.1);
            self.exceeds(path, (band.0, mid)) || self.exceeds(path, (mid, band.1))
        }
    }
}

fn cuts_of(operation: &ToolpathOperation) -> Result<Vec<Cut>, CamError> {
    operation.validate()?;
    if operation.plane != MachiningPlane::Xy {
        return Err(CamError::Simulation(
            "the tilted flute length check supports G17 XY operations only".to_string(),
        ));
    }
    let cutter = Cutter::new(&operation.tool)?;
    let mut cuts = Vec::new();
    let mut previous: Option<[f64; 3]> = None;
    for mv in &operation.moves {
        let axis = mv.axis();
        if axis[0].abs() > 1.0e-9 || axis[1].abs() > 1.0e-9 || axis[2] <= 0.0 {
            return Err(CamError::Simulation(
                "the tilted flute length check needs moves along the setup tool axis".to_string(),
            ));
        }
        let end = match *mv {
            ToolMove::Rapid { target, .. } => target,
            ToolMove::Linear { target, .. } => {
                let start = previous.unwrap_or(target);
                let (a, b) = ([start[0], start[1]], [target[0], target[1]]);
                let vertical = distance(a, b) <= 1.0e-9;
                cuts.push(Cut {
                    core: Core::Line {
                        a: if vertical { b } else { a },
                        b,
                    },
                    z0: if vertical {
                        start[2].min(target[2])
                    } else {
                        start[2]
                    },
                    z1: if vertical {
                        start[2].min(target[2])
                    } else {
                        target[2]
                    },
                    cutter,
                });
                target
            }
            ToolMove::ArcCw {
                target,
                center_offset,
                ..
            }
            | ToolMove::ArcCcw {
                target,
                center_offset,
                ..
            } => {
                let start = previous.unwrap_or(target);
                let clockwise = matches!(mv, ToolMove::ArcCw { .. });
                let (radius, angle, sweep, center) = arc_sweep_rad(
                    [start[0], start[1]],
                    [target[0], target[1]],
                    center_offset,
                    clockwise,
                );
                cuts.push(Cut {
                    core: Core::Arc {
                        center,
                        radius,
                        start: angle,
                        sweep: if clockwise { -sweep } else { sweep },
                    },
                    z0: start[2],
                    z1: target[2],
                    cutter,
                });
                target
            }
            ToolMove::DrillCycle {
                x,
                y,
                z_bottom,
                retract_z,
                ..
            } => {
                cuts.push(Cut {
                    core: Core::Line {
                        a: [x, y],
                        b: [x, y],
                    },
                    z0: z_bottom,
                    z1: z_bottom,
                    cutter,
                });
                [x, y, retract_z]
            }
        };
        previous = Some(end);
    }
    Ok(cuts)
}

/// Returns the operations of one setup, in order, with a move that cuts deeper along the tool axis than the flute length.
pub fn indexed_flute_overruns<'a>(
    stock: &StockSpec,
    workplane: &IndexedWorkPlane,
    operations: impl IntoIterator<Item = &'a ToolpathOperation>,
) -> Result<Vec<String>, CamError> {
    let faces = Faces::new(stock, workplane)?;
    let mut earlier: Vec<Cut> = Vec::new();
    let mut overruns = Vec::new();
    for operation in operations {
        let limit = operation.tool.flute_length_mm + FLUTE_TOL_MM;
        let mut overrun = false;
        for cut in cuts_of(operation)? {
            overrun = overrun
                || Query {
                    faces: &faces,
                    earlier: &earlier,
                    cut,
                    limit: limit - cut.cutter.rim_margin(),
                }
                .exceeds((0.0, 1.0), (0.0, cut.cutter.corner));
            earlier.push(cut);
        }
        if overrun {
            overruns.push(operation.name.clone());
        }
    }
    Ok(overruns)
}

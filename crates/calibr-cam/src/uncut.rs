//! Uncut material check: the stock left above the part after every operation, cell by cell.

use std::collections::BTreeMap;

use crate::dexel::DexelGrid;
use crate::error::{CamError, cross3, norm3, sub3};
use crate::pocket_clearance::TOLERANCE_MM as LATERAL_TOL_MM;
use crate::safety::GateResult;
use crate::toolpath::{
    CamProgram, MachiningPlane, OperationKind, ToolMove, TriangleSurface, arc_sweep_rad,
};
use crate::tools::{ToolKind, ToolSpec};

const EPS: f64 = 1.0e-9;
const UNIT_EPS: f64 = 1.0e-6;

type Point = [f64; 2];
type Edge = (Point, Point);

/// What the uncut material check measured.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UncutReport {
    /// Cells compared with the part.
    pub judged_cells: usize,
    /// Cells that fail because stock is left in them.
    pub uncut_cells: usize,
    /// Largest depth of stock left in a failing cell.
    pub max_depth_mm: f64,
    /// X and Y of that cell.
    pub worst_xy_mm: [f64; 2],
    /// Cells left in inside corners that the cutting tool cannot reach.
    pub corner_cells: usize,
    /// Largest depth of stock left in those corners.
    pub corner_depth_mm: f64,
    /// Cells left within a declared stock allowance.
    pub allowance_cells: usize,
    /// Width of the band judged outside the part outline.
    pub band_mm: f64,
}

/// A flat bottomed end mill operation and the lowest tip height it reaches over each cell.
struct FlatCut {
    radius: f64,
    allowance: f64,
    finishing: bool,
    low: Vec<f64>,
    near: Vec<f64>,
    near_allowed: Vec<f64>,
}

/// An inside corner of two walls with the tool resting against both.
struct Corner {
    vertex: Point,
    centre: Point,
    normals: [Point; 2],
    along: [Point; 2],
    reach: [f64; 2],
    clearance: f64,
}

impl Corner {
    /// `true` when `p` lies between the two walls and the resting tool.
    fn holds(&self, p: Point) -> bool {
        let d = [p[0] - self.vertex[0], p[1] - self.vertex[1]];
        (0..2).all(|i| {
            d[0] * self.normals[i][0] + d[1] * self.normals[i][1] >= -UNIT_EPS
                && d[0] * self.along[i][0] + d[1] * self.along[i][1] <= self.reach[i] + UNIT_EPS
        }) && (p[0] - self.centre[0]).hypot(p[1] - self.centre[1])
            >= self.clearance - LATERAL_TOL_MM
    }
}

fn not_checked(reason: &str) -> Result<(GateResult, Option<UncutReport>), CamError> {
    Ok((
        GateResult::NotChecked {
            reason: reason.to_string(),
        },
        None,
    ))
}

fn is_flat(tool: &ToolSpec) -> bool {
    tool.kind == ToolKind::FlatEndMill
        || (tool.kind == ToolKind::FaceMill && tool.corner_radius_mm <= EPS)
}

fn is_rounded(tool: &ToolSpec) -> bool {
    matches!(
        tool.kind,
        ToolKind::BallEndMill | ToolKind::BullNoseEndMill | ToolKind::FaceMill
    ) && !is_flat(tool)
}

/// Runs the check on the stock left by the whole program in `stock`.
pub(crate) fn check_uncut(
    program: &CamProgram,
    target: &TriangleSurface,
    stock: &DexelGrid,
    tol_mm: f64,
) -> Result<(GateResult, Option<UncutReport>), CamError> {
    let (bmin, _) = target.bounds_mm()?;
    let mut up = Vec::new();
    let mut down = Vec::new();
    let mut sloped = false;
    for tri in &target.triangles {
        let v = tri.map(|i| target.positions[i]);
        let n = cross3(sub3(v[1], v[0]), sub3(v[2], v[0]));
        let len = norm3(n);
        if len <= 1.0e-12 {
            continue;
        }
        let nz = n[2] / len;
        if nz < -UNIT_EPS {
            if v.iter().any(|p| p[2] > bmin[2] + tol_mm) {
                return not_checked(
                    "the part has a surface that faces down above its bottom, such as an \
                     undercut, a side hole or a feature on the second side",
                );
            }
            down.push([tri[0], tri[2], tri[1]]);
        } else if nz > UNIT_EPS {
            sloped |= nz < 1.0 - UNIT_EPS;
            up.push(*tri);
        }
    }
    if sloped {
        return not_checked(
            "the part has a sloped or curved upward surface and no tolerance is set for it",
        );
    }
    let Some(mut outline) = outer_loops(&up, &target.positions) else {
        return not_checked("the part outline could not be built from the mesh");
    };
    let Some(bottom) = outer_loops(&down, &target.positions) else {
        return not_checked("the part outline could not be built from the mesh");
    };
    outline.extend(bottom);

    let total = stock.nx * stock.ny;
    let mut face_z: Vec<Option<f64>> = vec![None; total];
    let mut level = vec![bmin[2]; total];
    for tri in &up {
        let v = tri.map(|i| target.positions[i]);
        let z = (v[0][2] + v[1][2] + v[2][2]) / 3.0;
        let flat = v.map(|p| [p[0], p[1]]);
        let low = [0, 1].map(|k| flat[0][k].min(flat[1][k]).min(flat[2][k]));
        let high = [0, 1].map(|k| flat[0][k].max(flat[1][k]).max(flat[2][k]));
        for idx in window(stock, low, high) {
            if in_triangle(center(stock, idx), &flat) && face_z[idx].is_none_or(|old| z > old) {
                face_z[idx] = Some(z);
                level[idx] = z;
            }
        }
    }

    let diameter = |flat_only: bool| {
        program
            .operations
            .iter()
            .filter(|op| !flat_only || is_flat(&op.tool) || is_rounded(&op.tool))
            .map(|op| op.tool.diameter_mm)
            .fold(f64::INFINITY, f64::min)
    };
    let mill = diameter(true);
    let band_mm = if mill.is_finite() {
        mill
    } else {
        diameter(false)
    };

    let judged: Vec<bool> = (0..total)
        .map(|idx| {
            if stock.active_mask[idx] <= 0.0 {
                return false;
            }
            let p = center(stock, idx);
            face_z[idx].is_some()
                || outline.iter().any(|ring| in_ring(p, ring))
                || outline
                    .iter()
                    .flat_map(|ring| ring_edges(ring))
                    .any(|edge| distance(p, edge) < band_mm - UNIT_EPS)
        })
        .collect();

    let mut left_z = stock.z_top.clone();
    let mut cuts = Vec::new();
    let mut rounded = vec![false; total];
    for op in &program.operations {
        if is_rounded(&op.tool) {
            let mut alone = stock.clone();
            alone.z_top.clone_from(&alone.initial_z_top);
            alone.forget_position();
            alone.simulate_operation(op)?;
            for (idx, flag) in rounded.iter_mut().enumerate() {
                *flag |= alone.z_top[idx] < alone.initial_z_top[idx] - EPS;
            }
        }
        if is_flat(&op.tool) {
            let radius = op.tool.radius_mm();
            let low = lowest_tip(stock, &op.moves, radius + LATERAL_TOL_MM);
            for (idx, z) in left_z.iter_mut().enumerate() {
                *z = z.min(low[idx].max(stock.z_bottom[idx]));
            }
            cuts.push(FlatCut {
                radius,
                allowance: op.stock_to_leave_mm,
                finishing: op.stock_to_leave_mm <= 0.0 && op.kind != OperationKind::DrillCycle,
                near: lowest_tip(stock, &op.moves, 2.0 * radius + LATERAL_TOL_MM),
                near_allowed: lowest_tip(
                    stock,
                    &op.moves,
                    2.0 * radius + op.stock_to_leave_mm + LATERAL_TOL_MM,
                ),
                low,
            });
        }
    }

    let left: Vec<bool> = (0..total)
        .map(|idx| judged[idx] && left_z[idx] - level[idx] > tol_mm)
        .collect();

    let finished = finished_regions(stock, &judged, &level, &cuts, tol_mm);
    let mut floors: BTreeMap<(u64, bool), Floor> = BTreeMap::new();
    for idx in (0..total).filter(|&idx| left[idx]) {
        let (floor, done) = (level[idx], finished.done[finished.region[idx]]);
        floors.entry((floor.to_bits(), done)).or_insert_with(|| {
            let walls = Obstacles::above(&up, &target.positions, floor + tol_mm);
            let allowances: Vec<f64> = cuts
                .iter()
                .map(|cut| if done { 0.0 } else { cut.allowance })
                .collect();
            let works = cuts
                .iter()
                .zip(&allowances)
                .map(|(cut, allowance)| {
                    (0..total).any(|q| {
                        judged[q]
                            && (level[q] - floor).abs() <= tol_mm
                            && cut.low[q] <= floor + allowance + tol_mm
                    })
                })
                .collect();
            let corners = cuts
                .iter()
                .zip(&allowances)
                .map(|(cut, allowance)| walls.corners(cut.radius + allowance))
                .collect();
            Floor {
                walls,
                works,
                allowances,
                corners,
            }
        });
    }

    let mut allowed = vec![false; total];
    let mut corner = vec![false; total];
    for idx in (0..total).filter(|&idx| left[idx]) {
        let (floor, region) = (level[idx], finished.region[idx]);
        let Some(here) = floors.get(&(floor.to_bits(), finished.done[region])) else {
            continue;
        };
        let p = center(stock, idx);
        let depth = left_z[idx] - floor;
        allowed[idx] = cuts.iter().zip(&here.allowances).any(|(cut, &allowance)| {
            allowance > 0.0
                && depth <= allowance + tol_mm
                && cut.low[idx] <= floor + allowance + tol_mm
        });
        if allowed[idx] {
            continue;
        }
        let reaches = |k: usize| {
            let radius = cuts[k].radius;
            here.walls.reachable(p, radius, radius + here.allowances[k])
        };
        let at_corner = |k: usize| here.works[k] && here.corners[k].iter().any(|c| c.holds(p));
        let beside_cut = |k: usize| {
            let (cut, allowance) = (&cuts[k], here.allowances[k]);
            let near = if allowance > 0.0 {
                &cut.near_allowed
            } else {
                &cut.near
            };
            near[idx] <= floor + allowance + tol_mm && finished.cut_here[region][k]
        };
        let excused = (0..cuts.len())
            .find(|&k| !reaches(k) && (at_corner(k) || beside_cut(k)))
            .filter(|&k| {
                !(0..cuts.len()).any(|j| j != k && reaches(j) && (at_corner(j) || beside_cut(j)))
            });
        if let Some(k) = excused {
            if here.allowances[k] > 0.0 {
                allowed[idx] = true;
            } else {
                corner[idx] = true;
            }
        }
    }

    let mut report = UncutReport {
        judged_cells: judged.iter().filter(|&&j| j).count(),
        uncut_cells: 0,
        max_depth_mm: 0.0,
        worst_xy_mm: [0.0, 0.0],
        corner_cells: 0,
        corner_depth_mm: 0.0,
        allowance_cells: 0,
        band_mm,
    };
    let mut scalloped = 0;
    for idx in (0..total).filter(|&idx| left[idx]) {
        let depth = left_z[idx] - level[idx];
        if corner[idx] {
            report.corner_cells += 1;
            report.corner_depth_mm = report.corner_depth_mm.max(depth);
        } else if allowed[idx] {
            report.allowance_cells += 1;
        } else if rounded[idx] {
            scalloped += 1;
        } else {
            report.uncut_cells += 1;
            if depth > report.max_depth_mm {
                report.max_depth_mm = depth;
                report.worst_xy_mm = center(stock, idx);
            }
        }
    }
    let result = if report.uncut_cells > 0 {
        GateResult::Failed
    } else if scalloped > 0 {
        GateResult::NotChecked {
            reason: "stock is left where a ball or corner radius tool cut, and no tolerance is \
                     set for it"
                .to_string(),
        }
    } else if report.judged_cells == 0 {
        GateResult::NotChecked {
            reason: "no dexel cell overlaps the part".to_string(),
        }
    } else {
        GateResult::Passed
    };
    Ok((result, Some(report)))
}

/// Reason the check cannot judge the program itself, or `None`.
pub(crate) fn unsupported_program(program: &CamProgram) -> Option<&'static str> {
    let vertical = |mv: &ToolMove| {
        let a = mv.axis();
        a[0].abs() <= EPS && a[1].abs() <= EPS && (a[2] - 1.0).abs() <= EPS
    };
    if program
        .operations
        .iter()
        .any(|op| op.plane != MachiningPlane::Xy)
    {
        Some("the dexel simulation covers G17 XY operations only")
    } else if !program
        .operations
        .iter()
        .all(|op| op.moves.iter().all(vertical))
    {
        Some("the program has tilted tool axis moves")
    } else {
        None
    }
}

/// Floor areas of one height bounded by walls, and which of them a finishing pass reaches.
struct Regions {
    region: Vec<usize>,
    done: Vec<bool>,
    cut_here: Vec<Vec<bool>>,
}

fn finished_regions(
    stock: &DexelGrid,
    judged: &[bool],
    level: &[f64],
    cuts: &[FlatCut],
    tol_mm: f64,
) -> Regions {
    let (nx, ny) = (stock.nx, stock.ny);
    let left_over = cuts.iter().map(|cut| cut.allowance).fold(0.0, f64::max);
    let mut region = vec![usize::MAX; judged.len()];
    let mut cells: Vec<Vec<usize>> = Vec::new();
    for first in 0..judged.len() {
        if !judged[first] || region[first] != usize::MAX {
            continue;
        }
        region[first] = cells.len();
        let mut part = vec![first];
        let mut at = 0;
        while at < part.len() {
            let (ix, iy) = (part[at] % nx, part[at] / nx);
            for y in iy.saturating_sub(1)..(iy + 2).min(ny) {
                for x in ix.saturating_sub(1)..(ix + 2).min(nx) {
                    let n = y * nx + x;
                    if judged[n]
                        && region[n] == usize::MAX
                        && (level[n] - level[first]).abs() <= tol_mm
                    {
                        region[n] = cells.len();
                        part.push(n);
                    }
                }
            }
            at += 1;
        }
        cells.push(part);
    }
    let done = cells
        .iter()
        .map(|part| {
            cuts.iter().filter(|cut| cut.finishing).any(|cut| {
                part.iter()
                    .any(|&q| cut.low[q] <= level[q] + left_over + tol_mm)
            })
        })
        .collect::<Vec<bool>>();
    let cut_here = cells
        .iter()
        .zip(&done)
        .map(|(part, &done)| {
            cuts.iter()
                .map(|cut| {
                    let allowance = if done { 0.0 } else { cut.allowance };
                    part.iter()
                        .any(|&q| cut.low[q] <= level[q] + allowance + tol_mm)
                })
                .collect()
        })
        .collect();
    Regions {
        region,
        done,
        cut_here,
    }
}

fn center(stock: &DexelGrid, idx: usize) -> Point {
    stock.cell_center_xy(idx % stock.nx, idx / stock.nx)
}

fn window(stock: &DexelGrid, low: Point, high: Point) -> impl Iterator<Item = usize> + use<> {
    let span = |axis: usize, step: f64, count: usize| {
        let first = ((low[axis] - stock.origin_xy[axis]) / step).floor() - 1.0;
        let last = ((high[axis] - stock.origin_xy[axis]) / step).ceil() + 1.0;
        (first.max(0.0) as usize)..(last.max(0.0) as usize).min(count)
    };
    let columns = span(0, stock.dx_mm, stock.nx);
    let rows = span(1, stock.dy_mm, stock.ny);
    let nx = stock.nx;
    rows.flat_map(move |iy| columns.clone().map(move |ix| iy * nx + ix))
}

/// Lowest tip height of a flat tool of `radius` over each cell centre, from the exact path.
fn lowest_tip(stock: &DexelGrid, moves: &[ToolMove], radius: f64) -> Vec<f64> {
    let mut low = vec![f64::INFINITY; stock.nx * stock.ny];
    let r = radius - EPS;
    let mut previous: Option<[f64; 3]> = None;
    for mv in moves {
        let end = mv.target();
        let start = previous.unwrap_or(end);
        previous = Some(end);
        match *mv {
            ToolMove::Rapid { .. } => {}
            ToolMove::Linear { .. } => {
                let (a, b) = ([start[0], start[1]], [end[0], end[1]]);
                let d = [b[0] - a[0], b[1] - a[1]];
                let length2 = d[0] * d[0] + d[1] * d[1];
                for idx in window(
                    stock,
                    [a[0].min(b[0]) - radius, a[1].min(b[1]) - radius],
                    [a[0].max(b[0]) + radius, a[1].max(b[1]) + radius],
                ) {
                    let p = center(stock, idx);
                    let e = [a[0] - p[0], a[1] - p[1]];
                    let c = e[0] * e[0] + e[1] * e[1] - r * r;
                    let (first, last) = if length2 <= EPS * EPS {
                        if c >= 0.0 {
                            continue;
                        }
                        (0.0, 1.0)
                    } else {
                        let half = e[0] * d[0] + e[1] * d[1];
                        let root = half * half - length2 * c;
                        if root <= 0.0 {
                            continue;
                        }
                        let root = root.sqrt();
                        (
                            ((-half - root) / length2).max(0.0),
                            ((-half + root) / length2).min(1.0),
                        )
                    };
                    if first <= last {
                        let z = |t: f64| start[2] + (end[2] - start[2]) * t;
                        low[idx] = low[idx].min(z(first)).min(z(last));
                    }
                }
            }
            ToolMove::ArcCw { center_offset, .. } | ToolMove::ArcCcw { center_offset, .. } => {
                let clockwise = matches!(mv, ToolMove::ArcCw { .. });
                let (rho, a0, sweep, mid) = arc_sweep_rad(
                    [start[0], start[1]],
                    [end[0], end[1]],
                    center_offset,
                    clockwise,
                );
                let sign = if clockwise { -1.0 } else { 1.0 };
                let reach = rho + radius;
                for idx in window(
                    stock,
                    [mid[0] - reach, mid[1] - reach],
                    [mid[0] + reach, mid[1] + reach],
                ) {
                    let p = center(stock, idx);
                    let d = (p[0] - mid[0]).hypot(p[1] - mid[1]);
                    let half = if d * rho <= EPS {
                        if (rho - d).abs() >= r {
                            continue;
                        }
                        std::f64::consts::PI
                    } else {
                        let cos = (rho * rho + d * d - r * r) / (2.0 * rho * d);
                        if cos >= 1.0 {
                            continue;
                        }
                        cos.max(-1.0).acos()
                    };
                    let toward = (p[1] - mid[1]).atan2(p[0] - mid[0]);
                    let at = (sign * (toward - a0)).rem_euclid(std::f64::consts::TAU);
                    for turn in [-std::f64::consts::TAU, 0.0, std::f64::consts::TAU] {
                        let first = (at - half + turn).max(0.0);
                        let last = (at + half + turn).min(sweep);
                        if first <= last {
                            let z = |s: f64| start[2] + (end[2] - start[2]) * s / sweep;
                            low[idx] = low[idx].min(z(first)).min(z(last));
                        }
                    }
                }
            }
            ToolMove::DrillCycle { x, y, z_bottom, .. } => {
                for idx in window(stock, [x - radius, y - radius], [x + radius, y + radius]) {
                    let p = center(stock, idx);
                    if (p[0] - x).hypot(p[1] - y) < r {
                        low[idx] = low[idx].min(z_bottom);
                    }
                }
                previous = Some([x, y, end[2]]);
            }
        }
    }
    low
}

/// Outer loops of the triangles in XY, holes left out; `None` when a loop stays open.
fn outer_loops(triangles: &[[usize; 3]], positions: &[[f64; 3]]) -> Option<Vec<Vec<Point>>> {
    let mut edges: BTreeMap<(usize, usize), i32> = BTreeMap::new();
    for tri in triangles {
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            if let Some(count) = edges.get_mut(&(b, a)).filter(|count| **count > 0) {
                *count -= 1;
            } else {
                *edges.entry((a, b)).or_insert(0) += 1;
            }
        }
    }
    let mut next: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (&(a, b), &count) in &edges {
        for _ in 0..count {
            next.entry(a).or_default().push(b);
        }
    }
    let mut loops = Vec::new();
    while let Some((&start, _)) = next.iter().find(|(_, to)| !to.is_empty()) {
        let mut ring = Vec::new();
        let mut at = start;
        loop {
            at = next.get_mut(&at)?.pop()?;
            ring.push([positions[at][0], positions[at][1]]);
            if at == start {
                break;
            }
        }
        let area: f64 = ring_edges(&ring)
            .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
            .sum();
        if area > 0.0 {
            loops.push(ring);
        }
    }
    Some(loops)
}

fn ring_edges(ring: &[Point]) -> impl Iterator<Item = Edge> + '_ {
    (0..ring.len()).map(|i| (ring[i], ring[(i + 1) % ring.len()]))
}

fn in_ring(p: Point, ring: &[Point]) -> bool {
    ring_edges(ring)
        .filter(|(a, b)| {
            (a[1] > p[1]) != (b[1] > p[1])
                && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1])
        })
        .count()
        % 2
        == 1
}

fn foot(p: Point, (a, b): Edge) -> Point {
    let d = [b[0] - a[0], b[1] - a[1]];
    let length2 = d[0] * d[0] + d[1] * d[1];
    let t = if length2 <= EPS * EPS {
        0.0
    } else {
        (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / length2).clamp(0.0, 1.0)
    };
    [a[0] + t * d[0], a[1] + t * d[1]]
}

fn distance(p: Point, edge: Edge) -> f64 {
    let q = foot(p, edge);
    (p[0] - q[0]).hypot(p[1] - q[1])
}

fn in_triangle(p: Point, t: &[Point; 3]) -> bool {
    let side = |a: Point, b: Point| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    let s = [side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0])];
    s.iter().all(|&v| v >= -EPS) || s.iter().all(|&v| v <= EPS)
}

/// What the check needs to know about one floor height.
struct Floor {
    walls: Obstacles,
    works: Vec<bool>,
    allowances: Vec<f64>,
    corners: Vec<Vec<Corner>>,
}

/// The part faces that stand above one floor, seen from above.
struct Obstacles {
    triangles: Vec<[Point; 3]>,
    edges: Vec<Edge>,
}

impl Obstacles {
    fn above(triangles: &[[usize; 3]], positions: &[[f64; 3]], height: f64) -> Self {
        let tall: Vec<[usize; 3]> = triangles
            .iter()
            .copied()
            .filter(|tri| tri.iter().all(|&i| positions[i][2] > height))
            .collect();
        let mut used: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        for tri in &tall {
            for k in 0..3 {
                let (a, b) = (tri[k], tri[(k + 1) % 3]);
                *used.entry((a.min(b), a.max(b))).or_insert(0) += 1;
            }
        }
        let xy = |i: usize| [positions[i][0], positions[i][1]];
        let mut edges = Vec::new();
        for tri in &tall {
            for k in 0..3 {
                let (a, b) = (tri[k], tri[(k + 1) % 3]);
                if used.get(&(a.min(b), a.max(b))) == Some(&1) {
                    edges.push((xy(a), xy(b)));
                }
            }
        }
        Self {
            edges,
            triangles: tall.iter().map(|tri| tri.map(xy)).collect(),
        }
    }

    fn covers(&self, p: Point) -> bool {
        self.triangles.iter().any(|t| in_triangle(p, t))
    }

    /// `true` when the part ends at `q` with its free side along `normal`.
    fn is_wall(&self, q: Point, normal: Point) -> bool {
        const STEP: f64 = 1.0e-5;
        self.covers([q[0] - STEP * normal[0], q[1] - STEP * normal[1]])
            && !self.covers([q[0] + STEP * normal[0], q[1] + STEP * normal[1]])
    }

    /// Vertices where two walls meet and a tool kept `clearance` away can rest against both.
    fn corners(&self, clearance: f64) -> Vec<Corner> {
        let mut edges = self.edges.clone();
        edges.sort_by(|a, b| a.0[0].min(a.1[0]).total_cmp(&b.0[0].min(b.1[0])));
        let mut found = Vec::new();
        for (i, &first) in edges.iter().enumerate() {
            let right = first.0[0].max(first.1[0]) + UNIT_EPS;
            for &second in edges[i + 1..]
                .iter()
                .take_while(|e| e.0[0].min(e.1[0]) <= right)
            {
                found.extend(self.corner(first, second, clearance));
            }
        }
        found
    }

    fn corner(&self, first: Edge, second: Edge, clearance: f64) -> Option<Corner> {
        let span = |(a, b): Edge| [b[0] - a[0], b[1] - a[1]];
        let (d, e) = (span(first), span(second));
        let (long, wide) = (d[0].hypot(d[1]), e[0].hypot(e[1]));
        let turn = d[0] * e[1] - d[1] * e[0];
        if long <= EPS || wide <= EPS || turn.abs() <= EPS * long * wide {
            return None;
        }
        let gap = [second.0[0] - first.0[0], second.0[1] - first.0[1]];
        let s = (gap[0] * e[1] - gap[1] * e[0]) / turn;
        let t = (gap[0] * d[1] - gap[1] * d[0]) / turn;
        let on =
            |at: f64, length: f64| (-UNIT_EPS / length..=1.0 + UNIT_EPS / length).contains(&at);
        if !on(s, long) || !on(t, wide) {
            return None;
        }
        let vertex = [first.0[0] + s * d[0], first.0[1] + s * d[1]];
        let normals = [[d[1] / long, -d[0] / long], [e[1] / wide, -e[0] / wide]];
        let [m, n] = normals;
        let det = m[0] * n[1] - m[1] * n[0];
        let centre = [
            vertex[0] + clearance * (n[1] - m[1]) / det,
            vertex[1] + clearance * (m[0] - n[0]) / det,
        ];
        let mut along = [[0.0; 2]; 2];
        let mut reach = [0.0; 2];
        for (i, normal) in normals.into_iter().enumerate() {
            let touch = [
                centre[0] - clearance * normal[0],
                centre[1] - clearance * normal[1],
            ];
            let to = [touch[0] - vertex[0], touch[1] - vertex[1]];
            reach[i] = to[0].hypot(to[1]);
            if reach[i] <= EPS {
                return None;
            }
            along[i] = [to[0] / reach[i], to[1] / reach[i]];
            let near = reach[i].min(1.0e-3);
            let beside = [
                vertex[0] + near * along[i][0],
                vertex[1] + near * along[i][1],
            ];
            if !self.is_wall(touch, normal) || !self.is_wall(beside, normal) {
                return None;
            }
        }
        let free = !self.covers(centre)
            && self
                .edges
                .iter()
                .all(|&edge| distance(centre, edge) >= clearance - LATERAL_TOL_MM);
        free.then_some(Corner {
            vertex,
            centre,
            normals,
            along,
            reach,
            clearance,
        })
    }

    /// `true` when a tool of `radius` kept `clearance` from every obstacle can cover `p`.
    fn reachable(&self, p: Point, radius: f64, clearance: f64) -> bool {
        let near: Vec<Edge> = self
            .edges
            .iter()
            .copied()
            .filter(|&edge| distance(p, edge) <= radius + clearance)
            .collect();
        let free = |c: Point| {
            (c[0] - p[0]).hypot(c[1] - p[1]) < radius - EPS
                && near
                    .iter()
                    .all(|&edge| distance(c, edge) >= clearance - UNIT_EPS)
                && !self.covers(c)
        };
        if free(p) {
            return true;
        }
        let mut lines = Vec::with_capacity(2 * near.len());
        let mut circles = Vec::with_capacity(2 * near.len());
        for &(a, b) in &near {
            let length = (b[0] - a[0]).hypot(b[1] - a[1]);
            if length > EPS {
                let along = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
                for side in [clearance, -clearance] {
                    lines.push(([a[0] - side * along[1], a[1] + side * along[0]], along));
                }
            }
            circles.extend([a, b]);
        }
        circles.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
        circles.dedup();
        let on_line = |&(o, u): &(Point, Point)| {
            let t = (p[0] - o[0]) * u[0] + (p[1] - o[1]) * u[1];
            [o[0] + t * u[0], o[1] + t * u[1]]
        };
        let on_circle = |&m: &Point| {
            let d = (p[0] - m[0]).hypot(p[1] - m[1]).max(EPS);
            [
                m[0] + clearance * (p[0] - m[0]) / d,
                m[1] + clearance * (p[1] - m[1]) / d,
            ]
        };
        if lines.iter().map(on_line).any(free) || circles.iter().map(on_circle).any(free) {
            return true;
        }
        for (i, &(o, u)) in lines.iter().enumerate() {
            for &(q, v) in &lines[i + 1..] {
                let turn = u[0] * v[1] - u[1] * v[0];
                if turn.abs() > EPS {
                    let t = ((q[0] - o[0]) * v[1] - (q[1] - o[1]) * v[0]) / turn;
                    if free([o[0] + t * u[0], o[1] + t * u[1]]) {
                        return true;
                    }
                }
            }
            for &m in &circles {
                let t = (m[0] - o[0]) * u[0] + (m[1] - o[1]) * u[1];
                let base = [o[0] + t * u[0], o[1] + t * u[1]];
                let off = (base[0] - m[0]).hypot(base[1] - m[1]);
                let half = (clearance * clearance - off * off).max(0.0).sqrt();
                if off <= clearance + UNIT_EPS
                    && [half, -half]
                        .iter()
                        .any(|&h| free([base[0] + h * u[0], base[1] + h * u[1]]))
                {
                    return true;
                }
            }
        }
        for (i, &m) in circles.iter().enumerate() {
            for &n in &circles[i + 1..] {
                let d = (n[0] - m[0]).hypot(n[1] - m[1]);
                if d <= EPS || d > 2.0 * clearance + UNIT_EPS {
                    continue;
                }
                let half = (clearance * clearance - 0.25 * d * d).max(0.0).sqrt();
                let mid = [0.5 * (m[0] + n[0]), 0.5 * (m[1] + n[1])];
                let normal = [-(n[1] - m[1]) / d, (n[0] - m[0]) / d];
                if [half, -half]
                    .iter()
                    .any(|&h| free([mid[0] + h * normal[0], mid[1] + h * normal[1]]))
                {
                    return true;
                }
            }
        }
        false
    }
}

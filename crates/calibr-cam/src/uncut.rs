//! Uncut material check: the stock left above the part after every operation, cell by cell.

use std::collections::BTreeMap;

use crate::dexel::DexelGrid;
use crate::error::{CamError, cross3, norm3, sub3};
use crate::safety::GateResult;
use crate::toolpath::{CamProgram, MachiningPlane, ToolMove, TriangleSurface, arc_sweep_rad};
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
    low: Vec<f64>,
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
            alone.simulate_operation(op)?;
            for (idx, flag) in rounded.iter_mut().enumerate() {
                *flag |= alone.z_top[idx] < alone.initial_z_top[idx] - EPS;
            }
        }
        if is_flat(&op.tool) {
            let low = lowest_tip(stock, &op.moves, op.tool.radius_mm());
            for (idx, z) in left_z.iter_mut().enumerate() {
                *z = z.min(low[idx].max(stock.z_bottom[idx]));
            }
            cuts.push(FlatCut {
                radius: op.tool.radius_mm(),
                allowance: op.stock_to_leave_mm,
                low,
            });
        }
    }

    let left: Vec<bool> = (0..total)
        .map(|idx| judged[idx] && left_z[idx] - level[idx] > tol_mm)
        .collect();

    let mut allowed = vec![false; total];
    let mut corner = vec![false; total];
    for cut in &cuts {
        for (idx, flag) in allowed.iter_mut().enumerate() {
            let leftover = left_z[idx] - level[idx];
            *flag |= left[idx]
                && leftover <= cut.allowance + tol_mm
                && cut.low[idx] <= level[idx] + cut.allowance + tol_mm;
        }
    }
    let mut walls: BTreeMap<u64, Obstacles> = BTreeMap::new();
    for cut in &cuts {
        for allowance in [0.0, cut.allowance] {
            let mut unreachable = vec![false; total];
            for idx in (0..total).filter(|&idx| left[idx]) {
                let floor = level[idx];
                let obstacles = walls
                    .entry(floor.to_bits())
                    .or_insert_with(|| Obstacles::above(&up, &target.positions, floor + tol_mm));
                unreachable[idx] =
                    !obstacles.reachable(center(stock, idx), cut.radius, cut.radius + allowance);
            }
            for part in components(stock, &unreachable, &level, tol_mm) {
                let beside: Vec<usize> = part
                    .iter()
                    .flat_map(|&idx| neighbours(stock, idx))
                    .filter(|&n| {
                        judged[n] && !left[n] && (level[n] - level[part[0]]).abs() <= tol_mm
                    })
                    .collect();
                let clean =
                    |other: &FlatCut| beside.iter().any(|&n| other.low[n] <= level[n] + tol_mm);
                if !clean(cut) {
                    continue;
                }
                for &idx in &part {
                    let p = center(stock, idx);
                    let narrow = walls.get(&level[idx].to_bits()).is_some_and(|obstacles| {
                        !obstacles.within(p, allowance + UNIT_EPS)
                            && obstacles.narrow(p, 2.0 * (cut.radius + allowance))
                    });
                    if narrow {
                        continue;
                    }
                    let other_reaches = cuts.iter().filter(|other| clean(other)).any(|other| {
                        walls.get(&level[idx].to_bits()).is_some_and(|obstacles| {
                            obstacles.reachable(p, other.radius, other.radius + other.allowance)
                        })
                    });
                    if other_reaches {
                        continue;
                    }
                    if allowance > 0.0 {
                        allowed[idx] = true;
                    } else {
                        corner[idx] = true;
                    }
                }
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

fn neighbours(stock: &DexelGrid, idx: usize) -> impl Iterator<Item = usize> + use<> {
    let (nx, ny) = (stock.nx, stock.ny);
    let (ix, iy) = (idx % nx, idx / nx);
    (iy.saturating_sub(1)..(iy + 2).min(ny))
        .flat_map(move |y| (ix.saturating_sub(1)..(ix + 2).min(nx)).map(move |x| y * nx + x))
        .filter(move |&n| n != idx)
}

fn components(stock: &DexelGrid, members: &[bool], level: &[f64], tol_mm: f64) -> Vec<Vec<usize>> {
    let mut seen = vec![false; members.len()];
    let mut parts = Vec::new();
    for first in 0..members.len() {
        if !members[first] || seen[first] {
            continue;
        }
        seen[first] = true;
        let mut part = vec![first];
        let mut at = 0;
        while at < part.len() {
            for n in neighbours(stock, part[at]) {
                if members[n] && !seen[n] && (level[n] - level[first]).abs() <= tol_mm {
                    seen[n] = true;
                    part.push(n);
                }
            }
            at += 1;
        }
        parts.push(part);
    }
    parts
}

/// Lowest tip height at which a flat tool of `radius` covers each cell centre, computed from the
/// exact path so that no sampling gap is left beside a wall.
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

/// Loops around the outside of the connected triangles in XY, or `None` when a loop stays open.
/// Loops around holes are left out.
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

    fn within(&self, p: Point, reach: f64) -> bool {
        self.edges.iter().any(|&edge| distance(p, edge) <= reach)
    }

    fn covers(&self, p: Point) -> bool {
        self.triangles.iter().any(|t| in_triangle(p, t))
    }

    /// Walls that face `p` squarely, each with its distance and its normal towards `p`.
    fn facing(&self, p: Point, reach: f64) -> Vec<(Edge, f64, Point)> {
        self.edges
            .iter()
            .filter_map(|&(a, b)| {
                let d = [b[0] - a[0], b[1] - a[1]];
                let length = d[0].hypot(d[1]);
                if length <= EPS {
                    return None;
                }
                let along = ((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / length;
                let normal = [d[1] / length, -d[0] / length];
                let gap = (p[0] - a[0]) * normal[0] + (p[1] - a[1]) * normal[1];
                let outside = [
                    p[0] - (gap - UNIT_EPS) * normal[0],
                    p[1] - (gap - UNIT_EPS) * normal[1],
                ];
                (along >= -EPS
                    && along <= length + EPS
                    && gap > 0.0
                    && gap < reach
                    && !self.covers(outside))
                .then_some(((a, b), gap, normal))
            })
            .collect()
    }

    /// `true` when `p` lies between two walls closer together than `width`, which are parallel
    /// or belong to separate outlines. A smaller tool is needed there; it is not a corner.
    fn narrow(&self, p: Point, width: f64) -> bool {
        let walls = self.facing(p, width);
        walls.iter().enumerate().any(|(i, &(first, near, n))| {
            walls[i + 1..].iter().any(|&(second, far, m)| {
                near + far < width - UNIT_EPS
                    && n[0] * m[0] + n[1] * m[1] < 0.0
                    && ((n[0] * m[1] - n[1] * m[0]).abs() <= UNIT_EPS
                        || !self.joined(first, second))
            })
        })
    }

    fn joined(&self, from: Edge, to: Edge) -> bool {
        let touch = |a: Edge, b: Edge| {
            [a.0, a.1].iter().any(|&p| distance(p, b) <= UNIT_EPS)
                || [b.0, b.1].iter().any(|&p| distance(p, a) <= UNIT_EPS)
        };
        let mut seen = vec![false; self.edges.len()];
        let mut open = vec![from];
        while let Some(edge) = open.pop() {
            if touch(edge, to) {
                return true;
            }
            for (i, &next) in self.edges.iter().enumerate() {
                if !seen[i] && touch(edge, next) {
                    seen[i] = true;
                    open.push(next);
                }
            }
        }
        false
    }

    /// `true` when a tool of `radius` can cover `p` with its centre `clearance` or more from
    /// every obstacle.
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

use cavalier_contours::polyline::{
    PlineSource, PlineSourceMut, Polyline, seg_arc_radius_and_center,
};
use cavalier_contours::shape_algorithms::{Shape, ShapeOffsetOptions};

use crate::error::{CamError, check_finite, check_positive};
use crate::toolpath::{
    OperationKind, ToolMove, ToolpathOperation, Z_AXIS, compute_z_levels, normalize_polygon_ccw,
};
use crate::tools::{ToolKind, ToolSpec};

use super::{check_heights, line, operation, rapid, require_kind};

/// Parameters for pocketing a closed boundary around optional islands.
#[derive(Debug, Clone, PartialEq)]
pub struct Pocket2dConfig {
    /// Operation name.
    pub name: String,
    /// Closed pocket wall.
    pub boundary_xy: Vec<[f64; 2]>,
    /// Closed islands strictly inside the boundary, apart from each other.
    pub islands_xy: Vec<Vec<[f64; 2]>>,
    /// Stock top Z.
    pub top_z_mm: f64,
    /// Pocket floor Z.
    pub bottom_z_mm: f64,
    /// Depth per level.
    pub stepdown_mm: f64,
    /// Distance between offset passes, at most the radius of the flat tool end.
    pub stepover_mm: f64,
    /// Rapid height above the stock.
    pub safe_z_mm: f64,
}

fn edges(polygon: &[[f64; 2]]) -> impl Iterator<Item = ([f64; 2], [f64; 2])> + '_ {
    (0..polygon.len()).map(|i| (polygon[i], polygon[(i + 1) % polygon.len()]))
}

fn cross(o: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

fn on_segment(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> bool {
    cross(a, b, p).abs() <= 1.0e-9
        && p[0] >= a[0].min(b[0]) - 1.0e-9
        && p[0] <= a[0].max(b[0]) + 1.0e-9
        && p[1] >= a[1].min(b[1]) - 1.0e-9
        && p[1] <= a[1].max(b[1]) + 1.0e-9
}

fn segments_touch(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let proper = cross(a, b, c) * cross(a, b, d) < 0.0 && cross(c, d, a) * cross(c, d, b) < 0.0;
    proper
        || on_segment(a, b, c)
        || on_segment(a, b, d)
        || on_segment(c, d, a)
        || on_segment(c, d, b)
}

fn contains(polygon: &[[f64; 2]], p: [f64; 2]) -> bool {
    edges(polygon).fold(false, |odd, (a, b)| {
        let crosses = (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
        odd != crosses
    })
}

fn polygons_touch(first: &[[f64; 2]], second: &[[f64; 2]]) -> bool {
    edges(first).any(|(a, b)| edges(second).any(|(c, d)| segments_touch(a, b, c, d)))
}

fn simple_polygon(points: &[[f64; 2]]) -> Result<Vec<[f64; 2]>, CamError> {
    let polygon = normalize_polygon_ccw(points)?;
    let count = polygon.len();
    for (i, (a, b)) in edges(&polygon).enumerate() {
        check_finite(a[0], "pocket.x")?;
        check_finite(a[1], "pocket.y")?;
        if (b[0] - a[0]).hypot(b[1] - a[1]) <= 1.0e-9 {
            return Err(CamError::InvalidGeometry(
                "pocket loop contains a zero-length edge".to_string(),
            ));
        }
        let crosses = edges(&polygon).enumerate().any(|(j, (c, d))| {
            let apart = j != i && j != (i + 1) % count && i != (j + 1) % count;
            apart && segments_touch(a, b, c, d)
        });
        if crosses {
            return Err(CamError::InvalidGeometry(
                "pocket loop intersects itself".to_string(),
            ));
        }
    }
    Ok(polygon)
}

fn polyline(points: impl Iterator<Item = [f64; 2]>) -> Polyline<f64> {
    let mut pline = Polyline::new_closed();
    for [x, y] in points {
        pline.add(x, y, 0.0);
    }
    pline
}

fn region(cfg: &Pocket2dConfig) -> Result<Shape<f64>, CamError> {
    let boundary = simple_polygon(&cfg.boundary_xy)?;
    let mut islands: Vec<Vec<[f64; 2]>> = Vec::with_capacity(cfg.islands_xy.len());
    for points in &cfg.islands_xy {
        let island = simple_polygon(points)?;
        if polygons_touch(&island, &boundary) || !contains(&boundary, island[0]) {
            return Err(CamError::InvalidGeometry(
                "island must lie strictly inside the pocket boundary".to_string(),
            ));
        }
        let overlaps = islands.iter().any(|other| {
            polygons_touch(&island, other)
                || contains(other, island[0])
                || contains(&island, other[0])
        });
        if overlaps {
            return Err(CamError::InvalidGeometry(
                "islands must not touch or contain each other".to_string(),
            ));
        }
        islands.push(island);
    }
    let holes = islands
        .iter()
        .map(|island| polyline(island.iter().rev().copied()));
    Ok(Shape::from_plines(
        std::iter::once(polyline(boundary.iter().copied())).chain(holes),
    ))
}

struct Segment {
    start: [f64; 2],
    end: [f64; 2],
    arc: Option<([f64; 2], bool)>,
    length: f64,
}

fn segments(pline: &Polyline<f64>) -> Vec<Segment> {
    pline
        .iter_segments()
        .map(|(v1, v2)| {
            let start = [v1.x, v1.y];
            let end = [v2.x, v2.y];
            if v1.bulge.abs() <= 1.0e-9 {
                let length = (end[0] - start[0]).hypot(end[1] - start[1]);
                return Segment {
                    start,
                    end,
                    arc: None,
                    length,
                };
            }
            let (radius, center) = seg_arc_radius_and_center(v1, v2);
            Segment {
                start,
                end,
                arc: Some(([center.x, center.y], v1.bulge > 0.0)),
                length: radius * 4.0 * v1.bulge.abs().atan(),
            }
        })
        .filter(|segment| segment.length > 1.0e-6)
        .collect()
}

fn cut(segment: &Segment, z: f64, feed_mm_min: f64) -> ToolMove {
    let target = [segment.end[0], segment.end[1], z];
    let Some((center, ccw)) = segment.arc else {
        return line(target[0], target[1], z, feed_mm_min);
    };
    let center_offset = [center[0] - segment.start[0], center[1] - segment.start[1]];
    if ccw {
        ToolMove::ArcCcw {
            target,
            center_offset,
            feed_mm_min,
            axis: Z_AXIS,
        }
    } else {
        ToolMove::ArcCw {
            target,
            center_offset,
            feed_mm_min,
            axis: Z_AXIS,
        }
    }
}

fn offset_loops(tool: &ToolSpec, cfg: &Pocket2dConfig) -> Result<Vec<Vec<Segment>>, CamError> {
    let shape = region(cfg)?;
    let span = edges(&cfg.boundary_xy).fold(0.0_f64, |sum, (a, b)| {
        sum + (b[0] - a[0]).hypot(b[1] - a[1])
    });
    let limit = (span / cfg.stepover_mm).ceil() as usize + 2;
    let mut levels = Vec::new();
    for step in 0..=limit {
        let distance = tool.radius_mm() + step as f64 * cfg.stepover_mm;
        let offset = shape.parallel_offset(distance, &ShapeOffsetOptions::new());
        let loops: Vec<Vec<Segment>> = offset
            .ccw_plines
            .iter()
            .chain(&offset.cw_plines)
            .map(|indexed| segments(&indexed.polyline))
            .filter(|segments| !segments.is_empty())
            .collect();
        if loops.is_empty() {
            break;
        }
        if step == limit {
            return Err(CamError::Toolpath(
                "pocket offsets did not converge".to_string(),
            ));
        }
        levels.push(loops);
    }
    if levels.is_empty() {
        return Err(CamError::InvalidParameter(format!(
            "a {} mm tool does not fit inside the pocket",
            tool.diameter_mm
        )));
    }
    Ok(levels.into_iter().rev().flatten().collect())
}

/// Clears a pocket with offset loops from the inside out, ramping into each loop over one lap.
/// Corners sharper than the tool radius keep stock.
pub fn generate_pocket_2d(
    tool: &ToolSpec,
    cfg: &Pocket2dConfig,
) -> Result<ToolpathOperation, CamError> {
    require_kind(
        tool,
        "pocket",
        &[ToolKind::FlatEndMill, ToolKind::BullNoseEndMill],
    )?;
    check_heights("pocket", cfg.top_z_mm, cfg.bottom_z_mm, cfg.safe_z_mm)?;
    check_positive(cfg.stepdown_mm, "pocket.stepdown_mm")?;
    check_positive(cfg.stepover_mm, "pocket.stepover_mm")?;
    let flat_radius = tool.radius_mm() - tool.corner_radius_mm;
    if cfg.stepover_mm > flat_radius {
        return Err(CamError::InvalidParameter(format!(
            "pocket stepover_mm ({}) must be <= the radius of the flat tool end ({flat_radius})",
            cfg.stepover_mm
        )));
    }
    let loops = offset_loops(tool, cfg)?;
    let mut moves = Vec::new();
    let mut previous = cfg.top_z_mm;
    for z in compute_z_levels(cfg.top_z_mm, cfg.bottom_z_mm, cfg.stepdown_mm) {
        for path in &loops {
            let Some(first) = path.first() else {
                continue;
            };
            let [x, y] = first.start;
            moves.push(rapid(x, y, cfg.safe_z_mm));
            moves.push(line(x, y, previous, tool.plunge_mm_min));
            let total: f64 = path.iter().map(|segment| segment.length).sum();
            let mut travelled = 0.0;
            for segment in path {
                travelled += segment.length;
                let ramp_z = previous + (z - previous) * (travelled / total);
                moves.push(cut(segment, ramp_z, tool.plunge_mm_min));
            }
            for segment in path {
                moves.push(cut(segment, z, tool.feed_mm_min));
            }
            let [x, y] = path.last().map_or(first.start, |segment| segment.end);
            moves.push(rapid(x, y, cfg.safe_z_mm));
        }
        previous = z;
    }
    operation(
        &cfg.name,
        OperationKind::Pocket2d,
        tool,
        cfg.safe_z_mm,
        moves,
    )
}

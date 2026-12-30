//! Refusals for profiles whose outline crosses itself or whose loops cross or touch.

use calibr_sketch::{
    SimpleLoop, Sketch2d, loops_cross, loops_touch, polygon_crosses_itself, polygon_touches_itself,
    sketch_has_crossing_chain, sketch_has_touching_hole,
};

use crate::error::FeatureError;

use super::solid::{ProfileHoleSpec, ProfileSource};

fn invalid(message: String) -> FeatureError {
    FeatureError::InvalidParameter(message)
}

/// Refuses a drawn sketch holding a closed chain that crosses itself.
pub(crate) fn refuse_crossing_sketch(name: &str, sketch: &Sketch2d) -> Result<(), FeatureError> {
    if sketch_has_crossing_chain(sketch)? {
        return Err(invalid(format!(
            "sketch `{name}` has a self-intersecting closed chain"
        )));
    }
    Ok(())
}

/// Refuses a drawn sketch holding a hole that touches its outline or another hole.
pub(super) fn refuse_touching_sketch(name: &str, sketch: &Sketch2d) -> Result<(), FeatureError> {
    if sketch_has_touching_hole(sketch)? {
        return Err(invalid(format!(
            "sketch `{name}` has a hole that touches the outline or another hole"
        )));
    }
    Ok(())
}

fn inline_loop(source: &ProfileSource) -> Option<SimpleLoop> {
    match source {
        ProfileSource::Rect {
            origin_uv_mm: [u, v],
            width_mm,
            height_mm,
            ..
        } => Some(SimpleLoop::Polygon(vec![
            [*u, *v],
            [u + width_mm, *v],
            [u + width_mm, v + height_mm],
            [*u, v + height_mm],
        ])),
        ProfileSource::Circle {
            center_uv_mm,
            radius_mm,
            ..
        } => Some(SimpleLoop::Circle {
            center: *center_uv_mm,
            radius: *radius_mm,
        }),
        ProfileSource::Polygon { points_uv_mm, .. } => {
            Some(SimpleLoop::Polygon(points_uv_mm.clone()))
        }
        ProfileSource::WithHoles { outer, .. } => inline_loop(outer),
        ProfileSource::Sketch { .. } => None,
    }
}

/// Refuses inline outlines that touch themselves and hole loops that cross or touch another loop.
pub(super) fn refuse_crossing_inline(source: &ProfileSource) -> Result<(), FeatureError> {
    match source {
        ProfileSource::Polygon { points_uv_mm, .. } => {
            if polygon_touches_itself(points_uv_mm)? {
                return Err(invalid(
                    "inline polygon profile is self-intersecting".to_string(),
                ));
            }
        }
        ProfileSource::WithHoles { outer, holes } => {
            refuse_crossing_inline(outer)?;
            let mut loops: Vec<SimpleLoop> = inline_loop(outer).into_iter().collect();
            for hole in holes {
                let next = match hole {
                    ProfileHoleSpec::Circle {
                        center_uv_mm,
                        radius_mm,
                    } => SimpleLoop::Circle {
                        center: *center_uv_mm,
                        radius: *radius_mm,
                    },
                    ProfileHoleSpec::Polygon { points_uv_mm } => {
                        if polygon_touches_itself(points_uv_mm)? {
                            return Err(invalid("hole polygon is self-intersecting".to_string()));
                        }
                        SimpleLoop::Polygon(points_uv_mm.clone())
                    }
                };
                for (index, other) in loops.iter().enumerate() {
                    let what = if index == 0 {
                        "the outer boundary"
                    } else {
                        "another hole"
                    };
                    if loops_cross(other, &next)? {
                        return Err(invalid(format!(
                            "profile hole is self-intersecting: it crosses {what}"
                        )));
                    }
                    if loops_touch(other, &next)? {
                        return Err(invalid(format!("profile hole touches {what}")));
                    }
                }
                loops.push(next);
            }
        }
        _ => {}
    }
    Ok(())
}

/// Refuses a planar, implicitly closed 3D point loop that crosses itself.
pub(super) fn refuse_crossing_points(points: &[[f64; 3]]) -> Result<(), FeatureError> {
    let Some(&first) = points.first() else {
        return Ok(());
    };
    let rel: Vec<[f64; 3]> = points
        .iter()
        .map(|p| [p[0] - first[0], p[1] - first[1], p[2] - first[2]])
        .collect();
    let norm = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let longest = |a: &[f64; 3], b: &[f64; 3]| norm(*a).total_cmp(&norm(*b));
    let Some(u) = rel.iter().copied().max_by(longest) else {
        return Ok(());
    };
    let Some(n) = rel.iter().map(|&p| cross(u, p)).max_by(longest) else {
        return Ok(());
    };
    let (u_len, n_len) = (norm(u), norm(n));
    if !(u_len > 0.0 && n_len > 1e-9 * u_len * u_len) {
        return Ok(());
    }
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    if rel.iter().any(|&p| (dot(p, n) / n_len).abs() > 1e-6) {
        return Ok(());
    }
    let v = cross(n, u);
    let v_len = norm(v);
    let flat: Vec<[f64; 2]> = rel
        .iter()
        .map(|&p| [dot(p, u) / u_len, dot(p, v) / v_len])
        .collect();
    if polygon_crosses_itself(&flat)? {
        return Err(invalid(
            "section point loop is self-intersecting".to_string(),
        ));
    }
    Ok(())
}

/// Refuses an explicitly closed section, first point equal to last, that crosses itself.
pub(super) fn refuse_crossing_closed(points: &[[f64; 3]]) -> Result<(), FeatureError> {
    match (points.first(), points.last()) {
        (Some(a), Some(b)) if points.len() > 3 && (0..3).all(|k| (a[k] - b[k]).abs() <= 1e-7) => {
            refuse_crossing_points(points)
        }
        _ => Ok(()),
    }
}

use std::f64::consts::PI;

use super::*;
use crate::toolpath::{MachiningPlane, OperationKind, ToolpathOperation, Z_AXIS};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const MIN: [f64; 3] = [0.0, 0.0, 0.0];
const MAX: [f64; 3] = [100.0, 60.0, 20.0];

fn plane(a_deg: f64, b_deg: f64, c_deg: f64) -> IndexedWorkPlane {
    IndexedWorkPlane {
        name: "W".to_string(),
        origin_mm: [0.0; 3],
        a_deg,
        b_deg,
        c_deg,
    }
}

fn flat(flute: f64) -> ToolSpec {
    ToolSpec::flat_endmill(1, 10.0, flute, 8000.0, 600.0, 200.0)
}

fn ball(flute: f64) -> ToolSpec {
    ToolSpec::ball_endmill(2, 10.0, flute, 8000.0, 600.0, 200.0)
}

fn bull(flute: f64) -> ToolSpec {
    ToolSpec::bull_nose_endmill(3, 10.0, flute, 1.0, 8000.0, 600.0, 200.0)
}

fn op(wp: IndexedWorkPlane, tool: ToolSpec, moves: Vec<ToolMove>) -> IndexedOperation {
    IndexedOperation {
        workplane: wp,
        local_operation: ToolpathOperation {
            name: "Rough".to_string(),
            kind: OperationKind::Contour2d,
            plane: MachiningPlane::Xy,
            tool,
            coolant: false,
            safe_z_mm: 300.0,
            moves,
            stock_to_leave_mm: 0.0,
        },
        clearance_sphere_radius_mm: 500.0,
    }
}

fn rapid(target: [f64; 3]) -> ToolMove {
    ToolMove::Rapid {
        target,
        axis: Z_AXIS,
    }
}

fn line(target: [f64; 3]) -> ToolMove {
    ToolMove::Linear {
        target,
        feed_mm_min: 600.0,
        axis: Z_AXIS,
    }
}

fn arc(target: [f64; 3], center_offset: [f64; 2], clockwise: bool) -> ToolMove {
    if clockwise {
        ToolMove::ArcCw {
            target,
            center_offset,
            feed_mm_min: 600.0,
            axis: Z_AXIS,
        }
    } else {
        ToolMove::ArcCcw {
            target,
            center_offset,
            feed_mm_min: 600.0,
            axis: Z_AXIS,
        }
    }
}

fn depth(wp: IndexedWorkPlane, tool: ToolSpec, moves: Vec<ToolMove>) -> Result<f64, CamError> {
    operation_depth(&op(wp, tool, moves), MIN, MAX, &mut None)
}

fn tilted(tool: ToolSpec, moves: Vec<ToolMove>) -> Result<f64, CamError> {
    depth(plane(0.0, 30.0, 0.0), tool, moves)
}

fn overruns(tool: ToolSpec, moves: Vec<ToolMove>) -> Result<Vec<String>, CamError> {
    let stock = StockSpec::BoxStock {
        min_mm: MIN,
        max_mm: MAX,
    };
    indexed_flute_overruns(&[op(plane(0.0, 30.0, 0.0), tool, moves)], &stock)
}

fn close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1.0e-3,
        "depth {actual}, expected {expected}"
    );
}

const P: [f64; 3] = [20.0, 30.0, 20.0];

#[test]
fn flat_point_depth_decides_the_flute() -> TestResult {
    close(tilted(flat(18.0), vec![line(P)])?, 17.528);
    assert!(overruns(flat(18.0), vec![line(P)])?.is_empty());
    assert_eq!(overruns(flat(17.0), vec![line(P)])?, ["Rough"]);
    Ok(())
}

#[test]
fn corner_radius_lowers_the_point_depth() -> TestResult {
    close(tilted(ball(18.0), vec![line(P)])?, 15.415);
    close(tilted(bull(18.0), vec![line(P)])?, 17.105);
    assert!(overruns(ball(16.0), vec![line(P)])?.is_empty());
    Ok(())
}

#[test]
fn a_line_peaks_inside_the_move() -> TestResult {
    let moves = vec![rapid(P), line([100.0, 30.0, 20.0])];
    let bound = tilted(flat(40.0), moves.clone())?;
    close(bound, 51.651);
    assert!(bound >= 47.321);
    assert_eq!(overruns(flat(40.0), moves)?, ["Rough"]);
    Ok(())
}

#[test]
fn off_stock_feeds_and_rapids_add_nothing() -> TestResult {
    for target in [[200.0, 30.0, 20.0], [20.0, 70.0, 20.0]] {
        close(tilted(flat(1.0), vec![line(target)])?, 0.0);
    }
    close(
        tilted(flat(1.0), vec![rapid([20.0, 30.0, -50.0]), rapid(P)])?,
        0.0,
    );
    Ok(())
}

#[test]
fn a_full_arc_is_checked_between_its_ends() -> TestResult {
    let start = [30.0, 30.0, 20.0];
    let bound = tilted(
        flat(60.0),
        vec![rapid(start), arc(start, [20.0, 0.0], false)],
    )?;
    assert!((46.395..=46.45).contains(&bound), "{bound}");
    close(tilted(flat(60.0), vec![line(start)])?, 23.301);
    Ok(())
}

#[test]
fn a_sloped_feed_has_the_same_depth_both_ways() -> TestResult {
    let low = [40.0, 30.0, 10.0];
    close(tilted(flat(60.0), vec![rapid(P), line(low)])?, 39.075);
    close(tilted(flat(60.0), vec![rapid(low), line(P)])?, 39.075);
    Ok(())
}

#[test]
fn an_untilted_plane_gives_the_height_above_the_tip() -> TestResult {
    let tip = [50.0, 30.0, 5.0];
    for tool in [flat(20.0), ball(20.0), bull(20.0)] {
        close(depth(plane(0.0, 0.0, 0.0), tool, vec![line(tip)])?, 15.0);
    }
    let drill = ToolMove::DrillCycle {
        x: 50.0,
        y: 30.0,
        z_bottom: 5.0,
        retract_z: 25.0,
        peck_depth_mm: None,
        feed_mm_min: 100.0,
        axis: Z_AXIS,
        cycle: None,
    };
    close(depth(plane(0.0, 0.0, 0.0), flat(20.0), vec![drill])?, 15.0);
    Ok(())
}

#[test]
fn tilted_tool_axes_and_round_stock_are_refused() {
    let leaning = ToolMove::Linear {
        target: P,
        feed_mm_min: 600.0,
        axis: [1.0, 0.0, 0.0],
    };
    assert!(tilted(flat(40.0), vec![leaning]).is_err());
    let round = StockSpec::CylinderStock {
        center_mm: [0.0; 3],
        radius_mm: 10.0,
        height_mm: 10.0,
        axis: Z_AXIS,
    };
    let ops = [op(plane(0.0, 0.0, 0.0), flat(20.0), vec![line(P)])];
    assert!(indexed_flute_overruns(&ops, &round).is_err());
}

struct SplitMix(u64);

impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * (self.next() >> 11) as f64 / (1_u64 << 53) as f64
    }
}

fn box_top(wp: &IndexedWorkPlane, min: [f64; 3], max: [f64; 3], x: f64, y: f64) -> Option<f64> {
    let origin = wp.local_to_world_point([x, y, 0.0]);
    let dir = wp.tool_axis_world();
    let (mut lo, mut hi) = (f64::NEG_INFINITY, f64::INFINITY);
    for k in 0..3 {
        if dir[k].abs() < 1.0e-12 {
            if origin[k] < min[k] || origin[k] > max[k] {
                return None;
            }
            continue;
        }
        let (t0, t1) = ((min[k] - origin[k]) / dir[k], (max[k] - origin[k]) / dir[k]);
        lo = lo.max(t0.min(t1));
        hi = hi.min(t0.max(t1));
    }
    (lo <= hi).then_some(hi)
}

#[test]
fn the_bound_covers_brute_force_sampling() -> TestResult {
    let mut rng = SplitMix(0x00CA_11B8);
    let mut cutting = 0;
    for case in 0..1500 {
        let min = [0, 1, 2].map(|_| rng.range(-40.0, 10.0));
        let max = [0, 1, 2].map(|k| min[k] + rng.range(2.0, 80.0));
        let mut wp = plane(
            rng.range(-100.0, 100.0),
            rng.range(-100.0, 100.0),
            rng.range(-180.0, 180.0),
        );
        if case % 10 == 0 {
            wp = plane(0.0, 90.0 * f64::from(case % 3), 0.0);
        }
        wp.origin_mm = [0, 1, 2].map(|_| rng.range(-10.0, 10.0));
        let d = rng.range(1.0, 25.0);
        let tool = match case % 5 {
            0 => ToolSpec::flat_endmill(1, d, 500.0, 8000.0, 600.0, 200.0),
            1 => ToolSpec::ball_endmill(1, d, 500.0, 8000.0, 600.0, 200.0),
            2 => {
                let rc = d * rng.range(0.05, 0.45);
                ToolSpec::bull_nose_endmill(1, d, 500.0, rc, 8000.0, 600.0, 200.0)
            }
            3 => ToolSpec::twist_drill(1, d, 500.0, 8000.0, 200.0),
            _ => {
                let mut face = ToolSpec::bull_nose_endmill(1, d, 500.0, 0.1 * d, 1.0e3, 1.0, 1.0);
                face.kind = ToolKind::FaceMill;
                face
            }
        };
        let mid = wp.world_to_local_point([0, 1, 2].map(|k| 0.5 * (min[k] + max[k])));
        let near = |rng: &mut SplitMix| [0, 1, 2].map(|k| mid[k] + rng.range(-50.0, 50.0));
        let start = near(&mut rng);
        let mut end = near(&mut rng);
        let offset = [rng.range(-30.0, 30.0), rng.range(-30.0, 30.0)];
        let clockwise = rng.next() & 1 == 0;
        let is_arc = case % 2 == 0;
        let (radius, a0, mut sweep, center) = arc_sweep_rad(
            [start[0], start[1]],
            [start[0], start[1]],
            offset,
            clockwise,
        );
        if is_arc {
            if case % 8 != 0 {
                sweep = rng.range(0.01, 2.0 * PI);
            }
            let a1 = a0 + if clockwise { -sweep } else { sweep };
            end[0] = center[0] + radius * a1.cos();
            end[1] = center[1] + radius * a1.sin();
        }
        let mv = if is_arc {
            arc(end, offset, clockwise)
        } else {
            line(end)
        };
        let bound = operation_depth(
            &op(wp.clone(), tool.clone(), vec![rapid(start), mv]),
            min,
            max,
            &mut None,
        )?;

        let mut brute = 0.0_f64;
        for i in 0..=120 {
            let t = f64::from(i) / 120.0;
            let mut c = [0, 1, 2].map(|k| start[k] + (end[k] - start[k]) * t);
            if is_arc {
                let angle = a0 + if clockwise { -sweep } else { sweep } * t;
                c[0] = center[0] + radius * angle.cos();
                c[1] = center[1] + radius * angle.sin();
            }
            for ring in 0..=8 {
                let r = tool.radius_mm() * f64::from(ring) / 8.0;
                let h = tool.tip_z_offset(r).ok_or("radius outside the tool")?;
                for spoke in 0..32 {
                    let phi = 2.0 * PI * f64::from(spoke) / 32.0;
                    let (x, y) = (c[0] + r * phi.cos(), c[1] + r * phi.sin());
                    if let Some(top) = box_top(&wp, min, max, x, y) {
                        brute = brute.max(top - c[2] - h);
                    }
                }
            }
        }
        assert!(bound >= brute - 1.0e-6, "case {case}: {bound} < {brute}");
        cutting += u32::from(brute > 0.0);
    }
    assert!(cutting > 300, "only {cutting} cases cut");
    Ok(())
}

#[test]
fn a_hundred_thousand_feeds_are_checked() -> TestResult {
    let start = [30.0, 30.0, 20.0];
    let mut moves = vec![rapid(start)];
    for i in 0..50_000 {
        let reach = f64::from(i % 1000);
        moves.push(line([30.0 + reach, 30.0, 20.0]));
        moves.push(arc([30.0 + reach, 30.0, 20.0], [20.0, 0.0], false));
    }
    let timer = std::time::Instant::now();
    assert_eq!(overruns(flat(40.0), moves)?, ["Rough"]);
    eprintln!("100000 feeds checked in {:?}", timer.elapsed());
    Ok(())
}

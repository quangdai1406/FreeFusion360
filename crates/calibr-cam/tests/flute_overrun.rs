//! Flute length check on the box stock of one tilted setup.

use calibr_cam::{
    CamError, IndexedWorkPlane, MachiningPlane, OperationKind, StockSpec, ToolMove, ToolSpec,
    ToolpathOperation, Z_AXIS, indexed_flute_overruns,
};

fn operation(name: &str, tool: ToolSpec, moves: Vec<ToolMove>) -> ToolpathOperation {
    ToolpathOperation {
        name: name.to_string(),
        kind: OperationKind::Pocket2d,
        plane: MachiningPlane::Xy,
        tool,
        coolant: false,
        safe_z_mm: 80.0,
        moves,
        stock_to_leave_mm: 0.0,
    }
}

fn rapid(target: [f64; 3]) -> ToolMove {
    ToolMove::Rapid {
        target,
        axis: Z_AXIS,
    }
}

fn feed(target: [f64; 3]) -> ToolMove {
    ToolMove::Linear {
        target,
        feed_mm_min: 200.0,
        axis: Z_AXIS,
    }
}

fn flat(diameter_mm: f64, flute_mm: f64) -> ToolSpec {
    ToolSpec::flat_endmill(1, diameter_mm, flute_mm, 8000.0, 600.0, 200.0)
}

fn workplane(b_deg: f64) -> IndexedWorkPlane {
    IndexedWorkPlane {
        name: "TILTED".to_string(),
        origin_mm: [0.0, 0.0, 0.0],
        a_deg: 0.0,
        b_deg,
        c_deg: 0.0,
    }
}

fn side_plunge(name: &str, flute_mm: f64, bottom_z_mm: f64) -> ToolpathOperation {
    operation(
        name,
        flat(2.0, flute_mm),
        vec![rapid([-2.5, 10.0, 25.0]), feed([-2.5, 10.0, bottom_z_mm])],
    )
}

fn on_side(operations: &[ToolpathOperation]) -> Result<Vec<String>, CamError> {
    let stock = StockSpec::BoxStock {
        min_mm: [0.0, 0.0, 0.0],
        max_mm: [20.0, 20.0, 5.0],
    };
    indexed_flute_overruns(&stock, &workplane(90.0), operations)
}

#[test]
fn tilted_depth_is_measured_along_the_tool_axis() -> Result<(), CamError> {
    assert_eq!(on_side(&[side_plunge("SHORT", 4.0, 15.0)])?, ["SHORT"]);
    assert!(on_side(&[side_plunge("LONG", 6.0, 15.0)])?.is_empty());
    Ok(())
}

#[test]
fn tilted_depth_equal_to_the_flute_passes_within_tolerance() -> Result<(), CamError> {
    assert!(on_side(&[side_plunge("EXACT", 5.0, 15.0)])?.is_empty());
    assert_eq!(on_side(&[side_plunge("OVER", 4.999, 15.0)])?, ["OVER"]);
    Ok(())
}

#[test]
fn stock_carries_between_operations_of_one_setup() -> Result<(), CamError> {
    let steps = [
        side_plunge("FIRST", 4.0, 17.0),
        side_plunge("SECOND", 4.0, 14.0),
    ];
    assert!(on_side(&steps)?.is_empty());
    assert_eq!(on_side(&steps[1..])?, ["SECOND"]);
    Ok(())
}

/// Asserts that a single cut of depth `depth_mm` on 30 degree tilted stock is measured within 0.01 mm.
fn assert_depth(
    tool: ToolSpec,
    moves: Vec<ToolMove>,
    depth_mm: f64,
) -> Result<(), Box<dyn std::error::Error>> {
    let stock = StockSpec::BoxStock {
        min_mm: [-100.0, -100.0, -100.0],
        max_mm: [100.0, 100.0, 0.0],
    };
    for (offset, overruns) in [(-0.001, 1), (0.01, 0)] {
        let mut tool = tool.clone();
        tool.flute_length_mm = depth_mm + offset;
        tool.stickout_mm = 40.0;
        let ops = [operation("CUT", tool, moves.clone())];
        let found = indexed_flute_overruns(&stock, &workplane(30.0), &ops)?;
        assert_eq!(found.len(), overruns, "flute {}", depth_mm + offset);
    }
    Ok(())
}

#[test]
fn tilted_depth_covers_plunges_ramps_arcs_and_corner_radii()
-> Result<(), Box<dyn std::error::Error>> {
    let (sin, cos) = 30.0_f64.to_radians().sin_cos();
    let slope = sin / cos;
    let top = |u: f64| u * slope;
    let plunge = vec![rapid([0.0, 0.0, 30.0]), feed([0.0, 0.0, -5.0])];
    assert_depth(flat(8.0, 10.0), plunge.clone(), top(4.0) + 5.0)?;

    let lift = (1.0 + slope * slope).sqrt() - 1.0;
    let ball = ToolSpec::ball_endmill(1, 8.0, 10.0, 8000.0, 600.0, 200.0);
    assert_depth(ball, plunge.clone(), 5.0 + 4.0 * lift)?;
    let bull = ToolSpec::bull_nose_endmill(1, 8.0, 10.0, 1.0, 8000.0, 600.0, 200.0);
    assert_depth(bull, plunge, 5.0 + 3.0 * slope + lift)?;

    let ramp = vec![rapid([0.0, 0.0, -2.0]), feed([10.0, 0.0, -5.0])];
    assert_depth(flat(8.0, 10.0), ramp, top(14.0) + 5.0)?;

    let circle = vec![
        rapid([3.0, 0.0, -5.0]),
        ToolMove::ArcCcw {
            target: [3.0, 0.0, -5.0],
            center_offset: [-3.0, 0.0],
            feed_mm_min: 200.0,
            axis: Z_AXIS,
        },
    ];
    assert_depth(flat(8.0, 10.0), circle, top(7.0) + 5.0)?;
    Ok(())
}

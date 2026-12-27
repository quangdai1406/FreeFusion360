//! Flute length rule on the stock of one tilted setup.

use calibr_cam::{
    CamError, DexelGrid, IndexedWorkPlane, MachiningPlane, OperationKind, StockSpec, ToolMove,
    ToolSpec, ToolpathOperation, Z_AXIS, flute_overruns,
};

fn plunge(name: &str, flute_mm: f64, bottom_z_mm: f64) -> ToolpathOperation {
    ToolpathOperation {
        name: name.to_string(),
        kind: OperationKind::DrillCycle,
        plane: MachiningPlane::Xy,
        tool: ToolSpec::flat_endmill(1, 2.0, flute_mm, 8000.0, 600.0, 200.0),
        coolant: false,
        safe_z_mm: 30.0,
        moves: vec![
            ToolMove::Rapid {
                target: [-2.5, 10.0, 25.0],
                axis: Z_AXIS,
            },
            ToolMove::Linear {
                target: [-2.5, 10.0, bottom_z_mm],
                feed_mm_min: 200.0,
                axis: Z_AXIS,
            },
        ],
        stock_to_leave_mm: 0.0,
    }
}

fn overruns(operations: &[ToolpathOperation]) -> Result<Vec<String>, CamError> {
    let stock = StockSpec::BoxStock {
        min_mm: [0.0, 0.0, 0.0],
        max_mm: [20.0, 20.0, 5.0],
    };
    let workplane = IndexedWorkPlane {
        name: "SIDE".to_string(),
        origin_mm: [0.0, 0.0, 0.0],
        a_deg: 0.0,
        b_deg: 90.0,
        c_deg: 0.0,
    };
    let mut dexel = DexelGrid::from_stock_in_workplane(&stock, &workplane, 0.5)?;
    flute_overruns(&mut dexel, operations)
}

#[test]
fn tilted_depth_is_measured_along_the_tool_axis() -> Result<(), CamError> {
    assert_eq!(overruns(&[plunge("SHORT", 4.0, 15.0)])?, ["SHORT"]);
    assert!(overruns(&[plunge("LONG", 6.0, 15.0)])?.is_empty());
    Ok(())
}

#[test]
fn tilted_depth_equal_to_the_flute_passes_within_tolerance() -> Result<(), CamError> {
    assert!(overruns(&[plunge("EXACT", 5.0, 15.0)])?.is_empty());
    assert_eq!(overruns(&[plunge("OVER", 4.999, 15.0)])?, ["OVER"]);
    Ok(())
}

#[test]
fn stock_carries_between_operations_of_one_setup() -> Result<(), CamError> {
    let steps = [plunge("FIRST", 4.0, 17.0), plunge("SECOND", 4.0, 14.0)];
    assert!(overruns(&steps)?.is_empty());
    assert_eq!(overruns(&steps[1..])?, ["SECOND"]);
    Ok(())
}

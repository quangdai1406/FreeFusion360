//! Lathe chuck keep-out check.

use calibr_cam::{
    CamError, IndexedOperation, IndexedWorkPlane, LatheChuck, LatheProfilePoint,
    LatheTurningConfig, MachiningPlane, OperationKind, PostDialect, ToolKind, ToolMove, ToolSpec,
    ToolpathOperation, WorkCoordinateSystem, check_lathe_collisions, generate_lathe_turning,
    post_process_indexed_gcode,
};

const AXIS: [f64; 3] = [1.0, 0.0, 0.0];
const CHUCK: LatheChuck = LatheChuck {
    face_z_mm: -60.0,
    radius_mm: 30.0,
};

fn shaft() -> Result<ToolpathOperation, CamError> {
    generate_lathe_turning(
        &ToolSpec::lathe_insert(4, 0.5, 1_800.0, 180.0),
        &LatheTurningConfig {
            name: "SHAFT".to_string(),
            profile: [(0.0, 10.0), (-80.0, 10.0)]
                .into_iter()
                .map(|(z_mm, radius_mm)| LatheProfilePoint { z_mm, radius_mm })
                .collect(),
            stock_radius_mm: 12.0,
            stock_z_min_mm: -85.0,
            stock_z_max_mm: 0.0,
            depth_of_cut_mm: 2.0,
            finish_allowance_mm: 0.0,
            retract_clearance_mm: 2.0,
            rough_feed_mm_min: 200.0,
            finish_feed_mm_min: 100.0,
        },
    )
}

fn rapid(r: f64, z: f64) -> ToolMove {
    ToolMove::Rapid {
        target: [r, 0.0, z],
        axis: AXIS,
    }
}

fn linear(r: f64, z: f64) -> ToolMove {
    ToolMove::Linear {
        target: [r, 0.0, z],
        feed_mm_min: 100.0,
        axis: AXIS,
    }
}

fn hits(moves: Vec<ToolMove>) -> Result<Vec<usize>, CamError> {
    let mut op = shaft()?;
    op.moves = moves;
    Ok(check_lathe_collisions(&op, &CHUCK)?.chuck_hit_moves)
}

#[test]
fn lathe_collision_check_finds_known_chuck_hit() -> Result<(), CamError> {
    let op = shaft()?;
    let report = check_lathe_collisions(&op, &CHUCK)?;
    assert_eq!(report.chuck_hit_moves, vec![2, 3, 4, 7, 8, 9]);
    Ok(())
}

#[test]
fn keep_out_is_grown_by_twice_the_nose_radius_and_touching_hits() -> Result<(), CamError> {
    assert_eq!(hits(vec![rapid(31.0, -59.0)])?, vec![0]);
    assert!(hits(vec![rapid(31.001, -59.0)])?.is_empty());
    assert!(hits(vec![rapid(31.0, -58.999)])?.is_empty());
    let mut op = shaft()?;
    op.tool.diameter_mm = 90.0;
    op.tool.shank_diameter_mm = 90.0;
    op.tool.holder_diameter_mm = 90.0;
    op.tool.flute_length_mm = 90.0;
    op.tool.stickout_mm = 90.0;
    op.moves = vec![rapid(31.001, -59.0)];
    assert!(
        check_lathe_collisions(&op, &CHUCK)?
            .chuck_hit_moves
            .is_empty()
    );
    Ok(())
}

#[test]
fn a_linear_move_is_tested_along_its_whole_segment() -> Result<(), CamError> {
    let crossing = vec![rapid(33.0, -59.5), linear(30.5, -57.0)];
    assert!(hits(crossing)?.is_empty());
    assert_eq!(
        hits(vec![rapid(33.0, -61.0), linear(29.0, -57.0)])?,
        vec![1]
    );
    assert_eq!(
        hits(vec![rapid(29.0, -57.0), linear(33.0, -61.0)])?,
        vec![1]
    );
    assert!(hits(vec![rapid(32.0, -59.0), linear(31.0, -57.999)])?.is_empty());
    assert!(hits(vec![rapid(33.01, -59.0), linear(31.0, -56.99)])?.is_empty());
    Ok(())
}

#[test]
fn a_later_rapid_is_tested_as_its_whole_rectangle() -> Result<(), CamError> {
    assert_eq!(hits(vec![rapid(50.0, -70.0), rapid(5.0, 5.0)])?, vec![1]);
    assert_eq!(hits(vec![rapid(5.0, 5.0), rapid(50.0, -70.0)])?, vec![1]);
    assert!(hits(vec![rapid(50.0, -70.0), linear(5.0, 5.0)])?.is_empty());
    assert!(hits(vec![rapid(5.0, 5.0)])?.is_empty());
    Ok(())
}

#[test]
fn unsupported_input_is_an_error() -> Result<(), CamError> {
    let good = shaft()?;
    let mut bad = Vec::new();
    let mut op = good.clone();
    op.plane = MachiningPlane::Xy;
    bad.push(op);
    let mut op = good.clone();
    op.kind = OperationKind::Contour2d;
    bad.push(op);
    let mut op = good.clone();
    op.tool.kind = ToolKind::BoringBar;
    bad.push(op);
    let arc = |cw: bool| {
        let (target, center_offset) = ([20.0, 0.0, 0.0], [1.0, 0.0]);
        let (feed_mm_min, axis) = (100.0, AXIS);
        if cw {
            ToolMove::ArcCw {
                target,
                center_offset,
                feed_mm_min,
                axis,
            }
        } else {
            ToolMove::ArcCcw {
                target,
                center_offset,
                feed_mm_min,
                axis,
            }
        }
    };
    let drill = ToolMove::DrillCycle {
        x: 0.0,
        y: 0.0,
        z_bottom: -5.0,
        retract_z: 2.0,
        peck_depth_mm: None,
        feed_mm_min: 100.0,
        axis: AXIS,
        cycle: None,
    };
    let off_plane = ToolMove::Rapid {
        target: [50.0, 0.1, 5.0],
        axis: AXIS,
    };
    for mv in [arc(true), arc(false), drill, off_plane, rapid(-0.1, 5.0)] {
        let mut op = good.clone();
        op.moves.push(mv);
        bad.push(op);
    }
    let mut op = good.clone();
    op.moves.clear();
    bad.push(op);
    for op in &bad {
        assert!(check_lathe_collisions(op, &CHUCK).is_err(), "{op:?}");
    }
    for (face_z_mm, radius_mm) in [
        (f64::NAN, 30.0),
        (f64::INFINITY, 30.0),
        (-60.0, f64::NAN),
        (-60.0, f64::INFINITY),
        (-60.0, 0.0),
        (-60.0, -1.0),
    ] {
        let chuck = LatheChuck {
            face_z_mm,
            radius_mm,
        };
        assert!(check_lathe_collisions(&good, &chuck).is_err(), "{chuck:?}");
    }
    Ok(())
}

#[test]
fn indexed_post_refuses_a_lathe_operation_relabelled_to_xy() -> Result<(), CamError> {
    let mut op = shaft()?;
    op.plane = MachiningPlane::Xy;
    let indexed = IndexedOperation {
        workplane: IndexedWorkPlane {
            name: "TOP".to_string(),
            origin_mm: [0.0, 0.0, 0.0],
            a_deg: 0.0,
            b_deg: 0.0,
            c_deg: 0.0,
        },
        local_operation: op,
        clearance_sphere_radius_mm: 100.0,
    };
    let result = post_process_indexed_gcode(
        1,
        "LATHE",
        &WorkCoordinateSystem::default(),
        &[indexed],
        PostDialect::Fanuc,
    );
    assert!(
        matches!(&result, Err(CamError::PostProcess(m)) if m.contains("lathe output not checked")),
        "{result:?}"
    );
    Ok(())
}

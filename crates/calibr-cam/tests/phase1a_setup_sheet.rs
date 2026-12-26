//! Setup sheet and NC program grouping tests for `calibr-cam`.

use calibr_cam::{
    CamError, CamProgram, Contour2dConfig, ContourSide, GateResult, MANUAL_GATE_LINES,
    MachiningPlane, NcProgramGroup, OperationKind, PostDialect, SafetyGateConfig, StockSpec,
    ToolMove, ToolSpec, ToolpathOperation, TriangleSurface, WorkCoordinateSystem,
    build_setup_sheet, generate_contour_2d, run_safety_gates, split_into_nc_programs,
};

fn box_surface(max: [f64; 3]) -> Result<TriangleSurface, CamError> {
    let [x, y, z] = max;
    let positions = vec![
        [0.0, 0.0, 0.0],
        [x, 0.0, 0.0],
        [x, y, 0.0],
        [0.0, y, 0.0],
        [0.0, 0.0, z],
        [x, 0.0, z],
        [x, y, z],
        [0.0, y, z],
    ];
    let triangles = vec![
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ];
    TriangleSurface::new(positions, triangles)
}

fn contour_program_with_tool(tool_id: u32, safe_z_mm: f64) -> Result<CamProgram, CamError> {
    let endmill = ToolSpec::flat_endmill(tool_id, 6.0, 20.0, 10_000.0, 1_200.0, 300.0);
    let contour = generate_contour_2d(
        &endmill,
        &Contour2dConfig {
            name: "SAFE_CONTOUR".to_string(),
            profile_xy: vec![[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]],
            side: ContourSide::Outer,
            top_z_mm: 5.0,
            bottom_z_mm: 0.0,
            safe_z_mm,
            stepdown_mm: 5.0,
            lead_radius_mm: 2.0,
            stock_to_leave_mm: 0.0,
        },
    )?;
    Ok(CamProgram {
        program_number: 1001,
        name: "THREE_AXIS_SAFE".to_string(),
        wcs: WorkCoordinateSystem::default(),
        stock: StockSpec::BoxStock {
            min_mm: [0.0, 0.0, 0.0],
            max_mm: [20.0, 20.0, 5.0],
        },
        operations: vec![contour],
    })
}

fn config() -> SafetyGateConfig {
    SafetyGateConfig {
        dialect: PostDialect::Fanuc,
        min_rapid_z_mm: 10.0,
        gouge_tol_mm: 0.05,
        collision_tol_mm: 0.0,
        dexel_resolution_mm: 1.0,
        expect_indexed_planes: false,
    }
}

fn three_op_program() -> Result<CamProgram, CamError> {
    let mut program = contour_program_with_tool(2, 15.0)?;
    let first = program.operations[0].clone();
    let mut second = first.clone();
    second.name = "SECOND".to_string();
    second.tool = ToolSpec::flat_endmill(1, 6.0, 20.0, 10_000.0, 1_200.0, 300.0);
    let mut third = first.clone();
    third.name = "THIRD".to_string();
    program.operations = vec![first, second, third];
    Ok(program)
}

fn safety_for(program: &CamProgram) -> Result<calibr_cam::SafetyGateReport, CamError> {
    let target = box_surface([20.0, 20.0, 5.0])?;
    run_safety_gates(program, &target, &config())
}

fn timing_op(moves: Vec<ToolMove>, plane: MachiningPlane) -> ToolpathOperation {
    ToolpathOperation {
        name: "TIMING".to_string(),
        kind: OperationKind::Contour2d,
        plane,
        tool: ToolSpec::flat_endmill(1, 6.0, 20.0, 10_000.0, 1_200.0, 300.0),
        coolant: false,
        safe_z_mm: 15.0,
        moves,
        stock_to_leave_mm: 0.0,
    }
}

const Z: [f64; 3] = [0.0, 0.0, 1.0];

#[test]
fn setup_sheet_lists_each_tool_once_in_first_use_order() -> Result<(), CamError> {
    let program = three_op_program()?;
    let sheet = build_setup_sheet(&program, &safety_for(&program)?)?;
    let ids: Vec<u32> = sheet.tools.iter().map(|tool| tool.id).collect();
    assert_eq!(ids, vec![2, 1]);
    let op_tools: Vec<u32> = sheet.operations.iter().map(|op| op.tool_id).collect();
    assert_eq!(op_tools, vec![2, 1, 2]);
    assert_eq!(sheet.program, "THREE_AXIS_SAFE");
    Ok(())
}

#[test]
fn setup_sheet_has_three_unsigned_manual_gate_lines() -> Result<(), CamError> {
    let program = contour_program_with_tool(1, 15.0)?;
    let sheet = build_setup_sheet(&program, &safety_for(&program)?)?;
    assert_eq!(sheet.manual_gates, MANUAL_GATE_LINES);
    assert_eq!(sheet.manual_gates.len(), 3);
    assert!(
        sheet
            .manual_gates
            .iter()
            .all(|line| line.contains("Signed: ____"))
    );
    assert!(sheet.manual_gates[0].starts_with("Gate 4"));
    assert!(sheet.manual_gates[1].starts_with("Gate 5"));
    assert!(sheet.manual_gates[2].starts_with("Gate 6"));
    assert_eq!(sheet.safety.lint_result, GateResult::Passed);
    Ok(())
}

#[test]
fn setup_sheet_rejects_one_tool_id_with_two_specs() -> Result<(), CamError> {
    let mut program = three_op_program()?;
    program.operations[2].tool = ToolSpec::flat_endmill(2, 8.0, 20.0, 10_000.0, 1_200.0, 300.0);
    let safety = safety_for(&three_op_program()?)?;
    assert!(build_setup_sheet(&program, &safety).is_err());
    Ok(())
}

#[test]
fn setup_sheet_cut_time_counts_feed_moves_only() -> Result<(), CamError> {
    let moves = vec![
        ToolMove::Rapid {
            target: [0.0, 0.0, 15.0],
            axis: Z,
        },
        ToolMove::Linear {
            target: [60.0, 0.0, 15.0],
            feed_mm_min: 600.0,
            axis: Z,
        },
        ToolMove::ArcCcw {
            target: [60.0, 0.0, 15.0],
            center_offset: [-10.0, 0.0],
            feed_mm_min: 600.0,
            axis: Z,
        },
    ];
    let mut program = contour_program_with_tool(1, 15.0)?;
    program.operations = vec![timing_op(moves, MachiningPlane::Xy)];
    let sheet = build_setup_sheet(&program, &safety_for(&contour_program_with_tool(1, 15.0)?)?)?;
    let time = sheet.operations[0].cut_time_s;
    let expected = 6.0 + std::f64::consts::TAU * 10.0 / 600.0 * 60.0;
    assert!(
        matches!(time, Some(t) if (t - expected).abs() < 1.0e-9),
        "{time:?}"
    );
    assert_eq!(sheet.operations[0].feed_range_mm_min, Some((600.0, 600.0)));
    Ok(())
}

#[test]
fn setup_sheet_gives_no_cut_time_for_g18_arcs() -> Result<(), CamError> {
    let moves = vec![
        ToolMove::Rapid {
            target: [10.0, 0.0, 0.0],
            axis: Z,
        },
        ToolMove::ArcCw {
            target: [0.0, 0.0, 10.0],
            center_offset: [-10.0, 0.0],
            feed_mm_min: 100.0,
            axis: Z,
        },
    ];
    let mut program = contour_program_with_tool(1, 15.0)?;
    program.operations = vec![timing_op(moves, MachiningPlane::Xz)];
    let sheet = build_setup_sheet(&program, &safety_for(&contour_program_with_tool(1, 15.0)?)?)?;
    assert_eq!(sheet.operations[0].cut_time_s, None);
    Ok(())
}

fn group(number: u32, name: &str, ops: &[usize]) -> NcProgramGroup {
    NcProgramGroup {
        program_number: number,
        name: name.to_string(),
        operation_indices: ops.to_vec(),
    }
}

#[test]
fn split_makes_one_program_per_group_in_group_order() -> Result<(), CamError> {
    let program = three_op_program()?;
    let parts = split_into_nc_programs(
        &program,
        &[group(2001, "SIDE B", &[2]), group(2002, "SIDE A", &[0, 1])],
    )?;
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0].program_number, 2001);
    assert_eq!(parts[0].operations[0].name, "THIRD");
    assert_eq!(parts[1].operations.len(), 2);
    assert_eq!(parts[1].operations[1].name, "SECOND");
    assert_eq!(parts[1].wcs, program.wcs);
    Ok(())
}

#[test]
fn split_rejects_operation_in_two_groups() -> Result<(), CamError> {
    let program = three_op_program()?;
    let result =
        split_into_nc_programs(&program, &[group(1, "A", &[0, 1]), group(2, "B", &[1, 2])]);
    assert!(matches!(result, Err(CamError::InvalidParameter(m)) if m.contains("two groups")));
    Ok(())
}

#[test]
fn split_rejects_empty_group() -> Result<(), CamError> {
    let program = three_op_program()?;
    let result = split_into_nc_programs(&program, &[group(1, "A", &[0, 1, 2]), group(2, "B", &[])]);
    assert!(matches!(result, Err(CamError::InvalidParameter(m)) if m.contains("no operations")));
    Ok(())
}

#[test]
fn split_rejects_missing_operation_bad_index_and_repeated_number() -> Result<(), CamError> {
    let program = three_op_program()?;
    assert!(split_into_nc_programs(&program, &[group(1, "A", &[0, 1])]).is_err());
    assert!(split_into_nc_programs(&program, &[group(1, "A", &[0, 1, 2, 3])]).is_err());
    assert!(
        split_into_nc_programs(&program, &[group(1, "A", &[0]), group(1, "B", &[1, 2])]).is_err()
    );
    assert!(split_into_nc_programs(&program, &[]).is_err());
    Ok(())
}

#[test]
fn setup_sheet_text_lists_tools_gates_and_unsigned_lines() -> Result<(), CamError> {
    let program = three_op_program()?;
    let text = build_setup_sheet(&program, &safety_for(&program)?)?.to_text();
    assert!(text.starts_with("SETUP SHEET: THREE_AXIS_SAFE\n"));
    let t02 = text
        .find("  T02 ")
        .ok_or(CamError::PostProcess("no T02".into()))?;
    let t01 = text
        .find("  T01 ")
        .ok_or(CamError::PostProcess("no T01".into()))?;
    assert!(t02 < t01);
    assert!(text.contains("G-code lint: PASSED"));
    assert!(text.contains("All software gates: PASSED"));
    for line in MANUAL_GATE_LINES {
        assert!(text.contains(line));
    }
    assert!(text.ends_with('\n'));
    Ok(())
}

#[test]
fn setup_sheet_names_a_cut_deeper_than_the_flute() -> Result<(), CamError> {
    let mut program = contour_program_with_tool(2, 15.0)?;
    program.operations[0].tool.flute_length_mm = 1.0;
    program.stock = StockSpec::BoxStock {
        min_mm: [-8.0, -8.0, 0.0],
        max_mm: [28.0, 28.0, 5.0],
    };
    let surface = box_surface([20.0, 20.0, 5.0])?;
    let safety = run_safety_gates(&program, &surface, &config())?;
    let text = build_setup_sheet(&program, &safety)?.to_text();
    assert!(
        text.contains("Cut deeper than flute length, SAFE_CONTOUR: FAILED"),
        "{text}"
    );
    Ok(())
}

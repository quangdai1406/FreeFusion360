use std::path::PathBuf;

use calibr::cam::{
    CamError, GateResult, RapidHit, SafetyGateReport, ToolMove, ToolSpec, TriangleSurface,
    run_safety_gates,
};

use super::{RasterArgs, check_and_write, raster_program, refusals};
use crate::commands::CliError;
use crate::manufacturing::CliPostDialect;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn block() -> Result<TriangleSurface, CamError> {
    let outline = [[0.0, 0.0], [30.0, 0.0], [30.0, 20.0], [0.0, 20.0]];
    let positions = [0.0, 8.0]
        .iter()
        .flat_map(|&z| outline.iter().map(move |p| [p[0], p[1], z]))
        .collect();
    let mut triangles = vec![[0, 2, 1], [0, 3, 2], [4, 5, 6], [4, 6, 7]];
    for i in 0..4 {
        let j = (i + 1) % 4;
        triangles.push([i, j, 4 + j]);
        triangles.push([i, 4 + j, 4 + i]);
    }
    TriangleSurface::new(positions, triangles)
}

fn args() -> RasterArgs {
    RasterArgs {
        input: PathBuf::from("block.calibr"),
        output: PathBuf::from("block.nc"),
        tools: PathBuf::from("shop.calibr-tools"),
        tool_id: 1,
        stepover: 0.5,
        step: 0.5,
        tolerance: 0.05,
        bottom_z: 0.0,
        stock_top_z: 9.0,
        safe_z: 20.0,
        dialect: CliPostDialect::Fanuc,
        json: false,
    }
}

fn ball() -> ToolSpec {
    ToolSpec::ball_endmill(1, 6.0, 20.0, 8000.0, 600.0, 200.0)
}

#[test]
fn cli_raster_finish_with_a_known_gouge_writes_no_file() -> TestResult {
    let surface = block()?;
    let (mut program, cfg) = raster_program(&args(), &ball(), &surface, "Mold".to_string())?;
    let dir = std::env::temp_dir().join(format!("calibr_finish_gouge_{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let output = dir.join("gouge.nc");
    check_and_write(&program, &surface, &cfg, &output)?;
    std::fs::remove_file(&output)?;

    for step in &mut program.operations[0].moves {
        if let ToolMove::Linear { target, .. } = step {
            target[2] -= 1.0;
        }
    }
    let message = match check_and_write(&program, &surface, &cfg, &output) {
        Ok(_) => String::new(),
        Err(error) => error.to_string(),
    };
    let written = output.exists();
    std::fs::remove_dir_all(&dir)?;
    assert!(message.contains("gouge failed"), "{message}");
    assert!(message.contains("nothing written"), "{message}");
    assert!(!written);
    Ok(())
}

#[test]
fn every_gate_but_uncut_material_stops_the_write() -> Result<(), CliError> {
    let surface = block()?;
    let (program, cfg) = raster_program(&args(), &ball(), &surface, "Mold".to_string())?;
    let clean: SafetyGateReport = run_safety_gates(&program, &surface, &cfg)?;
    assert!(refusals(&clean).is_empty(), "{:?}", refusals(&clean));

    let mut uncut = clean.clone();
    uncut.uncut_result = GateResult::Failed;
    assert!(refusals(&uncut).is_empty());

    let unchecked = GateResult::NotChecked {
        reason: "x".to_string(),
    };
    let mut broken = vec![clean; 9];
    broken[0].lint_result = GateResult::Failed;
    broken[1].lint_result = unchecked.clone();
    broken[2].gouge_result = GateResult::Failed;
    broken[3].gouge_result = unchecked.clone();
    broken[4].flute_overruns = vec!["op".to_string()];
    broken[5].rapid_hits = vec![RapidHit {
        op: "op".to_string(),
        xy: [0.0, 0.0],
        tip_z: 0.0,
        depth_mm: 1.0,
    }];
    broken[6].rapids_unchecked = true;
    for (slot, result) in [(7, GateResult::Failed), (8, unchecked)] {
        for collision in &mut broken[slot].collisions {
            collision.1 = result.clone();
        }
    }
    let names = [
        "G-code lint failed",
        "G-code lint not checked",
        "gouge failed",
        "gouge not checked",
        "flute length",
        "rapid into stock",
        "rapids into stock not checked",
        "collision in 'Raster Finish' failed",
        "collision in 'Raster Finish' not checked",
    ];
    for (report, name) in broken.iter().zip(names) {
        let lines = refusals(report);
        assert!(
            lines.len() == 1 && lines[0].contains(name),
            "{name}: {lines:?}"
        );
    }
    Ok(())
}

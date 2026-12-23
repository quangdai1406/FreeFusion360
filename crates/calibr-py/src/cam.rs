//! Feeds and speeds advice and setup sheet calls.

use calibr::cam::{
    CamProgram, CuttingAdvice, CuttingDataRow, CuttingDataTable, PostDialect, SafetyGateConfig,
    ToolKind, ToolSpec, TriangleSurface, advise, build_setup_sheet, limit_spindle,
    run_safety_gates,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Row {
    source: String,
    tool_kind: ToolKind,
    material: String,
    diameter_min_mm: f64,
    diameter_max_mm: f64,
    vc_m_min: f64,
    fz_mm: f64,
}

pub(crate) fn advice_json(
    rows: &str,
    tool: &str,
    flutes: u32,
    material: &str,
    max_rpm: Option<f64>,
) -> Result<String, String> {
    let rows: Vec<Row> = serde_json::from_str(rows).map_err(|e| format!("rows: {e}"))?;
    let tool: ToolSpec = serde_json::from_str(tool).map_err(|e| format!("tool: {e}"))?;
    let table = CuttingDataTable {
        rows: rows
            .into_iter()
            .map(|row| CuttingDataRow {
                source: row.source,
                tool_kind: row.tool_kind,
                material: row.material,
                diameter_range_mm: (row.diameter_min_mm, row.diameter_max_mm),
                vc_m_min: row.vc_m_min,
                fz_mm: row.fz_mm,
            })
            .collect(),
    };
    let mut advice = advise(&table, &tool, flutes, material).map_err(|e| e.to_string())?;
    if let Some(max_rpm) = max_rpm {
        advice = limit_spindle(advice, max_rpm).map_err(|e| e.to_string())?;
    }
    Ok(match advice {
        CuttingAdvice::Advice {
            rpm,
            feed_mm_min,
            source,
        } => serde_json::json!({ "rpm": rpm, "feed_mm_min": feed_mm_min, "source": source }),
        CuttingAdvice::NoData => serde_json::Value::Null,
    }
    .to_string())
}

pub(crate) struct GateNumbers<'a> {
    pub(crate) dialect: &'a str,
    pub(crate) min_rapid_z_mm: f64,
    pub(crate) gouge_tol_mm: f64,
    pub(crate) collision_tol_mm: f64,
    pub(crate) dexel_resolution_mm: f64,
}

pub(crate) fn setup_sheet_json(
    program: &str,
    positions: Vec<[f64; 3]>,
    triangles: Vec<[usize; 3]>,
    gates: &GateNumbers<'_>,
) -> Result<String, String> {
    let program: CamProgram = serde_json::from_str(program).map_err(|e| format!("program: {e}"))?;
    let dialect: PostDialect = serde_json::from_value(serde_json::Value::from(gates.dialect))
        .map_err(|e| format!("dialect {}: {e}", gates.dialect))?;
    let target = TriangleSurface::new(positions, triangles).map_err(|e| e.to_string())?;
    let config = SafetyGateConfig {
        dialect,
        min_rapid_z_mm: gates.min_rapid_z_mm,
        gouge_tol_mm: gates.gouge_tol_mm,
        collision_tol_mm: gates.collision_tol_mm,
        dexel_resolution_mm: gates.dexel_resolution_mm,
        expect_indexed_planes: false,
    };
    let report = run_safety_gates(&program, &target, &config).map_err(|e| e.to_string())?;
    let sheet = build_setup_sheet(&program, &report).map_err(|e| e.to_string())?;
    let tool_ids: Vec<_> = sheet.tools.iter().map(|tool| tool.id).collect();
    Ok(serde_json::json!({
        "tool_ids": tool_ids,
        "passed": sheet.safety.passed,
        "text": sheet.to_text(),
    })
    .to_string())
}

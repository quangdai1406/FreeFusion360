//! Python binding for Calibr.

use std::collections::BTreeMap;
use std::path::Path;

use calibr::cam::{
    CamProgram, PostDialect, PostTemplate, ToolLibrary, lint_gcode_safety,
    post_process_with_template,
};
use calibr::features::{EvaluatorConfig, evaluate_document};
use calibr::model::CstDocument;
use calibr::regen::build_regen_report;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyDict;

fn regen_json(path: &Path) -> Result<String, String> {
    let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let raw = std::fs::read_to_string(path).map_err(|e| fail(&e))?;
    let doc = CstDocument::parse(&raw).map_err(|e| fail(&e))?;
    let eval = evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())
        .map_err(|e| fail(&e))?;
    serde_json::to_string(&build_regen_report(path, &eval)).map_err(|e| fail(&e))
}

/// Regenerates the part at `path` and returns the same fields as `calibr regen --json`.
#[pyfunction]
fn regen<'py>(py: Python<'py>, path: &str) -> PyResult<Bound<'py, PyAny>> {
    let text = py
        .detach(|| regen_json(Path::new(path)))
        .map_err(PyValueError::new_err)?;
    py.import("json")?.call_method1("loads", (text,))
}

fn post_json(
    template: &str,
    dialect: &str,
    program: &str,
    min_rapid_z_mm: f64,
) -> Result<String, String> {
    let base: PostDialect = serde_json::from_value(serde_json::Value::from(dialect))
        .map_err(|e| format!("dialect {dialect}: {e}"))?;
    let program: CamProgram = serde_json::from_str(program).map_err(|e| format!("program: {e}"))?;
    let template = PostTemplate::parse("python", base, template).map_err(|e| e.to_string())?;
    let gcode = post_process_with_template(&program, &template).map_err(|e| e.to_string())?;
    let lint = lint_gcode_safety(&gcode, min_rapid_z_mm, false).map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "gcode": gcode, "lint": lint }).to_string())
}

/// Posts `program` through `template` and returns the G-code and its safety lint report.
#[pyfunction]
fn post<'py>(
    py: Python<'py>,
    template: &str,
    dialect: &str,
    program: &Bound<'py, PyDict>,
    min_rapid_z_mm: f64,
) -> PyResult<Bound<'py, PyAny>> {
    let json = py.import("json")?;
    let program: String = json.call_method1("dumps", (program,))?.extract()?;
    let text = py
        .detach(|| post_json(template, dialect, &program, min_rapid_z_mm))
        .map_err(PyValueError::new_err)?;
    json.call_method1("loads", (text,))
}

/// Parses a tool library and returns its tools and its canonical text.
#[pyfunction]
fn tool_library<'py>(py: Python<'py>, text: &str) -> PyResult<Bound<'py, PyAny>> {
    let library = ToolLibrary::parse(text).map_err(|e| PyValueError::new_err(e.to_string()))?;
    let out = serde_json::json!({ "tools": library.tools, "text": library.to_text() });
    py.import("json")?.call_method1("loads", (out.to_string(),))
}

/// The `calibr_py` Python module.
#[pymodule]
fn calibr_py(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(regen, module)?)?;
    module.add_function(wrap_pyfunction!(post, module)?)?;
    module.add_function(wrap_pyfunction!(tool_library, module)?)
}

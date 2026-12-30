//! Python binding for Calibr.

mod cam;
mod dimensions;

use std::collections::BTreeMap;
use std::path::Path;

use calibr::cam::{
    CamProgram, MachiningPlane, PostDialect, PostTemplate, ToolLibrary, add_header_note,
    check_program_rapids, gate_resolution_mm, lint_gcode_safety, post_process_with_template,
    rapid_refusal_lines,
};
use calibr::features::{EvaluatorConfig, Opened, evaluate_document, open_step};
use calibr::model::CstDocument;
use calibr::regen::build_regen_report;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};

fn load_document(path: &Path) -> Result<(CstDocument, Option<String>), String> {
    let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let raw = std::fs::read_to_string(path).map_err(|e| fail(&e))?;
    let is_step = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("step") || e.eq_ignore_ascii_case("stp"));
    if !is_step {
        return CstDocument::parse(&raw)
            .map(|doc| (doc, None))
            .map_err(|e| fail(&e));
    }
    match open_step(&raw).map_err(|e| fail(&e))? {
        Opened::History(doc) => Ok((doc, None)),
        Opened::GeometryOnly { doc, reason } => Ok((doc, Some(reason))),
    }
}

fn regen_json(path: &Path) -> Result<String, String> {
    let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let (doc, notice) = load_document(path)?;
    let eval = evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())
        .map_err(|e| fail(&e))?;
    let mut report = serde_json::to_value(build_regen_report(path, &eval)).map_err(|e| fail(&e))?;
    if let Some(reason) = notice {
        report["history_notice"] = serde_json::Value::from(reason);
    }
    serde_json::to_string(&report).map_err(|e| fail(&e))
}

/// Regenerates the part at `path` and returns the same fields as `calibr regen --json`.
#[pyfunction]
fn regen<'py>(py: Python<'py>, path: &str) -> PyResult<Bound<'py, PyAny>> {
    let text = py
        .detach(|| regen_json(Path::new(path)))
        .map_err(PyValueError::new_err)?;
    py.import("json")?.call_method1("loads", (text,))
}

fn refuse_unchecked_or_struck_stock(program: &CamProgram) -> Result<(), String> {
    let unchecked = |why: &str| Err(format!("rapids into stock not checked: {why}"));
    let operations = &program.operations;
    if operations.iter().any(|op| op.plane != MachiningPlane::Xy) {
        return unchecked("the dexel simulation covers G17 XY operations only");
    }
    let vertical = |a: [f64; 3]| a[0].abs() <= 1e-9 && a[1].abs() <= 1e-9 && a[2] > 0.0;
    let mut moves = operations.iter().flat_map(|op| &op.moves);
    if !moves.all(|mv| vertical(mv.axis())) {
        return unchecked("the program has tilted tool axis moves");
    }
    let (min, max) = program.stock.bounds_mm().map_err(|e| e.to_string())?;
    let rapids = check_program_rapids(&program.stock, operations, gate_resolution_mm(min, max))
        .map_err(|e| e.to_string())?;
    if !rapids.hits.is_empty() {
        return Err(rapid_refusal_lines(&rapids.hits).join("; "));
    }
    if rapids.unchecked {
        return unchecked("a rapid could not be judged");
    }
    Ok(())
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
    if !lint.passed {
        return Err(format!("safety lint failed: {}", lint.warnings.join("; ")));
    }
    refuse_unchecked_or_struck_stock(&program)?;
    let gcode = add_header_note(
        &gcode,
        base,
        "NOT CHECKED: gouge, collision, uncut material, flute length",
    );
    Ok(serde_json::json!({ "gcode": gcode, "lint": lint }).to_string())
}

/// Returns G-code and lint report; raises on a failed lint, on rapids into stock or ones it cannot check, not flute length.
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

fn loads<'py>(py: Python<'py>, text: Result<String, String>) -> PyResult<Bound<'py, PyAny>> {
    let text = text.map_err(PyValueError::new_err)?;
    py.import("json")?.call_method1("loads", (text,))
}

/// Lists the reference point and radius of each face that a dimension can anchor to.
#[pyfunction]
fn face_points<'py>(py: Python<'py>, path: &str) -> PyResult<Bound<'py, PyAny>> {
    let text = py.detach(|| dimensions::face_points(Path::new(path)));
    loads(py, text)
}

/// Returns the anchor of the only face whose reference point is within `tol_mm` of `point`.
#[pyfunction]
fn anchor_at<'py>(
    py: Python<'py>,
    path: &str,
    point: [f64; 3],
    tol_mm: f64,
) -> PyResult<Bound<'py, PyAny>> {
    let text = py.detach(|| dimensions::anchor_at(Path::new(path), point, tol_mm));
    loads(py, text)
}

/// Returns the sheet point of each anchor in an orthographic view, or a dangling-anchor error.
#[pyfunction]
fn resolve_anchors<'py>(
    py: Python<'py>,
    path: &str,
    view: &str,
    origin_mm: [f64; 2],
    scale: f64,
    anchors: &Bound<'py, PyList>,
) -> PyResult<Bound<'py, PyAny>> {
    let anchors: String = py
        .import("json")?
        .call_method1("dumps", (anchors,))?
        .extract()?;
    let text = py
        .detach(|| dimensions::resolve_anchors(Path::new(path), view, origin_mm, scale, &anchors));
    loads(py, text)
}

/// Returns speed and feed from the caller's table rows, or `None` when no row matches.
#[pyfunction]
#[pyo3(signature = (rows, tool, flutes, material, max_rpm=None))]
fn advise<'py>(
    py: Python<'py>,
    rows: &Bound<'py, PyList>,
    tool: &Bound<'py, PyDict>,
    flutes: u32,
    material: &str,
    max_rpm: Option<f64>,
) -> PyResult<Bound<'py, PyAny>> {
    let json = py.import("json")?;
    let rows: String = json.call_method1("dumps", (rows,))?.extract()?;
    let tool: String = json.call_method1("dumps", (tool,))?.extract()?;
    let text = py.detach(|| cam::advice_json(&rows, &tool, flutes, material, max_rpm));
    loads(py, text)
}

/// Runs the safety gates on `program` and returns its setup sheet.
#[pyfunction]
#[pyo3(signature = (program, positions, triangles, *, dialect, min_rapid_z_mm, gouge_tol_mm, collision_tol_mm, dexel_resolution_mm))]
#[allow(clippy::too_many_arguments)]
fn setup_sheet<'py>(
    py: Python<'py>,
    program: &Bound<'py, PyDict>,
    positions: Vec<[f64; 3]>,
    triangles: Vec<[usize; 3]>,
    dialect: &str,
    min_rapid_z_mm: f64,
    gouge_tol_mm: f64,
    collision_tol_mm: f64,
    dexel_resolution_mm: f64,
) -> PyResult<Bound<'py, PyAny>> {
    let json = py.import("json")?;
    let program: String = json.call_method1("dumps", (program,))?.extract()?;
    let gates = cam::GateNumbers {
        dialect,
        min_rapid_z_mm,
        gouge_tol_mm,
        collision_tol_mm,
        dexel_resolution_mm,
    };
    let text = py.detach(|| cam::setup_sheet_json(&program, positions, triangles, &gates));
    loads(py, text)
}

/// The `calibr_py` Python module.
#[pymodule]
fn calibr_py(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(regen, module)?)?;
    module.add_function(wrap_pyfunction!(advise, module)?)?;
    module.add_function(wrap_pyfunction!(setup_sheet, module)?)?;
    module.add_function(wrap_pyfunction!(post, module)?)?;
    module.add_function(wrap_pyfunction!(tool_library, module)?)?;
    module.add_function(wrap_pyfunction!(face_points, module)?)?;
    module.add_function(wrap_pyfunction!(anchor_at, module)?)?;
    module.add_function(wrap_pyfunction!(resolve_anchors, module)?)
}

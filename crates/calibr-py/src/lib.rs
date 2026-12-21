//! Python binding for Calibr.

use std::collections::BTreeMap;
use std::path::Path;

use calibr::features::{EvaluatorConfig, evaluate_document};
use calibr::model::CstDocument;
use calibr::regen::build_regen_report;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;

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

/// The `calibr_py` Python module.
#[pymodule]
fn calibr_py(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.add_function(wrap_pyfunction!(regen, module)?)
}

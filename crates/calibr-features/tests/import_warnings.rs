//! Warnings from importing a STEP body travel with the evaluation.

use std::collections::BTreeMap;

use calibr_features::{
    EvaluatorConfig, Opened, PartEvaluation, evaluate_document, evaluate_document_with_store,
    open_step, save_step,
};
use calibr_model::{CstDocument, ModelStore};

const OPEN_FACE: &str = include_str!("../../calibr-step/tests/fixtures/open_face.step");
const BOX_AND_FACE: &str = include_str!("../../calibr-step/tests/fixtures/box_and_open_face.step");

fn document(step: &str) -> Result<CstDocument, Box<dyn std::error::Error>> {
    match open_step(step)? {
        Opened::History(doc) | Opened::GeometryOnly { doc, .. } => Ok(doc),
    }
}

fn evaluate(doc: &CstDocument) -> Result<PartEvaluation, Box<dyn std::error::Error>> {
    Ok(evaluate_document(
        doc,
        None,
        &BTreeMap::new(),
        &EvaluatorConfig::default(),
    )?)
}

fn mentions_open_shell(warnings: &[String]) -> bool {
    warnings.iter().any(|w| w.contains("open/unclosed shell"))
}

#[test]
fn an_unclosed_shell_import_warns_in_the_evaluation() -> Result<(), Box<dyn std::error::Error>> {
    let eval = evaluate(&document(OPEN_FACE)?)?;
    assert!(
        mentions_open_shell(&eval.warnings),
        "warnings: {:?}",
        eval.warnings
    );
    Ok(())
}

#[test]
fn a_warm_cache_keeps_the_import_warning() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("calibr-import-warn-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let store = ModelStore::open(dir.join("cache.redb"))?;
    let doc = document(BOX_AND_FACE)?;
    let cfg = EvaluatorConfig::default();
    let (cold, _) = evaluate_document_with_store(&doc, None, &BTreeMap::new(), &store, &cfg)?;
    let (warm, stats) = evaluate_document_with_store(&doc, None, &BTreeMap::new(), &store, &cfg)?;
    assert_eq!(stats.cache_hits, 1);
    assert!(mentions_open_shell(&warm.warnings), "{:?}", warm.warnings);
    assert_eq!(cold.warnings, warm.warnings);
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn a_file_with_warnings_saves_and_regenerates_the_same_geometry()
-> Result<(), Box<dyn std::error::Error>> {
    let doc = document(BOX_AND_FACE)?;
    let first = evaluate(&doc)?;
    let saved = save_step(&doc, "part")?;
    assert!(saved.warning.is_none());
    let again = evaluate(&document(&saved.text)?)?;
    assert_eq!(first.digest, again.digest);
    let shape = |eval: &PartEvaluation| {
        eval.bodies
            .values()
            .map(|b| (b.solid.topology_counts(), b.open_shell.is_some()))
            .collect::<Vec<_>>()
    };
    assert_eq!(shape(&first), shape(&again));
    assert_eq!(shape(&first), [((8, 12, 6), false), ((4, 4, 1), true)]);
    Ok(())
}

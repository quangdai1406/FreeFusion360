//! Volume warnings in mass and diff results.

use std::error::Error;

use calibr_ai::{McpServer, diff_documents};
use calibr_features::{EvaluatorConfig, NOT_RELIABLE};
use calibr_model::CstDocument;
use serde_json::{Value, json};

const BOX: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"B1\"\nfeature 1 box \"F1\" body=1 {\n    origin = [0 mm, 0 mm, 0 mm]\n    width = 10 mm\n    depth = 10 mm\n    height = 10 mm\n}\n";
const SHELLED: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"B1\"\nfeature 1 cylinder \"F1\" body=1 {\n    radius = 5 mm\n    height = 10 mm\n}\nfeature 2 shell \"F2\" body=1 deps=1 {\n    thickness = 1 mm\n}\n";

fn mass_report(text: &str) -> Result<Value, Box<dyn Error>> {
    let mut server = McpServer::new(CstDocument::parse(text)?, EvaluatorConfig::default());
    Ok(server.call_tool("compute_mass", json!({}))?)
}

#[test]
fn mass_results_warn_only_for_flagged_bodies() -> Result<(), Box<dyn Error>> {
    let good = mass_report(BOX)?;
    assert!(!good.to_string().contains("volume_warning"));
    let bad = mass_report(SHELLED)?;
    for value in [&bad["bodies"][0]["mass"], &bad["combined_mass"]] {
        assert_eq!(value["volume_warning"]["label"], NOT_RELIABLE);
        assert!(value["volume_mm3"].as_f64().is_some_and(|v| v < 120.0));
        assert!(
            value["volume_warning"]["mesh_volume_mm3"]
                .as_f64()
                .is_some_and(|v| v > 380.0)
        );
    }
    Ok(())
}

#[test]
fn diffs_from_or_to_a_flagged_body_warn() -> Result<(), Box<dyn Error>> {
    let cfg = EvaluatorConfig::default();
    let good = CstDocument::parse(BOX)?;
    let bad = CstDocument::parse(SHELLED)?;
    for (old, new) in [(&good, &bad), (&bad, &good)] {
        let diff = diff_documents(old, new, None, &cfg)?;
        assert!(diff.summary.volume_warning.is_some());
        assert!(diff.bodies.iter().all(|b| b.volume_warning.is_some()));
    }
    assert!(
        diff_documents(&good, &good, None, &cfg)?
            .summary
            .volume_warning
            .is_none()
    );
    Ok(())
}

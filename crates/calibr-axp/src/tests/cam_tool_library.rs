use super::support::*;
use calibr::features::{EvaluatorConfig, evaluate_document};
use serde_json::{Value, json};
use std::collections::BTreeMap;
const LIBRARY: &str = "format_version = 1

[tool 3]
kind = FlatEndMill
diameter_mm = 4
flute_length_mm = 30
corner_radius_mm = 0
shank_diameter_mm = 4
stickout_mm = 40
holder_diameter_mm = 20
rpm = 9000
feed_mm_min = 700
plunge_mm_min = 250
";

async fn run(arguments: Value) -> Result<Option<String>, Box<dyn std::error::Error>> {
    run_with_library(LIBRARY, arguments).await
}

async fn run_with_library(
    library: &str,
    arguments: Value,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let host = CalibrAxpHost::new(CstDocument::parse(SAMPLE_BOX_DOC)?, None)?;
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("shop.calibr-tools"), library)?;
    let (sid, _token) = host
        .open_ai_session(dir.path(), EnforcementTier::DevNone, None)
        .await?;
    let job = host
        .run_tool(
            &sid,
            "calibr.cam.generate",
            arguments,
            false,
            None,
            Some(20_000),
        )
        .await;
    let out = dir.path().join("out.nc");
    if job.is_ok() && out.is_file() {
        return Ok(Some(std::fs::read_to_string(out)?));
    }
    Ok(None)
}

fn tool_changes(code: &str) -> Vec<&str> {
    code.lines().filter(|line| line.ends_with(" M06")).collect()
}

#[tokio::test]
async fn cam_generate_accepts_tool_id_from_library() -> TestResult {
    let code = run(json!({
        "tool_library_path": "shop.calibr-tools",
        "tool_id": 3,
        "path": "out.nc"
    }))
    .await?
    .ok_or("no G-code")?;
    let changes = tool_changes(&code);
    assert_eq!(changes.first(), Some(&"T03 M06"), "{changes:?}");
    assert!(code.contains("S9000 M03"));
    assert!(changes.iter().all(|line| *line == "T03 M06"), "{changes:?}");
    Ok(())
}

#[tokio::test]
async fn cam_generate_with_library_refuses_a_default_tool_number() -> TestResult {
    let library = format!(
        "{LIBRARY}\n[tool 1]\nkind = FlatEndMill\ndiameter_mm = 6\nflute_length_mm = 20\ncorner_radius_mm = 0\nshank_diameter_mm = 6\nstickout_mm = 30\nholder_diameter_mm = 20\nrpm = 12000\nfeed_mm_min = 800\nplunge_mm_min = 280\n"
    );
    let code = run_with_library(
        &library,
        json!({ "tool_library_path": "shop.calibr-tools", "path": "out.nc" }),
    )
    .await?;
    assert!(code.is_none(), "{code:?}");
    Ok(())
}

#[tokio::test]
async fn cam_generate_without_library_keeps_old_behavior() -> TestResult {
    let code = run(json!({ "path": "out.nc" })).await?.ok_or("no G-code")?;
    let changes = tool_changes(&code);
    assert_eq!(changes.first(), Some(&"T01 M06"), "{changes:?}");
    Ok(())
}

#[tokio::test]
async fn cam_generate_rejects_conflicting_tool_arguments() -> TestResult {
    let library = "shop.calibr-tools";
    for arguments in [
        json!({ "tool_id": 3, "path": "out.nc" }),
        json!({ "tool_library_path": library, "tool_id": 9, "path": "out.nc" }),
        json!({ "tool_library_path": library, "tool_id": 3, "tool_diameter_mm": 6.0, "path": "out.nc" }),
        json!({ "tool_library_path": library, "tool_id": 3, "feed_mm_min": 500.0, "path": "out.nc" }),
    ] {
        assert!(run(arguments.clone()).await?.is_none(), "{arguments}");
    }
    Ok(())
}

const SLOT_DOC: &str = "calibr 1
units mm
lifecycle in_work

body 1 \"P\"

feature 1 box \"b\" body=1 {
    width = 40 mm
    depth = 40 mm
    height = 10 mm
}

feature 2 cut \"c\" body=1 deps=1 {
    plane = xy
    origin_uv = [10 mm, 10 mm]
    width = 6 mm
    height = 6 mm
    distance = 10 mm
}
";

#[test]
fn cam_reports_an_operation_it_could_not_generate() -> TestResult {
    let doc = CstDocument::parse(SLOT_DOC)?;
    let eval = evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())?;

    let small = cam_refusal(&eval, 2.0, 3.0, 800.0)?;
    assert!(!small.contains("skipped"), "{small}");

    let large = cam_refusal(&eval, 20.0, 3.0, 800.0)?;
    assert_eq!(large.matches("skipped ").count(), 1, "{large}");
    assert!(
        large.contains("skipped 2.5D Adaptive Pocket 1 ("),
        "{large}"
    );
    Ok(())
}

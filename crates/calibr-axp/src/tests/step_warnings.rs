use super::support::*;

const OPEN_FACE: &str = include_str!("../../../calibr-step/tests/fixtures/open_face.step");
const BOX_AND_FACE: &str =
    include_str!("../../../calibr-step/tests/fixtures/box_and_open_face.step");
const PUCK: &str = include_str!("../../../calibr-step/tests/fixtures/seamless_rounded_puck.step");
const TWO_BOXES: &str = include_str!("../../../calibr-step/tests/fixtures/two_boxes.step");

async fn import(step: &str) -> Result<(Value, String, String), Box<dyn std::error::Error>> {
    let host = CalibrAxpHost::new(CstDocument::parse(SAMPLE_BOX_DOC)?, None)?;
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("part.step"), step)?;
    let (sid, _) = host
        .open_ai_session(dir.path(), EnforcementTier::DevNone, None)
        .await?;
    let before = host.current_cst_source().await;
    let reply = host
        .run_tool(
            &sid,
            "calibr.io.import",
            json!({ "path": "part.step" }),
            false,
            None,
            Some(20_000),
        )
        .await?;
    let out = match reply.status {
        Some(JobStatusProto::Exited { code: 0 }) => reply.result.ok_or("no import result")?,
        other => json!({ "failed": format!("{other:?}") }),
    };
    Ok((out, before, host.current_cst_source().await))
}

fn mentions_open_shell(out: &Value) -> bool {
    out["warnings"].to_string().contains("open/unclosed shell")
}

#[tokio::test]
async fn headless_import_returns_the_warning() -> TestResult {
    let (out, _, _) = import(BOX_AND_FACE).await?;
    assert!(mentions_open_shell(&out), "{out}");
    Ok(())
}

#[tokio::test]
async fn headless_import_of_a_surface_only_file_returns_the_warning() -> TestResult {
    let (out, _, _) = import(OPEN_FACE).await?;
    assert!(mentions_open_shell(&out), "{out}");
    assert_eq!(out["imported_bodies"], json!(1), "{out}");
    Ok(())
}

#[tokio::test]
async fn headless_import_counts_the_evaluated_bodies() -> TestResult {
    let (out, _, _) = import(BOX_AND_FACE).await?;
    assert_eq!(out["imported_bodies"], json!(2), "{out}");
    Ok(())
}

#[tokio::test]
async fn a_clean_single_solid_import_has_no_warning_field() -> TestResult {
    let (out, _, _) = import(PUCK).await?;
    assert_eq!(out["imported_bodies"], json!(1), "{out}");
    assert!(out.get("warnings").is_none(), "{out}");
    Ok(())
}

#[tokio::test]
async fn two_solids_fail_import_and_keep_the_document() -> TestResult {
    let (out, before, after) = import(TWO_BOXES).await?;
    assert!(out["failed"].to_string().contains("closed solids"), "{out}");
    assert_eq!(before, after);
    Ok(())
}

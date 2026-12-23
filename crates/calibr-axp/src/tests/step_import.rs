use super::support::*;
use crate::workflows::parse_import_file_to_cst;

fn step_text_of_box() -> Result<String, Box<dyn std::error::Error>> {
    let doc = CstDocument::parse(SAMPLE_BOX_DOC)?;
    Ok(calibr::features::save_step(&doc, "part")?.text)
}

fn without_history_comment(text: &str) -> String {
    text.lines()
        .filter(|line| !line.contains("CALIBR1"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[tokio::test]
async fn import_of_a_step_file_keeps_its_calibr_history() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("part.step");
    std::fs::write(&path, step_text_of_box()?)?;

    let imported = parse_import_file_to_cst(&path).await?;

    assert_eq!(imported.ext, "step");
    assert!(imported.notice.is_none());
    assert_eq!(CstDocument::parse(&imported.cst)?.features().len(), 1);
    assert!(imported.cst.contains("\"Base\""));
    Ok(())
}

#[tokio::test]
async fn import_of_a_step_file_without_history_reports_the_reason() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("part.stp");
    std::fs::write(&path, without_history_comment(&step_text_of_box()?))?;

    let imported = parse_import_file_to_cst(&path).await?;

    assert_eq!(imported.ext, "stp");
    assert_eq!(
        imported.notice.as_deref(),
        Some("no Calibr history in this file")
    );
    assert_eq!(imported.imported_bodies, 1);
    assert_eq!(CstDocument::parse(&imported.cst)?.features().len(), 1);
    Ok(())
}

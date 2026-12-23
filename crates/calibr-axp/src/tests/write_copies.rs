use super::support::*;

#[tokio::test]
async fn export_over_a_different_step_file_keeps_a_copy_of_it() -> TestResult {
    let host = CalibrAxpHost::new(CstDocument::parse(SAMPLE_BOX_DOC)?, None)?;
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("part.step"), "old step text\n")?;
    let (sid, _token) = host
        .open_ai_session(dir.path(), EnforcementTier::DevNone, None)
        .await?;

    let exp = host
        .run_tool(
            &sid,
            "calibr.io.export",
            json!({ "format": "step", "path": "part.step", "body_id": 1 }),
            false,
            None,
            Some(10_000),
        )
        .await?;
    assert_eq!(exp.status, Some(JobStatusProto::Exited { code: 0 }));
    assert!(std::fs::read_to_string(dir.path().join("part.step"))?.starts_with("ISO-10303-21;"));

    let mut copies = Vec::new();
    for entry in std::fs::read_dir(dir.path())? {
        let path = entry?.path();
        if path.file_name() != Some(std::ffi::OsStr::new("part.step"))
            && std::fs::read_to_string(&path).ok().as_deref() == Some("old step text\n")
        {
            copies.push(path);
        }
    }
    assert_eq!(copies.len(), 1, "expected one copy of the replaced file");
    Ok(())
}

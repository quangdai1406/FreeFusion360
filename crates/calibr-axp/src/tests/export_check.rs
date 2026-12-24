use super::support::*;

const BAD_DOC: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Bad\"\n\
feature 1 cylinder \"F1\" body=1 {\n    radius = 5 mm\n    height = 10 mm\n}\n\
feature 2 shell \"F2\" body=1 deps=1 {\n    thickness = 1 mm\n}\n";

#[tokio::test]
async fn export_of_a_mismatched_body_writes_only_when_allowed() -> TestResult {
    let host = CalibrAxpHost::new(CstDocument::parse(BAD_DOC)?, None)?;
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("part.stl"), "old")?;
    let (sid, _token) = host
        .open_ai_session(dir.path(), EnforcementTier::DevNone, None)
        .await?;

    for (format, path) in [
        ("stl", "part.stl"),
        ("obj", "new/part.obj"),
        ("3mf", "part.3mf"),
    ] {
        let stopped = host
            .run_tool(
                &sid,
                "calibr.io.export",
                json!({ "format": format, "path": path }),
                false,
                None,
                Some(20_000),
            )
            .await;
        let text = match stopped {
            Ok(response) => format!("{response:?}"),
            Err(err) => err.to_string(),
        };
        assert!(text.contains("Bad: volumes differ by "), "{text}");
    }
    assert_eq!(std::fs::read(dir.path().join("part.stl"))?, b"old");
    assert!(!dir.path().join("new").exists());
    assert!(!dir.path().join("part.3mf").exists());

    let done = host
        .run_tool(
            &sid,
            "calibr.io.export",
            json!({ "format": "stl", "path": "part.stl", "allow_volume_mismatch": true }),
            false,
            None,
            Some(20_000),
        )
        .await?;
    let result = done.result.ok_or("missing export result")?;
    assert_eq!(result["volume_mismatch"][0]["body"], json!("Bad"));
    assert!(std::fs::read(dir.path().join("part.stl"))?.len() > 84);
    Ok(())
}

#[tokio::test]
async fn export_without_geometry_keeps_the_target() -> TestResult {
    let blank = "calibr 1\nunits mm\nlifecycle in_work\n";
    let host = CalibrAxpHost::new(CstDocument::parse(blank)?, None)?;
    let dir = tempfile::tempdir()?;
    let (sid, _token) = host
        .open_ai_session(dir.path(), EnforcementTier::DevNone, None)
        .await?;
    for format in ["stl", "obj", "3mf", "step"] {
        let path = format!("part.{format}");
        std::fs::write(dir.path().join(&path), "old")?;
        let stopped = host
            .run_tool(
                &sid,
                "calibr.io.export",
                json!({ "format": format, "path": path }),
                false,
                None,
                Some(20_000),
            )
            .await;
        let text = match stopped {
            Ok(response) => format!("{response:?}"),
            Err(err) => err.to_string(),
        };
        assert!(text.contains("no evaluated 3D bodies"), "{text}");
        assert_eq!(std::fs::read(dir.path().join(&path))?, b"old");
    }
    Ok(())
}

#[tokio::test]
async fn a_suppressed_or_blank_host_draws_and_exports_nothing() -> TestResult {
    let blank = "calibr 1\nunits mm\nlifecycle in_work\n";
    let suppressed = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"A\"\n\
feature 1 box \"F1\" body=1 suppressed {\n    width = 5 mm\n    depth = 5 mm\n    height = 5 mm\n}\n";
    for doc in [blank, suppressed] {
        let host = CalibrAxpHost::new(CstDocument::parse(doc)?, None)?;
        let dir = tempfile::tempdir()?;
        let (sid, _token) = host
            .open_ai_session(dir.path(), EnforcementTier::DevNone, None)
            .await?;
        for (tool, path, args) in [
            (
                "calibr.io.export",
                "part.stl",
                json!({ "format": "stl", "path": "part.stl" }),
            ),
            (
                "calibr.io.export",
                "part.step",
                json!({ "format": "step", "path": "part.step" }),
            ),
            (
                "calibr.drawing.generate",
                "part.svg",
                json!({ "format": "svg", "path": "part.svg" }),
            ),
            (
                "calibr.review.tooling",
                "part.stp",
                json!({ "export_step": true }),
            ),
        ] {
            std::fs::write(dir.path().join(path), "old")?;
            let stopped = host
                .run_tool(&sid, tool, args, false, None, Some(20_000))
                .await;
            let text = match stopped {
                Ok(response) => format!("{response:?}"),
                Err(err) => err.to_string(),
            };
            assert!(
                text.contains("no evaluated")
                    || text.contains("no geometry")
                    || text.contains("no bod"),
                "{tool}: {text}"
            );
            assert!(!text.contains("artifact_id"), "{tool}: {text}");
            assert_eq!(std::fs::read(dir.path().join(path))?, b"old", "{tool}");
        }
    }
    Ok(())
}

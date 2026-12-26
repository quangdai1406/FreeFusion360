//! CAM generation writes nothing unless every safety gate passes.

use super::support::*;
use calibr::features::{EvaluatorConfig, PartEvaluation, evaluate_document};

const OLD: &str = "(OLD PROGRAM)\n";
const HEAD: &str = "calibr 1\nunits mm\nlifecycle in_work\n\nbody 1 \"P\"\n\n";
const PLATE: &str =
    "feature 1 box \"b\" body=1 {\n    width = 60 mm\n    depth = 40 mm\n    height = 10 mm\n}\n";
const POCKET: &str = "feature 2 cut \"c\" body=1 deps=1 {\n    plane = \"xy@5 mm\"\n    origin_uv = [10 mm, 10 mm]\n    width = 20 mm\n    height = 20 mm\n    distance = 5 mm\n}\n";

fn evaluate(body: &str) -> Result<PartEvaluation, Box<dyn std::error::Error>> {
    let doc = CstDocument::parse(body)?;
    Ok(evaluate_document(
        &doc,
        None,
        &BTreeMap::new(),
        &EvaluatorConfig::default(),
    )?)
}

fn refusal(body: &str) -> Result<String, Box<dyn std::error::Error>> {
    match crate::compute_cam_for_eval(&evaluate(body)?, None, None, None, None) {
        Ok(data) => Err(format!("generated: {data}").into()),
        Err(err) => Ok(err.to_string()),
    }
}

async fn call(
    doc: &str,
    existing: Option<&str>,
    arguments: Value,
) -> Result<(String, Vec<String>), Box<dyn std::error::Error>> {
    let host = CalibrAxpHost::new(CstDocument::parse(doc)?, None)?;
    let dir = tempfile::tempdir()?;
    if let Some(text) = existing {
        std::fs::write(dir.path().join("out.nc"), text)?;
    }
    let (sid, _token) = host
        .open_ai_session(dir.path(), EnforcementTier::DevNone, None)
        .await?;
    let reply = host
        .run_tool(
            &sid,
            "calibr.cam.generate",
            arguments,
            false,
            None,
            Some(60_000),
        )
        .await;
    let text = match reply {
        Ok(job) => serde_json::to_string(&job)?,
        Err(err) => err.to_string(),
    };
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir.path())? {
        let path = entry?.path();
        if path.is_file() {
            files.push(std::fs::read_to_string(path)?);
        }
    }
    Ok((text, files))
}

fn assert_gate_refusal(reply: &str) {
    assert!(reply.contains("safety gates failed"), "{reply}");
    assert!(reply.contains("G-code lint"), "{reply}");
    assert!(!reply.contains("artifact_id"), "{reply}");
}

#[tokio::test]
async fn axp_refuses_with_and_without_a_path_and_keeps_an_existing_file() -> TestResult {
    let doc = format!("{HEAD}{PLATE}{POCKET}");
    let (reply, files) = call(&doc, None, json!({ "path": "out.nc" })).await?;
    assert_gate_refusal(&reply);
    assert_eq!(files, Vec::<String>::new());

    let (reply, files) = call(&doc, None, json!({})).await?;
    assert_gate_refusal(&reply);
    assert_eq!(files, Vec::<String>::new());

    let (reply, files) = call(&doc, Some(OLD), json!({ "path": "out.nc" })).await?;
    assert_gate_refusal(&reply);
    assert_eq!(files, [OLD]);
    Ok(())
}

#[tokio::test]
async fn axp_keeps_the_path_refusal_ahead_of_the_gates() -> TestResult {
    let doc = format!("{HEAD}{PLATE}{POCKET}");
    let (reply, files) = call(&doc, None, json!({ "path": "../out.nc" })).await?;
    assert!(!reply.contains("safety gates"), "{reply}");
    assert!(!reply.contains("artifact_id"), "{reply}");
    assert!(
        reply.contains("is outside the session workspace"),
        "{reply}"
    );
    assert_eq!(files, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_skipped_pocket_is_named_with_the_gate_result() -> TestResult {
    let wall = |id: u32, origin: [u32; 2], size: [u32; 2]| {
        let ([x, y], [w, d]) = (origin, size);
        format!(
            "feature {id} box \"w{id}\" body=1 deps={} {{\n    origin = [{x} mm, {y} mm, 5 mm]\n    width = {w} mm\n    depth = {d} mm\n    height = 5 mm\n}}\n",
            id - 1
        )
    };
    let boss = format!(
        "{HEAD}feature 1 box \"b\" body=1 {{\n    width = 40 mm\n    depth = 40 mm\n    height = 5 mm\n}}\n{}{}{}{}{}",
        wall(2, [0, 0], [40, 8]),
        wall(3, [0, 32], [40, 8]),
        wall(4, [0, 8], [8, 24]),
        wall(5, [32, 8], [8, 24]),
        wall(6, [16, 16], [8, 8])
    );
    let message = refusal(&boss)?;
    assert!(message.contains("uncut material"), "{message}");
    assert!(
        message.contains("skipped 2.5D Adaptive Pocket 1"),
        "{message}"
    );
    Ok(())
}

#[tokio::test]
async fn a_side_hole_is_refused_as_not_checked() -> TestResult {
    let hole = "feature 2 hole \"s\" body=1 deps=1 {\n    entry_point = [0 mm, 20 mm, 5 mm]\n    direction = +x\n    diameter = 4 mm\n    depth = 10 mm\n}\n";
    let (reply, files) = call(
        &format!("{HEAD}{PLATE}{hole}"),
        None,
        json!({ "path": "out.nc" }),
    )
    .await?;
    assert!(reply.contains("uncut material NOT CHECKED"), "{reply}");
    assert!(reply.contains("faces down"), "{reply}");
    assert!(!reply.contains("artifact_id"), "{reply}");
    assert_eq!(files, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_part_with_two_bodies_is_refused() -> TestResult {
    let second = "body 2 \"Q\"\nfeature 2 box \"q\" body=2 {\n    origin = [100 mm, 0 mm, 0 mm]\n    width = 10 mm\n    depth = 10 mm\n    height = 10 mm\n}\n";
    let message = refusal(&format!("{HEAD}{PLATE}{second}"))?;
    assert!(message.contains("this part has 2"), "{message}");
    Ok(())
}

#[test]
fn plain_outlines_are_written_and_report_the_uncut_result() -> TestResult {
    let dir = tempfile::tempdir()?;
    let out = dir.path().join("out.nc");
    let l_shape = "feature 1 extrude \"e\" body=1 {\n    plane = xy\n    points = [(0 mm, 0 mm), (60 mm, 0 mm), (60 mm, 20 mm), (30 mm, 20 mm), (30 mm, 40 mm), (0 mm, 40 mm)]\n    distance = 10 mm\n}\n";
    for (body, corner) in [(PLATE, false), (l_shape, true)] {
        std::fs::write(&out, OLD)?;
        let eval = evaluate(&format!("{HEAD}{body}"))?;
        let data = crate::compute_cam_for_eval(&eval, None, None, None, Some(&out))?;
        let uncut = data["uncut_material"].as_str().ok_or("no uncut result")?;
        assert!(uncut.starts_with("PASSED"), "{uncut}");
        assert_eq!(uncut.contains("inside corners"), corner, "{uncut}");
        assert_eq!(std::fs::metadata(&out)?.len(), data["byte_len"]);
    }
    Ok(())
}

#[test]
fn a_pocket_that_passes_every_gate_is_still_refused() -> TestResult {
    let shallow = POCKET
        .replace("xy@5 mm", "xy@9 mm")
        .replace("distance = 5 mm", "distance = 1 mm");
    let message = refusal(&format!("{HEAD}{PLATE}{shallow}"))?;
    assert!(
        message.starts_with("invalid parameter: CAM refused, nothing written: parts with pockets"),
        "{message}"
    );
    Ok(())
}

#[tokio::test]
async fn curved_outlines_are_refused_and_an_existing_file_is_untouched() -> TestResult {
    let cylinder = |radius: u32| {
        format!(
            "{HEAD}feature 1 cylinder \"c\" body=1 {{\n    radius = {radius} mm\n    height = 10 mm\n}}\n"
        )
    };
    let filleted = format!(
        "{HEAD}{PLATE}feature 2 fillet \"f\" body=1 deps=1 {{\n    radius = 3 mm\n    edges = near:[0 mm, 0 mm, 5 mm] | [60 mm, 0 mm, 5 mm] | [60 mm, 40 mm, 5 mm] | [0 mm, 40 mm, 5 mm]\n}}\n"
    );
    for doc in [cylinder(90), cylinder(20), filleted] {
        for existing in [None, Some(OLD)] {
            let (reply, files) = call(&doc, existing, json!({ "path": "out.nc" })).await?;
            assert!(reply.contains("curved face or edge"), "{reply}");
            assert!(!reply.contains("artifact_id"), "{reply}");
            assert_eq!(files, Vec::from_iter(existing));
        }
    }
    Ok(())
}

#[test]
fn a_thin_lip_beyond_the_outline_is_refused() -> TestResult {
    let lip = "feature 2 box \"t\" body=1 deps=1 {\n    origin = [59 mm, 10 mm, 0 mm]\n    width = 1.15 mm\n    depth = 10 mm\n    height = 10 mm\n}\n";
    let message = refusal(&format!("{HEAD}{PLATE}{lip}"))?;
    assert!(message.contains("extends past the outline"), "{message}");
    Ok(())
}

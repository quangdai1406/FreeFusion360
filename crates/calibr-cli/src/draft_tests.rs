//! Draft check cases C1-C5 and C8-C10 through `calibr dfm`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use calibr::features::EvaluatorConfig;
use calibr::sim::{DfmConfig, DfmFindingKind, design_advice};

use crate::commands::{evaluate, read_and_parse};
use crate::engineering::{CliBackend, cmd_dfm};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Found = BTreeSet<(String, String, i64)>;

const BOX20: &str =
    "feature 1 box \"B\" body=1 {\n width = 20 mm\n depth = 20 mm\n height = 20 mm\n}\n";

fn drafted(deg: &str) -> String {
    format!(
        "feature 1 extrude \"E\" body=1 {{\n width = 40 mm\n height = 40 mm\n distance = 20 mm\n draft_deg = {deg}\n}}\n"
    )
}

fn cylinder(radius: u32) -> String {
    format!(
        "feature 1 cylinder \"C\" body=1 {{\n plane = xz\n radius = {radius} mm\n height = 40 mm\n}}\n"
    )
}

fn part(name: &str, features: &str) -> Result<std::path::PathBuf, std::io::Error> {
    let path =
        std::env::temp_dir().join(format!("calibr-draft-{name}-{}.calibr", std::process::id()));
    fs::write(
        &path,
        format!("calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"P\"\n{features}"),
    )?;
    Ok(path)
}

fn key(face: String, kind: &str, measured: f64) -> (String, String, i64) {
    (face, kind.to_string(), (measured * 100.0).round() as i64)
}

fn dfm(name: &str, features: &str, limit: f64) -> Result<Found, Box<dyn std::error::Error>> {
    let path = part(name, features)?;
    let out = cmd_dfm(&path, None, Some(limit), None, CliBackend::Cpu, true)?;
    fs::remove_file(&path)?;
    let json: serde_json::Value = serde_json::from_str(&out)?;
    let mut found = Found::new();
    for finding in json["bodies"][0]["findings"]
        .as_array()
        .ok_or("no findings array")?
    {
        let kind = finding["kind"].as_str().ok_or("kind")?;
        if kind == "insufficient_draft" || kind == "undercut_tool_access" {
            found.insert(key(
                finding["face"].as_str().ok_or("face")?.to_string(),
                kind,
                finding["measured"].as_f64().ok_or("measured")?,
            ));
        }
    }
    Ok(found)
}

fn values(found: &Found, kind: &str) -> Vec<i64> {
    found.iter().filter(|f| f.1 == kind).map(|f| f.2).collect()
}

const LOW: &str = "insufficient_draft";
const UNDER: &str = "undercut_tool_access";

#[test]
fn c1_c2_below_limit_flags_only_walls() -> TestResult {
    assert!(dfm("c1a", &drafted("3"), 3.0)?.is_empty());
    for limit in [3.01, 5.0] {
        let found = dfm("c1b", &drafted("3"), limit)?;
        assert_eq!(values(&found, LOW), vec![300; 4]);
        assert!(values(&found, UNDER).is_empty());
    }
    let found = dfm("c2a", BOX20, 1.0)?;
    assert_eq!(values(&found, LOW), vec![0; 4]);
    assert!(values(&found, UNDER).is_empty());
    assert!(dfm("c2b", BOX20, 0.0)?.is_empty());
    Ok(())
}

#[test]
fn c3_c4_negative_draft_is_undercut_and_below_limit() -> TestResult {
    for limit in [0.0, 1.0, 5.0] {
        let found = dfm("c3", &drafted("-3"), limit)?;
        assert_eq!(values(&found, UNDER), vec![-300; 4]);
        assert_eq!(values(&found, LOW), vec![-300; 4]);
    }
    for limit in [0.0, 0.01] {
        let found = dfm("c4", &drafted("-0.05"), limit)?;
        assert_eq!(values(&found, UNDER), vec![-5; 4]);
    }
    Ok(())
}

#[test]
fn c5_curved_face_is_below_limit_and_undercut() -> TestResult {
    for (radius, limit) in [(100, 1.0), (10, 3.0)] {
        let found = dfm("c5", &cylinder(radius), limit)?;
        assert_eq!(values(&found, LOW), vec![0; 3]);
        assert_eq!(values(&found, UNDER), vec![-9000]);
        let curved = found.iter().find(|f| f.1 == UNDER).ok_or("no undercut")?;
        assert!(found.contains(&(curved.0.clone(), LOW.to_string(), 0)));
    }
    Ok(())
}

#[test]
fn c8_reversed_and_scaled_pull() -> TestResult {
    let path = part("c8", &drafted("3"))?;
    let doc = read_and_parse(&path)?;
    fs::remove_file(&path)?;
    let eval = evaluate(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())?;
    let body = eval.bodies.values().next().ok_or("no body")?;
    let advice = |pull_direction| {
        let cfg = DfmConfig {
            pull_direction,
            ..DfmConfig::default()
        };
        design_advice(&body.solid.model, body.solid.solid, &cfg)
    };
    let reversed = advice([0.0, 0.0, -1.0])?;
    let under: Vec<_> = reversed
        .iter()
        .filter(|f| f.kind == DfmFindingKind::UndercutToolAccess)
        .collect();
    assert_eq!(under.len(), 4);
    assert!(under.iter().all(|f| (f.measured + 3.0).abs() < 0.01));
    assert_eq!(advice([0.0, 0.0, 5.0])?, advice([0.0, 0.0, 1.0])?);

    for pull in [
        [0.0, 0.0, 0.0],
        [f64::NAN, 0.0, 1.0],
        [f64::INFINITY, 0.0, 0.0],
    ] {
        assert!(matches!(
            advice(pull),
            Err(calibr::sim::SimError::InvalidParameter(_))
        ));
    }
    for min_draft_deg in [-1.0, f64::NAN, 90.0] {
        let cfg = DfmConfig {
            min_draft_deg,
            ..DfmConfig::default()
        };
        assert!(matches!(
            design_advice(&body.solid.model, body.solid.solid, &cfg),
            Err(calibr::sim::SimError::InvalidParameter(_))
        ));
    }
    Ok(())
}

#[test]
fn design_advice_matches_dfm_check() -> TestResult {
    for (features, limit) in [
        (drafted("3"), 5.0),
        (drafted("-3"), 1.0),
        (cylinder(100), 1.0),
    ] {
        let path = part("c10", &features)?;
        let doc = read_and_parse(&path)?;
        fs::remove_file(&path)?;
        let eval = evaluate(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())?;
        let body = eval.bodies.values().next().ok_or("no body")?;
        let cfg = DfmConfig {
            min_draft_deg: limit,
            ..DfmConfig::default()
        };
        let advice: Found = design_advice(&body.solid.model, body.solid.solid, &cfg)?
            .into_iter()
            .map(|f| {
                let kind = if f.kind == DfmFindingKind::InsufficientDraft {
                    LOW
                } else {
                    UNDER
                };
                key(format!("{:?}", f.face), kind, f.measured)
            })
            .collect();
        assert!(!advice.is_empty());
        assert_eq!(advice, dfm("c10b", &features, limit)?);
    }
    Ok(())
}

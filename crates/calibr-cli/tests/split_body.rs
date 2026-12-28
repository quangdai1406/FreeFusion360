//! `calibr regen` on a saved part with a `split_body` feature.

use std::path::Path;
use std::process::{Command, Output};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn regen(x: &str, threads: &str) -> Result<Output, Box<dyn std::error::Error>> {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("split_body-{}-{x}-{threads}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let part = dir.join("split.calibr");
    std::fs::write(
        &part,
        format!(
            "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Block\"\nfeature 1 box \"Base\" body=1 {{ width = 40 mm; depth = 30 mm; height = 20 mm }}\nfeature 2 split_body \"Cut\" body=1 deps=1 {{ target = 1; new_body = 2; plane_origin = [{x} mm, 0 mm, 0 mm]; plane_normal = [1, 0, 0] }}\n"
        ),
    )?;
    Ok(Command::new(env!("CARGO_BIN_EXE_calibr"))
        .arg("regen")
        .arg(&part)
        .args(["--json", "--threads", threads])
        .env("HOME", &dir)
        .output()?)
}

#[test]
fn regen_json_reports_both_bodies_with_a_stable_digest() -> TestResult {
    let mut reports = Vec::new();
    for threads in ["1", "1", "4"] {
        let out = regen("10", threads)?;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        reports.push(serde_json::from_slice::<serde_json::Value>(&out.stdout)?);
    }
    assert_eq!(reports[0]["digest"], reports[1]["digest"]);
    assert_eq!(reports[0]["digest"], reports[2]["digest"]);
    let bodies = reports[0]["bodies"].as_array().ok_or("bodies")?;
    assert_eq!(bodies.len(), 2);
    for (body, (id, volume)) in bodies.iter().zip([(1, 18000.0), (2, 6000.0)]) {
        assert_eq!(body["id"], id);
        let got = body["volume_mm3"].as_f64().ok_or("volume")?;
        assert!((got - volume).abs() < 1e-6, "{got}");
    }
    Ok(())
}

#[test]
fn regen_fails_with_the_split_refusal() -> TestResult {
    let out = regen("50", "1")?;
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("split_body refused"), "{err}");
    Ok(())
}

//! `calibr check` must not pass a document that would discard a body.

use std::process::Command;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn check_refuses_a_discarded_body() -> TestResult {
    let path = std::env::temp_dir().join(format!("calibr-body-loss-{}.calibr", std::process::id()));
    std::fs::write(
        &path,
        "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"P\"\nfeature 1 box \"B\" body=1 { width = 40 mm, depth = 40 mm, height = 10 mm }\nfeature 2 sphere \"S\" body=1 { radius = 3 mm }\n",
    )?;
    let out = Command::new(env!("CARGO_BIN_EXE_calibr"))
        .arg("check")
        .arg(&path)
        .output()?;
    std::fs::remove_file(&path)?;
    assert!(!out.status.success());
    assert!(!String::from_utf8_lossy(&out.stdout).contains("check OK"));
    assert!(String::from_utf8_lossy(&out.stderr).contains("would discard existing body 1"));
    Ok(())
}

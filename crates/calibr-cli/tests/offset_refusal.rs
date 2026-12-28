//! `calibr regen` refuses an inexact `offset_face`.

use std::process::Command;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const DOC: &str = concat!(
    "calibr 1\n",
    "units mm\n",
    "lifecycle in_work\n",
    "body 1 \"P\"\n",
    "feature 1 revolve \"R\" body=1 {\n",
    " plane = xz\n",
    " points = [[0 mm,0 mm],[5 mm,0 mm],[5 mm,10 mm],[0 mm,15 mm]]\n",
    " axis_dir = [0,0,1]\n",
    "}\n",
    "feature 2 offset_face \"O\" {\n",
    " target = \"face:1:0:side:2\"\n",
    " distance = 1 mm\n",
    "}\n"
);

#[test]
fn regen_exits_non_zero_and_names_offset_face() -> TestResult {
    let dir = std::env::temp_dir().join(format!("calibr-cli-offset-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("cone.calibr");
    std::fs::write(&path, DOC)?;
    let out = Command::new(env!("CARGO_BIN_EXE_calibr"))
        .arg("regen")
        .arg(&path)
        .output()?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let unchanged = std::fs::read_to_string(&path)? == DOC;
    std::fs::remove_file(&path)?;
    std::fs::remove_dir(&dir)?;
    assert!(!out.status.success(), "{text}");
    assert!(text.contains("OffsetFace refused"), "{text}");
    assert!(unchanged);
    Ok(())
}

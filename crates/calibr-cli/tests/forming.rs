//! `calibr forming tool`, `draft` and `thickness` through the binary.

use std::path::PathBuf;
use std::process::{Command, Output};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const PART: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Block\"\nfeature 1 box \"Base\" body=1 { width = 100 mm; depth = 60 mm; height = 40 mm }\n";
const SPLIT: &str = "feature 2 split_body \"Cut\" body=1 deps=1 { target = 1; new_body = 2; plane_origin = [40 mm, 0 mm, 0 mm]; plane_normal = [1, 0, 0] }\n";
const EMPTY: &str = "calibr 1\nunits mm\nlifecycle in_work\n";
const NOTE: &str =
    "average estimate not compared with real parts; it gives no local or minimum thickness";

const TOOL: [&str; 4] = ["--shrink-percent", "0.5", "--scale-origin", "0,0,0"];
const DRAFT: [&str; 4] = ["--min-draft-deg", "3", "--pull", "0,0,1"];
const THICKNESS: [&str; 15] = [
    "--tool-type",
    "male",
    "--sheet-thickness-mm",
    "3",
    "--frame-centre",
    "50,30,0",
    "--frame-u",
    "1,0,0",
    "--frame-v",
    "0,1,0",
    "--frame-width-mm",
    "200",
    "--frame-height-mm",
    "150",
    "--json",
];

struct Work(PathBuf);

impl Work {
    fn new(tag: &str) -> Result<Self, std::io::Error> {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("forming-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("p.calibr"), PART)?;
        std::fs::write(dir.join("two.calibr"), format!("{PART}{SPLIT}"))?;
        std::fs::write(dir.join("none.calibr"), EMPTY)?;
        Ok(Self(dir))
    }

    fn run(&self, args: &[&str]) -> Result<Output, std::io::Error> {
        Command::new(env!("CARGO_BIN_EXE_calibr"))
            .args(args)
            .current_dir(&self.0)
            .env("HOME", &self.0)
            .output()
    }

    fn ok(&self, args: &[&str]) -> Result<String, Box<dyn std::error::Error>> {
        let out = self.run(args)?;
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(String::from_utf8(out.stdout)?)
    }

    fn json(&self, args: &[&str]) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
        Ok(serde_json::from_str(&self.ok(args)?)?)
    }

    fn refused(&self, args: &[&str], expect: &str) -> TestResult {
        let out = self.run(args)?;
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{args:?} succeeded");
        assert!(out.stdout.is_empty(), "{args:?} printed a result");
        assert!(
            err.contains("error:") && err.contains(expect),
            "{args:?}: {err}"
        );
        assert!(!self.0.join("out.step").exists(), "{args:?} wrote a file");
        Ok(())
    }
}

fn cmd<'a>(sub: &'a str, files: &[&'a str], flags: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec!["forming", sub];
    args.extend_from_slice(files);
    args.extend_from_slice(flags);
    args
}

fn with<'a>(flags: &[&'a str], name: &str, value: &'a str) -> Vec<&'a str> {
    let mut flags = flags.to_vec();
    if let Some(at) = flags.iter().position(|flag| *flag == name) {
        flags[at + 1] = value;
    }
    flags
}

fn close(value: &serde_json::Value, want: f64, tol: f64) -> TestResult {
    let got = value.as_f64().ok_or("not a number")?;
    assert!((got - want).abs() <= tol, "{got} != {want}");
    Ok(())
}

#[test]
fn tool_scales_about_the_origin_given() -> TestResult {
    let work = Work::new("tool")?;
    let before = std::fs::read(work.0.join("p.calibr"))?;
    let cases = [
        ("0,0,0", [0.0, 0.0, 0.0], [100.502513, 60.301508, 40.201005]),
        (
            "50,30,0",
            [-0.251256, -0.150754, 0.0],
            [100.251256, 60.150754, 40.201005],
        ),
    ];
    for (index, (origin, min, max)) in cases.into_iter().enumerate() {
        let name = format!("tool{index}.step");
        let flags = with(&TOOL, "--scale-origin", origin);
        work.ok(&cmd("tool", &["p.calibr", &name], &flags))?;
        let mass = work.json(&["mass", &name, "--json"])?;
        assert_eq!(mass["bodies"].as_array().map(Vec::len), Some(1));
        for axis in 0..3 {
            close(&mass["combined"]["bbox_min_mm"][axis], min[axis], 1e-5)?;
            close(&mass["combined"]["bbox_max_mm"][axis], max[axis], 1e-5)?;
        }
        close(&mass["combined"]["volume_mm3"], 243_636.30, 0.1)?;
    }
    assert_eq!(std::fs::read(work.0.join("p.calibr"))?, before);
    Ok(())
}

#[test]
fn tool_keeps_both_bodies_and_a_copy_of_a_replaced_file() -> TestResult {
    let work = Work::new("two")?;
    std::fs::write(work.0.join("two.step"), "user file")?;
    work.ok(&cmd("tool", &["two.calibr", "two.step"], &TOOL))?;
    let mass = work.json(&["mass", "two.step", "--json"])?;
    assert_eq!(mass["bodies"].as_array().map(Vec::len), Some(2));
    close(&mass["combined"]["volume_mm3"], 243_636.30, 0.1)?;
    let mut kept = false;
    for entry in std::fs::read_dir(&work.0)? {
        kept |= std::fs::read(entry?.path()).is_ok_and(|bytes| bytes == b"user file");
    }
    assert!(kept);
    Ok(())
}

#[test]
fn tool_refuses_an_output_that_is_the_input_or_not_step() -> TestResult {
    let work = Work::new("same")?;
    work.ok(&cmd("tool", &["p.calibr", "in.step"], &TOOL))?;
    let before = std::fs::read(work.0.join("in.step"))?;
    work.refused(
        &cmd("tool", &["in.step", "./in.step"], &TOOL),
        "is the input file",
    )?;
    assert_eq!(std::fs::read(work.0.join("in.step"))?, before);
    work.refused(&cmd("tool", &["p.calibr", "out.stl"], &TOOL), ".step")?;
    assert!(!work.0.join("out.stl").exists());
    Ok(())
}

#[test]
fn draft_reports_the_four_walls() -> TestResult {
    let work = Work::new("draft")?;
    work.ok(&cmd("tool", &["p.calibr", "t.stp"], &TOOL))?;
    for input in ["p.calibr", "t.stp"] {
        let report = work.json(&cmd("draft", &[input, "--json"], &DRAFT))?;
        assert_eq!(report["passed"], false);
        assert_eq!(report["total_findings"], 4);
        let findings = report["bodies"][0]["findings"]
            .as_array()
            .ok_or("findings")?;
        assert_eq!(findings.len(), 4);
        for finding in findings {
            assert_eq!(finding["kind"], "insufficient_draft");
            close(&finding["measured"], 0.0, 1e-6)?;
            close(&finding["limit"], 3.0, 0.0)?;
        }
    }
    let text = work.ok(&cmd("draft", &["p.calibr"], &DRAFT))?;
    assert!(text.contains("[FAIL]"), "{text}");
    assert_eq!(text.matches("body \"Block\"").count(), 4, "{text}");
    let flags = with(&DRAFT, "--min-draft-deg", "0");
    let text = work.ok(&cmd("draft", &["p.calibr"], &flags))?;
    assert!(text.contains("[PASS]: bodies=1, findings=0"), "{text}");
    work.ok(&cmd(
        "draft",
        &["p.calibr"],
        &with(&DRAFT, "--pull", "0,0,-1"),
    ))?;
    work.ok(&cmd(
        "draft",
        &["p.calibr"],
        &with(&DRAFT, "--pull", "-1,0,0"),
    ))?;
    Ok(())
}

#[test]
fn thickness_reports_an_average_estimate() -> TestResult {
    let work = Work::new("thickness")?;
    let report = work.json(&cmd("thickness", &["p.calibr"], &THICKNESS))?;
    close(&report["average_thickness_mm"], 2.102804, 1e-6)?;
    close(&report["sheet_area_mm2"], 30000.0, 1e-6)?;
    close(&report["footprint_area_mm2"], 6000.0, 1e-6)?;
    close(&report["tool_area_mm2"], 18800.0, 1e-6)?;
    close(&report["formed_area_mm2"], 42800.0, 1e-6)?;
    assert!(report["note"].as_str().is_some_and(|n| n.contains(NOTE)));
    let text_flags: Vec<&str> = THICKNESS
        .iter()
        .copied()
        .filter(|flag| *flag != "--json")
        .collect();
    let text = work.ok(&cmd("thickness", &["p.calibr"], &text_flags))?;
    assert!(text.contains("2.102804 mm"), "{text}");
    assert!(text.contains(NOTE), "{text}");
    work.ok(&cmd("tool", &["p.calibr", "t.step"], &TOOL))?;
    let report = work.json(&cmd("thickness", &["t.step"], &THICKNESS))?;
    close(&report["average_thickness_mm"], 2.096487, 1e-5)?;
    Ok(())
}

#[test]
fn every_parameter_is_required() -> TestResult {
    let work = Work::new("required")?;
    let subcommands: [(&str, &[&str], &[&str]); 3] = [
        ("tool", &["p.calibr", "out.step"], &TOOL),
        ("draft", &["p.calibr"], &DRAFT),
        ("thickness", &["p.calibr"], &THICKNESS[..14]),
    ];
    for (sub, files, flags) in subcommands {
        for at in (0..flags.len()).step_by(2) {
            let mut rest = flags.to_vec();
            rest.drain(at..at + 2);
            work.refused(&cmd(sub, files, &rest), flags[at])?;
        }
    }
    Ok(())
}

#[test]
fn bad_values_and_parts_are_refused() -> TestResult {
    let work = Work::new("refused")?;
    let tool = ["p.calibr", "out.step"];
    for shrink in ["-0.5", "100"] {
        let flags = with(&TOOL, "--shrink-percent", shrink);
        work.refused(&cmd("tool", &tool, &flags), "shrink_percent")?;
    }
    for limit in ["-1", "90"] {
        let flags = with(&DRAFT, "--min-draft-deg", limit);
        work.refused(&cmd("draft", &["p.calibr"], &flags), "min_draft_deg")?;
    }
    let flags = with(&DRAFT, "--pull", "0,0,0");
    work.refused(&cmd("draft", &["p.calibr"], &flags), "pull_direction")?;
    for (name, value, expect) in [
        ("--tool-type", "female", "female"),
        ("--sheet-thickness-mm", "0", "thickness must be > 0"),
        ("--frame-u", "2,0,0", "unit"),
        ("--frame-width-mm", "90", "inside the clamp frame"),
        ("--frame-centre", "50,30,5", "plate"),
    ] {
        let flags = with(&THICKNESS, name, value);
        work.refused(&cmd("thickness", &["p.calibr"], &flags), expect)?;
    }
    work.refused(
        &cmd("thickness", &["two.calibr"], &THICKNESS),
        "takes one body",
    )?;
    let none = "zero solid bodies";
    work.refused(&cmd("tool", &["none.calibr", "out.step"], &TOOL), none)?;
    work.refused(&cmd("draft", &["none.calibr"], &DRAFT), none)?;
    work.refused(&cmd("thickness", &["none.calibr"], &THICKNESS), none)?;
    Ok(())
}

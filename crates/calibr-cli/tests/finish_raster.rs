//! `calibr finish raster` through the binary.

use std::path::PathBuf;
use std::process::{Command, Output};

use calibr::cam::{ToolLibrary, ToolSpec, lint_gcode_safety};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const BLOCK: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Mold\"\nfeature 1 box \"Base\" body=1 { width = 30 mm; depth = 20 mm; height = 8 mm }\n";
const CHAMFER: &str = "feature 2 chamfer \"E\" body=1 deps=1 {\n distance = 3 mm\n edges = \"near:[15 mm, 0 mm, 8 mm]\"\n}\n";
const SPLIT: &str = "feature 2 split_body \"Cut\" body=1 deps=1 { target = 1; new_body = 2; plane_origin = [12 mm, 0 mm, 0 mm]; plane_normal = [1, 0, 0] }\n";
const EMPTY: &str = "calibr 1\nunits mm\nlifecycle in_work\n";

const FLAGS: [(&str, &str); 9] = [
    ("--tool-id", "1"),
    ("--stepover", "0.5"),
    ("--step", "0.5"),
    ("--tolerance", "0.05"),
    ("--bottom-z", "0"),
    ("--stock-top-z", "9"),
    ("--safe-z", "20"),
    ("--dialect", "fanuc"),
    ("--tools", "shop.calibr-tools"),
];

struct Work(PathBuf);

impl Work {
    fn new(tag: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("finish-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("mold.calibr"), format!("{BLOCK}{CHAMFER}"))?;
        std::fs::write(dir.join("block.calibr"), BLOCK)?;
        std::fs::write(dir.join("two.calibr"), format!("{BLOCK}{SPLIT}"))?;
        std::fs::write(dir.join("none.calibr"), EMPTY)?;
        let mut drill = ToolSpec::ball_endmill(3, 6.0, 20.0, 8000.0, 600.0, 200.0);
        drill.kind = calibr::cam::ToolKind::TwistDrill;
        drill.corner_radius_mm = 0.0;
        let tools = vec![
            ToolSpec::ball_endmill(1, 6.0, 20.0, 8000.0, 600.0, 200.0),
            ToolSpec::ball_endmill(2, 6.0, 4.0, 8000.0, 600.0, 200.0),
            drill,
        ];
        std::fs::write(
            dir.join("shop.calibr-tools"),
            ToolLibrary::new(tools)?.to_text(),
        )?;
        Ok(Self(dir))
    }

    fn run(&self, args: &[String]) -> Result<Output, std::io::Error> {
        Command::new(env!("CARGO_BIN_EXE_calibr"))
            .args(args)
            .current_dir(&self.0)
            .env("HOME", &self.0)
            .output()
    }

    fn read(&self, name: &str) -> Result<String, std::io::Error> {
        std::fs::read_to_string(self.0.join(name))
    }
}

fn args(input: &str, output: &str, changes: &[(&str, &str)]) -> Vec<String> {
    let mut args = vec!["finish", "raster", input, "--output", output]
        .into_iter()
        .map(str::to_string)
        .collect::<Vec<_>>();
    for (flag, value) in FLAGS {
        let value = changes
            .iter()
            .find(|(name, _)| *name == flag)
            .map_or(value, |(_, changed)| changed);
        args.push(flag.to_string());
        args.push(value.to_string());
    }
    args
}

fn refused(work: &Work, args: &[String], expect: &str) -> TestResult {
    let out = work.run(args)?;
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{args:?} succeeded");
    assert!(out.stdout.is_empty(), "{args:?} printed a result");
    assert!(err.contains(expect), "{args:?}: {err}");
    assert!(!work.0.join("out.nc").exists(), "{args:?} wrote a file");
    Ok(())
}

#[test]
fn cli_raster_finish_writes_a_program_that_passes_the_gates() -> TestResult {
    let work = Work::new("pass")?;
    for dialect in ["fanuc", "haas", "siemens", "grbl", "linux-cnc"] {
        let name = format!("{dialect}.nc");
        let out = work.run(&args("mold.calibr", &name, &[("--dialect", dialect)]))?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(
            out.status.success(),
            "{dialect}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            text.contains("lint, gouge, flute length, rapid and collision gates passed"),
            "{text}"
        );
        assert!(text.contains("uncut material: NOT CHECKED"), "{text}");
        let gcode = work.read(&name)?;
        assert!(gcode.contains("NOT CHECKED: uncut material"), "{gcode}");
        assert!(gcode.contains("needs roughed stock"), "{gcode}");
        assert!(lint_gcode_safety(&gcode, 9.0, false)?.passed, "{dialect}");
    }
    let mut json = args("mold.calibr", "json.nc", &[]);
    json.push("--json".to_string());
    let out = work.run(&json)?;
    let report: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    assert_eq!(report["gouge"]["passed"], serde_json::json!(true));
    assert!(
        report["uncut_material"]
            .as_str()
            .is_some_and(|line| line.starts_with("NOT CHECKED")),
        "{report}"
    );
    Ok(())
}

#[test]
fn cli_raster_finish_refuses_bad_values_and_writes_nothing() -> TestResult {
    let work = Work::new("values")?;
    let cases: [(&str, &str, &str); 17] = [
        ("--tolerance", "100", "--tolerance"),
        ("--tolerance", "0", "--tolerance"),
        ("--tolerance", "nan", "--tolerance"),
        ("--stepover", "0", "stepover"),
        ("--stepover", "4", "stepover"),
        ("--stepover", "-1", "stepover"),
        ("--step", "0", "step"),
        ("--step", "inf", "step"),
        ("--bottom-z", "-1", "bottom_z_mm"),
        ("--bottom-z", "nan", "bottom_z_mm"),
        ("--stock-top-z", "7", "below the part top"),
        ("--stock-top-z", "nan", "--stock-top-z"),
        ("--safe-z", "9", "--safe-z"),
        ("--safe-z", "9.0004", "--safe-z"),
        ("--safe-z", "8", "--safe-z"),
        ("--tool-id", "9", "tool 9 is not in"),
        ("--tool-id", "3", "drop cutter"),
    ];
    for (flag, value, expect) in cases {
        refused(
            &work,
            &args("mold.calibr", "out.nc", &[(flag, value)]),
            expect,
        )?;
    }
    refused(
        &work,
        &args(
            "mold.calibr",
            "out.nc",
            &[("--tool-id", "2"), ("--stock-top-z", "15")],
        ),
        "flute length",
    )?;
    refused(&work, &args("two.calibr", "out.nc", &[]), "one body")?;
    refused(
        &work,
        &args("none.calibr", "out.nc", &[]),
        "zero solid bodies",
    )?;
    Ok(())
}

#[test]
fn cli_raster_finish_needs_every_machining_value() -> TestResult {
    let work = Work::new("missing")?;
    for (flag, _) in FLAGS {
        let mut list = args("mold.calibr", "out.nc", &[]);
        let at = list.iter().position(|a| a == flag).ok_or("flag")?;
        list.drain(at..at + 2);
        refused(&work, &list, flag)?;
    }
    Ok(())
}

#[test]
fn cli_raster_finish_keeps_existing_files() -> TestResult {
    let work = Work::new("keep")?;
    for target in ["mold.calibr", "shop.calibr-tools", "./shop.calibr-tools"] {
        let before = std::fs::read(work.0.join(target))?;
        let out = work.run(&args("mold.calibr", target, &[]))?;
        assert!(!out.status.success(), "{target} succeeded");
        assert_eq!(std::fs::read(work.0.join(target))?, before, "{target}");
    }
    refused(&work, &args("mold.calibr", "out.step", &[]), "NC program")?;
    std::fs::write(work.0.join("old.nc"), "older program")?;
    let out = work.run(&args(
        "mold.calibr",
        "old.nc",
        &[("--tool-id", "2"), ("--stock-top-z", "15")],
    ))?;
    assert!(!out.status.success());
    assert_eq!(work.read("old.nc")?, "older program");
    assert!(String::from_utf8_lossy(&out.stderr).contains("nothing written"));
    Ok(())
}

#[test]
fn cli_raster_finish_takes_a_part_below_zero() -> TestResult {
    let work = Work::new("negative")?;
    std::fs::write(
        work.0.join("low.calibr"),
        "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Mold\"\nfeature 1 box \"Base\" body=1 { width = 30 mm; depth = 20 mm; height = 8 mm; origin = [0 mm, 0 mm, -34 mm] }\n",
    )?;
    let mut list = args("low.calibr", "low.nc", &[]);
    for (flag, value) in [
        ("--bottom-z", "-34"),
        ("--stock-top-z", "-25"),
        ("--safe-z", "-10"),
    ] {
        let at = list.iter().position(|a| a == flag).ok_or("flag")?;
        list[at + 1] = value.to_string();
    }
    let out = work.run(&list)?;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let gcode = work.read("low.nc")?;
    assert!(gcode.contains("Z-10.000"), "{gcode}");
    assert!(gcode.contains("Z-25.750"), "{gcode}");
    Ok(())
}

#[test]
fn cli_raster_finish_refuses_a_tip_deeper_than_the_flute() -> TestResult {
    let work = Work::new("deep")?;
    std::fs::write(
        work.0.join("hole.calibr"),
        "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Mold\"\nfeature 1 box \"Base\" body=1 { width = 121 mm; depth = 40 mm; height = 40 mm }\nfeature 2 hole \"H\" body=1 deps=1 {\n entry_point = [61.25 mm, 21 mm, 40 mm]\n direction = -z\n diameter = 2.4 mm\n depth = 35 mm\n}\n",
    )?;
    std::fs::write(
        work.0.join("wedge.calibr"),
        "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Mold\"\nfeature 1 box \"Base\" body=1 { width = 60 mm; depth = 40 mm; height = 30 mm }\nfeature 2 chamfer \"E\" body=1 deps=1 {\n distance = 29 mm\n edges = \"near:[30 mm, 40 mm, 30 mm]\"\n}\n",
    )?;
    let mut pin = ToolSpec::flat_endmill(1, 1.0, 6.0, 8000.0, 600.0, 200.0);
    pin.stickout_mm = 45.0;
    let mut wide = ToolSpec::ball_endmill(2, 20.0, 18.0, 8000.0, 600.0, 200.0);
    wide.stickout_mm = 18.0;
    wide.holder_diameter_mm = 40.0;
    std::fs::write(
        work.0.join("deep.calibr-tools"),
        ToolLibrary::new(vec![pin, wide])?.to_text(),
    )?;
    for (part, tool, stock_top) in [("hole.calibr", "1", "40"), ("wedge.calibr", "2", "30")] {
        refused(
            &work,
            &args(
                part,
                "out.nc",
                &[
                    ("--tools", "deep.calibr-tools"),
                    ("--tool-id", tool),
                    ("--step", "0.25"),
                    ("--stock-top-z", stock_top),
                    ("--safe-z", "60"),
                ],
            ),
            "flute length",
        )?;
    }
    Ok(())
}

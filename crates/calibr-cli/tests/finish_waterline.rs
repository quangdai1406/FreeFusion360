//! `calibr finish waterline` through the binary.

use std::path::PathBuf;
use std::process::{Command, Output};

use calibr::cam::{ToolLibrary, ToolSpec, lint_gcode_safety};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const HEAD: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Mold\"\n";
const BLOCK: &str =
    "feature 1 box \"Base\" body=1 { width = 30 mm; depth = 20 mm; height = 8 mm }\n";
const POST: &str = "feature 1 cylinder \"Post\" body=1 { radius = 10 mm; height = 8 mm }\n";
const POCKET: &str = "feature 2 box \"Pocket\" body=1 deps=1 { origin = [10 mm, 5 mm, 4 mm]; width = 10 mm; depth = 10 mm; height = 4 mm; cut = true }\n";
const GROOVE: &str = "feature 2 box \"Groove\" body=1 deps=1 { origin = [10 mm, 0 mm, 3 mm]; width = 5 mm; depth = 0.05 mm; height = 2 mm; cut = true }\n";
const NOTCH: &str = "feature 2 box \"Notch\" body=1 deps=1 { origin = [20 mm, 10 mm, 0 mm]; width = 10 mm; depth = 10 mm; height = 8 mm; cut = true }\n";
const UNDERCUT: &str = "feature 2 chamfer \"E\" body=1 deps=1 {\n distance = 3 mm\n edges = \"near:[15 mm, 0 mm, 0 mm]\"\n}\n";

const FLAGS: [(&str, &str); 9] = [
    ("--tool-id", "1"),
    ("--stepdown", "2"),
    ("--chord-tol", "0.01"),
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
            .join(format!("waterline-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        for (name, body) in [
            ("block", BLOCK.to_string()),
            ("post", POST.to_string()),
            ("pocket", format!("{BLOCK}{POCKET}")),
            ("groove", format!("{BLOCK}{GROOVE}")),
            ("notch", format!("{BLOCK}{NOTCH}")),
            ("undercut", format!("{BLOCK}{UNDERCUT}")),
        ] {
            std::fs::write(dir.join(format!("{name}.calibr")), format!("{HEAD}{body}"))?;
        }
        let mut drill = ToolSpec::ball_endmill(3, 6.0, 20.0, 8000.0, 600.0, 200.0);
        drill.kind = calibr::cam::ToolKind::TwistDrill;
        drill.corner_radius_mm = 0.0;
        let tools = vec![
            ToolSpec::ball_endmill(1, 6.0, 20.0, 8000.0, 600.0, 200.0),
            ToolSpec::ball_endmill(2, 6.0, 4.0, 8000.0, 600.0, 200.0),
            drill,
            ToolSpec::flat_endmill(4, 6.0, 20.0, 8000.0, 600.0, 200.0),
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
    let mut args = vec!["finish", "waterline", input, "--output", output]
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
    std::fs::write(work.0.join("out.nc"), "older program")?;
    let out = work.run(args)?;
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{args:?} succeeded");
    assert!(out.stdout.is_empty(), "{args:?} printed a result");
    assert!(err.contains(expect), "{args:?}: {err}");
    assert_eq!(work.read("out.nc")?, "older program", "{args:?} wrote");
    Ok(())
}

/// Tool tip positions of every move, sampled along the straight line from the position before.
fn tip_path(gcode: &str) -> Result<Vec<[f64; 3]>, std::num::ParseFloatError> {
    let mut now = [None::<f64>; 3];
    let mut path = Vec::new();
    for line in gcode.lines() {
        let before = now;
        let code = line.split('(').next().unwrap_or_default();
        if code.contains("G28") {
            continue;
        }
        for word in code.split_whitespace() {
            for (axis, letter) in ['X', 'Y', 'Z'].into_iter().enumerate() {
                if let Some(value) = word.strip_prefix(letter) {
                    now[axis] = Some(value.parse()?);
                }
            }
        }
        let (Some(x), Some(y), Some(z)) = (now[0], now[1], now[2]) else {
            continue;
        };
        if now == before {
            continue;
        }
        let from = match before {
            [Some(a), Some(b), Some(c)] => [a, b, c],
            _ => [x, y, z],
        };
        for i in 0..=200 {
            let t = f64::from(i) / 200.0;
            path.push([
                from[0] + t * (x - from[0]),
                from[1] + t * (y - from[1]),
                from[2] + t * (z - from[2]),
            ]);
        }
    }
    Ok(path)
}

/// Checks that no part of the ball or of the cylinder above it is inside the part.
fn assert_no_gouge(gcode: &str, side: impl Fn([f64; 2]) -> f64) -> TestResult {
    let path = tip_path(gcode)?;
    assert!(path.iter().any(|p| p[2] == 0.0), "no cut at the bottom Z");
    let mut nearest = f64::INFINITY;
    for [x, y, z] in path {
        let above = (z + 3.0 - 8.0).max(0.0);
        nearest = nearest.min(side([x, y]).hypot(above));
    }
    assert!(nearest >= 3.0 - 0.003, "tool is {nearest} mm from the part");
    assert!(
        nearest <= 3.0 + 0.012,
        "tool never reaches the wall: {nearest}"
    );
    Ok(())
}

#[test]
fn cli_waterline_on_a_boss_passes_the_gates() -> TestResult {
    let work = Work::new("pass")?;
    for dialect in ["fanuc", "haas", "siemens", "grbl", "linux-cnc"] {
        let name = format!("{dialect}.nc");
        let out = work.run(&args("block.calibr", &name, &[("--dialect", dialect)]))?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(
            out.status.success(),
            "{dialect}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            text.contains("finish waterline block.calibr")
                && text.contains("lint, gouge, flute length, rapid and collision gates passed")
                && text.contains("Flat tops are not finished"),
            "{text}"
        );
        let gcode = work.read(&name)?;
        assert!(gcode.contains("needs roughed stock"), "{gcode}");
        assert!(gcode.contains("Flat tops are not finished"), "{gcode}");
        assert!(
            gcode.contains("uncut material") || gcode.contains("UNCUT"),
            "{gcode}"
        );
        assert!(lint_gcode_safety(&gcode, 9.0, false)?.passed, "{dialect}");
    }
    let block = |[x, y]: [f64; 2]| {
        (-x).max(x - 30.0)
            .max(0.0)
            .hypot((-y).max(y - 20.0).max(0.0))
    };
    assert_no_gouge(&work.read("fanuc.nc")?, block)?;

    let out = work.run(&args("post.calibr", "post.nc", &[]))?;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_no_gouge(&work.read("post.nc")?, |[x, y]| {
        (x.hypot(y) - 10.0).max(0.0)
    })?;

    let mut json = args("block.calibr", "json.nc", &[]);
    json.push("--json".to_string());
    let out = work.run(&json)?;
    let report: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    assert_eq!(report["gouge"]["passed"], serde_json::json!(true));
    assert!(
        report["notes"].to_string().contains("Flat tops"),
        "{report}"
    );
    assert_eq!(work.read("json.nc")?, work.read("fanuc.nc")?);
    Ok(())
}

#[test]
fn cli_waterline_on_a_pocket_is_refused() -> TestResult {
    let work = Work::new("shape")?;
    for part in ["pocket", "groove", "notch"] {
        refused(
            &work,
            &args(&format!("{part}.calibr"), "out.nc", &[]),
            "one closed convex boss",
        )?;
    }
    refused(
        &work,
        &args("undercut.calibr", "out.nc", &[("--bottom-z", "4")]),
        "undercut",
    )
}

#[test]
fn cli_waterline_refuses_a_cut_below_the_flute() -> TestResult {
    let work = Work::new("flute")?;
    let short = ("--tool-id", "2");
    let out = work.run(&args(
        "block.calibr",
        "short.nc",
        &[short, ("--bottom-z", "5")],
    ))?;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    for changes in [
        [short, ("--bottom-z", "4.9"), ("--stock-top-z", "9")],
        [short, ("--bottom-z", "5"), ("--stock-top-z", "9.1")],
    ] {
        refused(
            &work,
            &args("block.calibr", "out.nc", &changes),
            "flute length",
        )?;
    }
    Ok(())
}

#[test]
fn cli_waterline_refuses_bad_values_tools_and_outputs() -> TestResult {
    let work = Work::new("values")?;
    let cases: [(&str, &str, &str); 17] = [
        ("--stepdown", "0", "stepdown_mm"),
        ("--stepdown", "-1", "stepdown_mm"),
        ("--stepdown", "0.0001", "levels"),
        ("--chord-tol", "0", "chord_tol_mm"),
        ("--chord-tol", "nan", "chord_tol_mm"),
        ("--tolerance", "0.051", "--tolerance"),
        ("--tolerance", "nan", "--tolerance"),
        ("--bottom-z", "-1", "bottom_z"),
        ("--bottom-z", "8", "bottom_z"),
        ("--stock-top-z", "7", "below the part top"),
        ("--stock-top-z", "nan", "--stock-top-z"),
        ("--stock-top-z", "25", "--safe-z"),
        ("--safe-z", "9.0004", "--safe-z"),
        ("--safe-z", "inf", "--safe-z"),
        ("--tool-id", "9", "tool 9 is not in"),
        ("--tool-id", "3", "waterline"),
        ("--tool-id", "4", "waterline"),
    ];
    for (flag, value, expect) in cases {
        refused(
            &work,
            &args("block.calibr", "out.nc", &[(flag, value)]),
            expect,
        )?;
    }
    let tools = work.read("shop.calibr-tools")?;
    let part = work.read("block.calibr")?;
    for output in ["./shop.calibr-tools", "./block.calibr"] {
        refused(&work, &args("block.calibr", output, &[]), "output")?;
    }
    assert_eq!(work.read("shop.calibr-tools")?, tools);
    assert_eq!(work.read("block.calibr")?, part);
    Ok(())
}

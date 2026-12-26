//! `calibr export` and `calibr convert` write no history-free STEP that Calibr cannot re-import.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use cadr::brep::{OriginFeature, TessellatedMesh};
use calibr::features::kernel::kernel_import_step_bodies;
use calibr::io::{IoMesh, ThreeDmLayer, export_obj, write_minimal_3dm_v7_test_bytes};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const ONE_BOX_DOC: &str = concat!(
    "calibr 1\n",
    "units mm\n",
    "lifecycle in_work\n",
    "body 1 \"A\"\n",
    "feature 1 box \"A\" body=1 {\n",
    "    width = 10 mm\n",
    "    depth = 10 mm\n",
    "    height = 10 mm\n",
    "}\n"
);

const SECOND_BOX: &str = concat!(
    "body 2 \"B\"\n",
    "feature 2 box \"B\" body=2 {\n",
    "    width = 5 mm\n",
    "    depth = 5 mm\n",
    "    height = 5 mm\n",
    "}\n"
);

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> std::io::Result<Self> {
        let dir =
            std::env::temp_dir().join(format!("calibr-cli-guard-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        Ok(Self(dir))
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).display().to_string()
    }

    fn write(&self, name: &str, bytes: &[u8]) -> std::io::Result<String> {
        std::fs::write(self.0.join(name), bytes)?;
        Ok(self.path(name))
    }

    fn two_body_doc(&self) -> std::io::Result<String> {
        self.write(
            "two.calibr",
            format!("{ONE_BOX_DOC}{SECOND_BOX}").as_bytes(),
        )
    }

    fn count(&self) -> std::io::Result<usize> {
        Ok(std::fs::read_dir(&self.0)?.count())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fixture(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../calibr-step/tests/fixtures")
        .join(name)
        .display()
        .to_string()
}

fn calibr(args: &[&str]) -> std::io::Result<Output> {
    Command::new(env!("CARGO_BIN_EXE_calibr"))
        .args(args)
        .output()
}

fn succeeds(args: &[&str]) -> TestResult {
    let out = calibr(args)?;
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{args:?}: {err}");
    Ok(())
}

fn refused(dir: &Scratch, args: &[&str]) -> TestResult {
    refused_for(dir, args, "assembly instances")
}

fn refused_for(dir: &Scratch, args: &[&str], reason: &str) -> TestResult {
    let before = dir.count()?;
    let out = calibr(args)?;
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{args:?} succeeded: {err}");
    assert!(err.contains("nothing written"), "{err}");
    assert!(err.contains("cannot re-import"), "{err}");
    assert!(err.contains(reason), "{err}");
    assert!(out.stdout.is_empty(), "a report was printed");
    assert_eq!(dir.count()?, before, "something was written");
    Ok(())
}

fn imports(path: &str) -> TestResult {
    let text = std::fs::read_to_string(path)?;
    kernel_import_step_bodies(&text, OriginFeature::new(0, 0))?;
    Ok(())
}

fn cube(offset: f64) -> TessellatedMesh {
    let positions = [
        [0, 0, 0],
        [1, 0, 0],
        [1, 1, 0],
        [0, 1, 0],
        [0, 0, 1],
        [1, 0, 1],
        [1, 1, 1],
        [0, 1, 1],
    ]
    .iter()
    .map(|c| {
        [
            offset + 10.0 * f64::from(c[0]),
            10.0 * f64::from(c[1]),
            10.0 * f64::from(c[2]),
        ]
    })
    .collect();
    let triangles = vec![
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ];
    TessellatedMesh {
        welded_positions: positions,
        welded_triangles: triangles,
        face_normals: vec![[[0.0, 0.0, 1.0]; 3]; 12],
        triangle_faces: Vec::new(),
        edges: Vec::new(),
        vertices: BTreeMap::new(),
    }
}

fn obj(dir: &Scratch, name: &str, offsets: &[f64]) -> Result<String, Box<dyn std::error::Error>> {
    let meshes: Vec<IoMesh> = offsets
        .iter()
        .enumerate()
        .map(|(idx, &offset)| {
            let mesh = cube(offset);
            IoMesh {
                name: format!("Cube{idx}"),
                positions: mesh.welded_positions,
                normals: None,
                uvs: Vec::new(),
                triangles: mesh.welded_triangles,
                triangle_faces: Vec::new(),
                color: None,
                material: None,
                foreign_metadata: None,
            }
        })
        .collect();
    Ok(dir.write(name, export_obj(&meshes)?.as_bytes())?)
}

fn three_dm(
    dir: &Scratch,
    name: &str,
    offsets: &[f64],
) -> Result<String, Box<dyn std::error::Error>> {
    let layer = ThreeDmLayer {
        index: 0,
        name: "Primary".to_string(),
        color_rgba: [200, 200, 200, 255],
        visible: true,
        locked: false,
    };
    let meshes: Vec<TessellatedMesh> = offsets.iter().map(|&offset| cube(offset)).collect();
    let bytes = write_minimal_3dm_v7_test_bytes(&[layer], &[], &[], &meshes)?;
    Ok(dir.write(name, &bytes)?)
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0_u32, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |c, _| {
            (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg())
        })
    })
}

fn stored_zip(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for &(name, data) in entries {
        let offset = out.len() as u32;
        let mut common = Vec::new();
        for field in [20_u16, 0, 0, 0, 0] {
            common.extend_from_slice(&field.to_le_bytes());
        }
        for field in [crc32(data.as_bytes()), data.len() as u32, data.len() as u32] {
            common.extend_from_slice(&field.to_le_bytes());
        }
        common.extend_from_slice(&(name.len() as u16).to_le_bytes());
        common.extend_from_slice(&0_u16.to_le_bytes());

        out.extend_from_slice(&0x0403_4B50_u32.to_le_bytes());
        out.extend_from_slice(&common);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data.as_bytes());

        central.extend_from_slice(&0x0201_4B50_u32.to_le_bytes());
        central.extend_from_slice(&20_u16.to_le_bytes());
        central.extend_from_slice(&common);
        central.extend_from_slice(&[0; 10]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let cd_offset = out.len() as u32;
    let count = entries.len() as u16;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4B50_u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out
}

fn fcstd(dir: &Scratch, name: &str, offsets: &[f64]) -> Result<String, Box<dyn std::error::Error>> {
    let mut objects = String::new();
    let mut data = String::new();
    for (idx, offset) in offsets.iter().enumerate() {
        objects.push_str(&format!(
            r#"<Object type="Part::Box" name="Box{idx}" id="{}"/>"#,
            idx + 1
        ));
        data.push_str(&format!(
            r#"<Object name="Box{idx}"><Properties Count="4">
<Property name="Length" type="App::PropertyLength"><Float value="10.0"/></Property>
<Property name="Width" type="App::PropertyLength"><Float value="10.0"/></Property>
<Property name="Height" type="App::PropertyLength"><Float value="10.0"/></Property>
<Property name="Placement" type="App::PropertyPlacement">
<PropertyPlacement Px="{offset}" Py="0" Pz="0" Q0="0" Q1="0" Q2="0" Q3="1"/>
</Property></Properties></Object>"#
        ));
    }
    let count = offsets.len();
    let xml = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<Document SchemaVersion="4" ProgramVersion="1.0.0" FileVersion="1">
<Objects Count="{count}">{objects}</Objects>
<ObjectData Count="{count}">{data}</ObjectData>
</Document>"#
    );
    Ok(dir.write(name, &stored_zip(&[("Document.xml", &xml)]))?)
}

fn f3d(dir: &Scratch, name: &str, offsets: &[f64]) -> Result<String, Box<dyn std::error::Error>> {
    let features: String = offsets
        .iter()
        .enumerate()
        .map(|(idx, offset)| {
            format!(
                r#"<Feature name="B{idx}" kind="Box" width="10" depth="10" height="10" x="{offset}"/>"#
            )
        })
        .collect();
    let xml = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<Design name="Plate" units="mm"><Timeline>{features}</Timeline></Design>"#
    );
    let zip = stored_zip(&[
        ("Manifest.dat", "DesignName=Plate\nUnits=mm\nVersion=1.0\n"),
        ("Design.xml", &xml),
    ]);
    Ok(dir.write(name, &zip)?)
}

#[test]
fn export_of_two_bodies_is_refused() -> TestResult {
    let dir = Scratch::new("c1")?;
    let doc = dir.two_body_doc()?;
    for out in [dir.path("out.step"), dir.path("new/out.stp")] {
        refused(&dir, &["export", "--geometry-only", &doc, &out])?;
    }
    Ok(())
}

#[test]
fn refused_export_leaves_an_existing_output_alone() -> TestResult {
    let dir = Scratch::new("c2")?;
    let doc = dir.two_body_doc()?;
    let out = dir.write("out.step", b"other bytes")?;
    refused(&dir, &["export", "--geometry-only", &doc, &out])?;
    assert_eq!(std::fs::read(&out)?, b"other bytes");
    Ok(())
}

#[test]
fn step_inputs_without_history_are_refused() -> TestResult {
    let dir = Scratch::new("c3")?;
    let out = dir.path("out.step");
    refused(
        &dir,
        &["convert", &fixture("two_boxes.step"), &out, "--json"],
    )?;
    let upper = dir.path("out.STP");
    refused(
        &dir,
        &["convert", &fixture("box_and_open_face.step"), &upper],
    )
}

#[test]
fn two_body_iges_to_step_is_refused() -> TestResult {
    let dir = Scratch::new("c5")?;
    let iges = dir.path("two.igs");
    succeeds(&["convert", &dir.two_body_doc()?, &iges])?;
    refused(&dir, &["convert", &iges, &dir.path("out.step")])
}

#[test]
fn two_solid_brep_inputs_to_step_are_refused() -> TestResult {
    let dir = Scratch::new("c6")?;
    let offsets = [0.0, 100.0];
    let inputs = [
        fcstd(&dir, "two.FCStd", &offsets)?,
        f3d(&dir, "two.f3d", &offsets)?,
    ];
    for input in inputs {
        refused(&dir, &["convert", &input, &dir.path("out.step")])?;
    }
    Ok(())
}

#[test]
fn two_mesh_inputs_to_step_are_refused() -> TestResult {
    let dir = Scratch::new("c7")?;
    let offsets = [0.0, 100.0];
    let inputs = [
        obj(&dir, "two.obj", &offsets)?,
        three_dm(&dir, "two.3dm", &offsets)?,
    ];
    for input in inputs {
        refused(&dir, &["convert", &input, &dir.path("out.step")])?;
    }
    Ok(())
}

#[test]
fn output_that_imports_but_does_not_regenerate_is_refused() -> TestResult {
    let dir = Scratch::new("sphere")?;
    let doc = dir.write(
        "sph.calibr",
        concat!(
            "calibr 1\n",
            "units mm\n",
            "lifecycle in_work\n",
            "body 1 \"A\"\n",
            "feature 1 sphere \"S\" body=1 {\n",
            "    radius = 5 mm\n",
            "}\n"
        )
        .as_bytes(),
    )?;
    let iges = dir.path("sph.igs");
    succeeds(&["convert", &doc, &iges])?;
    let kept = dir.write("out.step", b"other bytes")?;
    for out in [kept.clone(), dir.path("new.step")] {
        refused_for(
            &dir,
            &["convert", &iges, &out, "--json"],
            "degenerate zero-area UV outer loop",
        )?;
    }
    assert_eq!(std::fs::read(&kept)?, b"other bytes");
    Ok(())
}

#[test]
fn one_body_step_round_trip_passes_check() -> TestResult {
    let dir = Scratch::new("c8")?;
    let doc = dir.write("one.calibr", ONE_BOX_DOC.as_bytes())?;
    let (plain, again) = (dir.path("plain.step"), dir.path("again.step"));
    succeeds(&["export", "--geometry-only", &doc, &plain])?;
    succeeds(&["export", "--geometry-only", &doc, &dir.path("new/one.stp")])?;
    succeeds(&["convert", &plain, &again])?;
    succeeds(&["check", &plain])?;
    succeeds(&["check", &again])
}

#[test]
fn single_body_inputs_are_written() -> TestResult {
    let dir = Scratch::new("c9")?;
    let doc = dir.write("one.calibr", ONE_BOX_DOC.as_bytes())?;
    let iges = dir.path("one.igs");
    let stl = dir.path("one.stl");
    succeeds(&["convert", &doc, &iges])?;
    succeeds(&["convert", &doc, &stl])?;
    let inputs = [
        iges,
        stl,
        fcstd(&dir, "one.FCStd", &[0.0])?,
        f3d(&dir, "one.f3d", &[0.0])?,
        three_dm(&dir, "one.3dm", &[0.0])?,
    ];
    for (idx, input) in inputs.iter().enumerate() {
        let out = dir.path(&format!("out{idx}.step"));
        succeeds(&["convert", input, &out])?;
        imports(&out)?;
    }
    Ok(())
}

#[test]
fn one_open_surface_is_written_and_keeps_a_copy() -> TestResult {
    let dir = Scratch::new("c10")?;
    let out = dir.write("out.step", b"other bytes")?;
    succeeds(&["convert", &fixture("open_face.step"), &out])?;
    imports(&out)?;
    let mut kept = false;
    for entry in std::fs::read_dir(&dir.0)? {
        kept |= std::fs::read(entry?.path())? == b"other bytes";
    }
    assert!(kept, "no copy of the replaced file");
    Ok(())
}

#[test]
fn outputs_that_are_not_history_free_step_are_unchanged() -> TestResult {
    let dir = Scratch::new("c11")?;
    let doc = dir.two_body_doc()?;
    let boxes = fixture("two_boxes.step");
    let meshes = obj(&dir, "two.obj", &[0.0, 100.0])?;
    for (input, out) in [
        (&doc, "a.igs"),
        (&doc, "a.stl"),
        (&boxes, "b.igs"),
        (&boxes, "b.stl"),
        (&boxes, "b.calibr"),
        (&meshes, "c.igs"),
    ] {
        succeeds(&["convert", input, &dir.path(out)])?;
    }
    Ok(())
}

#[test]
fn history_writes_of_two_bodies_are_unchanged() -> TestResult {
    let dir = Scratch::new("c12")?;
    let (step, again) = (dir.path("two.step"), dir.path("again.step"));
    succeeds(&["convert", &dir.two_body_doc()?, &step])?;
    succeeds(&["convert", &step, &again])?;
    for path in [step, again] {
        assert!(std::fs::read_to_string(path)?.contains("/* CALIBR1 "));
    }
    Ok(())
}

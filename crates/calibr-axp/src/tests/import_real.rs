//! `calibr.io.import` gives real geometry or a clear error for every non-STEP format.

use super::support::*;
use crate::{LiveStudioController, StudioAction, StudioActionResult};
use cadr::brep::TessellatedMesh;
use cadr::nurbs::NurbsSurface;
use calibr::io::{IoMesh, IoUnit, ThreeMfConfig};

type Points = Vec<[f64; 3]>;
type Triangles = Vec<[usize; 3]>;

fn block(origin: [f64; 3], size: [f64; 3]) -> (Points, Triangles) {
    let positions = (0..8)
        .map(|i| {
            let bit = [(i ^ (i >> 1)) & 1, (i >> 1) & 1, (i >> 2) & 1];
            std::array::from_fn(|a| origin[a] + size[a] * f64::from(bit[a]))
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
    (positions, triangles)
}

fn tetrahedron() -> (Points, Triangles) {
    (
        vec![
            [0.0, 0.0, 0.0],
            [20.0, 0.0, 0.0],
            [0.0, 30.0, 0.0],
            [0.0, 0.0, 40.0],
        ],
        vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
    )
}

fn io_mesh(name: &str, (positions, triangles): (Points, Triangles)) -> IoMesh {
    IoMesh {
        name: name.to_owned(),
        positions,
        normals: None,
        triangles,
        triangle_faces: Vec::new(),
        color: None,
        uvs: Vec::new(),
        material: None,
        foreign_metadata: None,
    }
}

fn stl(meshes: &[(Points, Triangles)]) -> String {
    let mut out = String::from("solid part\n");
    for (positions, triangles) in meshes {
        for triangle in triangles {
            out.push_str("facet normal 0 0 0\nouter loop\n");
            for &vertex in triangle {
                let [x, y, z] = positions[vertex];
                out.push_str(&format!("vertex {x} {y} {z}\n"));
            }
            out.push_str("endloop\nendfacet\n");
        }
    }
    out.push_str("endsolid part\n");
    out
}

fn obj(meshes: &[(Points, Triangles)]) -> String {
    let mut out = String::new();
    let mut base = 1;
    for (index, (positions, triangles)) in meshes.iter().enumerate() {
        out.push_str(&format!("o part{index}\n"));
        for [x, y, z] in positions {
            out.push_str(&format!("v {x} {y} {z}\n"));
        }
        for [a, b, c] in triangles {
            out.push_str(&format!("f {} {} {}\n", a + base, b + base, c + base));
        }
        base += positions.len();
    }
    out
}

fn three_mf(
    meshes: &[(Points, Triangles)],
    unit: IoUnit,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let meshes: Vec<_> = meshes
        .iter()
        .enumerate()
        .map(|(i, m)| io_mesh(&format!("part{i}"), m.clone()))
        .collect();
    let config = ThreeMfConfig {
        unit,
        ..ThreeMfConfig::default()
    };
    Ok(calibr::io::export_3mf(&meshes, &config)?)
}

fn three_dm(
    meshes: &[(Points, Triangles)],
    surface: bool,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let meshes: Vec<_> = meshes
        .iter()
        .map(|(positions, triangles)| TessellatedMesh {
            welded_positions: positions.clone(),
            welded_triangles: triangles.clone(),
            face_normals: vec![[[0.0, 0.0, 1.0]; 3]; triangles.len()],
            triangle_faces: Vec::new(),
            edges: Vec::new(),
            vertices: BTreeMap::new(),
        })
        .collect();
    let surfaces = if surface {
        vec![NurbsSurface::new(
            1,
            1,
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
            2,
            2,
            vec![
                [0.0, 0.0, 0.0, 1.0],
                [0.0, 5.0, 0.0, 1.0],
                [5.0, 0.0, 0.0, 1.0],
                [5.0, 5.0, 1.0, 1.0],
            ],
        )?]
    } else {
        Vec::new()
    };
    let bytes = if meshes.is_empty() && surfaces.is_empty() {
        let mut bytes = b"3D Geometry File Format       70".to_vec();
        bytes.extend_from_slice(&0x7FFF_u32.to_le_bytes());
        bytes.extend_from_slice(&0_u64.to_le_bytes());
        bytes
    } else {
        calibr::io::write_minimal_3dm_v7_test_bytes(&[], &[], &surfaces, &meshes)?
    };
    Ok(bytes)
}

fn zip(entries: &[(&str, &str)]) -> Vec<u8> {
    let crc32 = |data: &[u8]| {
        !data.iter().fold(u32::MAX, |mut crc, &byte| {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
            }
            crc
        })
    };
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for (name, text) in entries {
        let data = text.as_bytes();
        let offset = out.len() as u32;
        let mut shared = Vec::new();
        shared.extend_from_slice(&[0; 8]);
        shared.extend_from_slice(&crc32(data).to_le_bytes());
        shared.extend_from_slice(&(data.len() as u32).to_le_bytes());
        shared.extend_from_slice(&(data.len() as u32).to_le_bytes());
        shared.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0x0403_4B50_u32.to_le_bytes());
        out.extend_from_slice(&20_u16.to_le_bytes());
        out.extend_from_slice(&shared);
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        central.extend_from_slice(&0x0201_4B50_u32.to_le_bytes());
        central.extend_from_slice(&20_u16.to_le_bytes());
        central.extend_from_slice(&20_u16.to_le_bytes());
        central.extend_from_slice(&shared);
        central.extend_from_slice(&[0; 12]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let start = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4B50_u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out
}

/// `objects` are `(type, name, [(property, value)], x offset)`.
type FcObject<'a> = (&'a str, &'a str, &'a [(&'a str, f64)], f64);

fn fcstd(objects: &[FcObject<'_>]) -> Vec<u8> {
    let (mut declared, mut data) = (String::new(), String::new());
    for (kind, name, properties, x) in objects {
        declared.push_str(&format!("<Object type=\"{kind}\" name=\"{name}\"/>"));
        data.push_str(&format!("<Object name=\"{name}\"><Properties>"));
        for (property, value) in *properties {
            data.push_str(&format!(
                "<Property name=\"{property}\"><Float value=\"{value}\"/></Property>"
            ));
        }
        data.push_str(&format!(
            "<Property name=\"Placement\"><PropertyPlacement Px=\"{x}\" Py=\"0\" Pz=\"0\" Q0=\"0\" Q1=\"0\" Q2=\"0\" Q3=\"1\"/></Property></Properties></Object>"
        ));
    }
    zip(&[(
        "Document.xml",
        &format!(
            "<?xml version=\"1.0\"?><Document><Objects>{declared}</Objects><ObjectData>{data}</ObjectData></Document>"
        ),
    )])
}

const BLOCK_DIMS: &[(&str, f64)] = &[("Length", 50.0), ("Width", 30.0), ("Height", 7.0)];

fn f3d(features: &str) -> Vec<u8> {
    zip(&[
        ("Manifest.dat", "DesignName=Part\nUnits=mm\n"),
        (
            "Design.xml",
            &format!("<Design units=\"mm\"><Timeline>{features}</Timeline></Design>"),
        ),
    ])
}

const F3D_BOX: &str =
    "<Feature name=\"Base\" kind=\"Box\" width=\"50\" depth=\"30\" height=\"7\"/>";

#[derive(Debug)]
struct Solid {
    min: [f64; 3],
    max: [f64; 3],
    volume: f64,
}

impl Solid {
    fn assert_is(&self, min: [f64; 3], size: [f64; 3], volume: f64) {
        for a in 0..3 {
            assert!((self.min[a] - min[a]).abs() < 1e-6, "{self:?}");
            assert!(
                (self.max[a] - self.min[a] - size[a]).abs() < 1e-6,
                "{self:?}"
            );
        }
        assert!((self.volume - volume).abs() < volume * 1e-6, "{self:?}");
    }
}

fn step_solids(text: &str) -> Result<Vec<Solid>, Box<dyn std::error::Error>> {
    let doc = calibr::io::import_step(text, &calibr::step::StepImportConfig::default())?;
    let mut out = Vec::new();
    for body in &doc.bodies {
        let calibr::step::StepBodyKind::ClosedSolid(sid) = body.kind else {
            return Err("open body in export".into());
        };
        let solid = calibr::features::KernelSolid::new(doc.model.clone(), sid)?;
        let mesh = solid
            .model
            .tessellate_solid(solid.solid, cadr::brep::TessellationLod::Fine)?;
        let (mut min, mut max) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for p in &mesh.welded_positions {
            for a in 0..3 {
                min[a] = min[a].min(p[a]);
                max[a] = max[a].max(p[a]);
            }
        }
        let volume = doc.model.mass_properties(sid, 1.0)?.volume;
        out.push(Solid { min, max, volume });
    }
    out.sort_by(|a, b| a.min[0].total_cmp(&b.min[0]));
    Ok(out)
}

struct Session {
    host: CalibrAxpHost,
    sid: axp_proto::SessionId,
    dir: tempfile::TempDir,
}

impl Session {
    async fn new(host: CalibrAxpHost) -> Result<Self, Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let (sid, _) = host
            .open_ai_session(dir.path(), EnforcementTier::DevNone, None)
            .await?;
        Ok(Self { host, sid, dir })
    }

    async fn blank() -> Result<Self, Box<dyn std::error::Error>> {
        Self::new(CalibrAxpHost::new(
            CstDocument::parse(SAMPLE_BOX_DOC)?,
            None,
        )?)
        .await
    }

    async fn call(&self, tool: &str, args: Value) -> Result<Value, String> {
        let response = self
            .host
            .run_tool(&self.sid, tool, args, false, None, Some(30_000))
            .await
            .map_err(|err| err.to_string())?;
        if response.status == Some(JobStatusProto::Exited { code: 0 }) {
            response.result.ok_or_else(|| "no result".to_owned())
        } else {
            Err(format!("{response:?}"))
        }
    }

    async fn import(&self, name: &str, bytes: &[u8]) -> Result<Value, String> {
        std::fs::write(self.dir.path().join(name), bytes).map_err(|err| err.to_string())?;
        self.call("calibr.io.import", json!({ "path": name })).await
    }

    async fn solids(&self) -> Result<Vec<Solid>, Box<dyn std::error::Error>> {
        self.call(
            "calibr.io.export",
            json!({ "format": "step", "path": "out.step" }),
        )
        .await?;
        step_solids(&std::fs::read_to_string(self.dir.path().join("out.step"))?)
    }

    async fn refused(&self, name: &str, bytes: &[u8], reasons: &[&str]) -> TestResult {
        let before = (
            self.host.engine().revision().await,
            self.solids().await?.len(),
        );
        let error = match self.import(name, bytes).await {
            Ok(out) => return Err(format!("{name} was imported: {out}").into()),
            Err(error) => error,
        };
        for reason in reasons {
            assert!(error.contains(reason), "{name}: {error}");
        }
        let after = (
            self.host.engine().revision().await,
            self.solids().await?.len(),
        );
        assert_eq!(before, after, "{name}");
        Ok(())
    }
}

#[tokio::test]
async fn c1_a_block_keeps_its_size_from_fcstd_f3d_f3z_and_3dm() -> TestResult {
    let inner = f3d(F3D_BOX);
    let f3z = {
        let design = format!("<Design units=\"mm\"><Timeline>{F3D_BOX}</Timeline></Design>");
        zip(&[
            ("Manifest.dat", "DesignName=Asm\nUnits=mm\n"),
            ("Design.xml", &design),
        ])
    };
    let files = [
        (
            "part.fcstd",
            fcstd(&[("Part::Box", "Box", BLOCK_DIMS, 0.0)]),
        ),
        ("part.f3d", inner),
        ("part.f3z", f3z),
        (
            "part.3dm",
            three_dm(&[block([0.0; 3], [50.0, 30.0, 7.0])], false)?,
        ),
    ];
    for (name, bytes) in files {
        let session = Session::blank().await?;
        let out = session.import(name, &bytes).await?;
        let solids = session.solids().await?;
        assert_eq!(solids.len(), 1, "{name}");
        solids[0].assert_is([0.0; 3], [50.0, 30.0, 7.0], 10_500.0);
        let warned = out["warnings"]
            .to_string()
            .contains("millimetres were assumed");
        assert_eq!(warned, name.ends_with("3dm"), "{name}: {out}");
    }
    Ok(())
}

#[tokio::test]
async fn c2_a_tetrahedron_keeps_its_volume_and_3mf_inches_are_scaled() -> TestResult {
    let tet = [tetrahedron()];
    let files = [
        ("t.stl", stl(&tet).into_bytes(), 1.0),
        ("t.obj", obj(&tet).into_bytes(), 1.0),
        ("t.3mf", three_mf(&tet, IoUnit::Millimetre)?, 1.0),
        ("inch.3mf", three_mf(&tet, IoUnit::Inch)?, 25.4),
    ];
    for (name, bytes, scale) in files {
        let session = Session::blank().await?;
        session.import(name, &bytes).await?;
        let solids = session.solids().await?;
        assert_eq!(solids.len(), 1, "{name}");
        solids[0].assert_is(
            [0.0; 3],
            [20.0 * scale, 30.0 * scale, 40.0 * scale],
            4_000.0 * scale * scale * scale,
        );
    }
    Ok(())
}

#[tokio::test]
async fn c3_a_block_as_stl_and_3mf_is_unchanged() -> TestResult {
    let meshes = [block([0.0; 3], [50.0, 30.0, 7.0])];
    for (name, bytes) in [
        ("b.stl", stl(&meshes).into_bytes()),
        ("b.3mf", three_mf(&meshes, IoUnit::Millimetre)?),
    ] {
        let session = Session::blank().await?;
        session.import(name, &bytes).await?;
        let solids = session.solids().await?;
        assert_eq!(solids.len(), 1, "{name}");
        solids[0].assert_is([0.0; 3], [50.0, 30.0, 7.0], 10_500.0);
    }
    Ok(())
}

#[tokio::test]
async fn c4_two_objects_keep_their_own_size_and_position() -> TestResult {
    let meshes = [
        block([0.0; 3], [10.0, 10.0, 10.0]),
        block([30.0, 0.0, 0.0], [5.0, 6.0, 7.0]),
    ];
    let fc = fcstd(&[
        (
            "Part::Box",
            "A",
            &[("Length", 10.0), ("Width", 10.0), ("Height", 10.0)],
            0.0,
        ),
        (
            "Part::Box",
            "B",
            &[("Length", 5.0), ("Width", 6.0), ("Height", 7.0)],
            30.0,
        ),
    ]);
    for (name, bytes) in [
        ("two.3mf", three_mf(&meshes, IoUnit::Millimetre)?),
        ("two.obj", obj(&meshes).into_bytes()),
        ("two.fcstd", fc),
    ] {
        let session = Session::blank().await?;
        let out = session.import(name, &bytes).await?;
        assert_eq!(out["imported_bodies"], json!(2), "{name}");
        let solids = session.solids().await?;
        assert_eq!(solids.len(), 2, "{name}");
        solids[0].assert_is([0.0; 3], [10.0, 10.0, 10.0], 1_000.0);
        solids[1].assert_is([30.0, 0.0, 0.0], [5.0, 6.0, 7.0], 210.0);
    }
    Ok(())
}

#[tokio::test]
async fn c5_non_solid_fcstd_objects_are_ignored() -> TestResult {
    let session = Session::blank().await?;
    let file = fcstd(&[
        ("Part::Box", "Box", BLOCK_DIMS, 0.0),
        ("Sketcher::SketchObject", "Sketch", &[], 0.0),
        ("App::Origin", "Origin", &[], 0.0),
        ("App::DocumentObjectGroup", "Group", &[], 0.0),
    ]);
    session.import("part.fcstd", &file).await?;
    let solids = session.solids().await?;
    assert_eq!(solids.len(), 1);
    solids[0].assert_is([0.0; 3], [50.0, 30.0, 7.0], 10_500.0);
    Ok(())
}

#[tokio::test]
async fn c6_live_and_stdio_give_the_same_bodies_warnings_and_errors() -> TestResult {
    let files = [
        (
            "part.fcstd",
            fcstd(&[("Part::Box", "Box", BLOCK_DIMS, 0.0)]),
        ),
        ("part.stl", stl(&[tetrahedron()]).into_bytes()),
    ];
    for (name, bytes) in files {
        let stdio = Session::blank().await?;
        let stdio_out = stdio.import(name, &bytes).await?;

        let target = Arc::new(Session::blank().await?);
        let applied = Arc::clone(&target);
        let (controller, mut rx) = LiveStudioController::channel();
        let pump = tokio::spawn(async move {
            while let Some(envelope) = rx.recv().await {
                let StudioAction::DocApplyCst { cst_source } = &envelope.action else {
                    continue;
                };
                let reply = applied
                    .host
                    .engine()
                    .apply_cst(cst_source, false, None)
                    .await
                    .map(|data| StudioActionResult {
                        ok: true,
                        summary: String::new(),
                        toast: None,
                        state: None,
                        data: json!({
                            "evaluated_body_count": data["body_count"],
                            "warnings": data["warnings"],
                        }),
                    })
                    .map_err(|err| err.to_string());
                let _ = envelope.reply_tx.send(reply);
            }
        });
        let live = Session::new(CalibrAxpHost::with_live_controller(
            CstDocument::parse(SAMPLE_BOX_DOC)?,
            None,
            controller,
        )?)
        .await?;
        let live_out = live.import(name, &bytes).await?;

        assert_eq!(live_out["imported_bodies"], stdio_out["imported_bodies"]);
        assert_eq!(live_out["warnings"], stdio_out["warnings"]);
        let (a, b) = (stdio.solids().await?, target.solids().await?);
        assert_eq!(format!("{a:?}"), format!("{b:?}"), "{name}");
        let expected = if name.ends_with("stl") {
            4_000.0
        } else {
            10_500.0
        };
        assert!((a[0].volume - expected).abs() < 1e-3, "{name}: {a:?}");

        let bad = stl(&[(tetrahedron().0, tetrahedron().1[..3].to_vec())]);
        let (x, y) = (
            stdio.import("open.stl", bad.as_bytes()).await,
            live.import("open.stl", bad.as_bytes()).await,
        );
        for result in [x, y] {
            assert!(result.is_err_and(|e| e.contains("open")));
        }
        pump.abort();
    }
    Ok(())
}

#[tokio::test]
async fn n1_no_solid_geometry_is_an_error() -> TestResult {
    let session = Session::blank().await?;
    session
        .refused("empty.3dm", &three_dm(&[], false)?, &["no mesh geometry"])
        .await?;
    session
        .refused("surface.3dm", &three_dm(&[], true)?, &["surface"])
        .await?;
    session
        .refused(
            "none.fcstd",
            &fcstd(&[("Sketcher::SketchObject", "Sketch", &[], 0.0)]),
            &["no solid geometry"],
        )
        .await?;
    session
        .refused("none.f3d", &f3d(""), &["no solid geometry"])
        .await
}

#[tokio::test]
async fn n2_a_partial_model_is_an_error_that_names_the_item() -> TestResult {
    let session = Session::blank().await?;
    for (kind, name) in [("PartDesign::Pad", "Pad"), ("Part::Feature", "Imported7")] {
        let file = fcstd(&[
            ("Part::Box", "Box", BLOCK_DIMS, 0.0),
            (kind, name, &[("Length", 4.0)], 0.0),
        ]);
        session.refused("part.fcstd", &file, &[kind, name]).await?;
    }
    let unknown = format!("{F3D_BOX}<Feature name=\"Web7\" kind=\"Rib\"/>");
    session
        .refused("part.f3d", &f3d(&unknown), &["Web7", "Rib"])
        .await?;
    let mixed = three_dm(&[block([0.0; 3], [1.0; 3])], true)?;
    session.refused("part.3dm", &mixed, &["surface"]).await
}

#[tokio::test]
async fn n3_open_non_manifold_and_two_shell_stl_are_errors() -> TestResult {
    let session = Session::blank().await?;
    let (positions, triangles) = tetrahedron();
    let open = stl(&[(positions.clone(), triangles[..3].to_vec())]);
    session
        .refused("open.stl", open.as_bytes(), &["open"])
        .await?;
    let mut fin = triangles.clone();
    fin.push([0, 1, 4]);
    let mut points = positions;
    points.push([10.0, -10.0, -10.0]);
    let fin = stl(&[(points, fin)]);
    session
        .refused("fin.stl", fin.as_bytes(), &["non-manifold"])
        .await?;
    let two = stl(&[
        block([0.0; 3], [10.0; 3]),
        block([30.0, 0.0, 0.0], [5.0; 3]),
    ]);
    session
        .refused("two.stl", two.as_bytes(), &["2 separate shells"])
        .await
}

#[tokio::test]
async fn n4_a_box_without_length_is_an_error() -> TestResult {
    let session = Session::blank().await?;
    let file = fcstd(&[(
        "Part::Box",
        "Plate",
        &[("Width", 30.0), ("Height", 7.0)],
        0.0,
    )]);
    session
        .refused("part.fcstd", &file, &["Plate", "Length"])
        .await
}

fn sphere(segments: usize, rings: usize, radius: f64) -> (Points, Triangles) {
    use std::f64::consts::PI;
    let single = |x: f64| f64::from(x as f32);
    let mut points = vec![[0.0, 0.0, -radius]];
    for i in 1..rings {
        let a = -PI / 2.0 + PI * i as f64 / rings as f64;
        for k in 0..segments {
            let t = 2.0 * PI * k as f64 / segments as f64;
            points
                .push([a.cos() * t.cos(), a.cos() * t.sin(), a.sin()].map(|v| single(radius * v)));
        }
    }
    points.push([0.0, 0.0, radius]);
    let mut triangles = Vec::new();
    for k in 0..segments {
        let j = (k + 1) % segments;
        triangles.push([0, 1 + j, 1 + k]);
        for i in 0..rings - 2 {
            let a = 1 + i * segments;
            let b = a + segments;
            triangles.push([a + k, a + j, b + j]);
            triangles.push([a + k, b + j, b + k]);
        }
        let a = 1 + (rings - 2) * segments;
        triangles.push([a + k, a + j, points.len() - 1]);
    }
    (points, triangles)
}

fn enclosed_volume((points, triangles): &(Points, Triangles)) -> f64 {
    triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| points[i]);
            (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0]))
                / 6.0
        })
        .sum()
}

#[tokio::test]
async fn c8_full_primitives_and_an_unmoved_part_import() -> TestResult {
    use std::f64::consts::PI;
    let cases: [(FcObject<'_>, f64); 4] = [
        (
            (
                "Part::Cylinder",
                "C",
                &[
                    ("Radius", 10.0),
                    ("Height", 5.0),
                    ("Angle", 360.0),
                    ("FirstAngle", 0.0),
                    ("SecondAngle", 0.0),
                ],
                0.0,
            ),
            500.0 * PI,
        ),
        (
            (
                "Part::Sphere",
                "S",
                &[
                    ("Radius", 10.0),
                    ("Angle1", -90.0),
                    ("Angle2", 90.0),
                    ("Angle3", 360.0),
                ],
                0.0,
            ),
            4000.0 / 3.0 * PI,
        ),
        (
            (
                "Part::Cone",
                "K",
                &[
                    ("Radius1", 5.0),
                    ("Radius2", 0.0),
                    ("Height", 9.0),
                    ("Angle", 360.0),
                ],
                0.0,
            ),
            75.0 * PI,
        ),
        (
            (
                "Part::Torus",
                "T",
                &[
                    ("Radius1", 10.0),
                    ("Radius2", 2.0),
                    ("Angle1", -180.0),
                    ("Angle2", 180.0),
                    ("Angle3", 360.0),
                ],
                0.0,
            ),
            80.0 * PI * PI,
        ),
    ];
    for (object, volume) in cases {
        let name = object.1;
        let session = Session::blank().await?;
        session
            .import(
                "p.fcstd",
                &fcstd(&[("App::Part", "Part", &[], 0.0), object]),
            )
            .await?;
        let solids = session.solids().await?;
        assert_eq!(solids.len(), 1, "{name}");
        assert!(
            (solids[0].volume - volume).abs() < volume * 1e-6,
            "{name}: {solids:?}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn c9_a_closed_sphere_with_fine_facets_imports() -> TestResult {
    let mesh = sphere(48, 24, 2.5);
    let volume = enclosed_volume(&mesh);
    let meshes = [mesh];
    for (name, bytes) in [
        ("s.stl", stl(&meshes).into_bytes()),
        ("s.obj", obj(&meshes).into_bytes()),
        ("s.3mf", three_mf(&meshes, IoUnit::Millimetre)?),
    ] {
        let session = Session::blank().await?;
        session.import(name, &bytes).await?;
        let solids = session.solids().await?;
        assert_eq!(solids.len(), 1, "{name}");
        assert!(
            (solids[0].volume - volume).abs() < volume * 1e-6,
            "{name}: {solids:?} {volume}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn n6_a_partial_primitive_is_an_error_that_names_the_angle() -> TestResult {
    let session = Session::blank().await?;
    let cylinder: &[(&str, f64)] = &[("Radius", 10.0), ("Height", 5.0)];
    let sphere_dims: &[(&str, f64)] = &[("Radius", 10.0)];
    let cone: &[(&str, f64)] = &[("Radius1", 5.0), ("Radius2", 0.0), ("Height", 9.0)];
    let torus: &[(&str, f64)] = &[("Radius1", 10.0), ("Radius2", 2.0)];
    for (kind, dims, setting, value) in [
        ("Part::Cylinder", cylinder, "Angle", 90.0),
        ("Part::Cylinder", cylinder, "FirstAngle", 10.0),
        ("Part::Cylinder", cylinder, "SecondAngle", 10.0),
        ("Part::Sphere", sphere_dims, "Angle1", 0.0),
        ("Part::Sphere", sphere_dims, "Angle2", 0.0),
        ("Part::Sphere", sphere_dims, "Angle3", 180.0),
        ("Part::Cone", cone, "Angle", 180.0),
        ("Part::Torus", torus, "Angle1", 0.0),
        ("Part::Torus", torus, "Angle2", 0.0),
        ("Part::Torus", torus, "Angle3", 90.0),
    ] {
        let mut properties = dims.to_vec();
        properties.push((setting, value));
        let file = fcstd(&[(kind, "Partial", &properties, 0.0)]);
        session
            .refused("p.fcstd", &file, &["Partial", setting])
            .await?;
    }
    Ok(())
}

#[tokio::test]
async fn n7_a_moved_container_is_an_error() -> TestResult {
    let session = Session::blank().await?;
    let moved = fcstd(&[
        ("App::Part", "Holder", &[], 100.0),
        ("Part::Box", "Box", BLOCK_DIMS, 0.0),
    ]);
    session.refused("a.fcstd", &moved, &["Holder"]).await?;
    let nested = fcstd(&[
        ("App::Part", "Outer", &[], 0.0),
        ("App::Part", "Inner", &[], 5.0),
        ("Part::Box", "Box", BLOCK_DIMS, 0.0),
    ]);
    session.refused("b.fcstd", &nested, &["Inner"]).await
}

#[tokio::test]
async fn n8_an_f3d_setting_that_is_not_applied_is_an_error() -> TestResult {
    let session = Session::blank().await?;
    for (attribute, value) in [
        ("angle", "90"),
        ("taper_deg", "5"),
        ("count", "3"),
        ("operation", "cut"),
    ] {
        let extra = format!(
            "{F3D_BOX}<Feature name=\"Set7\" kind=\"Extrude\" distance=\"5\" radius=\"2\" {attribute}=\"{value}\"/>"
        );
        session
            .refused("p.f3d", &f3d(&extra), &["Set7", attribute])
            .await?;
    }
    Ok(())
}

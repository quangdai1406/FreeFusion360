//! Every public geometry writer in `calibr-io` and `calibr-step` refuses empty input.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use cadr::brep::{
    BrepModel, ExtrudeConfig, MassProperties, OriginFeature, Profile2d, ProfileLoop2d,
    extrude_profile,
};
use calibr_io::{
    DxfBlockDef, DxfBlockInsert, DxfDocument, DxfExportConfig, GltfSceneNode, IgesConfig, IoMesh,
    IoUnit, PmiAnnotationSet, SvgExportConfig, ThreeMfConfig, UrdfLinkSpec, export_3mf,
    export_dxf_document, export_dxf_profiles, export_glb, export_glb_scene, export_iges,
    export_minimal_3dm, export_obj, export_solid_iges, export_step_with_pmi,
    export_step_with_pmi_anchors, export_stl_ascii, export_stl_binary, export_svg_profiles,
    export_urdf_robot, write_minimal_3dm_v7_test_bytes,
};
use calibr_step::{
    StepBody, StepBodyKind, StepExportConfig, StepPlacement, export_solid_step, export_step,
    export_step_assembly,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Outcome = Result<Result<(), String>, Box<dyn std::error::Error>>;

fn outcome<T, E: std::fmt::Display>(result: Result<T, E>) -> Result<(), String> {
    result.map(|_| ()).map_err(|e| e.to_string())
}

fn mesh(triangles: Vec<[usize; 3]>) -> IoMesh {
    IoMesh {
        name: "m".to_string(),
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: None,
        uvs: Vec::new(),
        triangles,
        triangle_faces: Vec::new(),
        color: None,
        material: None,
        foreign_metadata: None,
    }
}

fn node(mesh: Option<IoMesh>, children: Vec<GltfSceneNode>) -> GltfSceneNode {
    GltfSceneNode {
        name: "n".to_string(),
        mesh,
        translation: None,
        rotation: None,
        scale: None,
        children,
    }
}

fn mass() -> Result<MassProperties, Box<dyn std::error::Error>> {
    let outer = ProfileLoop2d::polygon(&[[0.0, 0.0], [4.0, 0.0], [4.0, 3.0]])?;
    let profile = Profile2d::xy(outer, Vec::new())?;
    let mut model = BrepModel::new();
    let (solid, _) = extrude_profile(
        &mut model,
        &profile,
        ExtrudeConfig::new(2.0, false, OriginFeature::new(1, 0)),
    )?;
    Ok(model.mass_properties(solid, 1.0)?)
}

fn empty_block_document() -> DxfDocument {
    let mut doc = DxfDocument::default();
    doc.blocks.insert(
        "EMPTY".to_string(),
        DxfBlockDef {
            name: "EMPTY".to_string(),
            base_point: [0.0, 0.0],
            entities: Vec::new(),
        },
    );
    doc.inserts.push(DxfBlockInsert {
        layer: "0".to_string(),
        block_name: "EMPTY".to_string(),
        position: [0.0, 0.0],
        scale: [1.0, 1.0],
        rotation_deg: 0.0,
    });
    doc
}

fn faceless() -> (BrepModel, cadr::brep::SolidId, Vec<StepBody>) {
    let mut model = BrepModel::new();
    let (solid, _) = model.create_solid_shell();
    let body = StepBody {
        name: "faceless".to_string(),
        kind: StepBodyKind::ClosedSolid(solid),
        color: None,
        face_colors: BTreeMap::new(),
        placement: StepPlacement::identity(),
    };
    (model, solid, vec![body])
}

fn cases() -> Result<Vec<(&'static str, Outcome)>, Box<dyn std::error::Error>> {
    let step = StepExportConfig::default();
    let iges = IgesConfig::default();
    let dxf = DxfExportConfig::default();
    let svg = SvgExportConfig::default();
    let mf = ThreeMfConfig::default();
    let pmi = PmiAnnotationSet::default();
    let empty = BrepModel::new();
    let (model, solid, bodies) = faceless();
    let no_tris = mesh(Vec::new());
    let link = UrdfLinkSpec {
        name: "l".to_string(),
        mesh_filename: "l.stl".to_string(),
        mass_props_mm: mass()?,
        visual_mesh: no_tris.clone(),
        color: None,
    };
    Ok(vec![
        (
            "export_stl_binary",
            Ok(outcome(export_stl_binary(&no_tris))),
        ),
        ("export_stl_ascii", Ok(outcome(export_stl_ascii(&no_tris)))),
        ("export_obj", Ok(outcome(export_obj(&[])))),
        (
            "export_obj",
            Ok(outcome(export_obj(std::slice::from_ref(&no_tris)))),
        ),
        ("export_3mf", Ok(outcome(export_3mf(&[], &mf)))),
        (
            "export_3mf",
            Ok(outcome(export_3mf(std::slice::from_ref(&no_tris), &mf))),
        ),
        ("export_glb", Ok(outcome(export_glb(&[])))),
        (
            "export_glb",
            Ok(outcome(export_glb(std::slice::from_ref(&no_tris)))),
        ),
        ("export_glb_scene", Ok(outcome(export_glb_scene(&[])))),
        (
            "export_glb_scene",
            Ok(outcome(export_glb_scene(&[node(
                None,
                vec![
                    node(Some(no_tris.clone()), Vec::new()),
                    node(None, Vec::new()),
                ],
            )]))),
        ),
        (
            "export_dxf_profiles",
            Ok(outcome(export_dxf_profiles(&[], &dxf))),
        ),
        (
            "export_dxf_document",
            Ok(outcome(export_dxf_document(&DxfDocument::default()))),
        ),
        (
            "export_dxf_document",
            Ok(outcome(export_dxf_document(&empty_block_document()))),
        ),
        (
            "export_svg_profiles",
            Ok(outcome(export_svg_profiles(&[], &svg))),
        ),
        (
            "export_minimal_3dm",
            Ok(outcome(export_minimal_3dm(70, &[], &[], &[], &[]))),
        ),
        (
            "write_minimal_3dm_v7_test_bytes",
            Ok(outcome(write_minimal_3dm_v7_test_bytes(&[], &[], &[], &[]))),
        ),
        (
            "export_urdf_robot",
            Ok(outcome(export_urdf_robot(
                "r",
                IoUnit::Millimetre,
                &[link],
                &[],
            ))),
        ),
        ("export_step", Ok(outcome(export_step(&empty, &[], &step)))),
        (
            "export_step",
            Ok(outcome(export_step(&model, &bodies, &step))),
        ),
        (
            "export_solid_step",
            Ok(outcome(export_solid_step(&model, solid, &step))),
        ),
        (
            "export_step_assembly",
            Ok(outcome(export_step_assembly(&empty, &[], &[], &step))),
        ),
        (
            "export_step_assembly",
            Ok(outcome(export_step_assembly(&model, &bodies, &[], &step))),
        ),
        (
            "export_step_with_pmi",
            Ok(outcome(export_step_with_pmi(&model, solid, &step, &pmi))),
        ),
        (
            "export_step_with_pmi_anchors",
            Ok(outcome(export_step_with_pmi_anchors(
                &model,
                solid,
                &[],
                &step,
                &pmi,
            ))),
        ),
        ("export_iges", Ok(outcome(export_iges(&empty, &iges)))),
        ("export_iges", Ok(outcome(export_iges(&model, &iges)))),
        (
            "export_solid_iges",
            Ok(outcome(export_solid_iges(&model, solid, &iges))),
        ),
    ])
}

#[test]
fn every_writer_refuses_empty_input() -> TestResult {
    let mut accepted = Vec::new();
    for (name, result) in cases()? {
        match result? {
            Err(message) if message.contains("no geometry") => {}
            other => accepted.push(format!("{name}: {other:?}")),
        }
    }
    assert!(accepted.is_empty(), "{accepted:#?}");
    Ok(())
}

fn public_writers(dir: &Path, found: &mut BTreeSet<String>) -> TestResult {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            public_writers(&path, found)?;
            continue;
        }
        for line in std::fs::read_to_string(&path)?.lines() {
            let Some(rest) = line.trim_start().strip_prefix("pub ") else {
                continue;
            };
            let rest = rest.strip_prefix("async ").unwrap_or(rest);
            let Some(rest) = rest.strip_prefix("fn ") else {
                continue;
            };
            if rest.starts_with("export_") || rest.starts_with("write_") {
                let name: String = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                found.insert(name);
            }
        }
    }
    Ok(())
}

#[test]
fn every_public_writer_is_in_the_empty_input_list() -> TestResult {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = BTreeSet::new();
    public_writers(&root.join("src"), &mut found)?;
    public_writers(&root.join("../calibr-step/src"), &mut found)?;
    found.remove("write_p21");
    let listed: BTreeSet<String> = cases()?.iter().map(|(n, _)| (*n).to_string()).collect();
    assert_eq!(found, listed);
    Ok(())
}

#[test]
fn an_empty_part_beside_a_real_one_still_exports() -> TestResult {
    let real = mesh(vec![[0, 1, 2]]);
    let both = [mesh(Vec::new()), real.clone()];
    export_obj(&both)?;
    export_3mf(&both, &ThreeMfConfig::default())?;
    export_glb(&both)?;
    export_glb_scene(&[node(
        Some(mesh(Vec::new())),
        vec![node(Some(real), Vec::new())],
    )])?;
    Ok(())
}

#[test]
fn an_empty_frame_link_beside_a_real_one_still_exports() -> TestResult {
    let link = |name: &str,
                triangles: Vec<[usize; 3]>|
     -> Result<UrdfLinkSpec, Box<dyn std::error::Error>> {
        Ok(UrdfLinkSpec {
            name: name.to_string(),
            mesh_filename: format!("{name}.stl"),
            mass_props_mm: mass()?,
            visual_mesh: mesh(triangles),
            color: None,
        })
    };
    let links = [link("frame", Vec::new())?, link("arm", vec![[0, 1, 2]])?];
    let bundle = export_urdf_robot("r", IoUnit::Millimetre, &links, &[])?;
    assert_eq!(bundle.meshes.keys().collect::<Vec<_>>(), ["arm.stl"]);
    assert_eq!(bundle.urdf_xml.matches("<link name=").count(), 2);
    assert_eq!(bundle.urdf_xml.matches("<visual>").count(), 1);
    assert_eq!(bundle.urdf_xml.matches("<collision>").count(), 1);
    assert_eq!(bundle.urdf_xml.matches("<inertial>").count(), 2);
    assert!(!bundle.urdf_xml.contains("frame.stl"));
    Ok(())
}

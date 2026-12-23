//! Imported STEP body feature: closed solids, loose surfaces, units, refusals, and caching.

use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::path::PathBuf;

use calibr_features::{
    EvaluatorConfig, PartEvaluation, evaluate_document, evaluate_document_with_store,
};
use calibr_model::{CstDocument, ModelStore, encode_payload};
use calibr_step::{
    P21Entity, P21File, P21Record, P21Value, StepAssemblyNode, StepBody, StepBodyKind,
    StepExportConfig, StepImportConfig, StepLengthUnit, StepPlacement, export_step,
    export_step_assembly, import_step, parse_p21, write_p21,
};

fn parametric_source(features: &str) -> String {
    format!("calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Part\"\n{features}")
}

fn evaluate_source(src: &str) -> Result<PartEvaluation, Box<dyn std::error::Error>> {
    let doc = CstDocument::parse(src)?;
    Ok(evaluate_document(
        &doc,
        None,
        &BTreeMap::new(),
        &EvaluatorConfig::default(),
    )?)
}

fn box_feature(dx: f64, dy: f64, dz: f64) -> String {
    format!(
        "feature 1 box \"Box\" body=1 {{\n    dx = {dx} mm\n    dy = {dy} mm\n    dz = {dz} mm\n}}\n"
    )
}

fn export_body(
    eval: &PartEvaluation,
    bid: calibr_model::BodyId,
    cfg: &StepExportConfig,
) -> Result<String, Box<dyn std::error::Error>> {
    let body = eval.bodies.get(&bid).ok_or("missing body")?;
    let kind = if body.open_shell.is_some() {
        let shell = body
            .solid
            .model
            .solids
            .get(body.solid.solid)
            .ok_or("missing carrier solid")?
            .outer_shell;
        StepBodyKind::OpenSurface(shell)
    } else {
        StepBodyKind::ClosedSolid(body.solid.solid)
    };
    let bodies = vec![StepBody {
        name: body.name.clone(),
        kind,
        color: None,
        face_colors: BTreeMap::new(),
        placement: StepPlacement::identity(),
    }];
    Ok(export_step(&body.solid.model, &bodies, cfg)?)
}

fn step_of_box(dx: f64, dy: f64, dz: f64) -> Result<String, Box<dyn std::error::Error>> {
    let eval = evaluate_source(&parametric_source(&box_feature(dx, dy, dz)))?;
    export_body(&eval, calibr_model::BodyId(1), &StepExportConfig::default())
}

/// Appends the DATA entities of `second` to `first`, renumbering `#n` past the largest id in `first`.
fn merge_step(first: &str, second: &str) -> Result<String, Box<dyn std::error::Error>> {
    let max_id = first
        .split('#')
        .skip(1)
        .filter_map(|part| {
            part.split(|c: char| !c.is_ascii_digit())
                .next()?
                .parse::<u64>()
                .ok()
        })
        .max()
        .unwrap_or(0);
    let data_start = second.find("DATA;").ok_or("no DATA section")? + "DATA;".len();
    let data_end = second.rfind("ENDSEC;").ok_or("no end of DATA")?;
    let mut shifted = String::new();
    let mut rest = &second[data_start..data_end];
    while let Some(pos) = rest.find('#') {
        shifted.push_str(&rest[..=pos]);
        let digits: String = rest[pos + 1..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        let number: u64 = digits.parse()?;
        shifted.push_str(&(number + max_id).to_string());
        rest = &rest[pos + 1 + digits.len()..];
    }
    shifted.push_str(rest);
    let first_end = first.rfind("ENDSEC;").ok_or("no end of DATA")?;
    Ok(format!(
        "{}{shifted}{}",
        &first[..first_end],
        &first[first_end..]
    ))
}

fn step_with_box_and_surface() -> Result<String, Box<dyn std::error::Error>> {
    let box_text = step_of_box(20.0, 20.0, 10.0)?;
    merge_step(&box_text, &step_of_surface()?)
}

fn step_of_surface() -> Result<String, Box<dyn std::error::Error>> {
    let src = concat!(
        "calibr 1\n",
        "units mm\n",
        "lifecycle in_work\n",
        "body 1 \"GuideSolid\"\n",
        "feature 1 extrude \"Block\" body=1 {\n",
        "    points = [[0 mm, 0 mm], [20 mm, 0 mm], [20 mm, 20 mm], [0 mm, 20 mm]]\n",
        "    distance = 10 mm\n",
        "}\n",
        "body 2 \"Sheet\"\n",
        "feature 2 boundary_surface \"EdgeFill\" body=2 deps=1 {\n",
        "    boundary_edges = 1:near:[10 mm, 0 mm, 0 mm] | 1:near:[20 mm, 0 mm, 5 mm] | 1:near:[10 mm, 0 mm, 10 mm] | 1:near:[0 mm, 0 mm, 5 mm]\n",
        "    continuity = g0\n",
        "}\n",
    );
    let eval = evaluate_source(src)?;
    export_body(&eval, calibr_model::BodyId(2), &StepExportConfig::default())
}

fn document_importing(step: &str) -> String {
    document_importing_in("mm", step)
}

fn document_importing_in(units: &str, step: &str) -> String {
    let payload = encode_payload(step);
    format!(
        "calibr 1\nunits {units}\nlifecycle in_work\nbody 1 \"Part\"\nstep_payload \"p1\" \"{payload}\"\nfeature 1 import \"Imported\" body=1 payload=\"p1\"\n"
    )
}

fn volume(eval: &PartEvaluation) -> f64 {
    eval.combined_mass.as_ref().map_or(0.0, |m| m.volume)
}

fn store_at(name: &str) -> Result<ModelStore, Box<dyn std::error::Error>> {
    let dir: PathBuf =
        std::env::temp_dir().join(format!("calibr_import_body_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    Ok(ModelStore::open(dir.join("cache.redb"))?)
}

#[test]
fn imported_box_has_the_same_volume() -> Result<(), Box<dyn std::error::Error>> {
    let eval = evaluate_source(&document_importing(&step_of_box(10.0, 20.0, 30.0)?))?;
    assert!(
        (volume(&eval) - 6000.0).abs() < 1e-6,
        "volume {}",
        volume(&eval)
    );
    Ok(())
}

#[test]
fn a_hole_can_be_cut_into_an_imported_body() -> Result<(), Box<dyn std::error::Error>> {
    let src = format!(
        "{}feature 2 hole \"Bore\" body=1 deps=1 {{\n    entry_point = [10 mm, 10 mm, 10 mm]\n    direction = -z\n    diameter = 6 mm\n}}\n",
        document_importing(&step_of_box(20.0, 20.0, 10.0)?)
    );
    let eval = evaluate_source(&src)?;
    let expected = 4000.0 - PI * 9.0 * 10.0;
    assert!(
        (volume(&eval) - expected).abs() < 1e-3,
        "volume {}",
        volume(&eval)
    );
    Ok(())
}

#[test]
fn a_solid_with_loose_surfaces_keeps_both() -> Result<(), Box<dyn std::error::Error>> {
    let eval = evaluate_source(&document_importing(&step_with_box_and_surface()?))?;
    let solids = eval
        .bodies
        .values()
        .filter(|b| b.open_shell.is_none())
        .count();
    let surfaces = eval
        .bodies
        .values()
        .filter(|b| b.open_shell.is_some())
        .count();
    assert_eq!(solids, 1);
    assert_eq!(surfaces, 1);
    assert!(
        (volume(&eval) - 4000.0).abs() < 1e-6,
        "volume {}",
        volume(&eval)
    );
    Ok(())
}

#[test]
fn a_surface_only_body_refuses_a_solid_operation() -> Result<(), Box<dyn std::error::Error>> {
    let src = format!(
        "{}feature 2 hole \"Bore\" body=1 deps=1 {{\n    entry_point = [10 mm, 10 mm, 10 mm]\n    direction = -z\n    diameter = 6 mm\n}}\n",
        document_importing(&step_of_surface()?)
    );
    let error = evaluate_source(&src).err().ok_or("expected an error")?;
    assert!(error.to_string().contains("surfaces only"), "{error}");
    Ok(())
}

#[test]
fn two_solids_are_refused() -> Result<(), Box<dyn std::error::Error>> {
    let two = merge_step(
        &step_of_box(10.0, 10.0, 10.0)?,
        &step_of_box(5.0, 5.0, 5.0)?,
    )?;
    let error = evaluate_source(&document_importing(&two))
        .err()
        .ok_or("expected an error")?;
    assert!(error.to_string().contains("2 bodies"), "{error}");
    Ok(())
}

#[test]
fn a_second_evaluation_with_a_store_hits_the_cache() -> Result<(), Box<dyn std::error::Error>> {
    let doc = CstDocument::parse(&document_importing(&step_of_box(10.0, 20.0, 30.0)?))?;
    let store = store_at("hit")?;
    let cfg = EvaluatorConfig::default();
    let (_, first) = evaluate_document_with_store(&doc, None, &BTreeMap::new(), &store, &cfg)?;
    assert_eq!(first.cache_misses, 1);
    let (eval, second) = evaluate_document_with_store(&doc, None, &BTreeMap::new(), &store, &cfg)?;
    assert_eq!(second.cache_hits, 1);
    assert_eq!(second.cache_misses, 0);
    assert!((volume(&eval) - 6000.0).abs() < 1e-6);
    Ok(())
}

#[test]
fn a_changed_payload_misses_the_cache() -> Result<(), Box<dyn std::error::Error>> {
    let store = store_at("miss")?;
    let cfg = EvaluatorConfig::default();
    let first = CstDocument::parse(&document_importing(&step_of_box(10.0, 20.0, 30.0)?))?;
    evaluate_document_with_store(&first, None, &BTreeMap::new(), &store, &cfg)?;
    let second = CstDocument::parse(&document_importing(&step_of_box(10.0, 20.0, 40.0)?))?;
    let (eval, stats) =
        evaluate_document_with_store(&second, None, &BTreeMap::new(), &store, &cfg)?;
    assert_eq!(stats.cache_hits, 0);
    assert_eq!(stats.cache_misses, 1);
    assert!((volume(&eval) - 8000.0).abs() < 1e-6);
    Ok(())
}

#[test]
fn an_inch_step_file_keeps_its_physical_size() -> Result<(), Box<dyn std::error::Error>> {
    let inch_cfg = StepExportConfig {
        unit: StepLengthUnit::Inch,
        ..StepExportConfig::default()
    };
    let eval = evaluate_source(&parametric_source(&box_feature(25.4, 25.4, 25.4)))?;
    let inch_text = export_body(&eval, calibr_model::BodyId(1), &inch_cfg)?;
    let imported = evaluate_source(&document_importing(&inch_text))?;
    assert!(
        (volume(&imported) - 16387.064).abs() < 1e-2,
        "volume {}",
        volume(&imported)
    );
    let inch_doc = evaluate_source(&document_importing_in("in", &inch_text))?;
    assert!(
        (volume(&inch_doc) - 16387.064).abs() < 1e-2,
        "volume {}",
        volume(&inch_doc)
    );
    let direct = import_step(&inch_text, &StepImportConfig::default())?;
    assert_eq!(direct.bodies.len(), 1);
    Ok(())
}

fn export_with_placements(
    eval: &PartEvaluation,
    placements: &[StepPlacement],
) -> Result<String, Box<dyn std::error::Error>> {
    let body = eval
        .bodies
        .get(&calibr_model::BodyId(1))
        .ok_or("missing body")?;
    let bodies: Vec<StepBody> = placements
        .iter()
        .map(|&placement| StepBody {
            name: body.name.clone(),
            kind: StepBodyKind::ClosedSolid(body.solid.solid),
            color: None,
            face_colors: BTreeMap::new(),
            placement,
        })
        .collect();
    Ok(export_step(
        &body.solid.model,
        &bodies,
        &StepExportConfig::default(),
    )?)
}

fn translated(x: f64) -> StepPlacement {
    StepPlacement::from_axis2([x, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0])
}

#[test]
fn a_single_part_under_a_root_node_is_imported() -> Result<(), Box<dyn std::error::Error>> {
    let eval = evaluate_source(&parametric_source(&box_feature(10.0, 10.0, 10.0)))?;
    let body = eval
        .bodies
        .get(&calibr_model::BodyId(1))
        .ok_or("missing body")?;
    let bodies = [StepBody {
        name: body.name.clone(),
        kind: StepBodyKind::ClosedSolid(body.solid.solid),
        color: None,
        face_colors: BTreeMap::new(),
        placement: StepPlacement::identity(),
    }];
    let tree = [StepAssemblyNode {
        name: "Root".to_string(),
        body_index: None,
        placement: StepPlacement::identity(),
        children: vec![StepAssemblyNode {
            name: "Part".to_string(),
            body_index: Some(0),
            placement: StepPlacement::identity(),
            children: Vec::new(),
        }],
    }];
    let step = export_step_assembly(
        &body.solid.model,
        &bodies,
        &tree,
        &StepExportConfig::default(),
    )?;
    let imported = evaluate_source(&document_importing(&step))?;
    assert!(imported.bodies.contains_key(&calibr_model::BodyId(1)));
    Ok(())
}

#[test]
fn a_placed_instance_is_refused_not_imported_at_the_origin()
-> Result<(), Box<dyn std::error::Error>> {
    let eval = evaluate_source(&parametric_source(&box_feature(10.0, 10.0, 10.0)))?;
    let placed = export_with_placements(&eval, &[translated(100.0)])?;
    let error = evaluate_source(&document_importing(&placed))
        .err()
        .ok_or("expected a placement refusal")?;
    assert!(error.to_string().contains("placement"), "{error}");
    Ok(())
}

#[test]
fn repeated_instances_of_one_solid_are_refused() -> Result<(), Box<dyn std::error::Error>> {
    let eval = evaluate_source(&parametric_source(&box_feature(10.0, 10.0, 10.0)))?;
    let three = export_with_placements(
        &eval,
        &[
            StepPlacement::identity(),
            StepPlacement::identity(),
            StepPlacement::identity(),
        ],
    )?;
    let error = evaluate_source(&document_importing(&three))
        .err()
        .ok_or("expected an assembly refusal")?;
    assert!(error.to_string().contains("assembly"), "{error}");
    Ok(())
}

fn document_with_import_and_second_body(step: &str) -> String {
    let payload = encode_payload(step);
    format!(
        "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Part\"\nbody 2 \"Blocker\"\nstep_payload \"p1\" \"{payload}\"\nfeature 1 import \"Imported\" body=1 payload=\"p1\"\nfeature 2 box \"Box\" body=2 {{\n    dx = 5 mm\n    dy = 5 mm\n    dz = 5 mm\n}}\n"
    )
}

#[test]
fn a_warm_cache_keeps_a_body_added_after_an_import() -> Result<(), Box<dyn std::error::Error>> {
    let step = step_with_box_and_surface()?;
    let without_second = CstDocument::parse(&document_importing(&step))?;
    let with_second = CstDocument::parse(&document_with_import_and_second_body(&step))?;
    let cfg = EvaluatorConfig::default();
    let store = store_at("auto_id")?;
    evaluate_document_with_store(&without_second, None, &BTreeMap::new(), &store, &cfg)?;
    let (warm, stats) =
        evaluate_document_with_store(&with_second, None, &BTreeMap::new(), &store, &cfg)?;
    assert_eq!(stats.cache_hits, 0);
    let cold = evaluate_document(&with_second, None, &BTreeMap::new(), &cfg)?;
    let shape = |eval: &PartEvaluation| {
        eval.bodies
            .iter()
            .map(|(id, b)| (id.0, b.open_shell.is_some()))
            .collect::<Vec<_>>()
    };
    assert_eq!(shape(&warm), shape(&cold));
    assert_eq!(shape(&warm).len(), 3);
    assert!((volume(&warm) - volume(&cold)).abs() < 1e-6);
    assert!(
        (volume(&warm) - 4125.0).abs() < 1e-6,
        "volume {}",
        volume(&warm)
    );
    Ok(())
}

fn add_entity(file: &mut P21File, name: &str, args: Vec<P21Value>) -> u64 {
    let id = file.entities.keys().next_back().copied().unwrap_or(0) + 1;
    file.entities.insert(
        id,
        P21Entity::Simple(P21Record {
            name: name.to_string(),
            args,
        }),
    );
    id
}

fn axis_at(file: &mut P21File, x: f64) -> u64 {
    let origin = add_entity(
        file,
        "CARTESIAN_POINT",
        vec![
            P21Value::String(String::new()),
            P21Value::List(vec![
                P21Value::Real(x),
                P21Value::Real(0.0),
                P21Value::Real(0.0),
            ]),
        ],
    );
    let z = add_entity(
        file,
        "DIRECTION",
        vec![
            P21Value::String(String::new()),
            P21Value::List(vec![
                P21Value::Real(0.0),
                P21Value::Real(0.0),
                P21Value::Real(1.0),
            ]),
        ],
    );
    let x_dir = add_entity(
        file,
        "DIRECTION",
        vec![
            P21Value::String(String::new()),
            P21Value::List(vec![
                P21Value::Real(1.0),
                P21Value::Real(0.0),
                P21Value::Real(0.0),
            ]),
        ],
    );
    add_entity(
        file,
        "AXIS2_PLACEMENT_3D",
        vec![
            P21Value::String(String::new()),
            P21Value::EntityRef(origin),
            P21Value::EntityRef(z),
            P21Value::EntityRef(x_dir),
        ],
    )
}

/// Adds a MAPPED_ITEM that places the representation `source_rep` at `x` millimetres.
fn mapped_copy(file: &mut P21File, source_rep: u64, x: f64) -> u64 {
    let origin = axis_at(file, 0.0);
    let map = add_entity(
        file,
        "REPRESENTATION_MAP",
        vec![P21Value::EntityRef(origin), P21Value::EntityRef(source_rep)],
    );
    let target = axis_at(file, x);
    add_entity(
        file,
        "MAPPED_ITEM",
        vec![
            P21Value::String(String::new()),
            P21Value::EntityRef(map),
            P21Value::EntityRef(target),
        ],
    )
}

fn only_entity(file: &P21File, name: &str) -> Result<u64, Box<dyn std::error::Error>> {
    let ids: Vec<u64> = file
        .entities
        .iter()
        .filter(|(_, ent)| ent.find_record(name).is_some())
        .map(|(&id, _)| id)
        .collect();
    match ids.as_slice() {
        [id] => Ok(*id),
        other => Err(format!("expected one {name}, found {}", other.len()).into()),
    }
}

fn record_args(file: &P21File, id: u64) -> Result<Vec<P21Value>, Box<dyn std::error::Error>> {
    let ent = file.entities.get(&id).ok_or("missing entity")?;
    Ok(ent.records().first().ok_or("empty entity")?.args.clone())
}

fn part_shape_ids(file: &P21File, body_rep: u64) -> Result<(u64, u64), Box<dyn std::error::Error>> {
    let context = match record_args(file, body_rep)?.get(2) {
        Some(P21Value::EntityRef(id)) => *id,
        _ => return Err("body representation has no context".into()),
    };
    let definition = file
        .entities
        .iter()
        .find_map(|(_, ent)| {
            let sdr = ent.find_record("SHAPE_DEFINITION_REPRESENTATION")?;
            match (sdr.args.first(), sdr.args.get(1)) {
                (Some(P21Value::EntityRef(pds)), Some(P21Value::EntityRef(rep)))
                    if *rep == body_rep =>
                {
                    Some(*pds)
                }
                _ => None,
            }
        })
        .ok_or("body representation has no shape definition")?;
    Ok((context, definition))
}

fn box_part_file() -> Result<(P21File, u64), Box<dyn std::error::Error>> {
    let file = parse_p21(&step_of_box(10.0, 20.0, 30.0)?)?;
    let body_rep = only_entity(&file, "ADVANCED_BREP_SHAPE_REPRESENTATION")?;
    Ok((file, body_rep))
}

#[test]
fn two_mapped_copies_on_the_part_shape_are_refused_under_a_root_node()
-> Result<(), Box<dyn std::error::Error>> {
    let eval = evaluate_source(&parametric_source(&box_feature(10.0, 20.0, 30.0)))?;
    let body = eval
        .bodies
        .get(&calibr_model::BodyId(1))
        .ok_or("missing body")?;
    let bodies = [StepBody {
        name: body.name.clone(),
        kind: StepBodyKind::ClosedSolid(body.solid.solid),
        color: None,
        face_colors: BTreeMap::new(),
        placement: StepPlacement::identity(),
    }];
    let tree = [StepAssemblyNode {
        name: "Root".to_string(),
        body_index: None,
        placement: StepPlacement::identity(),
        children: vec![StepAssemblyNode {
            name: "Part".to_string(),
            body_index: Some(0),
            placement: StepPlacement::identity(),
            children: Vec::new(),
        }],
    }];
    let text = export_step_assembly(
        &body.solid.model,
        &bodies,
        &tree,
        &StepExportConfig::default(),
    )?;
    let mut file = parse_p21(&text)?;
    let body_rep = only_entity(&file, "ADVANCED_BREP_SHAPE_REPRESENTATION")?;
    let (context, body_pds) = part_shape_ids(&file, body_rep)?;
    let copies = [
        mapped_copy(&mut file, body_rep, 0.0),
        mapped_copy(&mut file, body_rep, 50.0),
    ];
    let part_rep = add_entity(
        &mut file,
        "SHAPE_REPRESENTATION",
        vec![
            P21Value::String("Part".to_string()),
            P21Value::List(copies.iter().map(|&id| P21Value::EntityRef(id)).collect()),
            P21Value::EntityRef(context),
        ],
    );
    add_entity(
        &mut file,
        "SHAPE_DEFINITION_REPRESENTATION",
        vec![P21Value::EntityRef(body_pds), P21Value::EntityRef(part_rep)],
    );
    let error = evaluate_source(&document_importing(&write_p21(&file)))
        .err()
        .ok_or("expected an assembly refusal")?;
    assert!(error.to_string().contains("assembly"), "{error}");
    Ok(())
}

#[test]
fn identity_copies_on_draughting_views_do_not_count_as_instances()
-> Result<(), Box<dyn std::error::Error>> {
    for view in [
        "DRAUGHTING_MODEL",
        "PRESENTATION_REPRESENTATION",
        "REPRESENTATION",
    ] {
        let (mut file, body_rep) = box_part_file()?;
        let (context, _) = part_shape_ids(&file, body_rep)?;
        let copies = [
            mapped_copy(&mut file, body_rep, 0.0),
            mapped_copy(&mut file, body_rep, 0.0),
        ];
        add_entity(
            &mut file,
            view,
            vec![
                P21Value::String("view".to_string()),
                P21Value::List(copies.iter().map(|&id| P21Value::EntityRef(id)).collect()),
                P21Value::EntityRef(context),
            ],
        );
        let eval = evaluate_source(&document_importing(&write_p21(&file)))?;
        assert!(
            (volume(&eval) - 6000.0).abs() < 1e-6,
            "{view}: volume {}",
            volume(&eval)
        );
    }
    Ok(())
}

#[test]
fn repeated_identity_copies_on_a_shape_representation_are_refused()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut file, body_rep) = box_part_file()?;
    let (context, _) = part_shape_ids(&file, body_rep)?;
    let copies = [
        mapped_copy(&mut file, body_rep, 0.0),
        mapped_copy(&mut file, body_rep, 0.0),
    ];
    add_entity(
        &mut file,
        "SHAPE_REPRESENTATION",
        vec![
            P21Value::String("Part".to_string()),
            P21Value::List(copies.iter().map(|&id| P21Value::EntityRef(id)).collect()),
            P21Value::EntityRef(context),
        ],
    );
    let error = evaluate_source(&document_importing(&write_p21(&file)))
        .err()
        .ok_or("expected an assembly refusal")?;
    assert!(error.to_string().contains("assembly"), "{error}");
    Ok(())
}

/// A box part whose body representation is reached through a plain shape representation.
///
/// The plain representation is linked to the body by SHAPE_REPRESENTATION_RELATIONSHIP and
/// returned as the second id. The first id is the body representation.
fn srr_linked_box_file() -> Result<(P21File, u64, u64), Box<dyn std::error::Error>> {
    let (mut file, body_rep) = box_part_file()?;
    let (context, body_pds) = part_shape_ids(&file, body_rep)?;
    let shape = add_entity(
        &mut file,
        "SHAPE_REPRESENTATION",
        vec![
            P21Value::String("Shape".to_string()),
            P21Value::List(Vec::new()),
            P21Value::EntityRef(context),
        ],
    );
    add_entity(
        &mut file,
        "SHAPE_DEFINITION_REPRESENTATION",
        vec![P21Value::EntityRef(body_pds), P21Value::EntityRef(shape)],
    );
    add_entity(
        &mut file,
        "SHAPE_REPRESENTATION_RELATIONSHIP",
        vec![
            P21Value::String(String::new()),
            P21Value::String(String::new()),
            P21Value::EntityRef(shape),
            P21Value::EntityRef(body_rep),
        ],
    );
    Ok((file, shape, context))
}

/// Adds a geometric shape representation named `Part` whose items are the given MAPPED_ITEMs.
fn add_part_representation(file: &mut P21File, items: &[u64], context: u64) -> u64 {
    add_entity(
        file,
        "SHAPE_REPRESENTATION",
        vec![
            P21Value::String("Part".to_string()),
            P21Value::List(items.iter().map(|&id| P21Value::EntityRef(id)).collect()),
            P21Value::EntityRef(context),
        ],
    )
}

fn refusal_of(file: &P21File) -> Result<String, Box<dyn std::error::Error>> {
    let error = evaluate_source(&document_importing(&write_p21(file)))
        .err()
        .ok_or("expected the import to be refused")?;
    Ok(error.to_string())
}

#[test]
fn srr_linked_copies_at_two_places_are_refused() -> Result<(), Box<dyn std::error::Error>> {
    let (mut file, shape, context) = srr_linked_box_file()?;
    let copies = [
        mapped_copy(&mut file, shape, 0.0),
        mapped_copy(&mut file, shape, 100.0),
    ];
    add_part_representation(&mut file, &copies, context);
    let message = refusal_of(&file)?;
    assert!(message.contains("assembly"), "{message}");
    Ok(())
}

#[test]
fn a_single_srr_linked_copy_placed_away_from_identity_is_refused()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut file, shape, context) = srr_linked_box_file()?;
    let copy = mapped_copy(&mut file, shape, 100.0);
    add_part_representation(&mut file, &[copy], context);
    let message = refusal_of(&file)?;
    assert!(message.contains("placement"), "{message}");
    Ok(())
}

#[test]
fn srr_linked_identity_copies_are_refused_as_instances() -> Result<(), Box<dyn std::error::Error>> {
    let (mut file, shape, context) = srr_linked_box_file()?;
    let copies = [
        mapped_copy(&mut file, shape, 0.0),
        mapped_copy(&mut file, shape, 0.0),
    ];
    add_part_representation(&mut file, &copies, context);
    let message = refusal_of(&file)?;
    assert!(message.contains("assembly"), "{message}");
    Ok(())
}

#[test]
fn nested_copies_of_a_representation_holding_one_are_refused()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut file, shape, context) = srr_linked_box_file()?;
    let inner_copy = mapped_copy(&mut file, shape, 0.0);
    let inner = add_part_representation(&mut file, &[inner_copy], context);
    let copies = [
        mapped_copy(&mut file, inner, 0.0),
        mapped_copy(&mut file, inner, 100.0),
    ];
    add_part_representation(&mut file, &copies, context);
    let message = refusal_of(&file)?;
    assert!(message.contains("assembly"), "{message}");
    Ok(())
}

#[test]
fn copies_on_a_part_shape_viewed_by_a_draughting_model_are_refused()
-> Result<(), Box<dyn std::error::Error>> {
    let (mut file, body_rep) = box_part_file()?;
    let (context, _) = part_shape_ids(&file, body_rep)?;
    let copies = [
        mapped_copy(&mut file, body_rep, 0.0),
        mapped_copy(&mut file, body_rep, 50.0),
    ];
    let part = add_part_representation(&mut file, &copies, context);
    let view_copy = mapped_copy(&mut file, part, 0.0);
    add_entity(
        &mut file,
        "DRAUGHTING_MODEL",
        vec![
            P21Value::String("view".to_string()),
            P21Value::List(vec![P21Value::EntityRef(view_copy)]),
            P21Value::EntityRef(context),
        ],
    );
    let message = refusal_of(&file)?;
    assert!(message.contains("assembly"), "{message}");
    Ok(())
}

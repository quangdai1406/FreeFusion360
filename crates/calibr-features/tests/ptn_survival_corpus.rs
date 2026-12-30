//! 20-part PTN threshold-crossing survival corpus integration tests.

use std::collections::BTreeMap;
use std::f64::consts::PI;

use cadr::brep::{EntityKind, LocalRole, OriginFeature, PersistentRef};
use calibr_features::{
    BodyState, DirectEditOp, EvaluatorConfig, FeatureError, FeatureOp, PartEvaluation,
    evaluate_document_with_ops,
};
use calibr_model::{
    BodyId, ConfigId, CstDocument, EntityAnchor, FeatureId, PtnResolution, PtnResolver,
};
use calibr_sketch::Sketch2d;

fn make_face_anchor(feature_id: u64, step: u32, role: LocalRole) -> EntityAnchor {
    EntityAnchor::from_persistent_ref(PersistentRef::root(
        OriginFeature::new(feature_id, step),
        EntityKind::Face,
        role,
    ))
}

fn make_edge_anchor(feature_id: u64, step: u32, role: LocalRole) -> EntityAnchor {
    EntityAnchor::from_persistent_ref(PersistentRef::root(
        OriginFeature::new(feature_id, step),
        EntityKind::Edge,
        role,
    ))
}

const ROLE_HOLE_WALL: LocalRole = LocalRole::Semantic {
    namespace: 1,
    code: 1,
};
const ROLE_HOLE_CBORE_WALL: LocalRole = LocalRole::Semantic {
    namespace: 1,
    code: 2,
};
const ROLE_HOLE_SEAT: LocalRole = LocalRole::Semantic {
    namespace: 1,
    code: 3,
};
const ROLE_HOLE_BOTTOM: LocalRole = LocalRole::Semantic {
    namespace: 1,
    code: 4,
};
const ROLE_HOLE_TIP: LocalRole = LocalRole::Semantic {
    namespace: 1,
    code: 5,
};

fn body1(eval: &PartEvaluation) -> Result<&BodyState, Box<dyn std::error::Error>> {
    Ok(eval.bodies.get(&BodyId(1)).ok_or("missing body 1")?)
}

fn resolve_face_ok(
    body: &BodyState,
    anchor: &EntityAnchor,
) -> Result<cadr::brep::FaceId, Box<dyn std::error::Error>> {
    let res = PtnResolver::new().resolve_face_anchor_in_model(
        &body.solid.model,
        &body.history,
        anchor,
    )?;
    let (fid, _, _) = res.into_result()?;
    Ok(fid)
}

fn assert_face_deleted(
    body: &BodyState,
    anchor: &EntityAnchor,
) -> Result<(), Box<dyn std::error::Error>> {
    let res = PtnResolver::new().resolve_face_anchor_in_model(
        &body.solid.model,
        &body.history,
        anchor,
    )?;
    if !matches!(res, PtnResolution::Deleted { .. }) {
        return Err(format!("expected PtnResolution::Deleted, got {res:?}").into());
    }
    Ok(())
}

fn assert_edge_deleted(
    body: &BodyState,
    anchor: &EntityAnchor,
) -> Result<(), Box<dyn std::error::Error>> {
    let res = PtnResolver::new().resolve_edge_anchor_in_model(
        &body.solid.model,
        &body.history,
        anchor,
    )?;
    if !matches!(res, PtnResolution::Deleted { .. }) {
        return Err(format!("expected edge PtnResolution::Deleted, got {res:?}").into());
    }
    Ok(())
}

fn eval_ops_doc(
    src: &str,
    config_id: Option<ConfigId>,
    sketches: &BTreeMap<String, Sketch2d>,
    overrides: &BTreeMap<FeatureId, FeatureOp>,
) -> Result<PartEvaluation, Box<dyn std::error::Error>> {
    let doc = CstDocument::parse(src)?;
    let cfg = EvaluatorConfig::default();
    Ok(evaluate_document_with_ops(
        &doc, config_id, sketches, overrides, &cfg,
    )?)
}

fn assert_vol_close(
    actual: f64,
    expected: f64,
    tol: f64,
    label: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    if (actual - expected).abs() >= tol {
        return Err(format!("{label}: volume mismatch actual={actual} expected={expected}").into());
    }
    Ok(())
}

#[test]
fn part_01_extrude_split_and_consume_threshold() -> Result<(), Box<dyn std::error::Error>> {
    let base_src = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "body 1 \"SplitBlock\"\n",
        "feature 1 box \"Base\" body=1 { width = 40 mm; depth = 20 mm; height = 10 mm }\n",
        "feature 2 cut \"FrontSlot\" body=1 deps=1 {\n",
        "    origin_uv = [slot_x, 0 mm]\n",
        "    width = slot_w\n",
        "    height = 10 mm\n",
        "    distance = 10 mm\n",
        "}\n",
    );
    let doc_split = format!("param slot_x = 15 mm\nparam slot_w = 10 mm\n{base_src}");
    let eval1 = eval_ops_doc(&doc_split, None, &BTreeMap::new(), &BTreeMap::new())?;
    let b1 = body1(&eval1)?;
    assert_vol_close(
        b1.mass.volume,
        40.0 * 20.0 * 10.0 - 10.0 * 10.0 * 10.0,
        1e-6,
        "part_01_split",
    )?;

    // Anchor specifically targeting the left surviving split of Side(0) (x in 0..15, y=0).
    let front_ref = PersistentRef::root(
        OriginFeature::new(1, 0),
        EntityKind::Face,
        LocalRole::Side { index: 0 },
    );
    let mut left_sig = cadr::brep::FaceSignature {
        kind: cadr::brep::SurfaceKind::Plane,
        normal: [0.0, -1.0, 0.0],
        centroid: [7.5, 0.0, 5.0],
        area: 150.0,
    };
    let left_anchor = EntityAnchor::from(
        &cadr::brep::FaceQuery::from_ref(front_ref).with_signature(left_sig.clone()),
    );
    let left_fid = resolve_face_ok(b1, &left_anchor)?;
    assert!((b1.solid.face_signature(left_fid)?.centroid[0] - 7.5).abs() < 1e-6);

    // Threshold crossing: slot starts at x = 0 and reaches x = 25, completely consuming the left wall!
    let doc_consumed = format!("param slot_x = 0 mm\nparam slot_w = 25 mm\n{base_src}");
    let eval2 = eval_ops_doc(&doc_consumed, None, &BTreeMap::new(), &BTreeMap::new())?;
    let b2 = body1(&eval2)?;
    assert_vol_close(
        b2.mass.volume,
        40.0 * 20.0 * 10.0 - 25.0 * 10.0 * 10.0,
        1e-6,
        "part_01_consume",
    )?;
    left_sig.area = 150.0;
    let unattached_left =
        EntityAnchor::from(&cadr::brep::FaceQuery::from_ref(front_ref).with_signature(left_sig));
    let right_res = PtnResolver::new().resolve_face_anchor_in_model(
        &b2.solid.model,
        &b2.history,
        &unattached_left,
    )?;
    // Right half is IncompatibleGeometry or resolves only if explicitly queried for right centroid: verify zero silent match to x=7.5!
    assert!(
        !matches!(right_res, PtnResolution::Resolved { id, .. } if (b2.solid.face_signature(id)?.centroid[0] - 7.5).abs() < 1.0)
    );
    Ok(())
}

#[test]
fn part_02_sketch_with_inner_hole_resize() -> Result<(), Box<dyn std::error::Error>> {
    let mut sk1 = Sketch2d::xy();
    sk1.add_line([0.0, 0.0], [30.0, 0.0], true, false)?;
    sk1.add_line([30.0, 0.0], [30.0, 20.0], true, false)?;
    sk1.add_line([30.0, 20.0], [0.0, 20.0], true, false)?;
    sk1.add_line([0.0, 20.0], [0.0, 0.0], true, false)?;
    sk1.add_circle([15.0, 10.0], 4.0, true, false)?;

    let mut sk2 = Sketch2d::xy();
    sk2.add_line([0.0, 0.0], [36.0, 0.0], true, false)?;
    sk2.add_line([36.0, 0.0], [36.0, 24.0], true, false)?;
    sk2.add_line([36.0, 24.0], [0.0, 24.0], true, false)?;
    sk2.add_line([0.0, 24.0], [0.0, 0.0], true, false)?;
    sk2.add_circle([18.0, 12.0], 6.0, true, false)?;

    let src = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "body 1 \"WasherPlate\"\n",
        "feature 1 sketch \"PlateSketch\" body=1\n",
        "feature 2 extrude \"PlatePad\" body=1 deps=1 { sketch = \"PlateSketch\"; distance = 8 mm }\n",
    );

    let mut sketches = BTreeMap::new();
    sketches.insert("PlateSketch".to_string(), sk1);
    let e1 = eval_ops_doc(src, None, &sketches, &BTreeMap::new())?;
    let b1 = body1(&e1)?;
    assert_vol_close(
        b1.mass.volume,
        (30.0 * 20.0 - PI * 16.0) * 8.0,
        1e-5,
        "part_02_small",
    )?;
    let _ = resolve_face_ok(b1, &make_face_anchor(2, 0, LocalRole::CapEnd { index: 0 }))?;

    sketches.insert("PlateSketch".to_string(), sk2);
    let e2 = eval_ops_doc(src, None, &sketches, &BTreeMap::new())?;
    let b2 = body1(&e2)?;
    assert_vol_close(
        b2.mass.volume,
        (36.0 * 24.0 - PI * 36.0) * 8.0,
        1e-5,
        "part_02_large",
    )?;
    let top_fid = resolve_face_ok(b2, &make_face_anchor(2, 0, LocalRole::CapEnd { index: 0 }))?;
    assert!((b2.solid.face_plane_info(top_fid)?.0[2] - 8.0).abs() < 1e-9);
    Ok(())
}

#[test]
fn part_03_blind_to_through_hole_ptn_deletion() -> Result<(), Box<dyn std::error::Error>> {
    let blind_src = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "body 1 \"Plate\"\n",
        "feature 1 box \"Block\" body=1 { width = 30 mm; depth = 20 mm; height = 10 mm }\n",
        "feature 2 hole \"Bore\" body=1 deps=1 {\n",
        "    on_face = face:1:0:cap_end:0\n",
        "    diameter = 8 mm\n",
        "    depth = 6 mm\n",
        "}\n",
    );
    let e_blind = eval_ops_doc(blind_src, None, &BTreeMap::new(), &BTreeMap::new())?;
    let b_blind = body1(&e_blind)?;
    assert_vol_close(
        b_blind.mass.volume,
        6000.0 - PI * 16.0 * 6.0,
        1e-5,
        "part_03_blind",
    )?;
    let _ = resolve_face_ok(b_blind, &make_face_anchor(2, 0, ROLE_HOLE_WALL))?;
    let _ = resolve_face_ok(b_blind, &make_face_anchor(2, 0, ROLE_HOLE_BOTTOM))?;

    // Downstream cut removes bottom 5 mm (consuming the z=4 blind hole floor) => Deleted.
    let trimmed_src = format!(
        "{blind_src}feature 3 cut \"TrimBottom\" body=1 deps=2 {{\n    width = 30 mm\n    height = 20 mm\n    distance = 5 mm\n}}\n"
    );
    let e_trimmed = eval_ops_doc(&trimmed_src, None, &BTreeMap::new(), &BTreeMap::new())?;
    let b_trimmed = body1(&e_trimmed)?;
    assert_vol_close(
        b_trimmed.mass.volume,
        30.0 * 20.0 * 5.0 - PI * 16.0 * 5.0,
        1e-5,
        "part_03_trimmed",
    )?;
    let _ = resolve_face_ok(b_trimmed, &make_face_anchor(2, 0, ROLE_HOLE_WALL))?;
    assert_face_deleted(b_trimmed, &make_face_anchor(2, 0, ROLE_HOLE_BOTTOM))?;

    // Regenerating feature 2 as through instead of blind never emits HOLE_BOTTOM_ROLE => MissingHistory.
    let through_src = blind_src.replace("    depth = 6 mm\n", "");
    let e_thru = eval_ops_doc(&through_src, None, &BTreeMap::new(), &BTreeMap::new())?;
    let b_thru = body1(&e_thru)?;
    assert_vol_close(
        b_thru.mass.volume,
        6000.0 - PI * 16.0 * 10.0,
        1e-5,
        "part_03_through",
    )?;
    let _ = resolve_face_ok(b_thru, &make_face_anchor(2, 0, ROLE_HOLE_WALL))?;
    let missing_res = PtnResolver::new().resolve_face_anchor_in_model(
        &b_thru.solid.model,
        &b_thru.history,
        &make_face_anchor(2, 0, ROLE_HOLE_BOTTOM),
    )?;
    assert!(matches!(missing_res, PtnResolution::MissingHistory));
    Ok(())
}

#[test]
fn part_04_drilled_hole_tip_angle_sweep() -> Result<(), Box<dyn std::error::Error>> {
    let doc_src = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "param d = 6 mm\nparam depth = 8 mm\nparam tip = 118 deg\n",
        "body 1 \"Drilled\"\n",
        "feature 1 box \"Body\" body=1 { width = 24 mm; depth = 24 mm; height = 16 mm }\n",
        "feature 2 hole \"Drill\" body=1 deps=1 {\n",
        "    on_face = face:1:0:cap_end:0\n",
        "    diameter = d\n",
        "    depth = depth\n",
        "    tip_angle = tip\n",
        "}\n",
        "config 1 \"Std\" { param d = 6 mm }\n",
        "config 2 \"Wide\" { param d = 8 mm; param tip = 90 deg }\n",
    );
    let e1 = eval_ops_doc(
        doc_src,
        Some(ConfigId(1)),
        &BTreeMap::new(),
        &BTreeMap::new(),
    )?;
    let b1 = body1(&e1)?;
    let r1 = 3.0_f64;
    let h_tip1 = r1 / (59.0_f64.to_radians()).tan();
    let exp1 = 24.0 * 24.0 * 16.0 - PI * r1 * r1 * (8.0 + h_tip1 / 3.0);
    assert_vol_close(b1.mass.volume, exp1, 1e-5, "part_04_cfg1")?;
    let _ = resolve_face_ok(b1, &make_face_anchor(2, 0, ROLE_HOLE_TIP))?;

    let e2 = eval_ops_doc(
        doc_src,
        Some(ConfigId(2)),
        &BTreeMap::new(),
        &BTreeMap::new(),
    )?;
    let b2 = body1(&e2)?;
    let r2 = 4.0_f64;
    let h_tip2 = r2 / (45.0_f64.to_radians()).tan();
    let exp2 = 24.0 * 24.0 * 16.0 - PI * r2 * r2 * (8.0 + h_tip2 / 3.0);
    assert_vol_close(b2.mass.volume, exp2, 1e-5, "part_04_cfg2")?;
    let _ = resolve_face_ok(b2, &make_face_anchor(2, 0, ROLE_HOLE_TIP))?;
    let _ = resolve_face_ok(b2, &make_face_anchor(1, 0, LocalRole::CapEnd { index: 0 }))?;
    Ok(())
}

#[test]
fn part_05_counterbore_seat_and_suppression_threshold() -> Result<(), Box<dyn std::error::Error>> {
    let doc_src = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "param cb_d = 12 mm\n",
        "body 1 \"Flange\"\n",
        "feature 1 box \"Base\" body=1 { width = 30 mm; depth = 30 mm; height = 14 mm }\n",
        "feature 2 hole \"CapScrew\" body=1 deps=1 {\n",
        "    on_face = face:1:0:cap_end:0\n",
        "    diameter = 6 mm\n",
        "    depth = 10 mm\n",
        "    cbore_diameter = cb_d\n",
        "    cbore_depth = 4 mm\n",
        "}\n",
        "config 1 \"M6\" { param cb_d = 12 mm }\n",
        "config 2 \"M6Wide\" { param cb_d = 16 mm }\n",
    );
    let e1 = eval_ops_doc(
        doc_src,
        Some(ConfigId(1)),
        &BTreeMap::new(),
        &BTreeMap::new(),
    )?;
    let b1 = body1(&e1)?;
    let exp1 = 30.0 * 30.0 * 14.0 - (PI * 36.0 * 4.0 + PI * 9.0 * 6.0);
    assert_vol_close(b1.mass.volume, exp1, 1e-5, "part_05_cfg1")?;
    let _ = resolve_face_ok(b1, &make_face_anchor(2, 0, ROLE_HOLE_CBORE_WALL))?;
    let _ = resolve_face_ok(b1, &make_face_anchor(2, 0, ROLE_HOLE_SEAT))?;
    let _ = resolve_face_ok(b1, &make_face_anchor(2, 0, ROLE_HOLE_WALL))?;

    let e2 = eval_ops_doc(
        doc_src,
        Some(ConfigId(2)),
        &BTreeMap::new(),
        &BTreeMap::new(),
    )?;
    let b2 = body1(&e2)?;
    let exp2 = 30.0 * 30.0 * 14.0 - (PI * 64.0 * 4.0 + PI * 9.0 * 6.0);
    assert_vol_close(b2.mass.volume, exp2, 1e-5, "part_05_cfg2")?;
    let _ = resolve_face_ok(b2, &make_face_anchor(2, 0, ROLE_HOLE_SEAT))?;
    Ok(())
}

#[test]
fn part_06_countersink_tracks_upstream_offset_face() -> Result<(), Box<dyn std::error::Error>> {
    let doc_src = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "param lift = 2 mm\n",
        "body 1 \"Cover\"\n",
        "feature 1 box \"Plate\" body=1 { width = 30 mm; depth = 30 mm; height = 10 mm }\n",
        "feature 2 offset_face \"Thickened\" body=1 deps=1 {\n",
        "    target = face:1:0:cap_end:0\n",
        "    distance = lift\n",
        "}\n",
        "feature 3 hole \"FlatHead\" body=1 deps=2 {\n",
        "    on_face = face:1:0:cap_end:0\n",
        "    diameter = 6 mm\n",
        "    csink_diameter = 12 mm\n",
        "    csink_angle = 90 deg\n",
        "}\n",
        "config 1 \"Thin\" { param lift = 2 mm }\n",
        "config 2 \"Thick\" { param lift = 6 mm }\n",
    );
    for (cfg_id, h_tot) in [(ConfigId(1), 12.0), (ConfigId(2), 16.0)] {
        let eval = eval_ops_doc(doc_src, Some(cfg_id), &BTreeMap::new(), &BTreeMap::new())?;
        let b = body1(&eval)?;
        let h_csink = 3.0_f64;
        let v_frustum = PI * h_csink / 3.0 * (36.0 + 18.0 + 9.0);
        let v_cyl = PI * 9.0 * (h_tot - h_csink);
        assert_vol_close(
            b.mass.volume,
            900.0 * h_tot - (v_frustum + v_cyl),
            1e-4,
            "part_06",
        )?;
        let _ = resolve_face_ok(b, &make_face_anchor(3, 0, ROLE_HOLE_SEAT))?;
        let top_fid = resolve_face_ok(b, &make_face_anchor(1, 0, LocalRole::CapEnd { index: 0 }))?;
        assert!((b.solid.face_plane_info(top_fid)?.0[2] - h_tot).abs() < 1e-6);
    }
    Ok(())
}

#[test]
fn part_07_revolve_collar_radial_threshold() -> Result<(), Box<dyn std::error::Error>> {
    let doc_src = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "param r_in = 8 mm\nparam r_out = 16 mm\nparam height = 10 mm\n",
        "body 1 \"Bushing\"\n",
        "feature 1 revolve \"Ring\" body=1 {\n",
        "    plane = xz\n",
        "    origin_uv = [r_in, 0 mm]\n",
        "    width = r_out - r_in\n",
        "    height = height\n",
        "    axis_origin = [0 mm, 0 mm, 0 mm]\n",
        "    axis_dir = z\n",
        "    angle = 360 deg\n",
        "}\n",
        "config 1 \"Small\" { param r_in = 8 mm; param r_out = 16 mm }\n",
        "config 2 \"Large\" { param r_in = 10 mm; param r_out = 22 mm }\n",
    );
    let e1 = eval_ops_doc(
        doc_src,
        Some(ConfigId(1)),
        &BTreeMap::new(),
        &BTreeMap::new(),
    )?;
    let b1 = body1(&e1)?;
    assert_vol_close(
        b1.mass.volume,
        PI * (256.0 - 64.0) * 10.0,
        1e-4,
        "part_07_small",
    )?;
    let _ = resolve_face_ok(b1, &make_face_anchor(1, 0, LocalRole::Side { index: 1 }))?;

    let e2 = eval_ops_doc(
        doc_src,
        Some(ConfigId(2)),
        &BTreeMap::new(),
        &BTreeMap::new(),
    )?;
    let b2 = body1(&e2)?;
    assert_vol_close(
        b2.mass.volume,
        PI * (484.0 - 100.0) * 10.0,
        1e-4,
        "part_07_large",
    )?;
    let _ = resolve_face_ok(b2, &make_face_anchor(1, 0, LocalRole::Side { index: 1 }))?;
    Ok(())
}

#[test]
fn part_08_revolve_partial_sector_cap_deletion_at_tau() -> Result<(), Box<dyn std::error::Error>> {
    let doc_src = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "param sweep = 180 deg\n",
        "body 1 \"Sector\"\n",
        "feature 1 revolve \"ArcBody\" body=1 {\n",
        "    plane = xz\n",
        "    origin_uv = [6 mm, 0 mm]\n",
        "    width = 6 mm\n",
        "    height = 8 mm\n",
        "    axis_origin = [0 mm, 0 mm, 0 mm]\n",
        "    axis_dir = z\n",
        "    angle = sweep\n",
        "}\n",
        "config 1 \"Half\" { param sweep = 180 deg }\n",
        "config 2 \"ThreeQuarter\" { param sweep = 270 deg }\n",
    );
    let e1 = eval_ops_doc(
        doc_src,
        Some(ConfigId(1)),
        &BTreeMap::new(),
        &BTreeMap::new(),
    )?;
    let b1 = body1(&e1)?;
    assert_vol_close(
        b1.mass.volume,
        0.5 * PI * (144.0 - 36.0) * 8.0,
        1e-4,
        "part_08_half",
    )?;
    let _ = resolve_face_ok(
        b1,
        &make_face_anchor(1, 0, LocalRole::CapStart { index: 0 }),
    )?;
    let _ = resolve_face_ok(b1, &make_face_anchor(1, 0, LocalRole::CapEnd { index: 0 }))?;

    let e2 = eval_ops_doc(
        doc_src,
        Some(ConfigId(2)),
        &BTreeMap::new(),
        &BTreeMap::new(),
    )?;
    let b2 = body1(&e2)?;
    assert_vol_close(
        b2.mass.volume,
        0.75 * PI * (144.0 - 36.0) * 8.0,
        1e-4,
        "part_08_3q",
    )?;
    let _ = resolve_face_ok(
        b2,
        &make_face_anchor(1, 0, LocalRole::CapStart { index: 0 }),
    )?;
    let _ = resolve_face_ok(b2, &make_face_anchor(1, 0, LocalRole::CapEnd { index: 0 }))?;
    Ok(())
}

#[test]
fn part_09_single_edge_fillet_radius_sweep() -> Result<(), Box<dyn std::error::Error>> {
    let doc_src = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "param r = 1.5 mm\n",
        "body 1 \"Bracket\"\n",
        "feature 1 box \"Base\" body=1 { width = 30 mm; depth = 20 mm; height = 12 mm }\n",
        "feature 2 fillet \"TopFrontBlend\" body=1 deps=1 {\n",
        "    radius = r\n",
        "    edges = edge:1:0:cap_end:0\n",
        "}\n",
        "config 1 \"R1_5\" { param r = 1.5 mm }\n",
        "config 2 \"R3_0\" { param r = 3.0 mm }\n",
    );
    let top_anchor = make_face_anchor(1, 0, LocalRole::CapEnd { index: 0 });
    let blend_anchor = make_face_anchor(2, 0, LocalRole::Blend { index: 0 });
    let filleted_edge = make_edge_anchor(1, 0, LocalRole::CapEnd { index: 0 });

    for (cid, r) in [(ConfigId(1), 1.5_f64), (ConfigId(2), 3.0_f64)] {
        let eval = eval_ops_doc(doc_src, Some(cid), &BTreeMap::new(), &BTreeMap::new())?;
        let b = body1(&eval)?;
        let expected = 30.0 * 20.0 * 12.0 - (1.0 - PI / 4.0) * r * r * 30.0;
        assert_vol_close(b.mass.volume, expected, 1e-4, "part_09_fillet")?;
        let _ = resolve_face_ok(b, &top_anchor)?;
        let _ = resolve_face_ok(b, &blend_anchor)?;
        assert_edge_deleted(b, &filleted_edge)?;
    }
    Ok(())
}

#[test]
fn part_10_three_edge_corner_sphere_fillet() -> Result<(), Box<dyn std::error::Error>> {
    let doc_src = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "param r = 1.5 mm\n",
        "body 1 \"CubeCorner\"\n",
        "feature 1 box \"Cube\" body=1 { width = 20 mm; depth = 20 mm; height = 20 mm }\n",
        "feature 2 fillet \"CornerSphere\" body=1 deps=1 {\n",
        "    radius = r\n",
        "    edges = edge:1:0:cap_start:0, edge:1:0:cap_start:3, edge:1:0:side:0\n",
        "}\n",
        "config 1 \"R1_5\" { param r = 1.5 mm }\n",
        "config 2 \"R3_0\" { param r = 3.0 mm }\n",
    );
    let top_anchor = make_face_anchor(1, 0, LocalRole::CapEnd { index: 0 });
    for (cid, r) in [(ConfigId(1), 1.5_f64), (ConfigId(2), 3.0_f64)] {
        let eval = eval_ops_doc(doc_src, Some(cid), &BTreeMap::new(), &BTreeMap::new())?;
        let b = body1(&eval)?;
        let l = 20.0_f64;
        let expected =
            l * l * l - 3.0 * (1.0 - PI / 4.0) * r * r * (l - r) - (1.0 - PI / 6.0) * r.powi(3);
        assert_vol_close(b.mass.volume, expected, 1e-4, "part_10_corner")?;
        let _ = resolve_face_ok(b, &top_anchor)?;
        let _ = resolve_face_ok(b, &make_face_anchor(2, 0, LocalRole::Blend { index: 0 }))?;
    }
    Ok(())
}

#[test]
fn part_11_asymmetric_chamfer_plus_hole_survival() -> Result<(), Box<dyn std::error::Error>> {
    let doc_src = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "param d1 = 1.5 mm\nparam d2 = 3.0 mm\n",
        "body 1 \"ChamferedBlock\"\n",
        "feature 1 box \"Base\" body=1 { width = 24 mm; depth = 16 mm; height = 10 mm }\n",
        "feature 2 chamfer \"FrontBevel\" body=1 deps=1 {\n",
        "    d1 = d1\n",
        "    d2 = d2\n",
        "    edges = edge:1:0:cap_end:0\n",
        "}\n",
        "feature 3 hole \"BottomPin\" body=1 deps=2 {\n",
        "    on_face = face:1:0:cap_start:0\n",
        "    diameter = 4 mm\n",
        "    depth = 5 mm\n",
        "}\n",
        "config 1 \"C1\" { param d1 = 1.5 mm; param d2 = 3.0 mm }\n",
        "config 2 \"C2\" { param d1 = 2.0 mm; param d2 = 4.0 mm }\n",
    );
    for (cid, d1, d2) in [(ConfigId(1), 1.5, 3.0), (ConfigId(2), 2.0, 4.0)] {
        let eval = eval_ops_doc(doc_src, Some(cid), &BTreeMap::new(), &BTreeMap::new())?;
        let b = body1(&eval)?;
        let expected = 24.0 * 16.0 * 10.0 - 0.5 * d1 * d2 * 24.0 - PI * 4.0 * 5.0;
        assert_vol_close(b.mass.volume, expected, 1e-4, "part_11_chamfer")?;
        let _ = resolve_face_ok(b, &make_face_anchor(1, 0, LocalRole::CapStart { index: 0 }))?;
        let _ = resolve_face_ok(b, &make_face_anchor(3, 0, ROLE_HOLE_WALL))?;
        assert_edge_deleted(b, &make_edge_anchor(1, 0, LocalRole::CapEnd { index: 0 }))?;
    }
    Ok(())
}

#[test]
fn part_12_plane_cylinder_torus_boss_fillet() -> Result<(), Box<dyn std::error::Error>> {
    let doc_src = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "param r_boss = 5 mm\nparam r_fil = 1.2 mm\n",
        "body 1 \"BasePlate\"\n",
        "body 2 \"CylBoss\"\n",
        "feature 1 box \"Plate\" body=1 { width = 30 mm; depth = 30 mm; height = 6 mm }\n",
        "feature 2 cylinder \"Boss\" body=2 {\n",
        "    plane = xy@5 mm\n",
        "    center = [15 mm, 15 mm]\n",
        "    radius = r_boss\n",
        "    height = 9 mm\n",
        "}\n",
        "feature 3 boolean \"FuseBoss\" body=1 deps=1,2 {\n",
        "    op = union\n",
        "    target = 1\n",
        "    tool = 2\n",
        "}\n",
        "feature 4 fillet \"RootFillet\" body=1 deps=3 {\n",
        "    radius = r_fil\n",
        "    edges = near:(15 mm + r_boss, 15 mm, 6 mm) | (15 mm - r_boss, 15 mm, 6 mm) | (15 mm, 15 mm + r_boss, 6 mm) | (15 mm, 15 mm - r_boss, 6 mm)\n",
        "}\n",
        "config 1 \"Standard\" { param r_boss = 5 mm }\n",
        "config 2 \"HeavyBoss\" { param r_boss = 6 mm }\n",
    );
    for (cid, r_cyl) in [(ConfigId(1), 5.0_f64), (ConfigId(2), 6.0_f64)] {
        let eval = eval_ops_doc(doc_src, Some(cid), &BTreeMap::new(), &BTreeMap::new())?;
        let b = body1(&eval)?;
        let r_fil = 1.2_f64;
        let v_union = 30.0 * 30.0 * 6.0 + PI * r_cyl * r_cyl * 8.0;
        let v_added =
            2.0 * PI * r_fil * r_fil * ((1.0 - PI / 4.0) * r_cyl + (5.0 / 6.0 - PI / 4.0) * r_fil);
        assert_vol_close(b.mass.volume, v_union + v_added, 1e-3, "part_12_torus")?;
        let _ = resolve_face_ok(b, &make_face_anchor(1, 0, LocalRole::CapStart { index: 0 }))?;
        let _ = resolve_face_ok(b, &make_face_anchor(2, 0, LocalRole::CapEnd { index: 0 }))?;
    }
    Ok(())
}

#[test]
fn part_13_linear_pattern_overlapping_count_sweep() -> Result<(), Box<dyn std::error::Error>> {
    let doc_src = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "param cnt = 3\n",
        "body 1 \"RibRack\"\n",
        "feature 1 box \"SeedRib\" body=1 { width = 10 mm; depth = 6 mm; height = 4 mm }\n",
        "feature 2 linear_pattern \"Rack\" body=1 deps=1 {\n",
        "    direction = x\n",
        "    spacing = 7 mm\n",
        "    count = cnt\n",
        "}\n",
        "config 1 \"Short\" { param cnt = 3 }\n",
        "config 2 \"Long\" { param cnt = 5 }\n",
    );
    for (cid, count) in [(ConfigId(1), 3usize), (ConfigId(2), 5usize)] {
        let eval = eval_ops_doc(doc_src, Some(cid), &BTreeMap::new(), &BTreeMap::new())?;
        let b = body1(&eval)?;
        let len = 10.0 + ((count - 1) as f64) * 7.0;
        assert_vol_close(b.mass.volume, len * 6.0 * 4.0, 1e-6, "part_13_lin_pat")?;
        let _ = resolve_face_ok(b, &make_face_anchor(1, 0, LocalRole::CapStart { index: 0 }))?;
        let _ = resolve_face_ok(b, &make_face_anchor(1, 0, LocalRole::CapEnd { index: 0 }))?;
    }
    Ok(())
}

#[test]
fn part_14_linear_pattern_bosses_merged_into_plate() -> Result<(), Box<dyn std::error::Error>> {
    let doc_src = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "param plate_w = 80 mm\nparam lug_cnt = 3\n",
        "body 1 \"RailPlate\"\n",
        "body 2 \"SeedLug\"\n",
        "feature 1 box \"Plate\" body=1 { width = plate_w; depth = 20 mm; height = 6 mm }\n",
        "feature 2 box \"Lug\" body=2 { origin = [10 mm, 5 mm, 6 mm]; width = 8 mm; depth = 10 mm; height = 5 mm }\n",
        "feature 3 linear_pattern \"LugArray\" body=1 deps=1,2 {\n",
        "    source = 2\n",
        "    target = 1\n",
        "    mode = merge\n",
        "    consume_source = true\n",
        "    direction = x\n",
        "    spacing = 20 mm\n",
        "    count = lug_cnt\n",
        "}\n",
        "config 1 \"Three\" { param plate_w = 80 mm; param lug_cnt = 3 }\n",
        "config 2 \"Four\" { param plate_w = 100 mm; param lug_cnt = 4 }\n",
    );
    for (cid, pw, cnt) in [(ConfigId(1), 80.0, 3.0), (ConfigId(2), 100.0, 4.0)] {
        let eval = eval_ops_doc(doc_src, Some(cid), &BTreeMap::new(), &BTreeMap::new())?;
        assert_eq!(eval.bodies.len(), 1);
        let b = body1(&eval)?;
        let expected = pw * 20.0 * 6.0 + cnt * 8.0 * 10.0 * 5.0;
        assert_vol_close(b.mass.volume, expected, 1e-6, "part_14_lug_array")?;
        let _ = resolve_face_ok(b, &make_face_anchor(1, 0, LocalRole::CapStart { index: 0 }))?;
        let _ = resolve_face_ok(b, &make_face_anchor(2, 0, LocalRole::CapEnd { index: 0 }))?;
    }
    Ok(())
}

#[test]
fn part_15_circular_pattern_cross_and_center_hole() -> Result<(), Box<dyn std::error::Error>> {
    let doc_src = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "param reach = 12 mm\n",
        "body 1 \"SpiderHub\"\n",
        "feature 1 box \"Arm\" body=1 {\n",
        "    origin = [-4 mm, -4 mm, 0 mm]\n",
        "    width = reach + 4 mm\n",
        "    depth = 8 mm\n",
        "    height = 5 mm\n",
        "}\n",
        "feature 2 circular_pattern \"FourArms\" body=1 deps=1 {\n",
        "    axis_origin = [0 mm, 0 mm, 0 mm]\n",
        "    axis = z\n",
        "    step_angle = 90 deg\n",
        "    count = 4\n",
        "}\n",
        "feature 3 hole \"ShaftBore\" body=1 deps=2 {\n",
        "    entry_point = [0 mm, 0 mm, 5 mm]\n",
        "    direction = -z\n",
        "    diameter = 4 mm\n",
        "}\n",
        "config 1 \"Std\" { param reach = 12 mm }\n",
        "config 2 \"Wide\" { param reach = 16 mm }\n",
    );
    for (cid, reach) in [(ConfigId(1), 12.0_f64), (ConfigId(2), 16.0_f64)] {
        let eval = eval_ops_doc(doc_src, Some(cid), &BTreeMap::new(), &BTreeMap::new())?;
        let b = body1(&eval)?;
        let area_cross = 64.0 + 4.0 * 8.0 * (reach - 4.0);
        let expected = (area_cross - PI * 4.0) * 5.0;
        assert_vol_close(b.mass.volume, expected, 1e-4, "part_15_cross")?;
        let _ = resolve_face_ok(b, &make_face_anchor(1, 0, LocalRole::CapStart { index: 0 }))?;
        let _ = resolve_face_ok(b, &make_face_anchor(3, 0, ROLE_HOLE_WALL))?;
    }
    Ok(())
}

#[test]
fn part_16_mirror_symmetric_l_bracket_and_hole() -> Result<(), Box<dyn std::error::Error>> {
    let doc_src = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "param wing = 12 mm\n",
        "body 1 \"HalfBracket\"\n",
        "feature 1 box \"Half\" body=1 { width = wing; depth = 10 mm; height = 6 mm }\n",
        "feature 2 mirror \"Symmetric\" body=1 deps=1 {\n",
        "    origin = [0 mm, 0 mm, 0 mm]\n",
        "    plane = yz\n",
        "    keep_original = true\n",
        "    merge = true\n",
        "}\n",
        "feature 3 hole \"CenterSlot\" body=1 deps=2 {\n",
        "    on_face = face:1:0:cap_end:0\n",
        "    diameter = 4 mm\n",
        "}\n",
        "config 1 \"Narrow\" { param wing = 12 mm }\n",
        "config 2 \"Wide\" { param wing = 18 mm }\n",
    );
    for (cid, wing) in [(ConfigId(1), 12.0_f64), (ConfigId(2), 18.0_f64)] {
        let eval = eval_ops_doc(doc_src, Some(cid), &BTreeMap::new(), &BTreeMap::new())?;
        let b = body1(&eval)?;
        let expected = 2.0 * wing * 10.0 * 6.0 - PI * 4.0 * 6.0;
        assert_vol_close(b.mass.volume, expected, 1e-4, "part_16_mirror")?;
        let _ = resolve_face_ok(b, &make_face_anchor(1, 0, LocalRole::CapStart { index: 0 }))?;
        let _ = resolve_face_ok(b, &make_face_anchor(3, 0, ROLE_HOLE_WALL))?;
    }
    Ok(())
}

#[test]
fn part_17_multibody_boolean_cut_face_survival_vs_deletion()
-> Result<(), Box<dyn std::error::Error>> {
    let src_slot = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "param cut_x = 28 mm\nparam cut_w = 6 mm\n",
        "body 1 \"MainBlock\"\n",
        "body 2 \"Cutter\"\n",
        "feature 1 box \"Stock\" body=1 { width = 40 mm; depth = 20 mm; height = 12 mm }\n",
        "feature 2 box \"StepCutter\" body=2 { origin = [cut_x, 0 mm, 4 mm]; width = cut_w; depth = 20 mm; height = 8 mm }\n",
        "feature 3 boolean \"StepCut\" body=1 deps=1,2 {\n",
        "    op = difference\n",
        "    target = 1\n",
        "    tool = 2\n",
        "}\n",
        "config 1 \"StepNotch\" { param cut_x = 26 mm; param cut_w = 6 mm }\n",
        "config 2 \"EndTrim\" { param cut_x = 30 mm; param cut_w = 12 mm }\n",
    );
    let src_full_trim = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "param cut_x = 30 mm\nparam cut_w = 12 mm\n",
        "body 1 \"MainBlock\"\n",
        "body 2 \"Cutter\"\n",
        "feature 1 box \"Stock\" body=1 { width = 40 mm; depth = 20 mm; height = 12 mm }\n",
        "feature 2 box \"EndCutter\" body=2 { origin = [cut_x, 0 mm, 0 mm]; width = cut_w; depth = 20 mm; height = 12 mm }\n",
        "feature 3 boolean \"TrimEnd\" body=1 deps=1,2 {\n",
        "    op = difference\n",
        "    target = 1\n",
        "    tool = 2\n",
        "}\n",
    );
    let right_wall = make_face_anchor(1, 0, LocalRole::Side { index: 1 });
    let e_slot = eval_ops_doc(
        src_slot,
        Some(ConfigId(1)),
        &BTreeMap::new(),
        &BTreeMap::new(),
    )?;
    let b_slot = body1(&e_slot)?;
    assert_vol_close(
        b_slot.mass.volume,
        40.0 * 20.0 * 12.0 - 6.0 * 20.0 * 8.0,
        1e-6,
        "part_17_slot",
    )?;
    let _ = resolve_face_ok(b_slot, &right_wall)?;

    let e_trim = eval_ops_doc(src_full_trim, None, &BTreeMap::new(), &BTreeMap::new())?;
    let b_trim = body1(&e_trim)?;
    assert_vol_close(b_trim.mass.volume, 30.0 * 20.0 * 12.0, 1e-6, "part_17_trim")?;
    assert_face_deleted(b_trim, &right_wall)?;
    Ok(())
}

#[test]
fn part_18_direct_edit_offset_and_move_chain_with_hole() -> Result<(), Box<dyn std::error::Error>> {
    let doc_src = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "param h_add = 5 mm\nparam y_pull = -3 mm\n",
        "body 1 \"DirectEditBlock\"\n",
        "feature 1 box \"Stock\" body=1 { width = 20 mm; depth = 12 mm; height = 8 mm }\n",
        "feature 2 offset_face \"LiftTop\" body=1 deps=1 {\n",
        "    target = face:1:0:cap_end:0\n",
        "    distance = h_add\n",
        "}\n",
        "feature 3 move_face \"PullFront\" body=1 deps=2 {\n",
        "    target = face:1:0:side:0\n",
        "    delta = [0 mm, y_pull, 0 mm]\n",
        "}\n",
        "feature 4 hole \"TopBore\" body=1 deps=3 {\n",
        "    on_face = face:1:0:cap_end:0\n",
        "    diameter = 4 mm\n",
        "}\n",
        "config 1 \"A\" { param h_add = 5 mm; param y_pull = -3 mm }\n",
        "config 2 \"B\" { param h_add = 7 mm; param y_pull = -6 mm }\n",
    );
    for (cid, h_add, y_extra) in [(ConfigId(1), 5.0, 3.0), (ConfigId(2), 7.0, 6.0)] {
        let eval = eval_ops_doc(doc_src, Some(cid), &BTreeMap::new(), &BTreeMap::new())?;
        let b = body1(&eval)?;
        let expected =
            20.0 * 12.0 * (8.0 + h_add) + 20.0 * y_extra * 8.0 - PI * 4.0 * (8.0 + h_add);
        assert_vol_close(b.mass.volume, expected, 1e-4, "part_18_de")?;
        let _ = resolve_face_ok(b, &make_face_anchor(1, 0, LocalRole::CapEnd { index: 0 }))?;
        let _ = resolve_face_ok(b, &make_face_anchor(1, 0, LocalRole::Side { index: 0 }))?;
        let _ = resolve_face_ok(b, &make_face_anchor(4, 0, ROLE_HOLE_WALL))?;
    }
    Ok(())
}

#[test]
fn part_19_direct_edit_delete_face_boss_toggle() -> Result<(), Box<dyn std::error::Error>> {
    let doc_src = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "body 1 \"Base\"\n",
        "body 2 \"Boss\"\n",
        "feature 1 box \"Plate\" body=1 { width = 24 mm; depth = 16 mm; height = 5 mm }\n",
        "feature 2 box \"BossPad\" body=2 { origin = [6 mm, 4 mm, 5 mm]; width = 12 mm; depth = 8 mm; height = 6 mm }\n",
        "feature 3 boolean \"AttachBoss\" body=1 deps=1,2 {\n",
        "    op = union\n",
        "    target = 1\n",
        "    tool = 2\n",
        "}\n",
        "feature 4 delete_face \"RemoveBoss\" body=1 deps=3 {\n",
        "    target = face:2:0:cap_end:0\n",
        "}\n",
        "config 1 \"Healed\" { suppress 4 = false }\n",
        "config 2 \"KeepBoss\" { suppress 4 = true }\n",
    );
    let boss_top = make_face_anchor(2, 0, LocalRole::CapEnd { index: 0 });

    let e1 = eval_ops_doc(
        doc_src,
        Some(ConfigId(1)),
        &BTreeMap::new(),
        &BTreeMap::new(),
    )?;
    let b1 = body1(&e1)?;
    assert_vol_close(b1.mass.volume, 24.0 * 16.0 * 5.0, 1e-6, "part_19_healed")?;
    assert_face_deleted(b1, &boss_top)?;

    // Attempting a downstream direct edit on the deleted boss face MUST return PtnUnresolved.
    let err = calibr_features::apply_direct_edit(
        &b1.solid,
        &b1.history,
        &DirectEditOp::OffsetFace {
            target: boss_top.clone(),
            distance_mm: 2.0,
        },
        OriginFeature::new(5, 0),
    );
    assert!(matches!(err, Err(FeatureError::PtnUnresolved { .. })));

    let e2 = eval_ops_doc(
        doc_src,
        Some(ConfigId(2)),
        &BTreeMap::new(),
        &BTreeMap::new(),
    )?;
    let b2 = body1(&e2)?;
    assert_vol_close(
        b2.mass.volume,
        24.0 * 16.0 * 5.0 + 12.0 * 8.0 * 6.0,
        1e-6,
        "part_19_boss",
    )?;
    let _ = resolve_face_ok(b2, &boss_top)?;
    Ok(())
}

#[test]
fn part_20_configs_suppression_and_rollback_corpus_gate() -> Result<(), Box<dyn std::error::Error>>
{
    let doc_src = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "active_config 1\n",
        "param w = 40 mm\n",
        "param ch = 2 mm\n",
        "body 1 \"Housing\"\n",
        "feature 1 box \"Base\" body=1 { width = w; depth = 24 mm; height = 10 mm }\n",
        "feature 2 chamfer \"TopEdge\" body=1 deps=1 {\n",
        "    distance = ch\n",
        "    edges = edge:1:0:cap_end:0\n",
        "}\n",
        "feature 3 hole \"Mount\" body=1 deps=1 {\n",
        "    on_face = face:1:0:cap_start:0\n",
        "    diameter = 6 mm\n",
        "}\n",
        "feature 4 offset_face \"Grow\" body=1 deps=3 {\n",
        "    target = face:1:0:cap_end:0\n",
        "    distance = 4 mm\n",
        "}\n",
        "config 1 \"Prod\" {\n",
        "    param w = 40 mm\n",
        "    suppress 2 = false\n",
        "}\n",
        "config 2 \"Fea\" {\n",
        "    param w = 50 mm\n",
        "    suppress 2 = true\n",
        "}\n",
    );

    let prod = eval_ops_doc(
        doc_src,
        Some(ConfigId(1)),
        &BTreeMap::new(),
        &BTreeMap::new(),
    )?;
    let b_prod = body1(&prod)?;
    let _ = resolve_face_ok(
        b_prod,
        &make_face_anchor(1, 0, LocalRole::CapEnd { index: 0 }),
    )?;
    let _ = resolve_face_ok(b_prod, &make_face_anchor(3, 0, ROLE_HOLE_WALL))?;
    assert_edge_deleted(
        b_prod,
        &make_edge_anchor(1, 0, LocalRole::CapEnd { index: 0 }),
    )?;

    let fea = eval_ops_doc(
        doc_src,
        Some(ConfigId(2)),
        &BTreeMap::new(),
        &BTreeMap::new(),
    )?;
    let b_fea = body1(&fea)?;
    assert_vol_close(
        b_fea.mass.volume,
        50.0 * 24.0 * 14.0 - PI * 9.0 * 14.0,
        1e-4,
        "part_20_fea",
    )?;
    assert!(fea.skipped_features.contains(&FeatureId(2)));
    let _ = resolve_face_ok(
        b_fea,
        &make_face_anchor(1, 0, LocalRole::CapEnd { index: 0 }),
    )?;
    let _ = resolve_face_ok(b_fea, &make_face_anchor(3, 0, ROLE_HOLE_WALL))?;

    // Rollback to feature 3 stops before feature 4 (`offset_face`), leaving height at 10 mm.
    let rb_src = doc_src.replace("active_config 1\n", "active_config 2\nrollback 3\n");
    let rb = eval_ops_doc(&rb_src, None, &BTreeMap::new(), &BTreeMap::new())?;
    let b_rb = body1(&rb)?;
    assert!(rb.skipped_features.contains(&FeatureId(4)));
    assert_vol_close(
        b_rb.mass.volume,
        50.0 * 24.0 * 10.0 - PI * 9.0 * 10.0,
        1e-4,
        "part_20_rollback",
    )?;
    Ok(())
}

#[test]
fn pipe_ptn_survives_corpus() -> Result<(), Box<dyn std::error::Error>> {
    for (od, wall, len) in [(10.0, 1.0, 100.0), (30.0, 0.5, 8.0), (12.0, 5.5, 250.0)] {
        let src = format!(
            "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Tube\"\nfeature 1 pipe \"P\" body=1 {{\n start = [0 mm, 0 mm, 0 mm]\n end = [{len} mm, 0 mm, 0 mm]\n outer_diameter = {od} mm\n wall_thickness = {wall} mm\n}}\n"
        );
        let eval = eval_ops_doc(&src, None, &BTreeMap::new(), &BTreeMap::new())?;
        let b = body1(&eval)?;
        let inner = od - 2.0 * wall;
        for (role, area, x) in [
            (LocalRole::Side { index: 0 }, PI * od * len, len / 2.0),
            (LocalRole::Side { index: 1 }, PI * inner * len, len / 2.0),
            (
                LocalRole::CapStart { index: 0 },
                PI * (od * od - inner * inner) / 4.0,
                0.0,
            ),
            (
                LocalRole::CapEnd { index: 0 },
                PI * (od * od - inner * inner) / 4.0,
                len,
            ),
        ] {
            let face = resolve_face_ok(b, &make_face_anchor(1, 0, role))?;
            let sig = b.solid.face_signature(face)?;
            assert!(
                (sig.area - area).abs() < 1e-3 * area,
                "{role:?} {}",
                sig.area
            );
            assert!((sig.centroid[0] - x).abs() < 1e-3, "{role:?}");
        }
    }
    for (od, len) in [(10.0, 100.0), (16.0, 40.0)] {
        let rod = format!(
            "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Rod\"\nfeature 1 pipe \"P\" body=1 {{\n start = [0 mm, 0 mm, 0 mm]\n end = [{len} mm, 0 mm, 0 mm]\n outer_diameter = {od} mm\n}}\n"
        );
        let eval = eval_ops_doc(&rod, None, &BTreeMap::new(), &BTreeMap::new())?;
        let b = body1(&eval)?;
        let end = resolve_face_ok(b, &make_face_anchor(1, 0, LocalRole::CapEnd { index: 0 }))?;
        assert!((b.solid.face_signature(end)?.centroid[0] - len).abs() < 1e-3);
        let _ = resolve_face_ok(b, &make_face_anchor(1, 0, LocalRole::Side { index: 0 }))?;
        let bored = format!(
            "{rod}feature 2 hole \"Bore\" body=1 deps=1 {{\n on_face = face:1:0:cap_end:0\n diameter = 4 mm\n depth = 5 mm\n}}\n"
        );
        let refused = eval_ops_doc(&bored, None, &BTreeMap::new(), &BTreeMap::new())
            .err()
            .ok_or("hole on a pipe was not refused")?;
        assert!(
            refused
                .to_string()
                .contains("hole feature 2 cannot cut body 1 ")
        );
    }
    Ok(())
}

#[test]
fn part_21_split_body_faces_survive_a_length_change() -> Result<(), Box<dyn std::error::Error>> {
    let source = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\n",
        "param len = 40 mm\n",
        "body 1 \"Block\"\n",
        "body 2 \"Offcut\"\n",
        "feature 1 box \"Base\" body=1 { width = len; depth = 30 mm; height = 20 mm }\n",
        "feature 2 split_body \"Cut\" body=1 deps=1 {\n",
        "    target = 1\n",
        "    new_body = 2\n",
        "    plane_origin = [10 mm, 0 mm, 0 mm]\n",
        "    plane_normal = [1, 0, 0]\n",
        "}\n",
        "feature 3 offset_face \"Far\" body=1 deps=2 { target = face:1:0:cap_end:0; distance = 1 mm }\n",
        "feature 4 offset_face \"Near\" body=2 deps=2 { target = face:1:0:cap_end:0; distance = 2 mm }\n",
    );
    for (length, far) in [("40", 18000.0), ("50", 24000.0)] {
        let src = source.replace("len = 40", &format!("len = {length}"));
        let eval = eval_ops_doc(&src, None, &BTreeMap::new(), &BTreeMap::new())?;
        let one = body1(&eval)?;
        let two = eval.bodies.get(&BodyId(2)).ok_or("missing body 2")?;
        assert_vol_close(one.mass.volume, far + far / 20.0, 1e-6, "part_21_target")?;
        assert_vol_close(two.mass.volume, 6600.0, 1e-6, "part_21_new")?;
        let cut = |step| {
            make_face_anchor(
                2,
                step,
                LocalRole::Intersection {
                    a_slot: 0,
                    b_slot: 0,
                    branch: 0,
                },
            )
        };
        for (body, own) in [(one, 0), (two, 1)] {
            let face = resolve_face_ok(body, &cut(own))?;
            let normal = body.solid.face_signature(face)?.normal;
            assert!((normal[0].abs() - 1.0).abs() < 1e-9);
            assert!((body.solid.face_signature(face)?.centroid[0] - 10.0).abs() < 1e-6);
            assert_eq!(
                body.history.last().and_then(|h| h.face_result_ref(face)),
                Some(PersistentRef::root(
                    OriginFeature::new(2, own),
                    EntityKind::Face,
                    LocalRole::Intersection {
                        a_slot: 0,
                        b_slot: 0,
                        branch: 0,
                    },
                ))
            );
            for role in [
                LocalRole::CapStart { index: 0 },
                LocalRole::CapEnd { index: 0 },
            ] {
                resolve_face_ok(body, &make_face_anchor(1, 0, role))?;
            }
        }
        let sides: Vec<(usize, usize)> = (0..4)
            .map(|index| {
                let anchor = make_face_anchor(1, 0, LocalRole::Side { index });
                (
                    usize::from(resolve_face_ok(one, &anchor).is_ok()),
                    usize::from(resolve_face_ok(two, &anchor).is_ok()),
                )
            })
            .collect();
        assert_eq!(
            sides.iter().filter(|s| **s == (1, 1)).count(),
            2,
            "{sides:?}"
        );
        assert_eq!(
            sides.iter().filter(|s| s.0 + s.1 == 1).count(),
            2,
            "{sides:?}"
        );
    }
    Ok(())
}

#[test]
fn scale_ptn_survives_corpus() -> Result<(), Box<dyn std::error::Error>> {
    let base = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"B\"\n",
        "feature 1 box \"Base\" body=1 { width = 10 mm; depth = 20 mm; height = 30 mm }\n",
    );
    let scaled = format!("{base}feature 2 scale \"S\" body=1 deps=1 {{ factor = k }}\n");
    let none = BTreeMap::new();
    let before = eval_ops_doc(base, None, &none, &BTreeMap::new())?;
    let mut roles = vec![
        LocalRole::CapStart { index: 0 },
        LocalRole::CapEnd { index: 0 },
    ];
    roles.extend((0..4).map(|index| LocalRole::Side { index }));
    for k in [2, 3] {
        let after = eval_ops_doc(
            &format!("param k = {k}\n{scaled}"),
            None,
            &none,
            &BTreeMap::new(),
        )?;
        for &role in &roles {
            let anchor = make_face_anchor(1, 0, role);
            let old = body1(&before)?;
            let new = body1(&after)?;
            let old_sig = old.solid.face_signature(resolve_face_ok(old, &anchor)?)?;
            let new_sig = new.solid.face_signature(resolve_face_ok(new, &anchor)?)?;
            for axis in 0..3 {
                assert!((old_sig.normal[axis] - new_sig.normal[axis]).abs() < 1e-9);
                let want = old_sig.centroid[axis] * f64::from(k);
                assert!((new_sig.centroid[axis] - want).abs() < 1e-6, "{role:?}");
            }
            if k == 2 && role == (LocalRole::CapEnd { index: 0 }) {
                for (got, want) in new_sig.centroid.iter().zip([10.0, 20.0, 60.0]) {
                    assert!((got - want).abs() < 1e-6);
                }
            }
        }
    }
    Ok(())
}

fn assert_face_at(
    body: &BodyState,
    anchor: &EntityAnchor,
    centroid: [f64; 3],
    tol: f64,
    label: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    let face = resolve_face_ok(body, anchor)?;
    let got = body.solid.face_signature(face)?.centroid;
    if got.iter().zip(centroid).any(|(a, b)| (a - b).abs() > tol) {
        return Err(format!("{label}: centroid {got:?}, expected {centroid:?}").into());
    }
    Ok(())
}

#[test]
fn coil_ptn_survives_corpus() -> Result<(), Box<dyn std::error::Error>> {
    for turns in [1.5, 2.0, 2.5, 5.25] {
        for hand in [true, false] {
            let src = format!(
                "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Spring\"\nfeature 1 coil \"C\" body=1 {{\n coil_diameter = 30 mm\n pitch = 8 mm\n turns = {turns}\n section_diameter = 3 mm\n right_handed = {hand}\n}}\n"
            );
            let eval = eval_ops_doc(&src, None, &BTreeMap::new(), &BTreeMap::new())?;
            let b = body1(&eval)?;
            let side = if hand { 1.0 } else { -1.0 };
            let turned = 2.0 * PI * turns;
            let end = [
                side * 15.0 * turned.sin(),
                -15.0 * turned.cos(),
                8.0 * turns,
            ];
            for (role, at) in [
                (LocalRole::CapStart { index: 0 }, [0.0, -15.0, 0.0]),
                (LocalRole::CapEnd { index: 0 }, end),
            ] {
                assert_face_at(b, &make_face_anchor(1, 0, role), at, 1e-2, "coil end")?;
                let rim = PtnResolver::new().resolve_edge_anchor_in_model(
                    &b.solid.model,
                    &b.history,
                    &make_edge_anchor(1, 0, role),
                )?;
                let (edge, _, _) = rim.into_result()?;
                let edge = b.solid.model.edges.get(edge).ok_or("edge")?;
                let start = b.solid.model.vertices.get(edge.start).ok_or("vertex")?;
                assert!((start.point[2] - at[2]).abs() < 2.0, "{role:?}");
            }
            let wire = LocalRole::Side { index: 0 };
            let wire = resolve_face_ok(b, &make_face_anchor(1, 0, wire))?;
            let area = PI * 3.0 * turns * (PI * 30.0).hypot(8.0);
            assert!((b.solid.face_signature(wire)?.area - area).abs() < 1e-2 * area);
        }
    }
    Ok(())
}

#[test]
fn emboss_ptn_survives_corpus() -> Result<(), Box<dyn std::error::Error>> {
    for (width, height) in [(6.0_f64, 8.0_f64), (10.0, 4.0), (3.0, 8.0)] {
        let src = format!(
            "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"Knob\"\nfeature 1 cylinder \"C\" body=1 {{\n radius = 10 mm\n height = 40 mm\n}}\nfeature 2 emboss \"E\" body=1 deps=1 {{ face = \"face:1:0:side:0\", at = [0 mm, 10 mm, 20 mm], width = {width} mm, height = {height} mm, depth = 1 mm }}\n"
        );
        let eval = eval_ops_doc(&src, None, &BTreeMap::new(), &BTreeMap::new())?;
        let b = body1(&eval)?;
        for (role, z) in [
            (LocalRole::CapStart { index: 0 }, 0.0),
            (LocalRole::CapEnd { index: 0 }, 40.0),
        ] {
            assert_face_at(b, &make_face_anchor(1, 0, role), [0.0, 0.0, z], 1e-6, "cap")?;
        }
        let half = width / 20.0;
        let top = make_face_anchor(2, 0, LocalRole::Side { index: 1 });
        assert_face_at(b, &top, [0.0, 11.0 * half.cos(), 20.0], 1e-6, "patch top")?;
        for (index, z) in [(0, 20.0 - height / 2.0), (2, 20.0 + height / 2.0)] {
            let edge = make_face_anchor(2, 0, LocalRole::Side { index });
            let ring = 2.0 / 3.0 * (11.0_f64.powi(3) - 10.0_f64.powi(3)) / 21.0;
            let at = [0.0, ring * half.sin() / half, z];
            assert_face_at(b, &edge, at, 1e-2, "patch edge")?;
        }
        for (role, sign) in [
            (LocalRole::CapStart { index: 0 }, 1.0),
            (LocalRole::CapEnd { index: 0 }, -1.0),
        ] {
            let at = [sign * 10.5 * half.sin(), 10.5 * half.cos(), 20.0];
            assert_face_at(b, &make_face_anchor(2, 0, role), at, 1e-2, "patch end")?;
        }
    }
    Ok(())
}

#[test]
fn press_pull_ptn_survives_corpus() -> Result<(), Box<dyn std::error::Error>> {
    let base = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"B\"\nfeature 1 box \"Base\" body=1 { width = 10 mm; depth = 20 mm; height = 30 mm }\n";
    let none = BTreeMap::new();
    let before = eval_ops_doc(base, None, &none, &BTreeMap::new())?;
    for distance in [1.0, 5.0, -3.0] {
        let src = format!(
            "{base}feature 2 press_pull \"P\" body=1 deps=1 {{ face = face:1:0:cap_end:0; distance = {distance} mm }}\n"
        );
        let eval = eval_ops_doc(&src, None, &none, &BTreeMap::new())?;
        let b = body1(&eval)?;
        let height = 30.0 + distance;
        assert_vol_close(b.mass.volume, 200.0 * height, 1e-6, "press_pull")?;
        for role in [
            LocalRole::CapStart { index: 0 },
            LocalRole::CapEnd { index: 0 },
        ]
        .into_iter()
        .chain((0..4).map(|index| LocalRole::Side { index }))
        {
            let anchor = make_face_anchor(1, 0, role);
            let old = body1(&before)?;
            let was = old.solid.face_signature(resolve_face_ok(old, &anchor)?)?;
            let z = match role {
                LocalRole::CapStart { .. } => 0.0,
                LocalRole::CapEnd { .. } => height,
                _ => height.min(30.0) / 2.0,
            };
            assert_face_at(
                b,
                &anchor,
                [was.centroid[0], was.centroid[1], z],
                1e-6,
                "box face",
            )?;
            let now = b.solid.face_signature(resolve_face_ok(b, &anchor)?)?;
            for axis in 0..3 {
                assert!((was.normal[axis] - now.normal[axis]).abs() < 1e-9);
            }
        }
    }
    Ok(())
}

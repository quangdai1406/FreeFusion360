use cadr::brep::{
    EntityKind, ExtrudeConfig, LocalRole, OriginFeature, PersistentRef, Profile2d, ProfileLoop2d,
    extrude_profile,
};
use cadr::hlr::HlrConfig;
use calibr_model::EntityAnchor;

use super::*;
use crate::view::{HlrFilter, OrthoDirection, project_view};

#[test]
fn annotations_evaluate_iso286_threads_tables_and_json_roundtrip()
-> Result<(), Box<dyn std::error::Error>> {
    let outer = ProfileLoop2d::polygon(&[[0.0, 0.0], [50.0, 0.0], [50.0, 30.0], [0.0, 30.0]])?;
    let hole = ProfileLoop2d::circle([20.0, 15.0], 10.0)?.with_segment_ids(vec![10])?;
    let prof = Profile2d::xy(outer, vec![hole])?;
    let mut model = BrepModel::new();
    let orig = OriginFeature::new(1, 0);
    let (solid, hist) = extrude_profile(&mut model, &prof, ExtrudeConfig::new(10.0, false, orig))?;
    let history = [hist];

    let cfg = HlrConfig::default();
    let top = project_view(
        2,
        "TOP",
        &model,
        &[solid],
        crate::view::ViewSpec::Orthographic {
            dir: OrthoDirection::Top,
            standard: ProjectionStandard::AsmeThirdAngle,
        },
        &HlrFilter::default(),
        [100.0, 120.0],
        1.0,
        &cfg,
    )?;
    let front = project_view(
        1,
        "FRONT",
        &model,
        &[solid],
        crate::view::ViewSpec::Orthographic {
            dir: OrthoDirection::Front,
            standard: ProjectionStandard::AsmeThirdAngle,
        },
        &HlrFilter::default(),
        [100.0, 50.0],
        1.0,
        &cfg,
    )?;

    let hole_pref = PersistentRef::root(orig, EntityKind::Face, LocalRole::Side { index: 10 });
    let hole_anchor_top = DrawingAnchor::new(2, EntityAnchor::from_persistent_ref(hole_pref));
    let hole_anchor_front = DrawingAnchor::new(1, EntityAnchor::from_persistent_ref(hole_pref));

    let thread_end = CosmeticThread {
        anchor: hole_anchor_top.clone(),
        callout: "M20x2.5-6H".to_string(),
        nominal_diameter_mm: 20.0,
        pitch_mm: 2.5,
        side: ThreadSide::Internal,
    };
    let end_curves = thread_end.to_drawing_curves(&model, &history, &top)?;
    assert_eq!(end_curves.len(), 1);
    assert!(matches!(
        end_curves[0].curve,
        ViewCurve2d::Arc { sweep, .. } if (sweep - 1.5 * PI).abs() < 1e-9
    ));

    let thread_side = CosmeticThread {
        anchor: hole_anchor_front,
        callout: "M20x2.5-6H".to_string(),
        nominal_diameter_mm: 20.0,
        pitch_mm: 2.5,
        side: ThreadSide::Internal,
    };
    let side_curves = thread_side.to_drawing_curves(&model, &history, &front)?;
    assert_eq!(side_curves.len(), 2);

    let dim = AssociativeDimension {
        id: 10,
        kind: DimensionKind::Diameter,
        primary: hole_anchor_top.clone(),
        secondary: None,
        offset_mm: 15.0,
        iso286_fit: Some((FitClass::parse("H7")?, FitClass::parse("g6")?)),
        resolved_value: None,
        callout_text: String::new(),
    };
    let dim_json = serde_json::to_string(&dim)?;
    let mut decoded_dim: AssociativeDimension = serde_json::from_str(&dim_json)?;
    decoded_dim.update_dimension(&model, &history, &top)?;
    assert_eq!(
        decoded_dim.callout_text,
        "Ø20 H7/g6 (+0.021/0 | -0.007/-0.020)"
    );

    let plate_origin = top.projected_to_sheet(top.projection.project_point([0.0, 0.0, 0.0])?.0);
    let entries = build_hole_table(
        plate_origin,
        &[("A1".to_string(), hole_anchor_top, "Ø20 THRU".to_string())],
        &model,
        &history,
        &top,
    )?;
    assert_eq!(entries.len(), 1);
    assert!((entries[0].x_mm - 20.0).abs() < 1e-6);
    assert!((entries[0].y_mm - 15.0).abs() < 1e-6);
    assert!((entries[0].diameter_mm - 20.0).abs() < 1e-6);
    Ok(())
}

#[test]
fn update_all_annotations_updates_anchored_datum_target_point()
-> Result<(), Box<dyn std::error::Error>> {
    let outer = ProfileLoop2d::polygon(&[[0.0, 0.0], [50.0, 0.0], [50.0, 30.0], [0.0, 30.0]])?;
    let hole = ProfileLoop2d::circle([20.0, 15.0], 10.0)?.with_segment_ids(vec![10])?;
    let prof = Profile2d::xy(outer, vec![hole])?;
    let mut model = BrepModel::new();
    let orig = OriginFeature::new(1, 0);
    let (solid, hist) = extrude_profile(&mut model, &prof, ExtrudeConfig::new(10.0, false, orig))?;
    let history = [hist];

    let cfg = HlrConfig::default();
    let front = project_view(
        1,
        "FRONT",
        &model,
        &[solid],
        crate::view::ViewSpec::Orthographic {
            dir: OrthoDirection::Front,
            standard: ProjectionStandard::AsmeThirdAngle,
        },
        &HlrFilter::default(),
        [100.0, 30.0],
        1.0,
        &cfg,
    )?;
    let top = project_view(
        2,
        "TOP",
        &model,
        &[solid],
        crate::view::ViewSpec::Orthographic {
            dir: OrthoDirection::Top,
            standard: ProjectionStandard::AsmeThirdAngle,
        },
        &HlrFilter::default(),
        [100.0, 120.0],
        1.0,
        &cfg,
    )?;

    let hole_pref = PersistentRef::root(orig, EntityKind::Face, LocalRole::Side { index: 10 });
    let hole_entity = EntityAnchor::from_persistent_ref(hole_pref);
    let expected_pt = resolve_anchor(
        &DrawingAnchor::new(top.id, hole_entity.clone()),
        &model,
        &history,
        &top,
    )?
    .point_2d;

    let stale_pt = [
        top.origin_sheet_mm[0] + top.bounds_2d.0[0] + 1.0,
        top.origin_sheet_mm[1] + top.bounds_2d.0[1] + 1.0,
    ];
    assert!((stale_pt[0] - expected_pt[0]).hypot(stale_pt[1] - expected_pt[1]) > 1.0);

    let fixed_origin = [80.0, 160.0];
    let mut sheet = DrawingSheet::new(
        SheetSize::A4,
        ProjectionStandard::AsmeThirdAngle,
        PartMetadata::default(),
    );
    sheet.add_view(front);
    sheet.add_view(top);
    sheet.datum_targets.push(DatumTargetCallout {
        datum_label: "A1".to_string(),
        target_area_diameter_mm: Some(6.0),
        origin_mm: fixed_origin,
        target_point_mm: stale_pt,
        radius_mm: 4.5,
        topo_anchor: Some(hole_entity),
    });

    sheet.update_all_annotations(&model, &history)?;

    assert_eq!(sheet.datum_targets[0].origin_mm, fixed_origin);
    assert!((sheet.datum_targets[0].target_point_mm[0] - expected_pt[0]).abs() < 1e-9);
    assert!((sheet.datum_targets[0].target_point_mm[1] - expected_pt[1]).abs() < 1e-9);
    Ok(())
}

#[test]
fn update_all_annotations_fails_on_dangling_datum_target_anchor()
-> Result<(), Box<dyn std::error::Error>> {
    let outer = ProfileLoop2d::polygon(&[[0.0, 0.0], [50.0, 0.0], [50.0, 30.0], [0.0, 30.0]])?;
    let prof = Profile2d::xy(outer, Vec::new())?;
    let mut model = BrepModel::new();
    let orig = OriginFeature::new(1, 0);
    let (solid, hist) = extrude_profile(&mut model, &prof, ExtrudeConfig::new(10.0, false, orig))?;
    let history = [hist];

    let cfg = HlrConfig::default();
    let top = project_view(
        1,
        "TOP",
        &model,
        &[solid],
        crate::view::ViewSpec::Orthographic {
            dir: OrthoDirection::Top,
            standard: ProjectionStandard::AsmeThirdAngle,
        },
        &HlrFilter::default(),
        [100.0, 120.0],
        1.0,
        &cfg,
    )?;

    let valid_pref = PersistentRef::root(orig, EntityKind::Face, LocalRole::CapEnd { index: 0 });
    let valid_anchor = EntityAnchor::from_persistent_ref(valid_pref);

    // 1. Empty views on sheet returns DanglingAnchor.
    let mut empty_sheet = DrawingSheet::new(
        SheetSize::A4,
        ProjectionStandard::AsmeThirdAngle,
        PartMetadata::default(),
    );
    empty_sheet.datum_targets.push(DatumTargetCallout {
        datum_label: "A1".to_string(),
        target_area_diameter_mm: None,
        origin_mm: [40.0, 40.0],
        target_point_mm: [110.0, 130.0],
        radius_mm: 4.5,
        topo_anchor: Some(valid_anchor.clone()),
    });
    assert!(matches!(
        empty_sheet.update_all_annotations(&model, &history),
        Err(DrawError::DanglingAnchor(_))
    ));

    // 2. Missing history returns DanglingAnchor.
    let mut sheet_with_view = DrawingSheet::new(
        SheetSize::A4,
        ProjectionStandard::AsmeThirdAngle,
        PartMetadata::default(),
    );
    sheet_with_view.add_view(top);
    sheet_with_view.datum_targets.push(DatumTargetCallout {
        datum_label: "A1".to_string(),
        target_area_diameter_mm: None,
        origin_mm: [40.0, 40.0],
        target_point_mm: [110.0, 130.0],
        radius_mm: 4.5,
        topo_anchor: Some(valid_anchor),
    });
    assert!(matches!(
        sheet_with_view.update_all_annotations(&model, &[]),
        Err(DrawError::DanglingAnchor(_))
    ));

    // 3. Deleted / non-existent topological entity returns DanglingAnchor.
    let missing_pref = PersistentRef::root(
        OriginFeature::new(999, 0),
        EntityKind::Face,
        LocalRole::CapEnd { index: 0 },
    );
    sheet_with_view.datum_targets[0].topo_anchor =
        Some(EntityAnchor::from_persistent_ref(missing_pref));
    assert!(matches!(
        sheet_with_view.update_all_annotations(&model, &history),
        Err(DrawError::DanglingAnchor(_))
    ));
    Ok(())
}

#[test]
fn update_all_annotations_leaves_unanchored_datum_target_unchanged()
-> Result<(), Box<dyn std::error::Error>> {
    let model = BrepModel::new();
    let mut sheet = DrawingSheet::new(
        SheetSize::A4,
        ProjectionStandard::AsmeThirdAngle,
        PartMetadata::default(),
    );
    let origin_mm = [42.0, 84.0];
    let target_point_mm = [96.0, 118.0];
    sheet.datum_targets.push(DatumTargetCallout {
        datum_label: "B2".to_string(),
        target_area_diameter_mm: Some(8.0),
        origin_mm,
        target_point_mm,
        radius_mm: 4.5,
        topo_anchor: None,
    });

    sheet.update_all_annotations(&model, &[])?;

    assert_eq!(sheet.datum_targets[0].origin_mm, origin_mm);
    assert_eq!(sheet.datum_targets[0].target_point_mm, target_point_mm);
    Ok(())
}

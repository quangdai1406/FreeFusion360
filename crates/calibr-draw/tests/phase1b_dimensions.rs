//! Ordinate dimensions that follow model anchors.

use cadr::brep::{
    BrepModel, EntityKind, ExtrudeConfig, LocalRole, OriginFeature, PersistentRef, Profile2d,
    ProfileLoop2d, extrude_profile,
};
use cadr::hlr::HlrConfig;
use calibr_draw::{
    DrawError, DrawingAnchor, DrawingSheet, HlrFilter, OrdinateAxis, OrdinateDimension,
    OrthoDirection, PartMetadata, ProjectionStandard, SheetSize, ViewSpec, export_sheet_dxf,
    export_sheet_pdfa2b, export_sheet_svg, project_view, resolve_anchor,
};
use calibr_model::EntityAnchor;

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Part {
    model: BrepModel,
    history: Vec<cadr::brep::EvolutionHistory>,
    sheet: DrawingSheet,
    top_id: u32,
}

const HOLE_ROLE: LocalRole = LocalRole::Side { index: 10 };

fn origin() -> OriginFeature {
    OriginFeature::new(1, 0)
}

fn hole_anchor() -> EntityAnchor {
    EntityAnchor::from_persistent_ref(PersistentRef::root(origin(), EntityKind::Face, HOLE_ROLE))
}

fn cap_anchor() -> EntityAnchor {
    EntityAnchor::from_persistent_ref(PersistentRef::root(
        origin(),
        EntityKind::Face,
        LocalRole::CapEnd { index: 0 },
    ))
}

fn part(hole_x_mm: f64) -> Result<Part, Box<dyn std::error::Error>> {
    let outer = ProfileLoop2d::polygon(&[[0.0, 0.0], [60.0, 0.0], [60.0, 30.0], [0.0, 30.0]])?;
    let hole = ProfileLoop2d::circle([hole_x_mm, 15.0], 5.0)?.with_segment_ids(vec![10])?;
    let profile = Profile2d::xy(outer, vec![hole])?;
    let mut model = BrepModel::new();
    let (solid, hist) = extrude_profile(
        &mut model,
        &profile,
        ExtrudeConfig::new(10.0, false, origin()),
    )?;
    let top = project_view(
        2,
        "TOP",
        &model,
        &[solid],
        ViewSpec::Orthographic {
            dir: OrthoDirection::Top,
            standard: ProjectionStandard::AsmeThirdAngle,
        },
        &HlrFilter::default(),
        [100.0, 120.0],
        1.0,
        &HlrConfig::default(),
    )?;
    let top_id = top.id;
    let mut sheet = DrawingSheet::new(
        SheetSize::A4,
        ProjectionStandard::AsmeThirdAngle,
        PartMetadata::default(),
    );
    sheet.add_view(top);
    Ok(Part {
        model,
        history: vec![hist],
        sheet,
        top_id,
    })
}

fn anchored_ordinate(top_id: u32) -> OrdinateDimension {
    OrdinateDimension {
        datum_origin_mm: [1.0, 1.0],
        feature_point_mm: [2.0, 2.0],
        leader_end_mm: [100.0, 60.0],
        axis: OrdinateAxis::X,
        label_override: None,
        datum_anchor: Some(DrawingAnchor::new(top_id, cap_anchor())),
        feature_anchor: Some(DrawingAnchor::new(top_id, hole_anchor())),
    }
}

fn resolved_point(
    part: &Part,
    anchor: EntityAnchor,
) -> Result<[f64; 2], Box<dyn std::error::Error>> {
    let view = part
        .sheet
        .view_by_id(part.top_id)
        .ok_or("top view missing")?;
    Ok(resolve_anchor(
        &DrawingAnchor::new(part.top_id, anchor),
        &part.model,
        &part.history,
        view,
    )?
    .point_2d)
}

#[test]
fn ordinate_with_anchors_updates_when_feature_moves() -> TestResult {
    let mut first = part(20.0)?;
    first
        .sheet
        .ordinate_dimensions
        .push(anchored_ordinate(first.top_id));
    first
        .sheet
        .update_all_annotations(&first.model, &first.history)?;
    let ord = &first.sheet.ordinate_dimensions[0];
    assert_eq!(ord.feature_point_mm, resolved_point(&first, hole_anchor())?);
    assert_eq!(ord.datum_origin_mm, resolved_point(&first, cap_anchor())?);
    let before = ord.feature_point_mm;

    let mut moved = part(40.0)?;
    moved
        .sheet
        .ordinate_dimensions
        .push(anchored_ordinate(moved.top_id));
    moved
        .sheet
        .update_all_annotations(&moved.model, &moved.history)?;
    let after = moved.sheet.ordinate_dimensions[0].feature_point_mm;
    assert_eq!(after, resolved_point(&moved, hole_anchor())?);
    assert!(
        (after[0] - before[0] - 20.0).abs() < 1.0e-6,
        "{before:?} -> {after:?}"
    );
    Ok(())
}

#[test]
fn ordinate_without_anchors_keeps_fixed_points() -> TestResult {
    let mut p = part(20.0)?;
    p.sheet.ordinate_dimensions.push(OrdinateDimension {
        datum_origin_mm: [60.0, 80.0],
        feature_point_mm: [105.0, 80.0],
        leader_end_mm: [105.0, 62.0],
        axis: OrdinateAxis::X,
        label_override: None,
        datum_anchor: None,
        feature_anchor: None,
    });
    p.sheet.update_all_annotations(&p.model, &p.history)?;
    let ord = &p.sheet.ordinate_dimensions[0];
    assert_eq!(ord.datum_origin_mm, [60.0, 80.0]);
    assert_eq!(ord.feature_point_mm, [105.0, 80.0]);
    Ok(())
}

#[test]
fn old_sheet_without_anchor_fields_still_loads() -> TestResult {
    let old = r#"{"datum_origin_mm":[1.0,2.0],"feature_point_mm":[3.0,4.0],"leader_end_mm":[5.0,6.0],"axis":"X","label_override":null}"#;
    let ord: OrdinateDimension = serde_json::from_str(old)?;
    assert!(ord.datum_anchor.is_none() && ord.feature_anchor.is_none());
    assert_eq!(ord.feature_point_mm, [3.0, 4.0]);
    Ok(())
}

#[test]
fn ordinate_group_reports_dangling_when_datum_deleted() -> TestResult {
    let mut p = part(20.0)?;
    let mut ord = anchored_ordinate(p.top_id);
    let missing = PersistentRef::root(
        OriginFeature::new(999, 0),
        EntityKind::Face,
        LocalRole::CapEnd { index: 0 },
    );
    ord.datum_anchor = Some(DrawingAnchor::new(
        p.top_id,
        EntityAnchor::from_persistent_ref(missing),
    ));
    p.sheet.ordinate_dimensions.push(ord);
    let result = p.sheet.update_all_annotations(&p.model, &p.history);
    assert!(
        matches!(result, Err(DrawError::DanglingAnchor(_))),
        "{result:?}"
    );

    let mut q = part(20.0)?;
    q.sheet
        .ordinate_dimensions
        .push(anchored_ordinate(q.top_id));
    assert!(matches!(
        q.sheet.update_all_annotations(&q.model, &[]),
        Err(DrawError::DanglingAnchor(_))
    ));

    let mut r = part(20.0)?;
    let mut ord = anchored_ordinate(r.top_id);
    ord.feature_anchor = Some(DrawingAnchor::new(77, hole_anchor()));
    r.sheet.ordinate_dimensions.push(ord);
    assert!(matches!(
        r.sheet.update_all_annotations(&r.model, &r.history),
        Err(DrawError::DanglingAnchor(_))
    ));
    Ok(())
}

#[test]
fn ordinate_exports_to_dxf_svg_and_pdfa() -> TestResult {
    let mut p = part(20.0)?;
    p.sheet
        .ordinate_dimensions
        .push(anchored_ordinate(p.top_id));
    p.sheet.update_all_annotations(&p.model, &p.history)?;
    let dxf = export_sheet_dxf(&p.sheet)?;
    let svg = export_sheet_svg(&p.sheet)?;
    let pdf = export_sheet_pdfa2b(&p.sheet)?;
    assert!(dxf.contains("EOF"));
    assert!(svg.contains("</svg>"));
    assert!(pdf.starts_with(b"%PDF"));
    let ord = &p.sheet.ordinate_dimensions[0];
    let value = ord.feature_point_mm[0] - ord.datum_origin_mm[0];
    assert!(value.abs() > 1.0e-6);
    let text = format!("{:.3}", value.abs());
    let text = text.trim_end_matches('0').trim_end_matches('.');
    assert!(
        svg.contains(&format!(">{text}<")),
        "ordinate value {text} not in SVG"
    );
    assert!(dxf.contains(text), "ordinate value {text} not in DXF");
    Ok(())
}

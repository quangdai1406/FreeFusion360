//! Ordinate dimensions that follow model anchors.

use cadr::brep::{
    BrepModel, EntityKind, ExtrudeConfig, LocalRole, OriginFeature, PersistentRef, Profile2d,
    ProfileLoop2d, extrude_profile,
};
use cadr::hlr::HlrConfig;
use calibr_draw::{
    BaselineDimension, ChainDimension, DrawError, DrawingAnchor, DrawingSheet, HlrFilter,
    OrdinateAxis, OrdinateDimension, OrthoDirection, PartMetadata, ProjectionStandard, SheetSize,
    ViewSpec, export_sheet_dxf, export_sheet_pdfa2b, export_sheet_svg, project_view,
    resolve_anchor,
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

fn chain(points: Vec<[f64; 2]>, anchors: Vec<DrawingAnchor>) -> ChainDimension {
    ChainDimension {
        points_mm: points,
        offset_mm: 10.0,
        horizontal: true,
        text_height_mm: 2.5,
        anchors,
    }
}

fn baseline(points: Vec<[f64; 2]>, spacing_mm: f64) -> BaselineDimension {
    BaselineDimension {
        points_mm: points,
        anchors: Vec::new(),
        offset_mm: 10.0,
        spacing_mm,
        horizontal: true,
        text_height_mm: 2.5,
    }
}

#[test]
fn chain_with_anchors_updates_when_model_changes() -> TestResult {
    let mut results = Vec::new();
    for hole_x in [20.0, 40.0] {
        let mut p = part(hole_x)?;
        let anchors = vec![
            DrawingAnchor::new(p.top_id, cap_anchor()),
            DrawingAnchor::new(p.top_id, hole_anchor()),
        ];
        p.sheet
            .chain_dimensions
            .push(chain(vec![[0.0, 0.0]; 2], anchors));
        p.sheet.update_all_annotations(&p.model, &p.history)?;
        let pts = p.sheet.chain_dimensions[0].points_mm.clone();
        assert_eq!(pts[0], resolved_point(&p, cap_anchor())?);
        assert_eq!(pts[1], resolved_point(&p, hole_anchor())?);
        results.push(pts);
    }
    assert!((results[1][1][0] - results[0][1][0] - 20.0).abs() < 1.0e-6);

    let old = r#"{"points_mm":[[0.0,0.0],[5.0,0.0]],"offset_mm":3.0,"horizontal":true,"text_height_mm":2.5}"#;
    let loaded: ChainDimension = serde_json::from_str(old)?;
    assert!(loaded.anchors.is_empty());
    Ok(())
}

#[test]
fn chain_sum_equals_overall_length() {
    let c = chain(
        vec![[0.0, 0.0], [20.0, 5.0], [50.0, 9.0], [70.0, 2.0]],
        Vec::new(),
    );
    let spans = c.spans_mm();
    assert_eq!(spans, vec![20.0, 30.0, 20.0]);
    assert!((spans.iter().sum::<f64>() - 70.0).abs() < 1.0e-9);
}

#[test]
fn baseline_all_dimensions_start_at_datum() -> TestResult {
    let b = baseline(vec![[5.0, 0.0], [25.0, 3.0], [45.0, 1.0], [95.0, 8.0]], 8.0);
    let segments = b.segments()?;
    assert_eq!(segments.len(), 3);
    assert!(segments.iter().all(|seg| seg.datum_mm == [5.0, 0.0]));
    let values: Vec<f64> = segments.iter().map(|seg| seg.value_mm).collect();
    assert_eq!(values, vec![20.0, 40.0, 90.0]);
    Ok(())
}

#[test]
fn baseline_lines_are_spaced_by_spacing_mm() -> TestResult {
    let b = baseline(vec![[0.0, 2.0], [10.0, 0.0], [20.0, 0.0], [30.0, 0.0]], 7.5);
    let lines: Vec<f64> = b.segments()?.iter().map(|seg| seg.line_coord_mm).collect();
    assert_eq!(lines, vec![12.0, 19.5, 27.0]);
    let mut vertical = b.clone();
    vertical.horizontal = false;
    let first = vertical.segments()?[0].line_coord_mm;
    assert_eq!(first, 10.0);
    Ok(())
}

#[test]
fn baseline_rejects_one_point_or_zero_spacing() -> TestResult {
    assert!(matches!(
        baseline(vec![[0.0, 0.0]], 5.0).segments(),
        Err(DrawError::InvalidDimension(_))
    ));
    for spacing in [0.0, -1.0, f64::NAN] {
        assert!(matches!(
            baseline(vec![[0.0, 0.0], [5.0, 0.0]], spacing).segments(),
            Err(DrawError::InvalidDimension(_))
        ));
    }
    let mut p = part(20.0)?;
    p.sheet
        .baseline_dimensions
        .push(baseline(vec![[0.0, 0.0], [5.0, 0.0]], 0.0));
    assert!(matches!(
        p.sheet.update_all_annotations(&p.model, &p.history),
        Err(DrawError::InvalidDimension(_))
    ));
    assert!(export_sheet_svg(&p.sheet).is_err());
    Ok(())
}

#[test]
fn baseline_with_deleted_member_reports_dangling() -> TestResult {
    let mut p = part(20.0)?;
    let missing = PersistentRef::root(
        OriginFeature::new(999, 0),
        EntityKind::Face,
        LocalRole::CapEnd { index: 0 },
    );
    let mut b = baseline(vec![[0.0, 0.0]; 3], 6.0);
    b.anchors = vec![
        DrawingAnchor::new(p.top_id, cap_anchor()),
        DrawingAnchor::new(p.top_id, hole_anchor()),
        DrawingAnchor::new(p.top_id, EntityAnchor::from_persistent_ref(missing)),
    ];
    p.sheet.baseline_dimensions.push(b);
    let result = p.sheet.update_all_annotations(&p.model, &p.history);
    assert!(
        matches!(result, Err(DrawError::DanglingAnchor(_))),
        "{result:?}"
    );

    p.sheet.baseline_dimensions[0].anchors.pop();
    p.sheet.baseline_dimensions[0].points_mm = vec![[0.0, 0.0]; 2];
    p.sheet.update_all_annotations(&p.model, &p.history)?;
    let svg = export_sheet_svg(&p.sheet)?;
    let value = p.sheet.baseline_dimensions[0].segments()?[0].value_mm;
    let text = format!("{value:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    assert!(
        svg.contains(&format!(">{text}<")),
        "baseline value {text} not in SVG"
    );
    Ok(())
}

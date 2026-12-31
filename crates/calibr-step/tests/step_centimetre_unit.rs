//! STEP files in centimetres report centimetre as their source unit and keep their size.

use calibr_step::{
    StepDocument, StepExportConfig, StepImportConfig, StepLengthUnit, export_step, import_step,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const PUCK: &str = include_str!("fixtures/seamless_rounded_puck.step");
const MM_UNIT: &str = "SI_UNIT(.MILLI.,.METRE.)";

fn extent(doc: &StepDocument) -> [f64; 3] {
    let (lo, hi) =
        doc.model
            .vertices
            .iter()
            .fold(([f64::MAX; 3], [f64::MIN; 3]), |(lo, hi), (_, v)| {
                let p = v.point;
                (
                    [lo[0].min(p[0]), lo[1].min(p[1]), lo[2].min(p[2])],
                    [hi[0].max(p[0]), hi[1].max(p[1]), hi[2].max(p[2])],
                )
            });
    [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]]
}

#[test]
fn a_centimetre_file_reports_centimetre_and_scales_by_ten() -> TestResult {
    assert_eq!(PUCK.matches(MM_UNIT).count(), 1);
    let cfg = StepImportConfig::default();
    let mm = import_step(PUCK, &cfg)?;
    let cm = import_step(&PUCK.replace(MM_UNIT, "SI_UNIT(.CENTI.,.METRE.)"), &cfg)?;
    assert_eq!(mm.source_unit, StepLengthUnit::Millimetre);
    assert_eq!(cm.source_unit, StepLengthUnit::Centimetre);
    for (a, b) in extent(&mm).iter().zip(extent(&cm)) {
        assert!((a * 10.0 - b).abs() <= 1e-9 * b.abs().max(1.0), "{a} {b}");
    }
    Ok(())
}

#[test]
fn centimetre_converts_exactly_and_round_trips_through_export() -> TestResult {
    let cm = StepLengthUnit::Centimetre;
    assert_eq!(cm.scale_to_mm(), 10.0);
    assert!((cm.conversion_factor(StepLengthUnit::Metre) - 0.01).abs() <= 1e-12);
    assert!((cm.conversion_factor(StepLengthUnit::Inch) - 1.0 / 2.54).abs() <= 1e-12);
    let doc = import_step(PUCK, &StepImportConfig::default())?;
    let cfg = StepExportConfig {
        unit: cm,
        ..StepExportConfig::default()
    };
    let text = export_step(&doc.model, &doc.bodies, &cfg)?;
    assert!(text.contains(".CENTI."), "no centimetre unit written");
    let back = import_step(&text, &StepImportConfig::default())?;
    assert_eq!(back.source_unit, cm);
    for (a, b) in extent(&doc).iter().zip(extent(&back)) {
        assert!((a - b).abs() <= 1e-6, "{a} {b}");
    }
    Ok(())
}

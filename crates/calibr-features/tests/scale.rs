//! Scale solid feature, cases C1 to C4 and C6.

use std::collections::BTreeMap;

use calibr_features::{
    BodyState, EvaluatorConfig, FeatureError, FeatureOp, PartEvaluation, ScaleSpec,
    evaluate_document, evaluate_document_with_ops, kernel_scale,
};
use calibr_model::{BodyId, CstDocument, FeatureId};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const BASE: &str = concat!(
    "calibr 1\nunits mm\nlifecycle in_work\n",
    "body 1 \"B\"\nbody 2 \"Other\"\n",
    "feature 1 box \"Base\" body=1 { width = 10 mm; depth = 20 mm; height = 30 mm }\n",
    "feature 3 box \"Far\" body=2 { width = 1 mm; depth = 2 mm; height = 3 mm }\n",
);

fn doc(params: &str) -> String {
    format!("{BASE}feature 2 scale \"S\" body=1 deps=1 {{ {params} }}\n")
}

fn eval(src: &str) -> Result<PartEvaluation, FeatureError> {
    let doc = CstDocument::parse(src)?;
    evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())
}

fn body(eval: &PartEvaluation, id: u64) -> Result<&BodyState, Box<dyn std::error::Error>> {
    Ok(eval.bodies.get(&BodyId(id)).ok_or("missing body")?)
}

fn check(b: &BodyState, volume: f64, lo: [f64; 3], hi: [f64; 3]) -> TestResult {
    assert!((b.mass.volume - volume).abs() < 1e-6, "{}", b.mass.volume);
    let (got_lo, got_hi) = b.solid.bounding_box()?;
    for k in 0..3 {
        assert!((got_lo[k] - lo[k]).abs() < 1e-6, "{got_lo:?}");
        assert!((got_hi[k] - hi[k]).abs() < 1e-6, "{got_hi:?}");
    }
    Ok(())
}

#[test]
fn scale_about_default_origin_changes_only_the_named_body() -> TestResult {
    let e = eval(&doc("factor = 2"))?;
    let b = body(&e, 1)?;
    check(b, 48000.0, [0.0; 3], [20.0, 40.0, 60.0])?;
    assert_eq!(b.solid.vertex_ids().len(), 8);
    assert_eq!(b.solid.edge_ids().len(), 12);
    assert_eq!(b.solid.face_ids().len(), 6);
    check(body(&e, 2)?, 6.0, [0.0; 3], [1.0, 2.0, 3.0])
}

#[test]
fn scale_about_center() -> TestResult {
    let half = eval(&doc("factor = 0.5; center = [10 mm, 20 mm, 30 mm]"))?;
    check(
        body(&half, 1)?,
        750.0,
        [5.0, 10.0, 15.0],
        [10.0, 20.0, 30.0],
    )?;
    let up = eval(&doc("factor = 1.1; center = [5 mm, 10 mm, 15 mm]"))?;
    check(
        body(&up, 1)?,
        7986.0,
        [-0.5, -1.0, -1.5],
        [10.5, 21.0, 31.5],
    )?;
    let same = eval(&doc("factor = 1; center = [5 mm, 10 mm, 15 mm]"))?;
    check(body(&same, 1)?, 6000.0, [0.0; 3], [10.0, 20.0, 30.0])
}

#[test]
fn bad_factor_center_or_body_is_an_error() -> TestResult {
    for bad in [
        "",
        "factor = 0",
        "factor = -1",
        "factor = NaN",
        "factor = inf",
        "factor = 1 / 0",
        "factor = 2 mm",
        "factor = 2; center = [NaN mm, 0 mm, 0 mm]",
        "factor = 2; center = [1 mm / 0, 0 mm, 0 mm]",
    ] {
        assert!(eval(&doc(bad)).is_err(), "{bad}");
    }

    let parsed = CstDocument::parse(&doc("factor = 2"))?;
    let solid = eval(BASE)?;
    let solid = &body(&solid, 1)?.solid;
    let origin = cadr::brep::OriginFeature::new(2, 0);
    for (factor, center_mm) in [
        (0.0, [0.0; 3]),
        (-1.0, [0.0; 3]),
        (f64::NAN, [0.0; 3]),
        (f64::INFINITY, [0.0; 3]),
        (2.0, [f64::NAN, 0.0, 0.0]),
        (2.0, [0.0, f64::INFINITY, 0.0]),
    ] {
        assert!(kernel_scale(solid, factor, center_mm, origin).is_err());
        let op = FeatureOp::Scale(ScaleSpec {
            body: BodyId(1),
            factor,
            center_mm,
        });
        let ops = BTreeMap::from([(FeatureId(2), op)]);
        let cfg = EvaluatorConfig::default();
        assert!(evaluate_document_with_ops(&parsed, None, &BTreeMap::new(), &ops, &cfg).is_err());
    }

    let missing = doc("factor = 2")
        .replace("body 2 \"Other\"\n", "body 2 \"Other\"\nbody 9 \"Empty\"\n")
        .replace("scale \"S\" body=1", "scale \"S\" body=9");
    assert!(matches!(
        eval(&missing),
        Err(FeatureError::MissingBody(BodyId(9)))
    ));
    Ok(())
}

#[test]
fn factor_follows_parameter_and_suppression() -> TestResult {
    let src = doc("factor = k");
    let two = eval(&format!("param k = 2\n{src}"))?;
    check(body(&two, 1)?, 48000.0, [0.0; 3], [20.0, 40.0, 60.0])?;
    let three = eval(&format!("param k = 3\n{src}"))?;
    check(body(&three, 1)?, 162000.0, [0.0; 3], [30.0, 60.0, 90.0])?;
    let off = src.replace("scale \"S\" body=1", "scale \"S\" suppressed body=1");
    let off = eval(&format!("param k = 2\n{off}"))?;
    check(body(&off, 1)?, 6000.0, [0.0; 3], [10.0, 20.0, 30.0])
}

#[test]
fn scale_save_load_round_trip() -> TestResult {
    let src = doc("factor = 0.5; center = [10 mm, 20 mm, 30 mm]");
    let first = CstDocument::parse(&src)?;
    let text = first.to_text();
    assert!(text.contains("factor"), "{text}");
    assert!(text.contains("center"), "{text}");
    let a = eval(&src)?;
    let b = eval(&text)?;
    assert_eq!(a.digest, b.digest);
    check(body(&b, 1)?, 750.0, [5.0, 10.0, 15.0], [10.0, 20.0, 30.0])
}

#[test]
fn scale_refuses_a_body_with_tapped_hole_or_sheet_data() -> TestResult {
    let tapped = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"P\"\n",
        "feature 1 box \"Base\" body=1 { width = 30 mm; depth = 30 mm; height = 10 mm }\n",
        "feature 2 hole \"M6Tap\" body=1 deps=1 {\n",
        "    standard = \"iso\"\n    size = \"M6\"\n    kind = \"tapped\"\n",
        "    entry_point = [15 mm, 15 mm, 10 mm]\n    direction = [0, 0, -1]\n}\n",
    );
    let sheet = concat!(
        "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"P\"\n",
        "feature 1 sheet_base_flange \"Tab\" body=1 { width = 40 mm; length = 30 mm; thickness = 1 mm }\n",
    );
    for base in [tapped, sheet] {
        eval(base)?;
        let with =
            |f: &str| format!("{base}feature 9 scale \"S\" body=1 deps=1 {{ factor = {f} }}\n");
        eval(&with("1"))?;
        let err = eval(&with("2")).err().ok_or("expected refusal")?;
        assert!(err.to_string().contains("old size"), "{err}");
    }
    Ok(())
}

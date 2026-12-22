//! Feeds and speeds advice tests for `calibr-cam`. Table values here are arithmetic test inputs,
//! not cutting data.

use calibr_cam::{
    CamError, CuttingAdvice, CuttingDataRow, CuttingDataTable, ToolKind, ToolSpec, advise,
    limit_spindle,
};

fn row(source: &str, material: &str, range: (f64, f64)) -> CuttingDataRow {
    CuttingDataRow {
        source: source.to_string(),
        tool_kind: ToolKind::FlatEndMill,
        material: material.to_string(),
        diameter_range_mm: range,
        vc_m_min: 100.0,
        fz_mm: 0.05,
    }
}

fn one_row_table() -> CuttingDataTable {
    CuttingDataTable {
        rows: vec![row("TEST ROW", "TEST", (6.0, 12.0))],
    }
}

fn endmill(diameter_mm: f64) -> ToolSpec {
    ToolSpec::flat_endmill(1, diameter_mm, 20.0, 5_000.0, 500.0, 200.0)
}

#[test]
fn advice_uses_formula_for_row_inside_range() -> Result<(), CamError> {
    let advice = advise(&one_row_table(), &endmill(10.0), 4, "TEST")?;
    match advice {
        CuttingAdvice::Advice {
            rpm,
            feed_mm_min,
            source,
        } => {
            assert!((rpm - 3183.1).abs() < 0.1, "{rpm}");
            assert!((feed_mm_min - 636.6).abs() < 0.1, "{feed_mm_min}");
            assert_eq!(source, "TEST ROW");
        }
        CuttingAdvice::NoData => return Err(CamError::PostProcess("expected advice".into())),
    }
    Ok(())
}

#[test]
fn calculator_returns_no_data_outside_table() -> Result<(), CamError> {
    let table = one_row_table();
    assert_eq!(
        advise(&table, &endmill(10.0), 4, "UNKNOWN")?,
        CuttingAdvice::NoData
    );
    assert_eq!(
        advise(&table, &endmill(5.9), 4, "TEST")?,
        CuttingAdvice::NoData
    );
    assert_eq!(
        advise(&table, &endmill(12.1), 4, "TEST")?,
        CuttingAdvice::NoData
    );
    let ball = ToolSpec::builder(ToolKind::BallEndMill)
        .id(1)
        .diameter_mm(10.0)
        .corner_radius_mm(5.0)
        .flute_length_mm(20.0)
        .rpm(5_000.0)
        .feed_mm_min(500.0)
        .plunge_mm_min(200.0)
        .validate()?;
    assert_eq!(advise(&table, &ball, 4, "TEST")?, CuttingAdvice::NoData);
    assert_eq!(
        advise(&CuttingDataTable::default(), &endmill(10.0), 4, "TEST")?,
        CuttingAdvice::NoData
    );
    Ok(())
}

#[test]
fn diameter_range_ends_are_inclusive() -> Result<(), CamError> {
    let table = one_row_table();
    assert!(matches!(
        advise(&table, &endmill(6.0), 2, "TEST")?,
        CuttingAdvice::Advice { .. }
    ));
    assert!(matches!(
        advise(&table, &endmill(12.0), 2, "TEST")?,
        CuttingAdvice::Advice { .. }
    ));
    Ok(())
}

#[test]
fn two_matching_rows_and_bad_inputs_are_errors() -> Result<(), CamError> {
    let table = CuttingDataTable {
        rows: vec![row("A", "TEST", (6.0, 12.0)), row("B", "TEST", (8.0, 20.0))],
    };
    assert!(advise(&table, &endmill(10.0), 4, "TEST").is_err());
    assert!(advise(&one_row_table(), &endmill(10.0), 0, "TEST").is_err());
    let mut bad = one_row_table();
    bad.rows[0].fz_mm = 0.0;
    assert!(advise(&bad, &endmill(10.0), 4, "TEST").is_err());
    bad.rows[0].fz_mm = f64::NAN;
    assert!(advise(&bad, &endmill(10.0), 4, "TEST").is_err());
    Ok(())
}

#[test]
fn calculator_agrees_with_five_toolmaker_cases() -> Result<(), CamError> {
    let cases = include_str!("fixtures/toolmaker_cases.txt");
    assert_eq!(cases.lines().count(), 5);
    for line in cases.lines() {
        let mut fields = line.split_whitespace();
        let part = fields.next().unwrap_or_default();
        let numbers: Vec<f64> = fields.map_while(|field| field.parse().ok()).collect();
        let &[
            diameter_in,
            sfm,
            fz_in,
            flutes,
            maker_rpm,
            maker_feed,
            limit_rpm,
            limit_feed,
        ] = numbers.as_slice()
        else {
            return Err(CamError::PostProcess(format!("bad case line: {line}")));
        };
        let table = CuttingDataTable {
            rows: vec![CuttingDataRow {
                source: part.to_string(),
                tool_kind: ToolKind::FlatEndMill,
                material: "6061".to_string(),
                diameter_range_mm: (0.0, 25.4),
                vc_m_min: sfm * 0.3048,
                fz_mm: fz_in * 25.4,
            }],
        };
        let advice = advise(&table, &endmill(diameter_in * 25.4), flutes as u32, "6061")?;
        for (max_rpm, feed_in_min) in [(maker_rpm, maker_feed), (limit_rpm, limit_feed)] {
            let CuttingAdvice::Advice {
                rpm, feed_mm_min, ..
            } = limit_spindle(advice.clone(), max_rpm)?
            else {
                return Err(CamError::PostProcess(format!("no advice for {part}")));
            };
            assert!((rpm - max_rpm).abs() < 1.0e-6, "{part}: {rpm} rpm");
            let found = feed_mm_min / 25.4;
            assert!(
                (found - feed_in_min).abs() < 0.05,
                "{part}: feed {found}, expected {feed_in_min}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_spindle_limit_leaves_slower_advice_alone_and_rejects_bad_limits() -> Result<(), CamError> {
    let advice = advise(&one_row_table(), &endmill(10.0), 4, "TEST")?;
    assert_eq!(limit_spindle(advice.clone(), 1.0e6)?, advice);
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(limit_spindle(advice.clone(), bad).is_err(), "{bad}");
    }
    assert_eq!(
        limit_spindle(CuttingAdvice::NoData, 10_000.0)?,
        CuttingAdvice::NoData
    );
    Ok(())
}

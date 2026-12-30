//! The one place where the app posts G-code: every post runs the safety gates first.

use calibr::cam::{
    CamProgram, GateResult, PostDialect, SafetyGateConfig, SafetyGateReport, ToolMove,
    TriangleSurface, add_header_note, rapid_refusal_lines, run_safety_gates,
};

use super::stock_resolution_mm;

const GOUGE_TOL_MM: f64 = 0.05;
const COLLISION_TOL_MM: f64 = 0.02;
const LINT_PREFIX: &str = "G-code lint: ";

/// G-code that no gate refused, with the notes its header carries.
pub(super) struct GatedPost {
    pub(super) report: SafetyGateReport,
    pub(super) gcode: String,
    /// Material left uncut and gates that did not run; empty for a clean pass.
    pub(super) notes: Vec<String>,
}

/// Posts `program` through the safety gates. A failed gate returns the reason and no G-code.
/// Two findings are posted with a note instead: uncut material, and rapids below the stock top
/// that stay over the stock and pass the stock-aware rapid check.
pub(super) fn gated_post(
    program: &CamProgram,
    target: &TriangleSurface,
    dialect: PostDialect,
) -> Result<GatedPost, String> {
    let (smin, smax) = program.stock.bounds_mm().map_err(|e| e.to_string())?;
    let config = SafetyGateConfig {
        dialect,
        min_rapid_z_mm: smax[2],
        gouge_tol_mm: GOUGE_TOL_MM,
        collision_tol_mm: COLLISION_TOL_MM,
        dexel_resolution_mm: stock_resolution_mm(smin, smax),
        expect_indexed_planes: false,
    };
    let report = run_safety_gates(program, target, &config).map_err(|e| e.to_string())?;
    let low_rapids_cleared = only_low_rapids(&report) && rapids_stay_over_stock(program)?;
    let mut failed = failed_gates(&report);
    if low_rapids_cleared {
        failed.retain(|line| !line.starts_with(LINT_PREFIX));
    }
    if !failed.is_empty() {
        return Err(format!(
            "Safety gates failed, no G-code: {}",
            failed.join("; ")
        ));
    }
    let mut notes = Vec::new();
    notes.extend(uncut_warning(&report));
    if low_rapids_cleared {
        notes.push(
            "NOTE: low rapids stay inside the stock and hit no stock. Vise and clamps not checked"
                .to_owned(),
        );
    }
    let not_checked = unchecked_gates(&report);
    if !not_checked.is_empty() {
        notes.push(format!("NOT CHECKED: {}", not_checked.join("; ")));
    }
    let gcode = notes
        .iter()
        .rev()
        .fold(report.gcode.clone(), |gcode, note| {
            add_header_note(&gcode, dialect, note)
        });
    Ok(GatedPost {
        report,
        gcode,
        notes,
    })
}

/// `true` when the lint found low rapids and nothing else, and no rapid enters stock.
fn only_low_rapids(report: &SafetyGateReport) -> bool {
    let lint = &report.lint;
    lint.low_rapid_count > 0
        && lint.spindle_off_cut_count == 0
        && lint.missing_safe_retract_before_index_count == 0
        && lint.unbalanced_workplane_count == 0
        && !lint.missing_spindle_stop
        && !lint.missing_coolant_off
        && report.rapid_hits.is_empty()
        && !report.rapids_unchecked
}

/// `true` when every rapid that ends below the stock top starts and ends over the stock with the
/// whole tool, and every drilled hole is over the stock, so none can reach beside it.
fn rapids_stay_over_stock(program: &CamProgram) -> Result<bool, String> {
    let (smin, smax) = program.stock.bounds_mm().map_err(|e| e.to_string())?;
    Ok(program.operations.iter().all(|op| {
        let radius = op.tool.diameter_mm / 2.0 - 1.0e-6;
        let over =
            |p: [f64; 3]| (0..2).all(|i| p[i] - radius >= smin[i] && p[i] + radius <= smax[i]);
        let mut last: Option<[f64; 3]> = None;
        op.moves.iter().all(|step| {
            let target = step.target();
            let clear = match step {
                ToolMove::Rapid { .. } => {
                    target[2] >= smax[2] - 1.0e-6 || (over(target) && last.is_some_and(over))
                }
                ToolMove::DrillCycle { .. } => over(target),
                ToolMove::Linear { .. } | ToolMove::ArcCw { .. } | ToolMove::ArcCcw { .. } => true,
            };
            last = Some(target);
            clear
        })
    }))
}

fn uncut_warning(report: &SafetyGateReport) -> Option<String> {
    (report.uncut_result == GateResult::Failed).then(|| {
        report.uncut.as_ref().map_or_else(
            || "WARNING: MATERIAL LEFT UNCUT".to_owned(),
            |uncut| {
                format!(
                    "WARNING: MATERIAL LEFT UNCUT, up to {:.3} mm deep, worst at X{:.3} Y{:.3}",
                    uncut.max_depth_mm, uncut.worst_xy_mm[0], uncut.worst_xy_mm[1]
                )
            },
        )
    })
}

fn failed_gates(report: &SafetyGateReport) -> Vec<String> {
    let mut failed = Vec::new();
    if report.lint_result == GateResult::Failed {
        failed.push(format!("{LINT_PREFIX}{}", report.lint.warnings.join(", ")));
    }
    if report.gouge_result == GateResult::Failed {
        let depth = report.gouge.map_or(0.0, |g| g.max_gouge_mm);
        failed.push(format!("gouge of {depth:.3} mm"));
    }
    failed.extend(
        report
            .flute_overruns
            .iter()
            .map(|name| format!("cut deeper than the flute length in '{name}'")),
    );
    failed.extend(rapid_refusal_lines(&report.rapid_hits));
    failed.extend(
        report
            .collisions
            .iter()
            .filter(|(_, result, _)| *result == GateResult::Failed)
            .map(|(name, _, _)| format!("collision in '{name}'")),
    );
    failed
}

fn unchecked_gates(report: &SafetyGateReport) -> Vec<String> {
    let named = |gate: &str, result: &GateResult| match result {
        GateResult::NotChecked { reason } => Some(format!("{gate}, {reason}")),
        GateResult::Passed | GateResult::Failed => None,
    };
    let mut unchecked: Vec<String> = [
        named("G-code lint", &report.lint_result),
        named("gouge", &report.gouge_result),
        named("uncut material", &report.uncut_result),
    ]
    .into_iter()
    .flatten()
    .collect();
    if report.rapids_unchecked {
        unchecked.push("rapids into stock".to_owned());
    }
    unchecked.extend(
        report
            .collisions
            .iter()
            .filter_map(|(name, result, _)| named(&format!("collision in '{name}'"), result)),
    );
    unchecked
}

#[cfg(test)]
mod tests {
    use super::{failed_gates, gated_post, rapids_stay_over_stock};
    use calibr::cam::{
        CamError, CamProgram, GateResult, PostDialect, SafetyGateReport, StockSpec, ToolMove,
        ToolSpec, ToolpathOperation, TriangleSurface, WorkCoordinateSystem, outline_milling,
    };
    use calibr::cam::{generate_adaptive_pocket, generate_contour_2d};

    fn clean_report() -> Result<SafetyGateReport, CamError> {
        let (bmin, bmax) = ([0.0, 0.0, 0.0], [20.0, 20.0, 5.0]);
        let profile = vec![[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]];
        let setup = outline_milling(bmin, bmax, 6.0, profile, 3.0, PostDialect::Fanuc);
        let tool = ToolSpec::flat_endmill(1, 6.0, setup.flute_length_mm, 8000.0, 600.0, 200.0);
        let operations: Vec<ToolpathOperation> = vec![
            generate_adaptive_pocket(&tool, &setup.facing)?,
            generate_contour_2d(&tool, &setup.contour)?,
        ];
        let program = CamProgram {
            program_number: 1,
            name: "T".to_owned(),
            wcs: WorkCoordinateSystem::default(),
            stock: setup.stock,
            operations,
        };
        let top = TriangleSurface::new(
            vec![
                [0.0, 0.0, 5.0],
                [20.0, 0.0, 5.0],
                [20.0, 20.0, 5.0],
                [0.0, 20.0, 5.0],
            ],
            vec![[0, 1, 2], [0, 2, 3]],
        )?;
        let StockSpec::BoxStock { .. } = program.stock else {
            return Err(CamError::Toolpath("box stock expected".to_owned()));
        };
        gated_post(&program, &top, PostDialect::Fanuc)
            .map(|posted| posted.report)
            .map_err(CamError::Toolpath)
    }

    #[test]
    fn each_failed_gate_refuses_and_uncut_material_does_not() -> Result<(), CamError> {
        let clean = clean_report()?;
        assert!(failed_gates(&clean).is_empty());
        let mut uncut = clean.clone();
        uncut.uncut_result = GateResult::Failed;
        assert!(failed_gates(&uncut).is_empty());
        let mut broken = vec![clean.clone(), clean.clone(), clean.clone(), clean.clone()];
        broken[0].lint_result = GateResult::Failed;
        broken[1].gouge_result = GateResult::Failed;
        broken[2].flute_overruns = vec!["op".to_owned()];
        if let Some((_, result, _)) = broken[3].collisions.first_mut() {
            *result = GateResult::Failed;
        }
        for report in &broken {
            assert_eq!(failed_gates(report).len(), 1);
        }
        Ok(())
    }

    #[test]
    fn a_low_rapid_beside_the_stock_is_not_cleared() -> Result<(), String> {
        let (bmin, bmax) = ([0.0, 0.0, 0.0], [20.0, 20.0, 5.0]);
        let profile = vec![[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]];
        let setup = outline_milling(bmin, bmax, 6.0, profile, 3.0, PostDialect::Fanuc);
        let tool = ToolSpec::flat_endmill(1, 6.0, setup.flute_length_mm, 8000.0, 600.0, 200.0);
        let mut op = generate_contour_2d(&tool, &setup.contour).map_err(|e| e.to_string())?;
        let axis = [0.0, 0.0, 1.0];
        op.moves = vec![
            ToolMove::Rapid {
                target: [10.0, 10.0, 2.0],
                axis,
            },
            ToolMove::Rapid {
                target: [60.0, 10.0, 2.0],
                axis,
            },
        ];
        let mut program = CamProgram {
            program_number: 1,
            name: "T".to_owned(),
            wcs: WorkCoordinateSystem::default(),
            stock: setup.stock,
            operations: vec![op],
        };
        assert!(!rapids_stay_over_stock(&program)?);
        for step in &mut program.operations[0].moves {
            if let ToolMove::Rapid { target, .. } = step {
                target[2] = 30.0;
            }
        }
        assert!(rapids_stay_over_stock(&program)?);
        Ok(())
    }
}

use calibr::cam::{CuttingDataRow, CuttingDataTable, ToolKind, advise, limit_spindle};
use calibr_axp::StudioAction;

use super::advice::AdviceReadout;
use super::tests::plate_with_one_contour;
use super::{AppError, CamWorkbenchState};
use crate::state::InspectorPanel;
use crate::studio_renderer::PersistentStudioRenderer;

const ROW: &str = r#"{"source":"TEST ROW","tool_kind":"FlatEndMill","material":"TESTMAT",
"diameter_min_mm":1.0,"diameter_max_mm":9.0,"vc_m_min":111.0,"fz_mm":0.011}"#;

fn rows() -> String {
    format!("[{ROW}]")
}

fn ready() -> Result<CamWorkbenchState, AppError> {
    let mut cam = CamWorkbenchState::default();
    cam.load_cutting_data_text(&rows())?;
    cam.advice.material = "TESTMAT".to_owned();
    cam.advice.flutes.insert(1, "7".to_owned());
    Ok(cam)
}

fn expected(cam: &CamWorkbenchState, max_rpm: Option<f64>) -> Result<AdviceReadout, AppError> {
    let table = CuttingDataTable {
        rows: vec![CuttingDataRow {
            source: "TEST ROW".to_owned(),
            tool_kind: ToolKind::FlatEndMill,
            material: "TESTMAT".to_owned(),
            diameter_range_mm: (1.0, 9.0),
            vc_m_min: 111.0,
            fz_mm: 0.011,
        }],
    };
    let to_app = |e: calibr::cam::CamError| AppError::Render(e.to_string());
    let mut advice = advise(&table, &cam.tools[0], 7, "TESTMAT").map_err(to_app)?;
    if let Some(max_rpm) = max_rpm {
        advice = limit_spindle(advice, max_rpm).map_err(to_app)?;
    }
    match advice {
        calibr::cam::CuttingAdvice::Advice {
            rpm,
            feed_mm_min,
            source,
        } => Ok(AdviceReadout::Advice {
            rpm,
            feed_mm_min,
            source,
        }),
        calibr::cam::CuttingAdvice::NoData => Ok(AdviceReadout::NoData),
    }
}

fn is_error(cam: &CamWorkbenchState) -> bool {
    matches!(cam.selected_tool_advice(), AdviceReadout::Error(_))
}

#[test]
fn a_new_workbench_has_no_rows_and_nothing_to_confirm() {
    let mut cam = CamWorkbenchState::default();
    assert!(cam.advice.rows.is_empty());
    assert_eq!(cam.selected_tool_advice(), AdviceReadout::NoTable);
    let tools = cam.tools.clone();
    assert!(!cam.confirm_advice());
    assert_eq!(cam.tools, tools);
}

#[test]
fn advice_equals_advise_and_the_spindle_limit() -> Result<(), AppError> {
    let mut cam = ready()?;
    assert_eq!(cam.selected_tool_advice(), expected(&cam, None)?);
    cam.advice.max_rpm = "123".to_owned();
    assert_eq!(cam.selected_tool_advice(), expected(&cam, Some(123.0))?);
    cam.advice.max_rpm = "  ".to_owned();
    assert_eq!(cam.selected_tool_advice(), expected(&cam, None)?);
    for bad in ["0", "-5", "inf", "NaN", "fast"] {
        cam.advice.max_rpm = bad.to_owned();
        assert!(is_error(&cam), "{bad}");
        assert!(!cam.confirm_advice(), "{bad}");
    }
    Ok(())
}

#[test]
fn unmatched_material_kind_or_diameter_is_no_data() -> Result<(), AppError> {
    let mut cam = ready()?;
    cam.advice.material = "OTHER".to_owned();
    assert_eq!(cam.selected_tool_advice(), AdviceReadout::NoData);
    cam = ready()?;
    cam.tools[0].kind = ToolKind::BallEndMill;
    assert_eq!(cam.selected_tool_advice(), AdviceReadout::NoData);
    cam = ready()?;
    cam.tools[0].diameter_mm = 9.5;
    assert_eq!(cam.selected_tool_advice(), AdviceReadout::NoData);
    assert!(!cam.confirm_advice());
    Ok(())
}

#[test]
fn missing_inputs_are_asked_for_and_bad_ones_are_errors() -> Result<(), AppError> {
    let mut cam = ready()?;
    cam.advice.flutes.clear();
    assert!(matches!(cam.selected_tool_advice(), AdviceReadout::Ask(_)));
    cam = ready()?;
    cam.advice.material.clear();
    assert!(matches!(cam.selected_tool_advice(), AdviceReadout::Ask(_)));
    for bad in ["0", "2.5", "-1"] {
        cam = ready()?;
        cam.advice.flutes.insert(1, bad.to_owned());
        assert!(is_error(&cam), "{bad}");
    }
    cam = ready()?;
    cam.load_cutting_data_text(&format!("[{ROW},{ROW}]"))?;
    assert!(is_error(&cam));
    assert!(!cam.confirm_advice());
    Ok(())
}

#[test]
fn a_bad_file_keeps_the_loaded_rows_and_says_why() -> Result<(), AppError> {
    let mut cam = ready()?;
    let kept = cam.advice.rows.clone();
    let no_source = rows().replace("\"source\":\"TEST ROW\",", "");
    let blank_source = rows().replace("TEST ROW", " ");
    for text in ["not json", "[]", "{}", &no_source, &blank_source] {
        cam.error = None;
        assert!(cam.load_cutting_data_text(text).is_err(), "{text}");
        assert!(cam.error.is_some(), "{text}");
        assert_eq!(cam.advice.rows, kept, "{text}");
    }
    cam.error = None;
    let missing = std::env::temp_dir().join("calibr_no_such_cutting_data/TEST.json");
    assert!(cam.load_cutting_data_file(&missing).is_err());
    assert!(cam.error.is_some());
    assert_eq!(cam.advice.rows, kept);
    Ok(())
}

#[test]
fn advice_follows_the_tool_and_never_borrows_its_flute_count() -> Result<(), AppError> {
    let mut cam = ready()?;
    let first = cam.selected_tool_advice();
    cam.selected_tool_idx = 1;
    assert!(matches!(cam.selected_tool_advice(), AdviceReadout::Ask(_)));
    assert!(!cam.confirm_advice());
    cam.selected_tool_idx = 0;
    cam.tools[0].diameter_mm = 5.0;
    assert_ne!(cam.selected_tool_advice(), first);
    assert_eq!(cam.selected_tool_advice(), expected(&cam, None)?);
    Ok(())
}

#[test]
fn a_library_load_forgets_flute_counts() -> Result<(), AppError> {
    let mut cam = ready()?;
    let text = calibr::cam::ToolLibrary::new(cam.tools.clone())
        .map_err(|e| AppError::Render(e.to_string()))?
        .to_text();
    assert!(cam.load_tool_library_text("format_version = 2\n").is_err());
    assert!(!cam.advice.flutes.is_empty());
    cam.load_tool_library_text(&text)?;
    assert!(cam.advice.flutes.is_empty());
    assert!(!cam.advice.rows.is_empty());
    Ok(())
}

#[test]
fn only_confirm_changes_the_tool_and_the_program() -> Result<(), AppError> {
    let mut state = plate_with_one_contour()?;
    state.generate_cam_workbench_program()?;
    state.dispatch_action(&StudioAction::CamSimulateStock)?;
    let before = state.cam.clone();
    state.cam.load_cutting_data_text(&rows())?;
    state.cam.advice.material = "TESTMAT".to_owned();
    state.cam.advice.flutes.insert(1, "7".to_owned());
    state.cam.selected_tool_idx = 0;
    let readout = state.cam.selected_tool_advice();
    assert_eq!(state.cam.tools, before.tools);
    assert_eq!(state.cam.operations, before.operations);
    assert_eq!(state.cam.program, before.program);
    assert!(state.cam.dexel_grid.is_some());

    assert!(state.cam.confirm_advice());
    let AdviceReadout::Advice {
        rpm, feed_mm_min, ..
    } = readout
    else {
        return Err(AppError::Render(format!("no advice: {readout:?}")));
    };
    let mut tools = before.tools.clone();
    tools[0].rpm = rpm;
    tools[0].feed_mm_min = feed_mm_min;
    assert_eq!(state.cam.tools, tools);
    assert_eq!(state.cam.operations, before.operations);
    assert!(state.cam.program.is_none());
    assert!(state.cam.dexel_grid.is_none());
    assert!(state.cam.gcode_text.is_empty());
    Ok(())
}

#[test]
fn confirm_with_a_library_makes_the_operation_need_a_new_pick() -> Result<(), AppError> {
    let mut state = plate_with_one_contour()?;
    let text = calibr::cam::ToolLibrary::new(state.cam.tools.clone())
        .map_err(|e| AppError::Render(e.to_string()))?
        .to_text();
    state.cam.load_tool_library_text(&text)?;
    state.cam.pick_operation_tool(0, 1);
    state.generate_cam_workbench_program()?;
    state.cam.load_cutting_data_text(&rows())?;
    state.cam.advice.material = "TESTMAT".to_owned();
    state.cam.advice.flutes.insert(1, "7".to_owned());
    assert!(state.cam.confirm_advice());
    let Err(err) = state.generate_cam_workbench_program() else {
        return Err(AppError::Render("generated with a changed tool".to_owned()));
    };
    assert!(err.to_string().contains("pick the tool again"), "{err}");
    Ok(())
}

#[test]
fn typing_the_inputs_and_clicking_confirm_sets_the_tool() -> Result<(), String> {
    let mut state = plate_with_one_contour().map_err(|e| e.to_string())?;
    state.inspector = InspectorPanel::CamSetup;
    state.cam.tab = "Tools".to_owned();
    let mut renderer = PersistentStudioRenderer::new(&state, 1600, 1600, 1.0)?;
    renderer.render_frame(&state, false, None)?;
    assert!(
        renderer
            .element_rect_physical("cam.advice_material")
            .is_none()
    );
    assert!(
        renderer
            .element_rect_physical("cam.advice_confirm")
            .is_none()
    );
    state
        .cam
        .load_cutting_data_text(&rows())
        .map_err(|e| e.to_string())?;
    renderer.render_frame(&state, false, None)?;
    assert!(
        renderer
            .ui_click_id("cam.advice_confirm", &mut state)
            .is_err()
    );
    renderer.ui_type_into_id("cam.advice_material", "TESTMAT", true, &mut state)?;
    renderer.ui_type_into_id("cam.advice_flutes", "7", true, &mut state)?;
    let before = state.cam.tools[0].clone();
    let AdviceReadout::Advice {
        rpm, feed_mm_min, ..
    } = state.cam.selected_tool_advice()
    else {
        return Err(format!("no advice: {:?}", state.cam.selected_tool_advice()));
    };
    renderer.render_frame(&state, false, None)?;
    renderer.ui_click_id("cam.advice_confirm", &mut state)?;
    assert_ne!(state.cam.tools[0], before);
    assert_eq!(state.cam.tools[0].rpm, rpm);
    assert_eq!(state.cam.tools[0].feed_mm_min, feed_mm_min);
    Ok(())
}

fn panel() -> Result<(crate::state::StudioState, PersistentStudioRenderer), String> {
    let mut state = plate_with_one_contour().map_err(|e| e.to_string())?;
    state.inspector = InspectorPanel::CamSetup;
    state.cam.tab = "Tools".to_owned();
    state
        .cam
        .load_cutting_data_text(&rows())
        .map_err(|e| e.to_string())?;
    state.cam.advice.material = "TESTMAT".to_owned();
    state.cam.advice.flutes.insert(1, "7".to_owned());
    let mut renderer = PersistentStudioRenderer::new(&state, 1600, 1600, 1.0)?;
    renderer.render_frame(&state, false, None)?;
    Ok((state, renderer))
}

fn type_then_confirm(field: &str, text: &str) -> Result<(), String> {
    let (mut state, mut renderer) = panel()?;
    let old = state.cam.selected_tool_advice();
    renderer.ui_type_into_id(field, text, false, &mut state)?;
    renderer.render_frame(&state, false, None)?;
    let shown = state.cam.selected_tool_advice();
    assert_ne!(shown, old, "{field}");
    let before = state.cam.tools[0].clone();
    let clicked = renderer.ui_click_id("cam.advice_confirm", &mut state);
    let tool = &state.cam.tools[0];
    match shown {
        AdviceReadout::Advice {
            rpm, feed_mm_min, ..
        } => {
            clicked?;
            assert_eq!((tool.rpm, tool.feed_mm_min), (rpm, feed_mm_min), "{field}");
        }
        _ => {
            assert!(clicked.is_err(), "{field}");
            assert_eq!(*tool, before, "{field}");
        }
    }
    Ok(())
}

#[test]
fn confirm_uses_a_max_spindle_typed_without_enter() -> Result<(), String> {
    type_then_confirm("cam.advice_max_rpm", "123")
}

#[test]
fn confirm_uses_a_flute_count_typed_without_enter() -> Result<(), String> {
    type_then_confirm("cam.advice_flutes", "3")
}

#[test]
fn a_material_typed_without_enter_withdraws_confirm() -> Result<(), String> {
    type_then_confirm("cam.advice_material", "OTHER")
}

#[test]
fn typing_key_by_key_keeps_every_character() -> Result<(), String> {
    let (mut state, mut renderer) = panel()?;
    renderer.ui_type_into_id("cam.advice_max_rpm", "1", false, &mut state)?;
    for key in ["2", ".", "5"] {
        renderer.render_frame(&state, false, None)?;
        renderer.ui_key_press(key, &mut state)?;
    }
    assert_eq!(state.cam.advice.max_rpm, "12.5");
    Ok(())
}

//! Inspector panel component for CNC CAM Workbench (`InspectorPanel::CamSetup`):
//! Stock & WCS setup, Tool Library, Operations queue, 3D Backplot / Dexel Stock toggles,
//! gouge/collision verification, and modal G-code post-processing.

use calibr::cam::{ContourSide, PostDialect, ToolKind, WorkOffset};
use calibr::model::{Dimension, Unit};
use calibr_axp::StudioAction;
use dioxus_native::prelude::*;

use crate::cam::{
    AdviceReadout, CamEdit, CamOpKind, CamWorkbenchState, open_cutting_data_dialog,
    open_tool_library_dialog, parse_work_offset, post_dialect_label, save_tool_library_dialog,
    work_offset_label,
};
use crate::components::icons::{CadIcon, CadIconSvg};
use crate::components::widgets::{PopoverSelect, SelectOption, UnitExprInput};
use crate::state::StudioState;
use crate::viewport_bridge::{SharedViewportBridge, sync_bridge};

fn flat_section_head(title: &str) -> Element {
    rsx! {
        div {
            class: "inspector-flat-section-head",
            style: "display: flex; align-items: center; gap: var(--space-4); font-size: var(--text-12); font-weight: 600; color: var(--text-primary); margin-bottom: var(--space-4);",
            span {
                style: "display: inline-flex; align-items: center; color: var(--text-muted);",
                CadIconSvg { icon: CadIcon::ChevronDown, size: 14 }
            }
            span { "{title}" }
        }
    }
}

fn flat_row_class() -> Option<String> {
    Some("inspector-flat-row field-row".to_owned())
}

const CAM_TABS: [&str; 4] = ["Setup", "Tools", "Operations", "Post"];

const WORK_OFFSETS: [WorkOffset; 6] = [
    WorkOffset::G54,
    WorkOffset::G55,
    WorkOffset::G56,
    WorkOffset::G57,
    WorkOffset::G58,
    WorkOffset::G59,
];

const POST_DIALECTS: [(&str, PostDialect); 5] = [
    ("fanuc", PostDialect::Fanuc),
    ("haas", PostDialect::Haas),
    ("siemens", PostDialect::Siemens),
    ("grbl", PostDialect::Grbl),
    ("linuxcnc", PostDialect::LinuxCnc),
];

const TOOL_KINDS: [(&str, ToolKind); 4] = [
    ("Flat Endmill", ToolKind::FlatEndMill),
    ("Ball Endmill", ToolKind::BallEndMill),
    ("Bull Nose", ToolKind::BullNoseEndMill),
    ("Twist Drill", ToolKind::TwistDrill),
];

/// Applies a CAM setup edit and redraws the viewport, or shows why the value was rejected.
fn commit_edit(app: &mut StudioState, bridge: CopyValue<SharedViewportBridge>, edit: CamEdit) {
    match app.apply_cam_edit(edit) {
        Ok(()) => sync_bridge(&bridge.read(), app),
        Err(message) => app.toast = Some((true, message.to_owned())),
    }
}

/// Returns the operation's label in the operation list, with its tool number or "no tool".
fn op_list_label(op: &crate::cam::CamOpEntry, library_loaded: bool) -> String {
    if !library_loaded || op.picked_tool.is_some() {
        format!("{} (T{})", op.name, op.tool_id)
    } else {
        format!("{} (no tool)", op.name)
    }
}

fn tool_kind_label(kind: ToolKind) -> &'static str {
    match kind {
        ToolKind::FlatEndMill => "Flat Endmill",
        ToolKind::BallEndMill => "Ball Endmill",
        ToolKind::BullNoseEndMill => "Bull Nose",
        ToolKind::TwistDrill => "Twist Drill",
        ToolKind::LatheTurningInsert => "Lathe Insert",
        ToolKind::Tap => "Tap",
        ToolKind::ThreadMill => "Thread Mill",
        ToolKind::ChamferMill => "Chamfer Mill",
        ToolKind::SpotDrill => "Spot Drill",
        ToolKind::FaceMill => "Face Mill",
        ToolKind::Engraver => "Engraver",
        ToolKind::BoringBar => "Boring Bar",
        ToolKind::GroovingInsert => "Grooving Insert",
        ToolKind::ThreadingInsert => "Threading Insert",
    }
}

/// Renders the `InspectorPanel::CamSetup` body inside the right docked inspector.
#[component]
pub fn CamPanel() -> Element {
    let mut state = use_context::<Signal<StudioState>>();
    let bridge = use_context::<CopyValue<SharedViewportBridge>>();

    let cam = state.read().cam.clone();
    let active_tab = if CAM_TABS.contains(&cam.tab.as_str()) {
        cam.tab.as_str()
    } else {
        "Setup"
    };

    rsx! {
        div { class: "inspector-flat-section", style: "border-top: none;",
            div { class: "segmented-control",
                for tab_name in CAM_TABS {
                    button {
                        key: "cam-tab-{tab_name}",
                        class: if active_tab == tab_name { "seg-btn active" } else { "seg-btn" },
                        onclick: move |_| {
                            state.write().cam.tab = tab_name.to_owned();
                        },
                        "{tab_name}"
                    }
                }
            }
        }

        match active_tab {
            "Setup" => setup_tab(state, bridge, &cam),
            "Tools" => tools_tab(state, bridge, &cam),
            "Operations" => operations_tab(state, bridge, &cam),
            _ => post_tab(state, bridge, &cam),
        }

        if let Some(ref status) = cam.status {
            div { class: "inspector-flat-section",
                div { class: "field-label mono", "{status}" }
            }
        }
        if let Some(ref err) = cam.error {
            div { class: "inspector-flat-section",
                div { class: "error-box",
                    div { class: "error-detail", "{err}" }
                }
            }
        }
    }
}

fn setup_tab(
    mut state: Signal<StudioState>,
    bridge: CopyValue<SharedViewportBridge>,
    cam: &CamWorkbenchState,
) -> Element {
    let (smin, smax) = cam
        .stock
        .bounds_mm()
        .unwrap_or(([0.0, 0.0, 0.0], [60.0, 40.0, 20.0]));
    let offset_options: Vec<SelectOption> = WORK_OFFSETS
        .iter()
        .map(|o| {
            let lbl = work_offset_label(*o);
            SelectOption::new(lbl, lbl)
        })
        .collect();
    let selected_offset = work_offset_label(cam.wcs.offset).to_owned();

    let min_fields: [(&str, &str, usize, f64); 3] = [
        ("cam.stock_min_x", "Min X", 0, smin[0]),
        ("cam.stock_min_y", "Min Y", 1, smin[1]),
        ("cam.stock_min_z", "Min Z", 2, smin[2]),
    ];
    let max_fields: [(&str, &str, usize, f64); 3] = [
        ("cam.stock_max_x", "Max X", 0, smax[0]),
        ("cam.stock_max_y", "Max Y", 1, smax[1]),
        ("cam.stock_max_z", "Max Z", 2, smax[2]),
    ];
    let origin_fields: [(&str, &str, usize, f64); 3] = [
        ("cam.wcs_x", "WCS X", 0, cam.wcs.origin_mm[0]),
        ("cam.wcs_y", "WCS Y", 1, cam.wcs.origin_mm[1]),
        ("cam.wcs_z", "WCS Z", 2, cam.wcs.origin_mm[2]),
    ];

    let row_cls = flat_row_class();

    rsx! {
        div { class: "inspector-flat-section",
            div {
                style: "display: flex; flex-direction: row; align-items: center; justify-content: space-between; margin-bottom: var(--space-4);",
                div {
                    class: "inspector-flat-section-head",
                    style: "display: flex; align-items: center; gap: var(--space-4); font-size: var(--text-12); font-weight: 600; color: var(--text-primary);",
                    span {
                        style: "display: inline-flex; align-items: center; color: var(--text-muted);",
                        CadIconSvg { icon: CadIcon::ChevronDown, size: 14 }
                    }
                    span { "Stock Box (mm)" }
                }
                button {
                    class: "secondary-btn",
                    onclick: move |_| commit_edit(&mut state.write(), bridge, CamEdit::FitStock),
                    "Fit Stock"
                }
            }
            for (id, label, axis, val) in min_fields {
                UnitExprInput {
                    key: "{id}",
                    id: Some(id.to_owned()),
                    label: label.to_owned(),
                    value: format!("{val:.2}"),
                    unit: "mm".to_owned(),
                    wrapper_class: row_cls.clone(),
                    on_commit: move |raw: String| {
                        let mut app = state.write();
                        match app.eval_inline_length_mm(&raw) {
                            Ok(v) => commit_edit(&mut app, bridge, CamEdit::StockMin(axis, v)),
                            Err(err) => app.toast = Some((true, format!("{err}"))),
                        }
                    },
                }
            }
            for (id, label, axis, val) in max_fields {
                UnitExprInput {
                    key: "{id}",
                    id: Some(id.to_owned()),
                    label: label.to_owned(),
                    value: format!("{val:.2}"),
                    unit: "mm".to_owned(),
                    wrapper_class: row_cls.clone(),
                    on_commit: move |raw: String| {
                        let mut app = state.write();
                        match app.eval_inline_length_mm(&raw) {
                            Ok(v) => commit_edit(&mut app, bridge, CamEdit::StockMax(axis, v)),
                            Err(err) => app.toast = Some((true, format!("{err}"))),
                        }
                    },
                }
            }
        }

        div { class: "inspector-flat-section",
            {flat_section_head("Work Coordinate System")}
            div { class: "inspector-flat-row field-row",
                span { class: "field-label", "Offset" }
                PopoverSelect {
                    id: "cam.wcs_offset".to_owned(),
                    label: String::new(),
                    options: offset_options,
                    selected: selected_offset,
                    compact: true,
                    preferred_width: Some(120.0),
                    on_select: move |raw: String| {
                        if let Ok(off) = parse_work_offset(&raw) {
                            commit_edit(&mut state.write(), bridge, CamEdit::WcsOffset(off));
                        }
                    },
                }
            }
            for (id, label, axis, val) in origin_fields {
                UnitExprInput {
                    key: "{id}",
                    id: Some(id.to_owned()),
                    label: label.to_owned(),
                    value: format!("{val:.2}"),
                    unit: "mm".to_owned(),
                    wrapper_class: row_cls.clone(),
                    on_commit: move |raw: String| {
                        let mut app = state.write();
                        match app.eval_inline_length_mm(&raw) {
                            Ok(v) => commit_edit(&mut app, bridge, CamEdit::WcsOrigin(axis, v)),
                            Err(err) => app.toast = Some((true, format!("{err}"))),
                        }
                    },
                }
            }
            UnitExprInput {
                id: Some("cam.safe_z".to_owned()),
                label: "Safe Z".to_owned(),
                value: format!("{:.2}", cam.safe_z_mm),
                unit: "mm".to_owned(),
                wrapper_class: row_cls,
                on_commit: move |raw: String| {
                    let mut app = state.write();
                    match app.eval_inline_length_mm(&raw) {
                        Ok(v) => commit_edit(&mut app, bridge, CamEdit::SafeZ(v)),
                        Err(err) => app.toast = Some((true, format!("{err}"))),
                    }
                },
            }
        }

        if let Some(ref feat) = cam.extracted_features {
            div { class: "inspector-flat-section",
                {flat_section_head("B-Rep Features")}
                div { class: "inspector-flat-row readout-row",
                    span { class: "field-label", "Outer Contour" }
                    span { class: "field-value mono", "{feat.outer_profile_xy.len()} pts" }
                }
                div { class: "inspector-flat-row readout-row",
                    span { class: "field-label", "Vertical Holes" }
                    span { class: "field-value mono", "{feat.holes.len()}" }
                }
                div { class: "inspector-flat-row readout-row",
                    span { class: "field-label", "Pockets" }
                    span { class: "field-value mono", "{feat.pockets.len()}" }
                }
            }
        }
    }
}

fn tools_tab(
    mut state: Signal<StudioState>,
    bridge: CopyValue<SharedViewportBridge>,
    cam: &CamWorkbenchState,
) -> Element {
    let tool_options: Vec<SelectOption> = cam
        .tools
        .iter()
        .enumerate()
        .map(|(i, t)| {
            SelectOption::new(
                i.to_string(),
                format!(
                    "T{} · {} Ø{:.1}",
                    t.id,
                    tool_kind_label(t.kind),
                    t.diameter_mm
                ),
            )
        })
        .collect();
    let sel_idx = cam.selected_tool_idx.min(cam.tools.len().saturating_sub(1));
    let selected_tool = cam.tools.get(sel_idx).cloned();
    let kind_options: Vec<SelectOption> = TOOL_KINDS
        .iter()
        .map(|(lbl, _)| SelectOption::new(*lbl, *lbl))
        .collect();

    let row_cls = flat_row_class();

    rsx! {
        div { class: "inspector-flat-section",
            {flat_section_head(&format!("Tool Library ({})", cam.tools.len()))}
            div { class: "inspector-flat-row field-row",
                span { class: "field-label", "Active Tool" }
                PopoverSelect {
                    id: "cam.tool_select".to_owned(),
                    label: String::new(),
                    options: tool_options,
                    selected: sel_idx.to_string(),
                    compact: true,
                    preferred_width: Some(165.0),
                    on_select: move |raw: String| {
                        let mut app = state.write();
                        if let Ok(v) = app.eval_inline_expr(
                            &raw,
                            Some(Dimension::DIMENSIONLESS),
                            Unit::Dimensionless,
                        ) {
                            let idx = (v.round().max(0.0) as usize)
                                .min(app.cam.tools.len().saturating_sub(1));
                            app.cam.selected_tool_idx = idx;
                        }
                    },
                }
            }
            div { style: "display: flex; flex-direction: row; gap: var(--space-4); margin-top: var(--space-4);",
                button {
                    class: "secondary-btn",
                    onclick: move |_| {
                        commit_edit(&mut state.write(), bridge, CamEdit::AddTool(ToolKind::FlatEndMill));
                    },
                    "+ Flat"
                }
                button {
                    class: "secondary-btn",
                    onclick: move |_| {
                        commit_edit(&mut state.write(), bridge, CamEdit::AddTool(ToolKind::BallEndMill));
                    },
                    "+ Ball"
                }
                button {
                    class: "secondary-btn",
                    onclick: move |_| {
                        commit_edit(&mut state.write(), bridge, CamEdit::AddTool(ToolKind::TwistDrill));
                    },
                    "+ Drill"
                }
                button {
                    class: "secondary-btn",
                    onclick: move |_| {
                        if let Some(path) = open_tool_library_dialog() {
                            let mut app = state.write();
                            let _ = app.load_cam_tool_library(&path);
                            app.refresh_cam_overlays();
                            sync_bridge(&bridge.read(), &app);
                        }
                    },
                    "Load Library"
                }
                button {
                    class: "secondary-btn",
                    onclick: move |_| {
                        if let Some(path) = save_tool_library_dialog() {
                            let mut app = state.write();
                            let _ = app.save_cam_tool_library(&path);
                        }
                    },
                    "Save Library"
                }
            }
        }

        if let Some(tool) = selected_tool {
            div { class: "inspector-flat-section",
                {flat_section_head(&format!("T{} Geometry & Feeds", tool.id))}
                div { class: "inspector-flat-row field-row",
                    span { class: "field-label", "Kind" }
                    PopoverSelect {
                        id: "cam.tool_kind".to_owned(),
                        label: String::new(),
                        options: kind_options,
                        selected: tool_kind_label(tool.kind).to_owned(),
                        compact: true,
                        preferred_width: Some(150.0),
                        on_select: move |raw: String| {
                            if let Some((_, kind)) = TOOL_KINDS.iter().find(|(lbl, _)| *lbl == raw) {
                                let edit = CamEdit::ToolKind(sel_idx, *kind);
                                commit_edit(&mut state.write(), bridge, edit);
                            }
                        },
                    }
                }
                UnitExprInput {
                    id: Some("cam.tool_diam".to_owned()),
                    label: "Diameter".to_owned(),
                    value: format!("{:.2}", tool.diameter_mm),
                    unit: "mm".to_owned(),
                    wrapper_class: row_cls.clone(),
                    on_commit: move |raw: String| {
                        let mut app = state.write();
                        match app.eval_inline_length_mm(&raw) {
                            Ok(v) => commit_edit(&mut app, bridge, CamEdit::Diameter(sel_idx, v)),
                            Err(err) => app.toast = Some((true, format!("{err}"))),
                        }
                    },
                }
                UnitExprInput {
                    id: Some("cam.tool_flute".to_owned()),
                    label: "Flute Len".to_owned(),
                    value: format!("{:.2}", tool.flute_length_mm),
                    unit: "mm".to_owned(),
                    wrapper_class: row_cls.clone(),
                    on_commit: move |raw: String| {
                        let mut app = state.write();
                        match app.eval_inline_length_mm(&raw) {
                            Ok(v) => commit_edit(&mut app, bridge, CamEdit::FluteLength(sel_idx, v)),
                            Err(err) => app.toast = Some((true, format!("{err}"))),
                        }
                    },
                }
                UnitExprInput {
                    id: Some("cam.tool_rpm".to_owned()),
                    label: "Spindle".to_owned(),
                    value: format!("{:.0}", tool.rpm),
                    unit: "rpm".to_owned(),
                    wrapper_class: row_cls.clone(),
                    on_commit: move |raw: String| {
                        let mut app = state.write();
                        match app.eval_inline_expr(
                            &raw,
                            Some(Dimension::DIMENSIONLESS),
                            Unit::Dimensionless,
                        ) {
                            Ok(v) => commit_edit(&mut app, bridge, CamEdit::Spindle(sel_idx, v)),
                            Err(err) => app.toast = Some((true, format!("{err}"))),
                        }
                    },
                }
                UnitExprInput {
                    id: Some("cam.tool_feed".to_owned()),
                    label: "Feed".to_owned(),
                    value: format!("{:.0}", tool.feed_mm_min),
                    unit: "mm/min".to_owned(),
                    wrapper_class: row_cls.clone(),
                    on_commit: move |raw: String| {
                        let mut app = state.write();
                        match app.eval_inline_expr(
                            &raw,
                            Some(Dimension::DIMENSIONLESS),
                            Unit::Dimensionless,
                        ) {
                            Ok(v) => commit_edit(&mut app, bridge, CamEdit::Feed(sel_idx, v)),
                            Err(err) => app.toast = Some((true, format!("{err}"))),
                        }
                    },
                }
                UnitExprInput {
                    id: Some("cam.tool_plunge".to_owned()),
                    label: "Plunge".to_owned(),
                    value: format!("{:.0}", tool.plunge_mm_min),
                    unit: "mm/min".to_owned(),
                    wrapper_class: row_cls,
                    on_commit: move |raw: String| {
                        let mut app = state.write();
                        match app.eval_inline_expr(
                            &raw,
                            Some(Dimension::DIMENSIONLESS),
                            Unit::Dimensionless,
                        ) {
                            Ok(v) => commit_edit(&mut app, bridge, CamEdit::Plunge(sel_idx, v)),
                            Err(err) => app.toast = Some((true, format!("{err}"))),
                        }
                    },
                }
            }
            {advice_section(state, bridge, cam, tool.id)}
        }
    }
}

fn advice_section(
    mut state: Signal<StudioState>,
    bridge: CopyValue<SharedViewportBridge>,
    cam: &CamWorkbenchState,
    tool_id: u32,
) -> Element {
    let readout = cam.selected_tool_advice();
    let flutes = cam.advice.flutes.get(&tool_id).cloned().unwrap_or_default();
    let row_cls = flat_row_class();

    rsx! {
        div { class: "inspector-flat-section",
            {flat_section_head("Feeds & Speeds Advice")}
            div { style: "display: flex; flex-direction: row; gap: var(--space-4); margin-bottom: var(--space-4);",
                button {
                    class: "secondary-btn",
                    onclick: move |_| {
                        if let Some(path) = open_cutting_data_dialog() {
                            let _ = state.write().cam.load_cutting_data_file(&path);
                        }
                    },
                    "Load Cutting Data"
                }
            }
            if readout == AdviceReadout::NoTable {
                div { class: "field-label", "No cutting data loaded" }
            } else {
                UnitExprInput {
                    id: Some("cam.advice_material".to_owned()),
                    label: "Material".to_owned(),
                    value: cam.advice.material.clone(),
                    wrapper_class: row_cls.clone(),
                    on_commit: move |raw: String| {
                        state.write().cam.advice.material = raw;
                    },
                }
                UnitExprInput {
                    id: Some("cam.advice_flutes".to_owned()),
                    label: "Flutes".to_owned(),
                    value: flutes,
                    wrapper_class: row_cls.clone(),
                    on_commit: move |raw: String| {
                        state.write().cam.advice.flutes.insert(tool_id, raw);
                    },
                }
                UnitExprInput {
                    id: Some("cam.advice_max_rpm".to_owned()),
                    label: "Max Spindle".to_owned(),
                    value: cam.advice.max_rpm.clone(),
                    unit: "rpm".to_owned(),
                    wrapper_class: row_cls,
                    on_commit: move |raw: String| {
                        state.write().cam.advice.max_rpm = raw;
                    },
                }
            }
            match readout {
                AdviceReadout::NoTable => rsx! {},
                AdviceReadout::Ask(message) => rsx! {
                    div { class: "field-label", "{message}" }
                },
                AdviceReadout::NoData => rsx! {
                    div { class: "field-label", "no data" }
                },
                AdviceReadout::Error(message) => rsx! {
                    div { class: "error-box",
                        div { class: "error-detail", "{message}" }
                    }
                },
                AdviceReadout::Advice { rpm, feed_mm_min, source } => rsx! {
                    div { class: "inspector-flat-row readout-row",
                        span { class: "field-label", "Spindle" }
                        span { class: "field-value mono", "{rpm:.0} rpm" }
                    }
                    div { class: "inspector-flat-row readout-row",
                        span { class: "field-label", "Feed" }
                        span { class: "field-value mono", "{feed_mm_min:.0} mm/min" }
                    }
                    div { class: "inspector-flat-row readout-row field-stacked",
                        span { class: "field-label", "Source" }
                        span { class: "field-value", "{source}" }
                    }
                    button {
                        id: "cam.advice_confirm",
                        class: "secondary-btn",
                        onclick: move |_| {
                            let mut app = state.write();
                            if app.cam.confirm_advice() {
                                app.refresh_cam_overlays();
                                sync_bridge(&bridge.read(), &app);
                            }
                        },
                        "Confirm"
                    }
                },
            }
        }
    }
}

fn operations_tab(
    mut state: Signal<StudioState>,
    bridge: CopyValue<SharedViewportBridge>,
    cam: &CamWorkbenchState,
) -> Element {
    let sel_idx = cam
        .selected_op_idx
        .min(cam.operations.len().saturating_sub(1));
    let selected_op = cam.operations.get(sel_idx).cloned();
    let tool_options: Vec<SelectOption> = cam
        .tools
        .iter()
        .map(|t| SelectOption::new(t.id.to_string(), format!("T{} Ø{:.1}", t.id, t.diameter_mm)))
        .collect();

    let row_cls = flat_row_class();

    rsx! {
        div { class: "inspector-flat-section",
            {flat_section_head(&format!("Operations ({})", cam.operations.len()))}
            div { style: "display: flex; flex-direction: row; flex-wrap: wrap; gap: var(--space-4); margin-bottom: var(--space-4);",
                button {
                    class: "secondary-btn",
                    onclick: move |_| {
                        commit_edit(&mut state.write(), bridge, CamEdit::AddOperation(CamOpKind::Face));
                    },
                    "+ Face"
                }
                button {
                    class: "secondary-btn",
                    onclick: move |_| {
                        commit_edit(&mut state.write(), bridge, CamEdit::AddOperation(CamOpKind::Contour2d));
                    },
                    "+ Contour"
                }
                button {
                    class: "secondary-btn",
                    onclick: move |_| {
                        commit_edit(&mut state.write(), bridge, CamEdit::AddOperation(CamOpKind::AdaptivePocket));
                    },
                    "+ Pocket"
                }
                button {
                    class: "secondary-btn",
                    onclick: move |_| {
                        commit_edit(&mut state.write(), bridge, CamEdit::AddOperation(CamOpKind::Drill));
                    },
                    "+ Drill"
                }
                button {
                    class: "secondary-btn",
                    onclick: move |_| {
                        commit_edit(&mut state.write(), bridge, CamEdit::AddOperation(CamOpKind::ParallelFinish));
                    },
                    "+ Finish"
                }
            }

            div { class: "checkbox-group",
                for (idx, op) in cam.operations.iter().enumerate() {
                    div {
                        key: "cam-op-{op.id}",
                        style: "display: flex; flex-direction: row; align-items: center; justify-content: space-between; gap: var(--space-4);",
                        button {
                            class: "checkbox-row",
                            onclick: move |_| {
                                let mut app = state.write();
                                commit_edit(&mut app, bridge, CamEdit::ToggleOperation(idx));
                                app.cam.selected_op_idx = idx;
                            },
                            span {
                                class: if op.enabled { "checkbox-box checked" } else { "checkbox-box" },
                                if op.enabled { "✓" }
                            }
                            span {
                                class: "checkbox-label",
                                {op_list_label(op, cam.library_loaded)}
                            }
                        }
                        button {
                            class: if sel_idx == idx { "seg-btn active" } else { "seg-btn" },
                            onclick: move |_| state.write().cam.selected_op_idx = idx,
                            "Edit"
                        }
                    }
                }
            }
        }

        if let Some(op) = selected_op {
            div { class: "inspector-flat-section",
                {flat_section_head(&op.name)}
                div { class: "inspector-flat-row field-row",
                    span { class: "field-label", "Tool" }
                    PopoverSelect {
                        id: "cam.op_tool".to_owned(),
                        label: String::new(),
                        options: tool_options,
                        selected: if op.tool_id == 0 {
                            String::new()
                        } else {
                            op.tool_id.to_string()
                        },
                        placeholder: "Pick a tool".to_owned(),
                        compact: true,
                        preferred_width: Some(140.0),
                        on_select: move |raw: String| {
                            let mut app = state.write();
                            if let Ok(v) = app.eval_inline_expr(
                                &raw,
                                Some(Dimension::DIMENSIONLESS),
                                Unit::Dimensionless,
                            ) {
                                let tid = v.round().max(1.0) as u32;
                                commit_edit(&mut app, bridge, CamEdit::PickTool(sel_idx, tid));
                            }
                        },
                    }
                    if cam.library_loaded && op.tool_id != 0 {
                        button {
                            id: "cam.confirm_tool",
                            class: "secondary-btn",
                            onclick: move |_| {
                                let edit = CamEdit::PickTool(sel_idx, op.tool_id);
                                commit_edit(&mut state.write(), bridge, edit);
                            },
                            "Confirm tool"
                        }
                    }
                }
                if matches!(
                    op.kind,
                    CamOpKind::Face | CamOpKind::Contour2d | CamOpKind::AdaptivePocket
                ) {
                    UnitExprInput {
                        id: Some("cam.op_stepdown".to_owned()),
                        label: "Stepdown".to_owned(),
                        value: format!("{:.2}", op.stepdown_mm),
                        unit: "mm".to_owned(),
                        wrapper_class: row_cls.clone(),
                        on_commit: move |raw: String| {
                            let mut app = state.write();
                            match app.eval_inline_length_mm(&raw) {
                                Ok(v) => commit_edit(&mut app, bridge, CamEdit::Stepdown(sel_idx, v)),
                                Err(err) => app.toast = Some((true, format!("{err}"))),
                            }
                        },
                    }
                }
                if matches!(
                    op.kind,
                    CamOpKind::Face | CamOpKind::AdaptivePocket | CamOpKind::ParallelFinish
                ) {
                    UnitExprInput {
                        id: Some("cam.op_stepover".to_owned()),
                        label: "Stepover".to_owned(),
                        value: format!("{:.2}", op.stepover_mm),
                        unit: "mm".to_owned(),
                        wrapper_class: row_cls.clone(),
                        on_commit: move |raw: String| {
                            let mut app = state.write();
                            match app.eval_inline_length_mm(&raw) {
                                Ok(v) => commit_edit(&mut app, bridge, CamEdit::Stepover(sel_idx, v)),
                                Err(err) => app.toast = Some((true, format!("{err}"))),
                            }
                        },
                    }
                }
                if op.kind == CamOpKind::Contour2d {
                    div { class: "segmented-control",
                        for (lbl, side) in [("Outer", ContourSide::Outer), ("Inner", ContourSide::Inner)] {
                            button {
                                key: "cam-side-{lbl}",
                                class: if op.contour_side == side { "seg-btn active" } else { "seg-btn" },
                                onclick: move |_| {
                                    let edit = CamEdit::ContourSide(sel_idx, side);
                                    commit_edit(&mut state.write(), bridge, edit);
                                },
                                "{lbl}"
                            }
                        }
                    }
                }
                if op.kind == CamOpKind::ParallelFinish {
                    UnitExprInput {
                        id: Some("cam.op_scan_angle".to_owned()),
                        label: "Scan Angle".to_owned(),
                        value: format!("{:.1}", op.scan_angle_deg),
                        unit: "deg".to_owned(),
                        wrapper_class: row_cls.clone(),
                        on_commit: move |raw: String| {
                            let mut app = state.write();
                            let normalized = raw.trim().replace('°', " deg");
                            match app.eval_inline_expr(&normalized, Some(Dimension::ANGLE), Unit::Deg) {
                                Ok(v) => commit_edit(&mut app, bridge, CamEdit::ScanAngle(sel_idx, v)),
                                Err(err) => app.toast = Some((true, format!("{err}"))),
                            }
                        },
                    }
                }
                UnitExprInput {
                    id: Some("cam.op_allowance".to_owned()),
                    label: "Allowance".to_owned(),
                    value: format!("{:.2}", op.stock_to_leave_mm),
                    unit: "mm".to_owned(),
                    wrapper_class: row_cls,
                    on_commit: move |raw: String| {
                        let mut app = state.write();
                        match app.eval_inline_length_mm(&raw) {
                            Ok(v) => commit_edit(&mut app, bridge, CamEdit::Allowance(sel_idx, v)),
                            Err(err) => app.toast = Some((true, format!("{err}"))),
                        }
                    },
                }
            }
        }

        div { class: "inspector-flat-section",
            {flat_section_head("Simulation & Toolpath")}
            div { class: "checkbox-group",
                button {
                    class: "checkbox-row",
                    onclick: move |_| {
                        let mut app = state.write();
                        let next = !app.cam.show_backplot;
                        let _ = app.dispatch_human_action(&StudioAction::CamToggleOverlay {
                            backplot: Some(next),
                            stock: None,
                        });
                        sync_bridge(&bridge.read(), &app);
                    },
                    span {
                        class: if cam.show_backplot { "checkbox-box checked" } else { "checkbox-box" },
                        if cam.show_backplot { "✓" }
                    }
                    span { class: "checkbox-label", "3D Toolpath Backplot" }
                }
                button {
                    class: "checkbox-row",
                    onclick: move |_| {
                        let mut app = state.write();
                        let next = !app.cam.show_dexel_preview;
                        let _ = app.dispatch_human_action(&StudioAction::CamToggleOverlay {
                            backplot: None,
                            stock: Some(next),
                        });
                        sync_bridge(&bridge.read(), &app);
                    },
                    span {
                        class: if cam.show_dexel_preview { "checkbox-box checked" } else { "checkbox-box" },
                        if cam.show_dexel_preview { "✓" }
                    }
                    span { class: "checkbox-label", "Dexel Stock Preview" }
                }
            }
            div { style: "display: flex; flex-direction: row; justify-content: flex-end; gap: var(--space-4); margin-top: var(--space-4);",
                button {
                    id: "cam.simulate",
                    class: "secondary-btn",
                    onclick: move |_| {
                        let mut app = state.write();
                        if let Err(err) = app.dispatch_human_action(&StudioAction::CamSimulateStock) {
                            app.cam.error = Some(format!("{err}"));
                            app.toast = Some((true, format!("{err}")));
                        }
                        sync_bridge(&bridge.read(), &app);
                    },
                    "Simulate"
                }
            }
            if let Some(ref prog) = cam.program {
                div { class: "inspector-flat-row readout-row",
                    span { class: "field-label", "Operations" }
                    span { class: "field-value mono", "{prog.operations.len()}" }
                }
                div { class: "inspector-flat-row readout-row",
                    span { class: "field-label", "Moves" }
                    span { class: "field-value mono", "{prog.total_move_count()}" }
                }
                div { class: "inspector-flat-row readout-row",
                    span { class: "field-label", "Length" }
                    span { class: "field-value mono", "{cam.toolpath_length_mm:.1} mm" }
                }
                div { class: "inspector-flat-row readout-row",
                    span { class: "field-label", "Cycle Time" }
                    span { class: "field-value mono", "{cam.cycle_time_min:.2} min" }
                }
            }
        }
    }
}

fn post_tab(
    mut state: Signal<StudioState>,
    bridge: CopyValue<SharedViewportBridge>,
    cam: &CamWorkbenchState,
) -> Element {
    let block_reason = cam.post_block_reason();
    let post_verified = block_reason.is_none();
    let dialect_options: Vec<SelectOption> = POST_DIALECTS
        .iter()
        .map(|(slug, d)| SelectOption::new(*slug, post_dialect_label(*d)))
        .collect();
    let selected_slug = POST_DIALECTS
        .iter()
        .find(|(_, d)| *d == cam.dialect)
        .map_or("fanuc", |(slug, _)| *slug)
        .to_owned();

    let preview_lines: String = cam
        .gcode_text
        .lines()
        .take(40)
        .collect::<Vec<_>>()
        .join("\n");

    rsx! {
        div { class: "inspector-flat-section",
            {flat_section_head("G-Code Post-Processor")}
            div { class: "inspector-flat-row field-row",
                span { class: "field-label", "Dialect" }
                PopoverSelect {
                    id: "cam.dialect".to_owned(),
                    label: String::new(),
                    options: dialect_options,
                    selected: selected_slug,
                    compact: true,
                    preferred_width: Some(150.0),
                    on_select: move |slug: String| {
                        let mut app = state.write();
                        if let Err(err) = app.dispatch_human_action(&StudioAction::CamSetDialect { dialect: slug }) {
                            app.cam.error = Some(format!("{err}"));
                            app.toast = Some((true, format!("{err}")));
                        }
                        sync_bridge(&bridge.read(), &app);
                    },
                }
            }
            div { style: "display: flex; flex-direction: row; justify-content: flex-end; gap: var(--space-4); margin-top: var(--space-4);",
                button {
                    class: "secondary-btn",
                    onclick: move |_| {
                        let mut app = state.write();
                        if let Err(err) = app.dispatch_human_action(&StudioAction::CamSimulateStock) {
                            app.cam.error = Some(format!("{err}"));
                            app.toast = Some((true, format!("{err}")));
                        }
                        sync_bridge(&bridge.read(), &app);
                    },
                    "Verify"
                }
                button {
                    class: "primary-btn",
                    disabled: !post_verified,
                    title: block_reason
                        .clone()
                        .unwrap_or_else(|| "Post-process verified toolpath to G-Code".to_owned()),
                    onclick: move |_| {
                        let mut app = state.write();
                        if let Some(reason) = app.cam.post_block_reason() {
                            app.toast = Some((true, reason));
                            return;
                        }
                        let slug = POST_DIALECTS
                            .iter()
                            .find(|(_, d)| *d == app.cam.dialect)
                            .map_or("fanuc", |(s, _)| *s)
                            .to_owned();
                        if let Err(err) = app.dispatch_human_action(&StudioAction::CamSetDialect { dialect: slug }) {
                            app.cam.error = Some(format!("{err}"));
                            app.toast = Some((true, format!("{err}")));
                        }
                        sync_bridge(&bridge.read(), &app);
                    },
                    "Post G-Code"
                }
            }
            if let Some(ref reason) = block_reason {
                div {
                    style: "font-size: var(--text-11); color: var(--text-muted); margin-top: var(--space-4);",
                    "{reason}"
                }
            }
        }

        if let Some(ref gouge) = cam.gouge_report {
            div { class: "inspector-flat-section",
                {flat_section_head("Verification")}
                div { class: "inspector-flat-row readout-row",
                    span { class: "field-label", "Gouge Check" }
                    span {
                        class: "field-value mono",
                        if gouge.passed { "PASS" } else { "GOUGE" }
                    }
                }
                div { class: "inspector-flat-row readout-row",
                    span { class: "field-label", "Max Gouge" }
                    span { class: "field-value mono", "{gouge.max_gouge_mm:.3} mm" }
                }
                div { class: "inspector-flat-row readout-row",
                    span { class: "field-label", "Removed Vol" }
                    span { class: "field-value mono", "{gouge.removed_volume_mm3:.1} mm³" }
                }
                if let Some(ref coll) = cam.collision_report {
                    {
                        let coll_label = if coll.passed {
                            format!("PASS ({:.2} mm)", coll.min_clearance_mm)
                        } else {
                            format!(
                                "{} hits",
                                coll.holder_collision_count
                                    + coll.shank_collision_count
                                    + coll.rapid_collision_count
                            )
                        };
                        rsx! {
                            div { class: "inspector-flat-row readout-row",
                                span { class: "field-label", "Holder / Rapid" }
                                span { class: "field-value mono", "{coll_label}" }
                            }
                        }
                    }
                }
            }
        }

        if let Some(ref summary) = cam.gcode_summary {
            div { class: "inspector-flat-section",
                {flat_section_head("G-Code Output")}
                div { class: "inspector-flat-row readout-row",
                    span { class: "field-label", "G-Code Lines" }
                    span { class: "field-value mono", "{summary.line_count}" }
                }
                if let Some(ref lint) = cam.gcode_lint {
                    div { class: "inspector-flat-row readout-row",
                        span { class: "field-label", "Safety Lint" }
                        span {
                            class: "field-value mono",
                            if lint.passed { "PASS" } else { "WARN" }
                        }
                    }
                }
                pre {
                    class: "mono",
                    style: "max-height: 180px; overflow-y: auto; font-size: var(--text-11); line-height: 1.35; white-space: pre-wrap; margin-top: var(--space-4);",
                    "{preview_lines}"
                }
            }
        }
    }
}

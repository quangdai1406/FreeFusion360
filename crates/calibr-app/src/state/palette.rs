//! `StudioState` command palette actions and palette item tables.

use std::collections::BTreeMap;

use cadr::brep::{Profile2d, ProfileSegment2d};
use calibr::view::FeaPlotMode;
use calibr_axp::StudioAction;

use super::{
    CommandPaletteItem, FeatureBuilderKind, InspectorPanel, SimBrowserSelection,
    SimCollectorTarget, SimSetupTab, StudioState, ToolSetupKind, WorkspaceMode, WorkspaceProfile,
};
use crate::commands::{self, KeyAction};
use crate::components::icons::CadIcon;
use crate::error::AppError;

const ZOOM_STEP: f64 = 120.0;

fn palette_aliases_for_label(label: &str) -> &'static [&'static str] {
    match label {
        "Simulation Supports" => &["fixture", "apply fixture", "supports", "fixed support"],
        "Simulation Run Study" => &["solve", "run study", "run fea", "fea"],
        "Simulation Results" => &[
            "von mises",
            "von mises stress",
            "results",
            "factor of safety",
        ],
        "Simulation Design Study" => &["design study", "optimization", "doe"],
        "Inspect Ergonomics" => &[
            "ergonomics",
            "ergonomic analysis",
            "manikin",
            "rula",
            "reba",
        ],
        "Manufacturing Additive Preflight" => {
            &["print check", "3d print", "additive preflight", "preflight"]
        }
        "Motion Sync Mates" => &["sync mates", "mates", "mbd"],
        "Manufacturing NC Program" => &[
            "g-code",
            "gcode",
            "nc program",
            "post g-code",
            "post processor",
        ],
        _ => &[],
    }
}

/// Hint text main showed for a main row, which search matched; `None` for other rows.
fn main_static_key(label: &str) -> Option<&'static str> {
    if !crate::state::keys::is_main_name(label) {
        return None;
    }
    MAIN_STATIC_KEYS
        .iter()
        .find(|(main, _)| main.eq_ignore_ascii_case(label))
        .map(|(_, keys)| *keys)
}

fn palette_item_matches_query(label: &str, shortcut: &str, query_lower: &str) -> bool {
    label.to_ascii_lowercase().contains(query_lower)
        || shortcut.to_ascii_lowercase().contains(query_lower)
        || palette_aliases_for_label(label)
            .iter()
            .any(|alias| alias.contains(query_lower))
}

impl StudioState {
    // -------------------------------------------------------------------------
    // Live Ctrl+K Command Palette & Configuration Family Switching
    // -------------------------------------------------------------------------

    /// Filters the open `Ctrl+K` command palette list by `query`.
    pub fn filter_command_palette(&mut self, query: &str) {
        let ranked = self.palette_items();
        let q = query.trim().to_ascii_lowercase();
        let filtered = if q.is_empty() {
            ranked
        } else {
            ranked
                .into_iter()
                .filter(|(label, shortcut, _, _)| {
                    let shortcut = main_static_key(label).unwrap_or(shortcut.as_str());
                    palette_item_matches_query(label, shortcut, &q)
                        || (!crate::state::keys::is_main_name(label)
                            && commands::find_by_label(label).is_some_and(|cmd| {
                                cmd.words.iter().any(|word| word.contains(q.as_str()))
                            }))
                })
                .collect()
        };
        self.command_palette = Some((query.to_string(), filtered));
    }

    /// Command palette entries for the active profile with the saved key overrides applied.
    #[must_use]
    pub fn palette_items(&self) -> Vec<CommandPaletteItem> {
        palette_items_with(
            self.active_profile,
            &self.copilot.settings.studio.command_keys,
        )
    }

    /// Runs a toolbar button by label when it is shown in the current workspace.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] when the button is hidden here or its action fails.
    pub fn run_toolbar_entry(
        &mut self,
        label: &'static str,
        icon: CadIcon,
    ) -> Result<(), AppError> {
        if !crate::components::tool_strip::visible_tool_labels_for_state(self).contains(&label) {
            return Err(AppError::Cli(format!(
                "'{label}' is not available in the {} workspace",
                self.workspace.label()
            )));
        }
        let button_icon = self.toolbar_icon(label, icon);
        crate::components::tool_strip::execute_toolbar_action(self, label, button_icon)
    }

    /// Runs a tool the automation layer resolved from the toolbar spec, without the button check.
    pub(super) fn run_toolbar_tool(
        &mut self,
        label: &'static str,
        icon: CadIcon,
    ) -> Result<(), AppError> {
        crate::components::tool_strip::execute_toolbar_action(self, label, icon)
    }

    /// Icon of the toolbar button `label` in the current profile and workspace.
    #[must_use]
    pub fn toolbar_icon(&self, label: &str, fallback: CadIcon) -> CadIcon {
        crate::components::tool_strip::resolve_toolbar_spec(
            self.active_profile,
            self.workspace,
            false,
            label,
        )
        .map_or(fallback, |spec| spec.icon)
    }

    /// Executes a `Ctrl+K` palette command by label or canonical ID, closing the palette.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] if the command is unrecognized or the underlying action fails.
    pub fn execute_palette_command(&mut self, cmd_id: &str) -> Result<String, AppError> {
        let key = cmd_id.trim().to_ascii_lowercase();
        self.command_palette = None;
        match key.as_str() {
            "start hub" => {
                let action = if self.show_start_hub {
                    StudioAction::HubDismiss
                } else {
                    StudioAction::HubOpen
                };
                self.dispatch_human_action(&action)?;
                Ok("Start Hub".to_string())
            }
            "export document" => {
                self.open_export_modal();
                Ok("Export Document".to_string())
            }
            "zoom in" => {
                self.zoom_by(-ZOOM_STEP, 0.0, 0.0);
                Ok("Zoom In".to_string())
            }
            "zoom out" => {
                self.zoom_by(ZOOM_STEP, 0.0, 0.0);
                Ok("Zoom Out".to_string())
            }
            "fit view" | "fit" => {
                let _ = self.dispatch_human_action(&StudioAction::ViewFit);
                Ok("Fit View".to_string())
            }
            "toggle projection" | "projection" => {
                self.dispatch_human_action(&StudioAction::ViewProjectionToggle)?;
                Ok("Toggle Projection".to_string())
            }
            "undo" => {
                let _ = self.undo()?;
                Ok("Undo".to_string())
            }
            "redo" => {
                let _ = self.redo()?;
                Ok("Redo".to_string())
            }
            "command search" => {
                self.toggle_command_palette();
                Ok("Command Search".to_string())
            }
            "toggle feature inspector" => {
                self.toggle_feature_inspector();
                Ok("Toggle Feature Inspector".to_string())
            }
            "toggle assistant" => {
                self.toggle_copilot();
                self.assistant_save_popup_geometry();
                Ok("Toggle Assistant".to_string())
            }
            "dimension box" => {
                self.open_dim_hud();
                Ok("Dimension Box".to_string())
            }
            "extrude boss" | "extrude" => {
                self.open_feature_builder(FeatureBuilderKind::Extrude);
                Ok("Extrude Boss".to_string())
            }
            "cut extrude" | "cut" => {
                self.open_feature_builder(FeatureBuilderKind::Cut);
                Ok("Cut Extrude".to_string())
            }
            "fillet edges" | "fillet" | "bevel / fillet" | "bevel" => {
                self.open_feature_builder(FeatureBuilderKind::Fillet);
                Ok("Fillet Edges".to_string())
            }
            "chamfer edges" | "chamfer" => {
                self.open_feature_builder(FeatureBuilderKind::Chamfer);
                Ok("Chamfer Edges".to_string())
            }
            "offset face" | "offset_face" => {
                self.start_direct_edit_op("OffsetFace", "+2.00 mm (Normal)");
                Ok("Offset Face".to_string())
            }
            "boolean" => {
                self.open_tool_setup(ToolSetupKind::Boolean);
                Ok("Boolean".to_string())
            }
            "knife imprint" | "knife" => {
                self.start_direct_edit_op("KnifeImprint", "Sketch / Edge Imprint");
                Ok("Knife Imprint".to_string())
            }
            "replace face" | "replace_face" => {
                self.start_direct_edit_op("ReplaceFace", "Target Surface");
                Ok("Replace Face".to_string())
            }
            "delete face + heal" | "delete_face" | "delete + heal" => {
                self.start_direct_edit_op("DeleteFace", "Remove + Heal");
                Ok("Delete Face + Heal".to_string())
            }
            "move / draft face" | "draft" => {
                self.open_feature_builder(FeatureBuilderKind::Draft);
                Ok("Move / Draft Face".to_string())
            }
            "measure distance" | "measure" => {
                let _ = self.run_live_measure();
                Ok("Measure Distance".to_string())
            }
            "section plane" | "section" => {
                let _ = self.toggle_section_plane();
                Ok("Section Plane".to_string())
            }
            "add box primitive" | "add_box" => {
                self.open_tool_setup(ToolSetupKind::AddBox);
                Ok("Add Box Primitive".to_string())
            }
            "toggle solid / hole" | "toggle_hole" => {
                let _ = self.toggle_active_body_hole_role()?;
                Ok("Toggle Solid / Hole".to_string())
            }
            "group selection" | "group" => {
                self.open_tool_setup(ToolSetupKind::Boolean);
                Ok("Group Selection".to_string())
            }
            "drop to workplane" | "drop" => {
                let _ = self.drop_to_workplane()?;
                Ok("Drop to Workplane".to_string())
            }
            "quick dimensions hud" | "dim_hud" => {
                self.open_dim_hud();
                Ok("Quick Dimensions HUD".to_string())
            }
            "2d line" | "line" => {
                self.enter_sketch_tool(CadIcon::Line);
                Ok("2D Line".to_string())
            }
            "2d circle" | "circle" => {
                self.enter_sketch_tool(CadIcon::Circle);
                Ok("2D Circle".to_string())
            }
            "2d offset" | "offset" => {
                self.open_tool_setup(ToolSetupKind::SketchOffset);
                Ok("2D Offset".to_string())
            }
            "2d trim" | "trim" => {
                self.open_tool_setup(ToolSetupKind::SketchTrim);
                Ok("2D Trim".to_string())
            }
            "toggle osnap" | "osnap" => {
                let _ = self.toggle_osnap();
                Ok("Toggle OSNAP".to_string())
            }
            "toggle ortho" | "ortho" => {
                let _ = self.toggle_ortho();
                Ok("Toggle ORTHO".to_string())
            }
            "generate fea mesh" | "mesh" => {
                let _ = self.sim_generate_mesh()?;
                Ok("Generate FEA Mesh".to_string())
            }
            "simulation supports" | "supports" | "apply fixture" | "fixture" => {
                self.set_workspace(WorkspaceMode::Sim);
                self.open_sim_setup_inspector();
                self.sim_setup.supports_section_open = true;
                self.sim_setup.selected_node = SimBrowserSelection::Support(0);
                self.sim_setup.active_support_idx = 0;
                self.sim_setup.expanded_support_id = self.sim_setup.supports.first().map(|s| s.id);
                self.sim_setup.expanded_load_id = None;
                self.active_sim_collector = Some(SimCollectorTarget::Fixed);
                Ok("Simulation Supports".to_string())
            }
            "apply structural load" | "load" => {
                self.sim_assign_load(None);
                Ok("Apply Structural Load".to_string())
            }
            "simulation run study" | "run study" | "solve" | "fea" | "run fea" => {
                self.set_workspace(WorkspaceMode::Sim);
                self.open_sim_setup_inspector();
                let _ = self.run_live_fea()?;
                Ok("Simulation Run Study".to_string())
            }
            "simulation results" | "von mises stress" | "von mises" | "results" => {
                self.set_workspace(WorkspaceMode::Sim);
                self.sim_setup.plot_mode = FeaPlotMode::VonMises;
                self.sim_setup.selected_node = SimBrowserSelection::Results;
                self.sim_setup.active_tab = SimSetupTab::Results;
                self.inspector = InspectorPanel::SimSetup;
                if self.sim_setup.last_fea_result.is_some() {
                    self.apply_fea_post_settings();
                }
                self.bump_sketch_revision();
                Ok("Simulation Results".to_string())
            }
            "simulation design study" | "design study" => {
                self.set_workspace(WorkspaceMode::Sim);
                self.open_design_study();
                Ok("Simulation Design Study".to_string())
            }
            "inspect ergonomics" | "ergonomics" => {
                self.set_workspace(WorkspaceMode::Inspect);
                self.open_ergonomic_analysis();
                Ok("Inspect Ergonomics".to_string())
            }
            "manufacturing additive preflight" | "additive preflight" | "print check" => {
                self.set_workspace(WorkspaceMode::Cam);
                self.open_print_preflight();
                Ok("Manufacturing Additive Preflight".to_string())
            }
            "motion sync mates" | "sync mates" => {
                self.set_workspace(WorkspaceMode::Motion);
                self.open_motion_setup();
                self.sync_motion_from_assembly(true);
                Ok("Motion Sync Mates".to_string())
            }
            "manufacturing nc program" | "nc program" | "g-code" | "gcode" | "post g-code" => {
                self.set_workspace(WorkspaceMode::Cam);
                self.open_cam_setup();
                self.cam.tab = "Post".to_owned();
                if self.cam.program.is_some() {
                    let _ = self.post_process_cam_dialect(self.cam.dialect);
                }
                Ok("Manufacturing NC Program".to_string())
            }
            "zebra stripes" | "zebra" => {
                self.toggle_zebra_shading();
                Ok("Zebra Stripes".to_string())
            }
            "toggle theme" | "theme" => {
                self.toggle_theme();
                Ok("Toggle Theme".to_string())
            }
            "toggle zen mode" | "zen" => {
                self.toggle_zen_mode();
                Ok("Toggle Zen Mode".to_string())
            }
            "cycle interface size" | "interface size" | "ui zoom" => {
                let pct = self.cycle_ui_zoom_percent();
                Ok(format!("Interface Size: {pct}%"))
            }
            "interface size: 90%" | "ui zoom 90" => {
                let _ = self.set_ui_zoom_percent(90);
                Ok("Interface Size: 90%".to_string())
            }
            "interface size: 100%" | "ui zoom 100" => {
                let _ = self.set_ui_zoom_percent(100);
                Ok("Interface Size: 100%".to_string())
            }
            "interface size: 110%" | "ui zoom 110" => {
                let _ = self.set_ui_zoom_percent(110);
                Ok("Interface Size: 110%".to_string())
            }
            "interface size: 125%" | "ui zoom 125" => {
                let _ = self.set_ui_zoom_percent(125);
                Ok("Interface Size: 125%".to_string())
            }
            "export step / mesh" | "export" => {
                self.open_export_modal();
                Ok("Export STEP / Mesh".to_string())
            }
            _ => self.execute_palette_label(cmd_id),
        }
    }

    pub(super) fn execute_palette_label(&mut self, cmd_id: &str) -> Result<String, AppError> {
        if let Some(cmd) = commands::find_by_label_in(cmd_id, self.active_profile) {
            match cmd.action {
                KeyAction::Window(_) => {
                    return Err(AppError::Cli(format!(
                        "'{}' runs from the window; use its key",
                        cmd.label
                    )));
                }
                KeyAction::Toolbar(label) => {
                    self.run_toolbar_entry(label, cmd.icon)?;
                    return Ok(cmd.label.to_owned());
                }
                KeyAction::Standard(view) => {
                    self.dispatch_human_action(&StudioAction::ViewStandard {
                        view: view.to_owned(),
                    })?;
                    return Ok(cmd.label.to_owned());
                }
                KeyAction::Workspace(digit) => {
                    if let Some(mode) = WorkspaceMode::from_digit(digit) {
                        self.set_workspace(mode);
                    }
                    return Ok(cmd.label.to_owned());
                }
                KeyAction::DeleteFeature => {
                    self.delete_selected_feature_command()?;
                    return Ok(cmd.label.to_owned());
                }
                KeyAction::DeleteAllFeatures => {
                    self.request_delete_all_features()?;
                    return Ok(cmd.label.to_owned());
                }
                _ => {}
            }
        }
        Err(AppError::Cli(format!("unknown palette command '{cmd_id}'")))
    }
}

pub(super) fn icon_for_feature_kind(kind: &str) -> CadIcon {
    match kind.trim().to_ascii_lowercase().as_str() {
        "box" | "wedge" | "prism" => CadIcon::Cube,
        "cylinder" | "cone" | "extrude" | "extrude_rect" => CadIcon::Extrude,
        "cut" => CadIcon::CutExtrude,
        "hole" => CadIcon::Hole,
        "fillet" => CadIcon::Fillet,
        "chamfer" => CadIcon::Chamfer,
        "revolve" | "sphere" | "torus" => CadIcon::Revolve,
        "group" => CadIcon::Layers,
        "align" => CadIcon::Constraint,
        "drop_to_workplane" | "drop" => CadIcon::MoveFace,
        "sketch" | "text3d" | "text_3d" | "text" => CadIcon::Sketch,
        _ => CadIcon::Part,
    }
}

pub(super) fn profile_outer_points_cst(profile: &Profile2d) -> Option<String> {
    let mut pts: Vec<[f64; 2]> = Vec::new();
    for seg in &profile.outer.segments {
        match seg {
            ProfileSegment2d::Line { start, .. } => pts.push(*start),
            ProfileSegment2d::Arc {
                center,
                radius,
                start_angle,
                sweep,
            } => {
                let steps = 8_usize;
                for i in 0..steps {
                    let t = start_angle + sweep * (i as f64) / (steps as f64);
                    pts.push([center[0] + radius * t.cos(), center[1] + radius * t.sin()]);
                }
            }
            ProfileSegment2d::Circle { center, radius, .. } => {
                let steps = 24_usize;
                for i in 0..steps {
                    let t = std::f64::consts::TAU * (i as f64) / (steps as f64);
                    pts.push([center[0] + radius * t.cos(), center[1] + radius * t.sin()]);
                }
            }
            ProfileSegment2d::Nurbs(curve) => {
                let (u0, u1) = curve.domain();
                let steps = 12_usize;
                for i in 0..steps {
                    let u = u0 + (u1 - u0) * (i as f64) / (steps as f64);
                    if let Ok(p) = curve.eval(u) {
                        pts.push(p);
                    }
                }
            }
        }
    }
    if pts.len() < 3 {
        return None;
    }
    let formatted: Vec<String> = pts
        .into_iter()
        .map(|[x, y]| format!("[{x:.3} mm, {y:.3} mm]"))
        .collect();
    Some(format!("[{}]", formatted.join(", ")))
}

/// Default deterministic command list shown in the `Ctrl+K` command palette for MCAD.
#[must_use]
pub fn default_palette_items() -> Vec<CommandPaletteItem> {
    palette_items_for_profile(WorkspaceProfile::Mcad)
}

/// Returns `Ctrl+K` command palette entries for `profile` with the default keys.
#[must_use]
pub fn palette_items_for_profile(profile: WorkspaceProfile) -> Vec<CommandPaletteItem> {
    palette_items_with(profile, &BTreeMap::new())
}

/// Static key text main's palette showed for each main row; the search filter matches it.
const MAIN_STATIC_KEYS: &[(&str, &str)] = &[
    ("Extrude Boss", "E"),
    ("Cut Extrude", "Shift+E"),
    ("Fillet Edges", "F"),
    ("Chamfer Edges", "C"),
    ("Measure Distance", "M"),
    ("Section Plane", "X"),
    ("Extrude", "E"),
    ("Bevel / Fillet", "B"),
    ("Chamfer", "C"),
    ("Offset Face", "O"),
    ("Boolean", "Q"),
    ("Knife Imprint", "K"),
    ("Replace Face", ""),
    ("Delete Face + Heal", "X"),
    ("Move / Draft Face", ""),
    ("Add Box Primitive", ""),
    ("Toggle Solid / Hole", "H"),
    ("Group Selection", "Ctrl+G"),
    ("Drop to Workplane", "D"),
    ("Quick Dimensions HUD", "N"),
    ("2D Line", "LINE"),
    ("2D Circle", "CIRCLE"),
    ("2D Offset", "OFFSET"),
    ("2D Trim", "TRIM"),
    ("Toggle OSNAP", "F3"),
    ("Toggle ORTHO", "F8"),
    ("Generate FEA Mesh", ""),
    ("Simulation Supports", ""),
    ("Apply Structural Load", ""),
    ("Simulation Run Study", ""),
    ("Simulation Results", ""),
    ("Simulation Design Study", ""),
    ("Zebra Stripes", ""),
    ("Toggle Theme", ""),
    ("Toggle Zen Mode", "Z"),
    ("Export STEP / Mesh", "Ctrl+Shift+E"),
    ("Cycle Interface Size", ""),
];

/// Palette rows main lists per profile, in main's order; branch-only commands follow them.
const MAIN_PALETTE_ORDER: &[(WorkspaceProfile, &[&str])] = &[
    (
        WorkspaceProfile::Mcad,
        &[
            "Extrude Boss",
            "Cut Extrude",
            "Fillet Edges",
            "Chamfer Edges",
            "Measure Distance",
            "Section Plane",
            "Toggle Zen Mode",
            "Export STEP / Mesh",
            "Cycle Interface Size",
            "Interface Size: 90%",
            "Interface Size: 100%",
            "Interface Size: 110%",
            "Interface Size: 125%",
            "Simulation Supports",
            "Simulation Run Study",
            "Simulation Results",
            "Simulation Design Study",
            "Inspect Ergonomics",
            "Manufacturing Additive Preflight",
            "Motion Sync Mates",
            "Manufacturing NC Program",
        ],
    ),
    (
        WorkspaceProfile::Direct,
        &[
            "Extrude",
            "Bevel / Fillet",
            "Chamfer",
            "Offset Face",
            "Boolean",
            "Knife Imprint",
            "Replace Face",
            "Delete Face + Heal",
            "Move / Draft Face",
            "Toggle Zen Mode",
            "Export STEP / Mesh",
            "Cycle Interface Size",
            "Interface Size: 90%",
            "Interface Size: 100%",
            "Interface Size: 110%",
            "Interface Size: 125%",
            "Simulation Supports",
            "Simulation Run Study",
            "Simulation Results",
            "Simulation Design Study",
            "Inspect Ergonomics",
            "Manufacturing Additive Preflight",
            "Motion Sync Mates",
            "Manufacturing NC Program",
        ],
    ),
    (
        WorkspaceProfile::Maker,
        &[
            "Add Box Primitive",
            "Toggle Solid / Hole",
            "Group Selection",
            "Drop to Workplane",
            "Quick Dimensions HUD",
            "Toggle Zen Mode",
            "Export STEP / Mesh",
            "Cycle Interface Size",
            "Interface Size: 90%",
            "Interface Size: 100%",
            "Interface Size: 110%",
            "Interface Size: 125%",
            "Simulation Supports",
            "Simulation Run Study",
            "Simulation Results",
            "Simulation Design Study",
            "Inspect Ergonomics",
            "Manufacturing Additive Preflight",
            "Motion Sync Mates",
            "Manufacturing NC Program",
        ],
    ),
    (
        WorkspaceProfile::Drafting2d,
        &[
            "2D Line",
            "2D Circle",
            "2D Offset",
            "2D Trim",
            "Toggle OSNAP",
            "Toggle ORTHO",
            "Toggle Zen Mode",
            "Export STEP / Mesh",
            "Cycle Interface Size",
            "Interface Size: 90%",
            "Interface Size: 100%",
            "Interface Size: 110%",
            "Interface Size: 125%",
            "Simulation Supports",
            "Simulation Run Study",
            "Simulation Results",
            "Simulation Design Study",
            "Inspect Ergonomics",
            "Manufacturing Additive Preflight",
            "Motion Sync Mates",
            "Manufacturing NC Program",
        ],
    ),
    (
        WorkspaceProfile::SimCam,
        &[
            "Generate FEA Mesh",
            "Simulation Supports",
            "Apply Structural Load",
            "Simulation Run Study",
            "Simulation Results",
            "Simulation Design Study",
            "Toggle Zen Mode",
            "Export STEP / Mesh",
            "Cycle Interface Size",
            "Interface Size: 90%",
            "Interface Size: 100%",
            "Interface Size: 110%",
            "Interface Size: 125%",
            "Inspect Ergonomics",
            "Manufacturing Additive Preflight",
            "Motion Sync Mates",
            "Manufacturing NC Program",
        ],
    ),
    (
        WorkspaceProfile::Viz,
        &[
            "Zebra Stripes",
            "Section Plane",
            "Toggle Theme",
            "Toggle Zen Mode",
            "Export STEP / Mesh",
            "Cycle Interface Size",
            "Interface Size: 90%",
            "Interface Size: 100%",
            "Interface Size: 110%",
            "Interface Size: 125%",
            "Simulation Supports",
            "Simulation Run Study",
            "Simulation Results",
            "Simulation Design Study",
            "Inspect Ergonomics",
            "Manufacturing Additive Preflight",
            "Motion Sync Mates",
            "Manufacturing NC Program",
        ],
    ),
];

/// Palette rows for `profile`: main's rows in main's order, then commands main did not list.
#[must_use]
pub fn palette_items_with(
    profile: WorkspaceProfile,
    overrides: &BTreeMap<String, Vec<String>>,
) -> Vec<CommandPaletteItem> {
    let bindings = commands::resolve_bindings(overrides);
    let key_for = |cmd: &commands::Command| {
        bindings
            .get(cmd.id)
            .map(|keys| keys.join(" / "))
            .unwrap_or_default()
    };
    let valid: Vec<&commands::Command> = commands::all()
        .iter()
        .filter(|cmd| commands::valid_in(cmd, profile))
        .collect();
    let mut items: Vec<CommandPaletteItem> = Vec::new();
    let mut listed: Vec<&'static str> = Vec::new();
    for label in main_palette_labels(profile) {
        let matched = valid
            .iter()
            .find(|cmd| cmd.label.eq_ignore_ascii_case(label));
        let (keys, icon, id) = match matched {
            Some(cmd) => {
                listed.push(cmd.id);
                (key_for(cmd), cmd.icon, Some(cmd.id))
            }
            None => (String::new(), CadIcon::Part, None),
        };
        items.push(((*label).to_owned(), keys, icon, id));
    }
    for cmd in valid {
        if listed.contains(&cmd.id) || UNLISTED_ROW_IDS.contains(&cmd.id) {
            continue;
        }
        items.push((cmd.label.to_owned(), key_for(cmd), cmd.icon, Some(cmd.id)));
    }
    items
}

/// Commands that stay out of search rows: main never listed them there, and a row would change main's
/// first result for a query (`osnap`, `ortho`) or run a different setup (Group Selection opened Boolean).
pub(crate) const UNLISTED_ROW_IDS: &[&str] = &[
    "group_selection",
    "quick_dimensions",
    "toggle_osnap",
    "toggle_ortho",
];

/// The palette labels main listed for a profile, in main's order.
fn main_palette_labels(profile: WorkspaceProfile) -> &'static [&'static str] {
    MAIN_PALETTE_ORDER
        .iter()
        .find(|(listed, _)| *listed == profile)
        .map_or(&[][..], |(_, labels)| *labels)
}

/// Whether main listed this label in the profile's palette, so its row runs main's outcome.
#[must_use]
pub(crate) fn main_lists(profile: WorkspaceProfile, label: &str) -> bool {
    main_palette_labels(profile)
        .iter()
        .any(|listed| listed.eq_ignore_ascii_case(label))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_palette_legacy_aliases_resolve_to_v02_owners() -> Result<(), AppError> {
        let cases = [
            ("fixture", "Simulation Supports"),
            ("solve", "Simulation Run Study"),
            ("von mises", "Simulation Results"),
            ("design study", "Simulation Design Study"),
            ("ergonomics", "Inspect Ergonomics"),
            ("print check", "Manufacturing Additive Preflight"),
            ("sync mates", "Motion Sync Mates"),
            ("g-code", "Manufacturing NC Program"),
            ("nc program", "Manufacturing NC Program"),
        ];

        for profile in [WorkspaceProfile::Mcad, WorkspaceProfile::SimCam] {
            let mut state = StudioState::default();
            state.set_profile(profile);
            state.toggle_command_palette();
            for (query, expected_owner) in cases {
                state.filter_command_palette(query);
                let results = &state
                    .command_palette
                    .as_ref()
                    .ok_or_else(|| AppError::Cli("missing open command palette".to_owned()))?
                    .1;
                assert!(
                    results
                        .iter()
                        .any(|(label, _, _, _)| label == expected_owner),
                    "query '{query}' in {profile:?} must match '{expected_owner}', got: {results:?}"
                );
            }
        }

        let mut exec_state = StudioState::default();
        assert_eq!(
            exec_state.execute_palette_command("Simulation Supports")?,
            "Simulation Supports"
        );
        assert_eq!(exec_state.workspace, WorkspaceMode::Sim);
        assert_eq!(exec_state.inspector, InspectorPanel::SimSetup);
        assert_eq!(
            exec_state.sim_setup.selected_node,
            SimBrowserSelection::Support(0)
        );
        assert!(exec_state.sim_setup.fixed_set.is_empty());
        assert!(exec_state.sim_setup.supports.is_empty());
        assert_eq!(
            exec_state.active_sim_collector,
            Some(SimCollectorTarget::Fixed)
        );

        assert_eq!(
            exec_state.execute_palette_command("Simulation Results")?,
            "Simulation Results"
        );
        assert_eq!(exec_state.workspace, WorkspaceMode::Sim);
        assert_eq!(exec_state.sim_setup.active_tab, SimSetupTab::Results);

        assert_eq!(
            exec_state.execute_palette_command("Simulation Design Study")?,
            "Simulation Design Study"
        );
        assert_eq!(exec_state.inspector, InspectorPanel::DesignStudy);

        assert_eq!(
            exec_state.execute_palette_command("Inspect Ergonomics")?,
            "Inspect Ergonomics"
        );
        assert_eq!(exec_state.workspace, WorkspaceMode::Inspect);
        assert_eq!(exec_state.inspector, InspectorPanel::Ergonomics);

        assert_eq!(
            exec_state.execute_palette_command("Manufacturing Additive Preflight")?,
            "Manufacturing Additive Preflight"
        );
        assert_eq!(exec_state.workspace, WorkspaceMode::Cam);
        assert_eq!(exec_state.inspector, InspectorPanel::PrintPreflight);

        assert_eq!(
            exec_state.execute_palette_command("Motion Sync Mates")?,
            "Motion Sync Mates"
        );
        assert_eq!(exec_state.workspace, WorkspaceMode::Motion);
        assert_eq!(exec_state.inspector, InspectorPanel::MotionSetup);

        assert_eq!(
            exec_state.execute_palette_command("Manufacturing NC Program")?,
            "Manufacturing NC Program"
        );
        assert_eq!(exec_state.workspace, WorkspaceMode::Cam);
        assert_eq!(exec_state.inspector, InspectorPanel::CamSetup);
        assert_eq!(exec_state.cam.tab, "Post");
        Ok(())
    }
}

//! Keeps finished UI areas on the shared type scale and spacing scale.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

const FINISHED_SECTIONS: &[(&str, &str)] = &[
    ("Top Bar Elements", "/* Workspace Segmented Tabs */"),
    (
        "Workspace Segmented Tabs",
        "/* Command Palette Pill & Icon Buttons */",
    ),
    (
        "Command Palette Pill & Icon Buttons",
        "/* Row 2 Tool Strip Buttons */",
    ),
    (
        "Row 2 Tool Strip Buttons",
        "/* Left Sidebar Sections & Tree Rows */",
    ),
    ("Left Sidebar Sections & Tree Rows", "/* Right Inspector */"),
    (
        "Maker Profile Sidebar Shape Library Bin",
        "/* Floating, Draggable, Resizable, Detachable AI-Native Assistant Popup */",
    ),
    (
        "Studio UI v0.2: Left Simulation Browser & Flat Inspector Sections",
        "/* Studio UI v0.2: 64px Vertical Icon-Over-Label ToolStrip & Model/Sketch Browser */",
    ),
    (
        "Studio UI v0.2: 64px Vertical Icon-Over-Label ToolStrip & Model/Sketch Browser",
        "/* Model & Sketch Browser Refinements inside .browser-shell */",
    ),
    (
        "Model & Sketch Browser Refinements inside .browser-shell",
        "/* Studio UI v0.2: Inline Assistant Change-Review Card inside Live Chat Stream */",
    ),
    (
        "Right Inspector",
        "/* Flat, De-Cramped SimSetup Inspector Layout */",
    ),
    (
        "Flat, De-Cramped SimSetup Inspector Layout",
        "/* Exploded View Inspector Panel */",
    ),
    (
        "Exploded View Inspector Panel",
        "/* Viewport Floating HUD Pills */",
    ),
    (
        "Editable Inspector & Floating Viewport Controls",
        ".context-menu {",
    ),
    (
        "3-Class Inspector Input Hierarchy (Class A: UnitExprInput, Class B: Collector, Class C: Readout)",
        "/* 3D Datum-Plane Picker Floating Bar */",
    ),
    (
        ".inspector-flat-section {",
        "/* Studio UI v0.2: 64px Vertical Icon-Over-Label ToolStrip & Model/Sketch Browser */",
    ),
    (
        "Fastener Catalog 2D & 3D Schematic Preview (Insert Assembly Component)",
        "/* Accessibility: Universal Keyboard Focus Rings (WCAG 2.1 AA) */",
    ),
    (
        "Workspace Profile Selector Pill",
        "/* Status Bar Live Toggle Controls (F3 OSNAP / F8 ORTHO) */",
    ),
    (
        "Multi-Document TopBar Tab Strip & Contextual Sketch Ribbon",
        "/* 3-Class Inspector Input Hierarchy (Class A: UnitExprInput, Class B: Collector, Class C: Readout) */",
    ),
    (
        "Top Bar Flat v0.2 Refinements",
        "/* Status Bar Flat Single-Line Readouts */",
    ),
    (
        "Viewport Floating HUD Pills",
        "/* Floating Modals & Overlays */",
    ),
    ("Status Bar Chips", ".primary-btn {"),
    (
        "Status Bar Live Toggle Controls (F3 OSNAP / F8 ORTHO)",
        "/* Compact Bottom 2D Command Bar */",
    ),
    (
        "Compact Bottom 2D Command Bar",
        "/* 2D Paper-Space Frame Overlay & Sheet Layout Tabs */",
    ),
    (
        "Floating, Draggable, Resizable, Detachable AI-Native Assistant Popup",
        "/* Live Thinking / Running Indicator */",
    ),
    (
        "Live Thinking / Running Indicator",
        "/* Assistant Markdown Prose Styling */",
    ),
    (
        "Assistant Markdown Prose Styling",
        "/* Modern Multi-Line Composer Box */",
    ),
    (
        "Modern Multi-Line Composer Box",
        "/* Start / Home Hub Full Overlay & Interactive Onboarding */",
    ),
    (
        "Start / Home Hub Full Overlay & Interactive Onboarding",
        "/* Light-Theme Start Hub High-Contrast Surface Overrides */",
    ),
    (
        "Light-Theme Start Hub High-Contrast Surface Overrides",
        "/* Inline SVG semantic color helpers (blitz-dom resolves currentColor via computed CSS color) */",
    ),
    (
        "Status Bar Flat Single-Line Readouts",
        "@media (max-width: 1599px) {",
    ),
    (
        "Studio UI v0.2: Inline Assistant Change-Review Card inside Live Chat Stream",
        "/* Drag-Resizable Dock Dividers (6 px centered hit target over 1 px border; 2 px teal hover/focus/drag bar) */",
    ),
    (
        "Conditional Lower Panel (Background Jobs & Diagnostics)",
        "/* Fastener Catalog 2D & 3D Schematic Preview (Insert Assembly Component) */",
    ),
    ("Floating Modals & Overlays", "/* Status Bar Chips */"),
    (
        ".primary-btn {",
        "/* Editable Inspector & Floating Viewport Controls */",
    ),
    (".context-menu {", "/* Workspace Profile Selector Pill */"),
    (
        "2D Paper-Space Frame Overlay & Sheet Layout Tabs",
        "/* Maker Profile Sidebar Shape Library Bin */",
    ),
    (
        "Top-Level Shell Overlay Portal (z-index 900: above chrome/modals, below tutorial.spotlight 950)",
        "/* Custom Primitive: VirtualList & VirtualTree */",
    ),
    (
        "Custom Primitive: VirtualList & VirtualTree",
        ".virtual-tree-badge {",
    ),
    (
        "Custom Primitive: VirtualDataGrid",
        "/* Multi-Document TopBar Tab Strip & Contextual Sketch Ribbon */",
    ),
    (
        "3D Datum-Plane Picker Floating Bar",
        "/* Sim Material Library Picker & 2-Pane Modal */",
    ),
    (
        "Sim Material Library Picker & 2-Pane Modal",
        "/* Parameters Add/Delete & FamilyTable Design Table Modal */",
    ),
    (
        ".input-placeholder-overlay {",
        "/* ==========================================================================",
    ),
    (".workspace-rail {", "/* Top Bar Flat v0.2 Refinements */"),
    (
        "@media (max-width: 1599px) {",
        "/* Studio UI v0.2: Left Simulation Browser & Flat Inspector Sections */",
    ),
];

const FINISHED_FILES: &[&str] = &[
    "src/components/assistant.rs",
    "src/components/cam_panel.rs",
    "src/components/design_study_panel.rs",
    "src/components/ergo_panel.rs",
    "src/components/inspector/assembly_drawing.rs",
    "src/components/inspector/collectors.rs",
    "src/components/inspector/diagnostics.rs",
    "src/components/inspector/mod.rs",
    "src/components/inspector/panel.rs",
    "src/components/inspector/part.rs",
    "src/components/inspector/sim.rs",
    "src/components/inspector/sim_sections.rs",
    "src/components/inspector/tool_setup.rs",
    "src/components/markdown.rs",
    "src/components/modals.rs",
    "src/components/motion_panel.rs",
    "src/components/print_preflight_panel.rs",
    "src/components/render_studio_panel.rs",
    "src/components/root.rs",
    "src/components/sidebar/mod.rs",
    "src/components/sidebar/model_browser.rs",
    "src/components/sidebar/model_browser_sections.rs",
    "src/components/sidebar/sketch_browser.rs",
    "src/components/sidebar/workbench_browsers.rs",
    "src/components/sim_browser.rs",
    "src/components/sim_browser_physics.rs",
    "src/components/start_hub.rs",
    "src/components/status_bar.rs",
    "src/components/tool_strip.rs",
    "src/components/top_bar.rs",
    "src/components/viewport.rs",
    "src/components/widgets/drag_reorder.rs",
    "src/components/widgets/numeric_slider.rs",
    "src/components/widgets/popover_select.rs",
    "src/components/widgets/unit_expr_input.rs",
    "src/components/widgets/virtual_grid.rs",
    "src/components/workspace_rail.rs",
];

const UNSCALED_LAYOUT_RULES: &[&str] =
    &["html {", ".sidebar-scroll {", ".tool-strip.sketch-ribbon {"];

const TEXT_PX: &[u32] = &[11, 12, 13, 15, 18];
const SPACE_PX: &[u32] = &[2, 4, 8, 12, 16, 24];

fn read(relative: &str) -> Result<String, String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    fs::read_to_string(path).map_err(|err| format!("{relative}: not found: {err}"))
}

fn text_allowed(value: &str) -> bool {
    matches!(value, "0" | "auto" | "inherit")
        || value.ends_with('%')
        || TEXT_PX.iter().any(|px| {
            value == format!("var(--text-{px})") || value == format!("{}.{}rem", px / 10, px % 10)
        })
}

fn space_allowed(value: &str) -> bool {
    let size = value.strip_prefix('-').unwrap_or(value);
    matches!(size, "0" | "auto" | "inherit" | "1px")
        || size.ends_with('%')
        || size
            .strip_suffix("px")
            .and_then(|n| n.parse::<f32>().ok())
            .is_some_and(|n| n > 24.0)
        || SPACE_PX
            .iter()
            .any(|px| size == format!("var(--space-{px})") || size == format!("{px}px"))
}

fn value_allowed(property: &str, value: &str) -> bool {
    let property = property.replace('_', "-");
    let spacing = ["padding", "margin"].iter().any(|name| {
        property
            .strip_prefix(name)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
    }) || matches!(
        property.strip_prefix("grid-").unwrap_or(&property),
        "gap" | "row-gap" | "column-gap"
    );
    let mut words = value
        .split_whitespace()
        .filter(|word| *word != "!important");
    match property.as_str() {
        "font-size" => words.all(text_allowed),
        "font" => value.trim() == "inherit",
        _ if spacing => words.all(space_allowed),
        _ => true,
    }
}

const DELIMITERS: [char; 4] = [';', '{', '}', '"'];

#[derive(Default)]
struct Declaration<'a> {
    property: Option<&'a str>,
    has_value: bool,
}

impl<'a> Declaration<'a> {
    fn read(&mut self, line: &'a str) -> bool {
        let mut allowed = true;
        for piece in line.split_inclusive(DELIMITERS) {
            let mut value = piece.trim_end_matches(DELIMITERS);
            if let Some((before, after)) = value.split_once(':') {
                self.property = before.split_whitespace().last();
                self.has_value = false;
                value = after;
            }
            if let Some(property) = self.property
                && !value.trim().is_empty()
            {
                self.has_value = true;
                allowed &= value_allowed(property, value);
            }
            let opens_string = piece.ends_with('"') && !self.has_value;
            if piece.ends_with(DELIMITERS) && !opens_string {
                self.property = None;
            }
        }
        allowed
    }
}

fn off_scale<'a>(name: &str, lines: impl Iterator<Item = (usize, &'a str)>) -> Vec<String> {
    let mut declaration = Declaration::default();
    lines
        .filter(|(_, line)| !declaration.read(line))
        .map(|(index, line)| format!("{name}:{}: {}", index + 1, line.trim()))
        .collect()
}

fn line_allowed(line: &str) -> bool {
    Declaration::default().read(line)
}

fn section_problems(css: &str, title: &str, end: &str) -> Vec<String> {
    let header = if title.ends_with('{') {
        title.to_string()
    } else {
        format!("/* {title} */")
    };
    let mut lines = css.lines().enumerate();
    if !lines.any(|(_, line)| line == header) {
        return vec![format!("theme.css: section not found: {title}")];
    }
    let mut ended = false;
    let body = lines.take_while(|(_, line)| {
        ended = *line == end;
        !ended
    });
    let mut problems = off_scale("theme.css", body);
    if !ended {
        problems.push(format!("theme.css: section end not found: {end}"));
    }
    problems
}

fn layout_problems(css: &str) -> Vec<String> {
    let mut problems: Vec<String> = UNSCALED_LAYOUT_RULES
        .iter()
        .filter(|rule| !css.lines().any(|line| line == **rule))
        .map(|rule| format!("layout.css: unscaled rule not found: {rule}"))
        .collect();
    let mut unscaled = false;
    let body = css.lines().enumerate().filter(|(_, line)| {
        unscaled |= UNSCALED_LAYOUT_RULES.contains(line);
        let checked = !unscaled;
        unscaled &= *line != "}";
        checked
    });
    problems.extend(off_scale("layout.css", body));
    problems
}

#[test]
fn finished_areas_use_only_scale_sizes() -> Result<(), String> {
    let css = read("assets/theme.css")?;
    let mut problems: Vec<String> = FINISHED_SECTIONS
        .iter()
        .flat_map(|(title, end)| section_problems(&css, title, end))
        .collect();
    problems.extend(layout_problems(&read("assets/layout.css")?));
    for file in FINISHED_FILES {
        problems.extend(off_scale(file, read(file)?.lines().enumerate()));
    }
    assert!(problems.is_empty(), "off scale:\n{}", problems.join("\n"));
    Ok(())
}

#[test]
fn tokens_define_exactly_the_scale() -> Result<(), String> {
    let tokens = read("assets/tokens.css")?;
    let defined: BTreeSet<&str> = tokens
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("--text-1") || line.starts_with("--space-"))
        .collect();
    let expected: Vec<String> = TEXT_PX
        .iter()
        .map(|px| format!("--text-{px}: {}.{}rem;", px / 10, px % 10))
        .chain(SPACE_PX.iter().map(|px| format!("--space-{px}: {px}px;")))
        .collect();
    assert_eq!(defined, expected.iter().map(String::as_str).collect());
    Ok(())
}

#[test]
fn scale_check_names_off_scale_lines_and_missing_sections() {
    let css = "/* Area */\n.a {\n  gap: 7px;\n  font-size: 1.25rem;\n  padding: 0 10px;\n}\n/* Next */\n.b {\n  gap: 7px;\n}\n";
    assert_eq!(
        section_problems(css, "Area", "/* Next */"),
        [
            "theme.css:3: gap: 7px;",
            "theme.css:4: font-size: 1.25rem;",
            "theme.css:5: padding: 0 10px;",
        ]
    );
    assert_eq!(
        section_problems(css, "Gone", "/* Next */"),
        ["theme.css: section not found: Gone"]
    );
    assert_eq!(
        section_problems("/* Area */\n", "Area", ".gone {"),
        ["theme.css: section end not found: .gone {"]
    );
    assert!(read("src/components/gone.rs").is_err());
    assert!(!line_allowed(r#"style: "display: flex; gap: 6px;","#));
    assert!(!line_allowed(r#"padding: "3px","#));
    assert!(!line_allowed("  font-size: 12px;"));
}

#[test]
fn scale_check_accepts_the_allowed_exceptions() {
    for line in [
        "  margin: 0 auto;",
        "  margin: inherit;",
        "  padding: 50% 1px;",
        "  margin-top: -1px;",
        "  padding: 40px 56px;",
        "  margin: -8px 0;",
        "  gap: var(--space-4);",
        "  font-size: var(--text-13);",
        "  font: inherit;",
        "  border: 3px solid;",
        "  height: 7px;",
    ] {
        assert!(line_allowed(line), "{line}");
    }
}

#[test]
fn scale_check_reads_a_value_on_a_later_line() {
    let css = "/* Area */\n.a {\n  gap:\n    7px;\n  padding: 4px\n    7px;\n}\n/* Next */\n";
    assert_eq!(
        section_problems(css, "Area", "/* Next */"),
        ["theme.css:4: 7px;", "theme.css:6: 7px;"]
    );
}

#[test]
fn scale_check_reads_past_a_comment_in_a_section() {
    let css = "/* Area */\n/* note */\n.a {\n  gap: 7px;\n}\n/* Next */\n";
    assert_eq!(
        section_problems(css, "Area", "/* Next */"),
        ["theme.css:4: gap: 7px;"]
    );
}

#[test]
fn scale_check_checks_grid_gaps() {
    for line in [
        "  grid-gap: 7px;",
        "  grid-row-gap: 7px;",
        "  grid-column-gap: 7px;",
    ] {
        assert!(!line_allowed(line), "{line}");
    }
}

#[test]
fn scale_check_starts_a_section_at_a_rule_line() {
    let css = ".a {\n  gap: 7px;\n}\n.b {\n  gap: 7px;\n}\n/* Next */\n";
    assert_eq!(
        section_problems(css, ".b {", "/* Next */"),
        ["theme.css:5: gap: 7px;"]
    );
}

#[test]
fn scale_check_skips_only_the_unscaled_layout_rules() {
    let css = "html {\n  font-size: 10px;\n}\nbody {\n  font-size: 14px;\n}\n.sidebar-scroll {\n  padding: 6px;\n}\n.tool-strip.sketch-ribbon {\n  padding: 0 5px;\n}\n.status-bar {\n  gap: 10px;\n}\n";
    assert_eq!(
        layout_problems(css),
        [
            "layout.css:5: font-size: 14px;",
            "layout.css:14: gap: 10px;"
        ]
    );
    assert_eq!(
        layout_problems(""),
        [
            "layout.css: unscaled rule not found: html {",
            "layout.css: unscaled rule not found: .sidebar-scroll {",
            "layout.css: unscaled rule not found: .tool-strip.sketch-ribbon {",
        ]
    );
}

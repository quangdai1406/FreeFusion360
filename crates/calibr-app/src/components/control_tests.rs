//! Keeps fields, selects, buttons, tabs, checkboxes and rows on the blocks ending `theme.css`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

const BLOCK_TITLE: &str = "/* Controls: fields */";
const BUTTONS_TITLE: &str = "/* Controls: buttons */";
const ROWS_TITLE: &str = "/* Controls: rows */";
const REST: &str = "var(--border-control)";
const HOVER: &str = "var(--text-secondary)";
const FOCUS: &str = "var(--accent)";

struct Field {
    class: &'static str,
    rest: &'static str,
    hover: &'static str,
    focus: &'static [&'static str],
}

const FIELDS: &[Field] = &[
    Field {
        class: "field-input",
        rest: ".field-input",
        hover: ".field-input:hover",
        focus: &[".field-input:focus"],
    },
    Field {
        class: "numeric-slider-input",
        rest: ".numeric-slider-input",
        hover: ".numeric-slider-input:hover",
        focus: &[".numeric-slider-input:focus"],
    },
    Field {
        class: "popover-select-trigger",
        rest: ".popover-select-trigger",
        hover: ".popover-select-trigger:hover",
        focus: &[
            ".popover-select-trigger:focus",
            ".popover-select-trigger.open",
        ],
    },
    Field {
        class: "unit-expr-wrap",
        rest: ".unit-expr-wrap",
        hover: ".unit-expr-wrap:hover",
        focus: &[".unit-expr-wrap:focus-within", ".unit-expr-wrap.focused"],
    },
    Field {
        class: "shell-overlay-search",
        rest: ".shell-overlay-search",
        hover: ".shell-overlay-search:hover",
        focus: &[".shell-overlay-search:focus"],
    },
    Field {
        class: "assistant-composer-textarea",
        rest: ".assistant-composer",
        hover: ".assistant-composer:hover",
        focus: &[".assistant-composer:focus-within"],
    },
    Field {
        class: "browser-filter-input",
        rest: ".browser-filter",
        hover: ".browser-filter:hover",
        focus: &[".browser-filter:focus-within"],
    },
    Field {
        class: "drafting-cmd-input",
        rest: ".drafting-cmd-input",
        hover: ".drafting-cmd-input:hover",
        focus: &[".drafting-cmd-input:focus"],
    },
    Field {
        class: "collector-chips",
        rest: ".collector-chips",
        hover: ".collector-row:hover .collector-chips",
        focus: &[".collector-row.active .collector-chips"],
    },
    Field {
        class: "virtual-grid-cell-btn",
        rest: ".virtual-grid-cell-btn",
        hover: ".virtual-grid-cell-btn:hover",
        focus: &[".virtual-grid-cell-btn:focus"],
    },
    Field {
        class: "virtual-grid-input",
        rest: ".virtual-grid-input",
        hover: ".virtual-grid-input:hover",
        focus: &[".virtual-grid-input:focus"],
    },
    Field {
        class: "tree-rename-input",
        rest: ".tree-rename-input",
        hover: ".tree-rename-input:hover",
        focus: &[".tree-rename-input:focus"],
    },
];

const EXEMPT: &[(&str, &str)] = &[
    (
        "palette-query",
        "borderless inside the palette card and focused on open",
    ),
    (
        "checkbox",
        "native checkbox, styled with the other checkboxes",
    ),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    /// Has a border at rest, which must reach three to one.
    Bordered,
    /// Has an accent or status border at rest.
    Toned,
    /// Solid fill; its focus ring is drawn in the inverse text colour.
    Filled,
    /// No border at rest; gains none.
    Flat,
    /// Styled by the field block.
    Field,
}

/// Every button class in the rsx. Table and list rows are a later change.
pub(crate) const BUTTONS: &[(&str, Kind)] = &[
    ("secondary-btn", Kind::Bordered),
    ("sim-mini-btn", Kind::Bordered),
    ("cmd-pill", Kind::Bordered),
    ("hud-pill", Kind::Bordered),
    ("chip-btn", Kind::Bordered),
    ("template-card", Kind::Bordered),
    ("playbook-card", Kind::Bordered),
    ("start-hub-card", Kind::Bordered),
    ("start-hub-sample-card", Kind::Bordered),
    ("start-hub-recent-row", Kind::Bordered),
    ("maker-shape-btn", Kind::Bordered),
    ("maker-action-btn", Kind::Bordered),
    ("datum-plane-btn", Kind::Bordered),
    ("drafting-cmd-chip", Kind::Bordered),
    ("sheet-tab", Kind::Bordered),
    ("assistant-hdr-btn", Kind::Bordered),
    ("assistant-composer-icon", Kind::Bordered),
    ("browser-cancel-btn", Kind::Bordered),
    ("tool-cancel-sketch", Kind::Bordered),
    ("mention-chip", Kind::Toned),
    ("drafting-cmd-run", Kind::Toned),
    ("rollback-step-btn", Kind::Toned),
    ("rollback-tag", Kind::Toned),
    ("primary-btn", Kind::Filled),
    ("assistant-send-btn", Kind::Filled),
    ("assistant-stop-btn", Kind::Filled),
    ("browser-run-btn", Kind::Filled),
    ("tool-btn-primary", Kind::Filled),
    ("popover-select-trigger", Kind::Field),
    ("virtual-grid-cell-btn", Kind::Field),
    ("assistant-activity-toggle", Kind::Flat),
    ("assistant-composer-ghost-btn", Kind::Flat),
    ("assistant-icon-btn", Kind::Flat),
    ("assistant-seg-tab", Kind::Flat),
    ("attached-mention-label", Kind::Flat),
    ("attached-mention-remove", Kind::Flat),
    ("brand-trigger", Kind::Flat),
    ("browser-filter-clear", Kind::Flat),
    ("browser-icon-btn", Kind::Flat),
    ("browser-row-chevron", Kind::Flat),
    ("checkbox-row", Kind::Flat),
    ("collector-chip-remove", Kind::Flat),
    ("context-menu-item", Kind::Flat),
    ("doc-tab-close", Kind::Flat),
    ("doc-tab-new", Kind::Flat),
    ("doc-tab-select", Kind::Flat),
    ("drag-reorder-handle", Kind::Flat),
    ("explode-step-del", Kind::Flat),
    ("icon-btn", Kind::Flat),
    ("material-list-row", Kind::Flat),
    ("palette-assign", Kind::Bordered),
    ("palette-conflict-cancel", Kind::Bordered),
    ("palette-conflict-move", Kind::Bordered),
    ("palette-item", Kind::Flat),
    ("palette-reset-keys", Kind::Bordered),
    ("rail-item", Kind::Flat),
    ("seg-btn", Kind::Flat),
    ("shell-overlay-item", Kind::Flat),
    ("sidebar-action-btn", Kind::Flat),
    ("sidebar-mention-btn", Kind::Flat),
    ("status-toggle", Kind::Flat),
    ("tool-btn", Kind::Flat),
    ("viewport-hud-icon-btn", Kind::Flat),
    ("viewport-hud-text-btn", Kind::Flat),
    ("virtual-grid-th", Kind::Flat),
    ("virtual-tree-disclosure", Kind::Flat),
];

const DISABLED: &[&str] = &[
    ".field-input:disabled",
    ".numeric-slider-input:disabled",
    ".popover-select-trigger:disabled",
    ".unit-expr-wrap.disabled",
];

const OWN_CLASSES: &[&str] = &[
    "material-search-input",
    "design-table-name-input",
    "params-name-input",
    "params-expr-input",
];

const UNTOUCHED: &[&str] = &[
    ".viewport-display-bar ",
    ".browser-filter",
    ".tree-rename-input",
];

fn read(relative: &str) -> Result<String, String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    fs::read_to_string(path).map_err(|err| format!("{relative}: not found: {err}"))
}

struct Rule {
    selectors: Vec<String>,
    declarations: Vec<(String, String)>,
}

fn strip_comments(css: &str) -> String {
    let mut out = String::new();
    let mut rest = css;
    while let Some((before, after)) = rest.split_once("/*") {
        out.push_str(before);
        rest = after.split_once("*/").map_or("", |(_, tail)| tail);
    }
    out.push_str(rest);
    out
}

fn rules(css: &str) -> Vec<Rule> {
    let mut found = Vec::new();
    let mut pending = String::new();
    let mut open: Vec<Rule> = Vec::new();
    for ch in strip_comments(css).chars() {
        match ch {
            '{' => {
                open.push(Rule {
                    selectors: pending
                        .split(',')
                        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
                        .collect(),
                    declarations: Vec::new(),
                });
                pending.clear();
            }
            ';' | '}' => {
                if let Some(rule) = open.last_mut()
                    && let Some((name, value)) = pending.split_once(':')
                {
                    rule.declarations
                        .push((name.trim().to_owned(), value.trim().to_owned()));
                }
                pending.clear();
                if ch == '}'
                    && let Some(rule) = open.pop()
                {
                    found.push(rule);
                }
            }
            _ => pending.push(ch),
        }
    }
    found
}

fn split_block(css: &str) -> Result<(&str, &str), String> {
    css.split_once(BLOCK_TITLE)
        .ok_or_else(|| format!("theme.css: no block {BLOCK_TITLE}"))
}

fn sets(rules: &[Rule], selector: &str, property: &str, value: &str) -> bool {
    rules.iter().any(|rule| {
        rule.selectors.iter().any(|s| s == selector)
            && rule
                .declarations
                .iter()
                .any(|(name, v)| name == property && v == value)
    })
}

fn literals(source: &str) -> Vec<&str> {
    source.split('"').skip(1).step_by(2).collect()
}

fn element_body(lines: &[&str]) -> String {
    let mut depth = 0_i32;
    let mut body = String::new();
    for line in lines {
        body.push_str(line);
        body.push('\n');
        depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
        if depth <= 0 {
            break;
        }
    }
    body
}

fn class_names(body: &str) -> Vec<String> {
    let Some((_, after)) = body.split_once("class:") else {
        return Vec::new();
    };
    let mut expression = String::new();
    let mut depth = 0_i32;
    for ch in after.chars() {
        match ch {
            '{' => depth += 1,
            '}' => depth -= 1,
            ',' if depth == 0 => break,
            _ => {}
        }
        if depth < 0 {
            break;
        }
        expression.push(ch);
    }
    literals(&expression)
        .iter()
        .flat_map(|text| text.split_whitespace())
        .map(str::to_owned)
        .collect()
}

fn listed(class: &str) -> bool {
    FIELDS.iter().any(|field| field.class == class) || EXEMPT.iter().any(|(name, _)| *name == class)
}

fn unlisted_controls(name: &str, source: &str) -> Vec<String> {
    let lines: Vec<&str> = source.lines().collect();
    let mut problems = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let tag = line.trim().strip_suffix('{').map(str::trim);
        if matches!(tag, Some("input" | "textarea" | "select")) {
            let body = element_body(&lines[index..]);
            let checkbox = literals(&body).contains(&"checkbox");
            if !checkbox && !class_names(&body).iter().any(|class| listed(class)) {
                problems.push(format!("{name}:{}: unlisted {}", index + 1, line.trim()));
            }
        }
        for class in literals(line).iter().flat_map(|t| t.split_whitespace()) {
            if class.ends_with("select-trigger") && !listed(class) {
                problems.push(format!("{name}:{}: unlisted {class}", index + 1));
            }
        }
    }
    problems
}

fn sources(dir: &str, out: &mut Vec<(String, String)>) -> Result<(), String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(dir);
    for entry in fs::read_dir(path).map_err(|err| format!("{dir}: {err}"))? {
        let entry = entry.map_err(|err| format!("{dir}: {err}"))?;
        let name = format!("{dir}/{}", entry.file_name().to_string_lossy());
        if entry.path().is_dir() {
            sources(&name, out)?;
        } else if name.ends_with(".rs") && !name.ends_with("_tests.rs") {
            let text = read(&name)?;
            out.push((name, text));
        }
    }
    Ok(())
}

#[test]
fn every_field_and_select_in_the_rsx_is_listed() -> Result<(), String> {
    let mut files = Vec::new();
    sources("src/components", &mut files)?;
    let problems: Vec<String> = files
        .iter()
        .flat_map(|(name, text)| unlisted_controls(name, text))
        .collect();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn field_scan_names_an_unlisted_control() {
    let source = "input {\n    class: \"odd-input\",\n}\ntextarea {\n    value: \"{v}\",\n}\nbutton {\n    class: \"odd-select-trigger\",\n}\ninput {\n    r#type: \"checkbox\",\n}\ninput {\n    class: if n { \"virtual-grid-input numeric\" } else { \"virtual-grid-input\" },\n}\n";
    assert_eq!(
        unlisted_controls("a.rs", source),
        [
            "a.rs:1: unlisted input {",
            "a.rs:4: unlisted textarea {",
            "a.rs:8: unlisted odd-select-trigger",
        ]
    );
}

#[test]
fn the_field_block_styles_every_listed_control() -> Result<(), String> {
    let css = read("assets/theme.css")?;
    let (_, block) = split_block(&css)?;
    let rules = rules(block);
    let mut problems = Vec::new();
    for field in FIELDS {
        let mut expected = vec![(field.rest, REST), (field.hover, HOVER)];
        expected.extend(field.focus.iter().map(|selector| (*selector, FOCUS)));
        for (selector, colour) in expected {
            if !sets(&rules, selector, "border-color", colour) {
                problems.push(format!("{selector}: no border-color: {colour}"));
            }
        }
        for selector in field.focus {
            if !sets(&rules, selector, "outline", "none") {
                problems.push(format!("{selector}: no outline: none"));
            }
        }
    }
    for selector in DISABLED {
        if !sets(&rules, selector, "border-color", "var(--border-subtle)") {
            problems.push(format!("{selector}: no disabled border"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

fn last_compound_classes(selector: &str) -> Vec<&str> {
    let last = selector.split_whitespace().last().unwrap_or("");
    let plain = last.split(':').next().unwrap_or("");
    plain.split('.').skip(1).collect()
}

#[test]
fn no_earlier_rule_colours_a_field_border() -> Result<(), String> {
    let css = read("assets/theme.css")?;
    let (before, after) = split_block(&css)?;
    assert_eq!(
        after.matches("\n/*").count(),
        2,
        "only the button and row blocks may follow the field block"
    );
    let targets: BTreeSet<&str> = FIELDS
        .iter()
        .filter_map(|field| field.rest.strip_prefix('.'))
        .chain(OWN_CLASSES.iter().copied())
        .collect();
    let layout = read("assets/layout.css")?;
    let mut problems = Vec::new();
    for rule in rules(before).iter().chain(rules(&layout).iter()) {
        for selector in &rule.selectors {
            if UNTOUCHED.iter().any(|skip| selector.contains(skip))
                || !last_compound_classes(selector)
                    .iter()
                    .any(|class| targets.contains(class))
            {
                continue;
            }
            for (name, value) in &rule.declarations {
                let colours = (name.starts_with("border") && value.contains("var(--"))
                    && !name.ends_with("radius")
                    || name == "border-color"
                    || (name.starts_with("outline") && value != "none");
                if colours {
                    problems.push(format!("{selector} {{ {name}: {value} }}"));
                }
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

fn theme_tokens(css: &str, theme: &str) -> BTreeMap<String, String> {
    let selector = format!("[data-theme=\"{theme}\"]");
    rules(css)
        .into_iter()
        .filter(|rule| rule.selectors.contains(&selector))
        .flat_map(|rule| rule.declarations)
        .collect()
}

fn rgba(value: &str) -> Option<([f64; 3], f64)> {
    if let Some(hex) = value.strip_prefix('#') {
        let part = |at: usize| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok();
        return Some(([part(0)?.into(), part(2)?.into(), part(4)?.into()], 1.0));
    }
    let inner = value.strip_prefix("rgba(")?.strip_suffix(')')?;
    let parts: Vec<f64> = inner
        .split(',')
        .filter_map(|part| part.trim().parse().ok())
        .collect();
    match parts[..] {
        [r, g, b, a] => Some(([r, g, b], a)),
        _ => None,
    }
}

fn luminance(colour: [f64; 3]) -> f64 {
    let [r, g, b] = colour.map(|channel| {
        let c = channel / 255.0;
        if c <= 0.040_45 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn ratio(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn field_borders_reach_three_to_one_in_both_themes() -> Result<(), String> {
    let tokens = read("assets/tokens.css")?;
    let mut problems = Vec::new();
    for theme in ["dark", "light"] {
        let values = theme_tokens(&tokens, theme);
        let colour = |name: &str| {
            values
                .get(name)
                .and_then(|value| rgba(value))
                .ok_or_else(|| format!("{theme}: no colour {name}"))
        };
        let (viewport, _) = colour("--bg-viewport")?;
        let (hud, alpha) = colour("--bg-hud")?;
        let mut backgrounds = vec![(
            "--bg-hud",
            [0, 1, 2].map(|i| hud[i] * alpha + viewport[i] * (1.0 - alpha)),
        )];
        for name in [
            "--bg-app",
            "--bg-surface",
            "--bg-viewport",
            "--bg-elevated",
            "--bg-hover",
            "--bg-input",
            "--bg-modal",
            "--bg-status",
        ] {
            backgrounds.push((name, colour(name)?.0));
        }
        for border in ["--border-control", "--text-secondary", "--accent"] {
            let (line, _) = colour(border)?;
            for (name, background) in &backgrounds {
                let found = ratio(line, *background);
                if found < 3.0 {
                    problems.push(format!("{theme}: {border} on {name} is {found:.2}"));
                }
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

fn button_block(css: &str) -> Result<Vec<Rule>, String> {
    let (_, block) = css
        .split_once(BUTTONS_TITLE)
        .ok_or_else(|| format!("theme.css: no block {BUTTONS_TITLE}"))?;
    let (block, _) = block
        .split_once(ROWS_TITLE)
        .ok_or_else(|| format!("theme.css: no block {ROWS_TITLE} after the button block"))?;
    Ok(rules(block))
}

/// Class literals a button can take, following a `{name}` class to its definition in the file.
fn button_classes(source: &str, body: &str) -> Vec<String> {
    let mut found = Vec::new();
    for class in class_names(body) {
        let Some(name) = class.strip_prefix('{').and_then(|c| c.strip_suffix('}')) else {
            found.push(class);
            continue;
        };
        let mut inside = false;
        for line in source.lines().map(str::trim) {
            inside |= line.starts_with(&format!("let {name} ="))
                || line.starts_with(&format!("let mut {name} ="))
                || line.starts_with("for (") && line.contains(&format!(" {name}) in ["));
            if inside || line.starts_with(&format!("{name}.push_str(")) {
                found.extend(
                    literals(line)
                        .iter()
                        .flat_map(|text| text.split_whitespace())
                        .map(str::to_owned),
                );
            }
            inside &= !line.ends_with(';') && line != "] {";
        }
    }
    found
}

fn buttons(source: &str) -> Vec<(usize, Vec<String>, bool)> {
    let lines: Vec<&str> = source.lines().collect();
    let mut found = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if line.trim() != "button {" {
            continue;
        }
        let body = element_body(&lines[index..]);
        let disabled = body
            .lines()
            .any(|l| l.trim_start().starts_with("disabled:"));
        found.push((index + 1, button_classes(source, &body), disabled));
    }
    found
}

fn kind(class: &str) -> Option<Kind> {
    BUTTONS
        .iter()
        .find(|(name, _)| *name == class)
        .map(|(_, kind)| *kind)
}

fn unlisted_buttons(name: &str, source: &str) -> Vec<String> {
    buttons(source)
        .into_iter()
        .filter(|(_, classes, _)| !classes.iter().any(|class| kind(class).is_some()))
        .map(|(line, classes, _)| format!("{name}:{line}: unlisted button {classes:?}"))
        .collect()
}

#[test]
fn every_button_class_in_the_rsx_is_listed() -> Result<(), String> {
    let mut files = Vec::new();
    sources("src/components", &mut files)?;
    let problems: Vec<String> = files
        .iter()
        .flat_map(|(name, text)| unlisted_buttons(name, text))
        .collect();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn button_scan_names_an_unlisted_button() {
    let source = "button {\n    class: \"odd-btn\",\n}\nlet cls = if a {\n    \"seg-btn active\"\n} else {\n    \"seg-btn\"\n};\nbutton {\n    class: \"{cls}\",\n}\nlet other = \"odd-row\";\nbutton {\n    class: \"{other}\",\n}\n";
    assert_eq!(
        unlisted_buttons("a.rs", source),
        [
            "a.rs:1: unlisted button [\"odd-btn\"]",
            "a.rs:13: unlisted button [\"odd-row\"]",
        ]
    );
}

fn mentions(rules: &[Rule], class: &str, state: &str) -> bool {
    let wanted = format!(".{class}");
    rules
        .iter()
        .flat_map(|rule| &rule.selectors)
        .any(|selector| {
            selector.split_whitespace().any(|part| {
                part.split(':')
                    .next()
                    .is_some_and(|plain| plain.split('.').skip(1).any(|name| wanted[1..] == *name))
                    && part.contains(state)
            })
        })
}

#[test]
fn the_button_block_styles_every_listed_button() -> Result<(), String> {
    let css = read("assets/theme.css")?;
    let rules = button_block(&css)?;
    let mut problems = Vec::new();
    for &(class, kind) in BUTTONS {
        let ringed_elsewhere = ["virtual-grid-cell-btn", "tool-cancel-sketch"].contains(&class);
        if !mentions(&rules, class, ":focus") && !ringed_elsewhere {
            problems.push(format!(".{class}: no focus rule"));
        }
        let bordered = sets(&rules, &format!(".{class}"), "border-color", REST);
        if kind == Kind::Flat && bordered {
            problems.push(format!(".{class}: flat button gains a resting border"));
        }
        if kind == Kind::Bordered && class != "tool-cancel-sketch" && !bordered {
            problems.push(format!(".{class}: no resting border-color: {REST}"));
        }
    }
    let mut files = Vec::new();
    sources("src/components", &mut files)?;
    for (name, text) in &files {
        for (line, classes, disabled) in buttons(text) {
            let covered = classes.iter().any(|class| {
                mentions(&rules, class, ":disabled") || kind(class) == Some(Kind::Field)
            });
            let field_block = classes.iter().any(|class| class == "shell-overlay-item");
            if disabled && !covered && !field_block {
                problems.push(format!("{name}:{line}: no disabled rule for {classes:?}"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn button_borders_and_focus_rings_reach_three_to_one_in_both_themes() -> Result<(), String> {
    let css = read("assets/theme.css")?;
    button_block(&css)?;
    let tokens = read("assets/tokens.css")?;
    let mut problems = Vec::new();
    for theme in ["dark", "light"] {
        let values = theme_tokens(&tokens, theme);
        let colour = |name: &str| {
            values
                .get(name)
                .and_then(|value| rgba(value))
                .map(|(rgb, _)| rgb)
                .ok_or_else(|| format!("{theme}: no colour {name}"))
        };
        for (line, fill) in [
            ("--accent", "--accent-soft"),
            ("--text-inverse", "--accent"),
            ("--text-inverse", "--accent-hover"),
            ("--text-inverse", "--danger"),
        ] {
            let found = ratio(colour(line)?, colour(fill)?);
            if found < 3.0 {
                problems.push(format!("{theme}: {line} on {fill} is {found:.2}"));
            }
        }
        let tick = if theme == "dark" {
            "--border-control"
        } else {
            "--accent"
        };
        let found = ratio([255.0; 3], colour(tick)?);
        if found < 3.0 {
            problems.push(format!("{theme}: native tick on {tick} is {found:.2}"));
        }
        let found = ratio(colour("--accent")?, colour("--accent-soft")?);
        if found < 4.5 {
            problems.push(format!("{theme}: accent text on accent-soft is {found:.2}"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    /// Reacts to the pointer and shows it.
    Reacts,
    /// Only reports or lays out; gains no hover look and no pointer cursor.
    Plain,
}

const ROWS: &[(&str, Row)] = &[
    ("browser-row", Row::Reacts),
    ("browser-run-row", Row::Plain),
    ("checkbox-row", Row::Reacts),
    ("collector-row", Row::Reacts),
    ("context-menu-item", Row::Reacts),
    ("dim-hud-row", Row::Reacts),
    ("drag-reorder-row", Row::Reacts),
    ("explode-step-row", Row::Reacts),
    ("material-list-row", Row::Reacts),
    ("palette-item", Row::Reacts),
    ("palette-row", Row::Plain),
    ("rail-item", Row::Reacts),
    ("shell-overlay-item", Row::Reacts),
    ("sim-list-row", Row::Reacts),
    ("start-hub-recent-row", Row::Reacts),
    ("virtual-grid-row", Row::Reacts),
    ("virtual-tree-row", Row::Reacts),
    ("assistant-attached-row", Row::Plain),
    ("assistant-diff-row", Row::Plain),
    ("assistant-field-label-row", Row::Plain),
    ("assistant-key-edit-row", Row::Plain),
    ("assistant-thinking-row", Row::Plain),
    ("contrast-row", Row::Plain),
    ("field-row", Row::Plain),
    ("hardware-preview-top-row", Row::Plain),
    ("inspector-flat-row", Row::Plain),
    ("lower-panel-row", Row::Plain),
    ("md-list-item", Row::Plain),
    ("palette-input-row", Row::Plain),
    ("params-add-row", Row::Plain),
    ("readout-row", Row::Plain),
];

fn row_classes(source: &str) -> BTreeSet<String> {
    literals(source)
        .iter()
        .flat_map(|text| text.split_whitespace())
        .filter_map(|word| word.split('{').next())
        .filter(|word| word.ends_with("-row") || word.ends_with("-item"))
        .filter(|word| {
            word.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
        .map(str::to_owned)
        .collect()
}

fn unlisted_rows(source: &str) -> Vec<String> {
    row_classes(source)
        .into_iter()
        .filter(|class| !ROWS.iter().any(|(name, _)| name == class))
        .collect()
}

#[test]
fn every_row_class_in_the_rsx_is_listed() -> Result<(), String> {
    let mut files = Vec::new();
    sources("src/components", &mut files)?;
    let problems: Vec<String> = files
        .iter()
        .flat_map(|(name, text)| {
            unlisted_rows(text)
                .into_iter()
                .map(move |class| format!("{name}: unlisted {class}"))
        })
        .collect();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn row_scan_names_an_unlisted_row() {
    let source = "class: \"odd-row\",\nclass: format!(\"virtual-tree-row{}\", x),\nclass: \"field-row odd-item\",\n";
    assert_eq!(unlisted_rows(source), ["odd-item", "odd-row"]);
}

#[test]
fn rows_that_react_have_a_hover_rule_and_plain_rows_have_none() -> Result<(), String> {
    let css = read("assets/theme.css")?;
    let rules = rules(&css);
    let mut problems = Vec::new();
    for &(class, row) in ROWS {
        let hover = mentions(&rules, class, ":hover");
        if hover != (row == Row::Reacts) {
            problems.push(format!(".{class}: hover rule {hover}"));
        }
        if row == Row::Plain && sets(&rules, &format!(".{class}"), "cursor", "pointer") {
            problems.push(format!(".{class}: pointer cursor"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

#[test]
fn the_row_block_ends_the_stylesheet_and_styles_the_rows() -> Result<(), String> {
    let css = read("assets/theme.css")?;
    let (_, block) = css
        .split_once(ROWS_TITLE)
        .ok_or_else(|| format!("theme.css: no block {ROWS_TITLE}"))?;
    assert!(
        !block.contains("\n/*"),
        "the row block must be the last section of theme.css"
    );
    let rules = rules(block);
    let mut problems = Vec::new();
    let marker = "inset 2px 0 0 var(--accent)";
    for (selector, property, value) in [
        (".lower-panel-row", "border-color", "transparent"),
        (".lower-panel-row", "background-color", "transparent"),
        (
            ".feature-value .field-label",
            "color",
            "var(--text-secondary)",
        ),
        (".feature-value .field-value", "white-space", "normal"),
        (".feature-value .field-value", "overflow-wrap", "anywhere"),
        (".explode-step-row.selected", "box-shadow", marker),
        (".virtual-grid-row.selected", "box-shadow", marker),
        (".dim-hud-row.active", "box-shadow", marker),
        (".dim-hud-row:hover", "background-color", "var(--bg-hover)"),
        (
            ".dim-hud-row.active:hover",
            "background-color",
            "var(--accent-soft)",
        ),
    ] {
        if !sets(&rules, selector, property, value) {
            problems.push(format!("{selector}: no {property}: {value}"));
        }
    }
    for (name, _) in rules.iter().flat_map(|rule| &rule.declarations) {
        let allowed = [
            "border-color",
            "background-color",
            "box-shadow",
            "color",
            "white-space",
            "overflow-wrap",
        ];
        if !allowed.contains(&name.as_str()) {
            problems.push(format!("row block sets {name}"));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    Ok(())
}

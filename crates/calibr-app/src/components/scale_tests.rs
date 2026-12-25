//! Keeps finished UI areas on the shared type scale and spacing scale.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

const FINISHED_SECTIONS: &[&str] = &[
    "Floating, Draggable, Resizable, Detachable AI-Native Assistant Popup",
    "Live Thinking / Running Indicator",
    "Assistant Markdown Prose Styling",
    "Modern Multi-Line Composer Box",
    "Start / Home Hub Full Overlay & Interactive Onboarding",
    "Light-Theme Start Hub High-Contrast Surface Overrides",
    "Studio UI v0.2: Inline Assistant Change-Review Card inside Live Chat Stream",
];

const FINISHED_FILES: &[&str] = &[
    "src/components/assistant.rs",
    "src/components/markdown.rs",
    "src/components/start_hub.rs",
];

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
    }) || matches!(property.as_str(), "gap" | "row-gap" | "column-gap");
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

fn line_allowed(line: &str) -> bool {
    let mut pending = None;
    line.split([';', '{', '}', '"']).all(|segment| {
        if let Some(property) = pending.take()
            && !segment.contains(':')
        {
            return value_allowed(property, segment);
        }
        let Some((property, value)) = segment.split_once(':') else {
            return true;
        };
        let property = property.trim();
        if value.trim().is_empty() {
            pending = Some(property);
            return true;
        }
        value_allowed(property, value)
    })
}

fn off_scale<'a>(name: &str, lines: impl Iterator<Item = (usize, &'a str)>) -> Vec<String> {
    lines
        .filter(|(_, line)| !line_allowed(line))
        .map(|(index, line)| format!("{name}:{}: {}", index + 1, line.trim()))
        .collect()
}

fn section_problems(css: &str, title: &str) -> Vec<String> {
    let header = format!("/* {title} */");
    let mut lines = css.lines().enumerate();
    if !lines.any(|(_, line)| line == header) {
        return vec![format!("theme.css: section not found: {title}")];
    }
    off_scale(
        "theme.css",
        lines.take_while(|(_, line)| !line.starts_with("/*")),
    )
}

#[test]
fn finished_areas_use_only_scale_sizes() -> Result<(), String> {
    let css = read("assets/theme.css")?;
    let mut problems: Vec<String> = FINISHED_SECTIONS
        .iter()
        .flat_map(|title| section_problems(&css, title))
        .collect();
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
        section_problems(css, "Area"),
        [
            "theme.css:3: gap: 7px;",
            "theme.css:4: font-size: 1.25rem;",
            "theme.css:5: padding: 0 10px;",
        ]
    );
    assert_eq!(
        section_problems(css, "Gone"),
        ["theme.css: section not found: Gone"]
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

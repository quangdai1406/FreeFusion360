//! Plain-text post templates: named blocks of G-code lines with `{field}` placeholders.

use std::collections::BTreeMap;

use crate::error::CamError;
use crate::post::PostDialect;

const REQUIRED_BLOCKS: [&str; 10] = [
    "header",
    "safe_retract",
    "op_comment",
    "tool_change",
    "tool_change_xy",
    "spindle_on",
    "coolant_on",
    "coolant_off",
    "spindle_off",
    "footer",
];

const OPTIONAL_BLOCKS: [&str; 6] = [
    "drill_cycle",
    "chip_break_cycle",
    "tap_cycle",
    "bore_cycle",
    "bore_stop_cycle",
    "fine_bore_cycle",
];

/// A field value substituted into a template line.
#[derive(Debug, Clone)]
pub(crate) enum Field {
    Int(i64),
    Text(String),
}

/// A post template: named blocks of G-code text. `base` selects the dialect-specific indexed
/// (3+2) output, which is not templated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostTemplate {
    /// Template name used in error messages.
    pub name: String,
    /// Dialect whose indexed-plane and canned-cycle behaviour this template shares.
    pub base: PostDialect,
    blocks: BTreeMap<String, Vec<String>>,
}

impl PostTemplate {
    /// Returns the built-in template for `dialect`.
    pub fn builtin(dialect: PostDialect) -> Self {
        let (name, text) = match dialect {
            PostDialect::Fanuc => ("fanuc", include_str!("../posts/fanuc.post")),
            PostDialect::Haas => ("haas", include_str!("../posts/haas.post")),
            PostDialect::Siemens => ("siemens", include_str!("../posts/siemens.post")),
            PostDialect::Grbl => ("grbl", include_str!("../posts/grbl.post")),
            PostDialect::LinuxCnc => ("linuxcnc", include_str!("../posts/linuxcnc.post")),
        };
        match Self::parse(name, dialect, text) {
            Ok(template) => template,
            Err(_) => Self {
                name: name.to_string(),
                base: dialect,
                blocks: BTreeMap::new(),
            },
        }
    }

    /// Parses template text. A line `[name]` starts a block; every following line up to the
    /// next `[name]` is the block body. Unknown blocks, unknown fields, repeated blocks and
    /// missing required blocks are errors.
    pub fn parse(name: &str, base: PostDialect, text: &str) -> Result<Self, CamError> {
        let mut blocks: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut current: Option<String> = None;
        for (idx, line) in text.lines().enumerate() {
            let trimmed = line.trim_end();
            if let Some(inner) = trimmed
                .strip_prefix('[')
                .and_then(|rest| rest.strip_suffix(']'))
            {
                if !REQUIRED_BLOCKS.contains(&inner) && !OPTIONAL_BLOCKS.contains(&inner) {
                    return Err(template_err(
                        name,
                        idx + 1,
                        format!("unknown block [{inner}]"),
                    ));
                }
                if blocks.insert(inner.to_string(), Vec::new()).is_some() {
                    return Err(template_err(
                        name,
                        idx + 1,
                        format!("block [{inner}] appears twice"),
                    ));
                }
                current = Some(inner.to_string());
                continue;
            }
            let Some(block_name) = current.as_ref() else {
                if trimmed.is_empty() {
                    continue;
                }
                return Err(template_err(
                    name,
                    idx + 1,
                    "text before the first block".into(),
                ));
            };
            check_fields(name, idx + 1, block_name, trimmed)?;
            if let Some(body) = blocks.get_mut(block_name) {
                body.push(trimmed.to_string());
            }
        }
        for required in REQUIRED_BLOCKS {
            if !blocks.contains_key(required) {
                return Err(template_err(
                    name,
                    0,
                    format!("missing required block [{required}]"),
                ));
            }
        }
        Ok(Self {
            name: name.to_string(),
            base,
            blocks,
        })
    }

    pub(crate) fn has_block(&self, block: &str) -> bool {
        self.blocks.contains_key(block)
    }

    pub(crate) fn render(&self, block: &str, fields: &[(&str, Field)]) -> Result<String, CamError> {
        let lines = self.blocks.get(block).ok_or_else(|| {
            template_err(&self.name, 0, format!("block [{block}] is not defined"))
        })?;
        let mut out = String::new();
        for line in lines {
            if line == "{safe_retract}" {
                let retract = self.render("safe_retract", &[])?;
                out.push_str(&retract);
                continue;
            }
            out.push_str(&self.render_line(line, fields)?);
            out.push('\n');
        }
        Ok(out)
    }

    fn render_line(&self, line: &str, fields: &[(&str, Field)]) -> Result<String, CamError> {
        let mut out = String::with_capacity(line.len() + 16);
        let mut rest = line;
        while let Some(start) = rest.find('{') {
            out.push_str(&rest[..start]);
            let after = &rest[start + 1..];
            let end = after
                .find('}')
                .ok_or_else(|| template_err(&self.name, 0, format!("unclosed '{{' in '{line}'")))?;
            let spec = &after[..end];
            out.push_str(&self.render_spec(spec, fields)?);
            rest = &after[end + 1..];
        }
        out.push_str(rest);
        Ok(out)
    }

    fn render_spec(&self, spec: &str, fields: &[(&str, Field)]) -> Result<String, CamError> {
        let (field_name, modifier) = split_spec(spec);
        let value = fields
            .iter()
            .find(|(key, _)| *key == field_name)
            .map(|(_, value)| value)
            .ok_or_else(|| {
                template_err(
                    &self.name,
                    0,
                    format!("field {{{field_name}}} has no value here"),
                )
            })?;
        match (value, modifier) {
            (Field::Text(text), Modifier::None) => Ok(text.clone()),
            (Field::Int(value), Modifier::None) => Ok(value.to_string()),
            (Field::Int(value), Modifier::Width(width)) => Ok(format!("{value:0width$}")),
            (Field::Int(value), Modifier::Modulo(digits)) => {
                let modulus = 10_i64.checked_pow(digits).ok_or_else(|| {
                    template_err(&self.name, 0, format!("modulo width {digits} is too large"))
                })?;
                let wrapped = value.rem_euclid(modulus);
                let width = digits as usize;
                Ok(format!("{wrapped:0width$}"))
            }
            (Field::Text(_), _) => Err(template_err(
                &self.name,
                0,
                format!("field {{{field_name}}} is text and takes no format"),
            )),
        }
    }
}

enum Modifier {
    None,
    Width(usize),
    Modulo(u32),
}

fn split_spec(spec: &str) -> (&str, Modifier) {
    if let Some((name, digits)) = spec.split_once('%')
        && let Ok(n) = digits.parse::<u32>()
    {
        return (name, Modifier::Modulo(n));
    }
    if let Some((name, width)) = spec.split_once(':')
        && let Ok(n) = width.strip_prefix('0').unwrap_or(width).parse::<usize>()
    {
        return (name, Modifier::Width(n));
    }
    (spec, Modifier::None)
}

fn allowed_fields(block: &str) -> &'static [&'static str] {
    match block {
        "header" => &["program_number", "name", "wcs", "safe_retract"],
        "footer" => &["safe_retract"],
        "op_comment" => &["op"],
        "tool_change" | "tool_change_xy" => &["tool"],
        "spindle_on" => &["rpm", "tool"],
        "drill_cycle" | "chip_break_cycle" | "tap_cycle" | "bore_cycle" | "bore_stop_cycle"
        | "fine_bore_cycle" => &["cycle", "x", "y", "z", "r", "q_word", "f"],
        _ => &[],
    }
}

fn check_fields(name: &str, line_no: usize, block: &str, line: &str) -> Result<(), CamError> {
    let mut rest = line;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let end = after
            .find('}')
            .ok_or_else(|| template_err(name, line_no, "unclosed '{'".into()))?;
        let (field_name, _) = split_spec(&after[..end]);
        if !allowed_fields(block).contains(&field_name) {
            return Err(template_err(
                name,
                line_no,
                format!("field {{{field_name}}} is not available in [{block}]"),
            ));
        }
        rest = &after[end + 1..];
    }
    if rest.contains('}') {
        return Err(template_err(name, line_no, "unmatched '}'".into()));
    }
    Ok(())
}

fn template_err(name: &str, line_no: usize, message: String) -> CamError {
    if line_no == 0 {
        CamError::PostProcess(format!("post template '{name}': {message}"))
    } else {
        CamError::PostProcess(format!("post template '{name}' line {line_no}: {message}"))
    }
}

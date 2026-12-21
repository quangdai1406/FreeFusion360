//! Text tool library file (`*.calibr-tools`): one `[tool N]` block per tool, keys in fixed order.

use std::collections::BTreeMap;

use crate::error::CamError;
use crate::tools::{ToolKind, ToolSpec};

/// Newest file format version this build reads and writes.
pub const TOOL_LIBRARY_FORMAT_VERSION: u32 = 1;

const KINDS: [(ToolKind, &str); 14] = [
    (ToolKind::FlatEndMill, "FlatEndMill"),
    (ToolKind::BallEndMill, "BallEndMill"),
    (ToolKind::BullNoseEndMill, "BullNoseEndMill"),
    (ToolKind::TwistDrill, "TwistDrill"),
    (ToolKind::LatheTurningInsert, "LatheTurningInsert"),
    (ToolKind::Tap, "Tap"),
    (ToolKind::ThreadMill, "ThreadMill"),
    (ToolKind::ChamferMill, "ChamferMill"),
    (ToolKind::SpotDrill, "SpotDrill"),
    (ToolKind::FaceMill, "FaceMill"),
    (ToolKind::Engraver, "Engraver"),
    (ToolKind::BoringBar, "BoringBar"),
    (ToolKind::GroovingInsert, "GroovingInsert"),
    (ToolKind::ThreadingInsert, "ThreadingInsert"),
];

const REQUIRED_KEYS: [&str; 10] = [
    "kind",
    "diameter_mm",
    "flute_length_mm",
    "corner_radius_mm",
    "shank_diameter_mm",
    "stickout_mm",
    "holder_diameter_mm",
    "rpm",
    "feed_mm_min",
    "plunge_mm_min",
];

const OPTIONAL_KEYS: [&str; 3] = ["point_angle_deg", "thread_pitch_mm", "insert_width_mm"];

/// A set of validated tools, sorted by id.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolLibrary {
    /// File format version.
    pub format_version: u32,
    /// Tools sorted by id; ids are unique.
    pub tools: Vec<ToolSpec>,
}

impl ToolLibrary {
    /// Builds a library from tools: validates each, rejects duplicate ids and sorts by id.
    pub fn new(mut tools: Vec<ToolSpec>) -> Result<Self, CamError> {
        for tool in &tools {
            tool.validate()?;
        }
        tools.sort_by_key(|tool| tool.id);
        if let Some(pair) = tools.windows(2).find(|pair| pair[0].id == pair[1].id) {
            return Err(CamError::InvalidParameter(format!(
                "tool library has tool id {} twice",
                pair[0].id
            )));
        }
        Ok(Self {
            format_version: TOOL_LIBRARY_FORMAT_VERSION,
            tools,
        })
    }

    /// Returns the tool with `id`.
    pub fn get(&self, id: u32) -> Option<&ToolSpec> {
        self.tools.iter().find(|tool| tool.id == id)
    }

    /// Writes the library as text. Tools are in id order and keys are in fixed order, so the
    /// same library always gives the same bytes.
    pub fn to_text(&self) -> String {
        let mut out = format!("format_version = {}\n", self.format_version);
        let mut sorted: Vec<&ToolSpec> = self.tools.iter().collect();
        sorted.sort_by_key(|tool| tool.id);
        for tool in sorted {
            out.push_str(&format!("\n[tool {}]\n", tool.id));
            out.push_str(&format!("kind = {}\n", kind_name(tool.kind)));
            out.push_str(&format!("diameter_mm = {}\n", tool.diameter_mm));
            out.push_str(&format!("flute_length_mm = {}\n", tool.flute_length_mm));
            out.push_str(&format!("corner_radius_mm = {}\n", tool.corner_radius_mm));
            out.push_str(&format!("shank_diameter_mm = {}\n", tool.shank_diameter_mm));
            out.push_str(&format!("stickout_mm = {}\n", tool.stickout_mm));
            out.push_str(&format!(
                "holder_diameter_mm = {}\n",
                tool.holder_diameter_mm
            ));
            out.push_str(&format!("rpm = {}\n", tool.rpm));
            out.push_str(&format!("feed_mm_min = {}\n", tool.feed_mm_min));
            out.push_str(&format!("plunge_mm_min = {}\n", tool.plunge_mm_min));
            for (key, value) in [
                ("point_angle_deg", tool.point_angle_deg),
                ("thread_pitch_mm", tool.thread_pitch_mm),
                ("insert_width_mm", tool.insert_width_mm),
            ] {
                if let Some(value) = value {
                    out.push_str(&format!("{key} = {value}\n"));
                }
            }
        }
        out
    }

    /// Reads a library from text. Every error names the line. An unknown tool kind, a newer
    /// format version, a repeated id or key, a missing key or an invalid tool is an error;
    /// no default tool is ever substituted.
    pub fn parse(text: &str) -> Result<Self, CamError> {
        let mut lines = text.lines().enumerate().map(|(idx, line)| (idx + 1, line));
        let version = read_version(&mut lines)?;
        let mut blocks: Vec<(usize, u32, BTreeMap<String, (usize, String)>)> = Vec::new();
        for (line_no, line) in lines {
            let line = line.trim_end();
            if line.is_empty() {
                continue;
            }
            if let Some(header) = line
                .strip_prefix("[tool ")
                .and_then(|r| r.strip_suffix(']'))
            {
                let id: u32 = header.trim().parse().map_err(|_| {
                    err(
                        line_no,
                        format!("tool id '{}' is not a whole number", header.trim()),
                    )
                })?;
                blocks.push((line_no, id, BTreeMap::new()));
                continue;
            }
            let Some((_, _, keys)) = blocks.last_mut() else {
                return Err(err(
                    line_no,
                    format!("text before the first [tool N] block: '{line}'"),
                ));
            };
            let Some((key, value)) = line.split_once(" = ") else {
                return Err(err(
                    line_no,
                    format!("expected 'key = value', found '{line}'"),
                ));
            };
            if !REQUIRED_KEYS.contains(&key) && !OPTIONAL_KEYS.contains(&key) {
                return Err(err(line_no, format!("unknown key '{key}'")));
            }
            if keys
                .insert(key.to_string(), (line_no, value.trim().to_string()))
                .is_some()
            {
                return Err(err(
                    line_no,
                    format!("key '{key}' appears twice in one tool"),
                ));
            }
        }
        let mut tools = Vec::with_capacity(blocks.len());
        for (line_no, id, keys) in blocks {
            tools.push(build_tool(line_no, id, &keys)?);
        }
        let mut library = Self::new(tools)?;
        library.format_version = version;
        Ok(library)
    }
}

fn err(line_no: usize, message: String) -> CamError {
    CamError::InvalidParameter(format!("tool library line {line_no}: {message}"))
}

fn kind_name(kind: ToolKind) -> &'static str {
    KINDS
        .iter()
        .find(|(candidate, _)| *candidate == kind)
        .map_or("Unknown", |(_, name)| name)
}

fn read_version<'a>(lines: &mut impl Iterator<Item = (usize, &'a str)>) -> Result<u32, CamError> {
    let Some((line_no, line)) = lines.find(|(_, line)| !line.trim().is_empty()) else {
        return Err(CamError::InvalidParameter(
            "tool library is empty; the first line must be 'format_version = 1'".to_string(),
        ));
    };
    let value = line
        .trim_end()
        .strip_prefix("format_version = ")
        .ok_or_else(|| {
            err(
                line_no,
                "the first line must be 'format_version = N'".to_string(),
            )
        })?;
    let version: u32 = value.trim().parse().map_err(|_| {
        err(
            line_no,
            format!("format_version '{}' is not a whole number", value.trim()),
        )
    })?;
    if version > TOOL_LIBRARY_FORMAT_VERSION {
        return Err(CamError::InvalidParameter(format!(
            "tool library file has format_version {version}, but this build reads up to {TOOL_LIBRARY_FORMAT_VERSION}"
        )));
    }
    if version == 0 {
        return Err(err(line_no, "format_version 0 is not valid".to_string()));
    }
    Ok(version)
}

fn number(keys: &BTreeMap<String, (usize, String)>, key: &str) -> Result<f64, CamError> {
    let (line_no, raw) = keys.get(key).ok_or_else(|| {
        CamError::InvalidParameter(format!("tool library: key '{key}' is missing"))
    })?;
    let value: f64 = raw
        .parse()
        .map_err(|_| err(*line_no, format!("'{raw}' is not a number for '{key}'")))?;
    if !value.is_finite() {
        return Err(err(*line_no, format!("'{key}' must be finite")));
    }
    Ok(value)
}

fn optional_number(
    keys: &BTreeMap<String, (usize, String)>,
    key: &str,
) -> Result<Option<f64>, CamError> {
    if keys.contains_key(key) {
        number(keys, key).map(Some)
    } else {
        Ok(None)
    }
}

fn build_tool(
    line_no: usize,
    id: u32,
    keys: &BTreeMap<String, (usize, String)>,
) -> Result<ToolSpec, CamError> {
    let context =
        |e: CamError| CamError::InvalidParameter(format!("tool {id} (line {line_no}): {e}"));
    let (kind_line, kind_text) = keys.get("kind").ok_or_else(|| {
        context(CamError::InvalidParameter(
            "key 'kind' is missing".to_string(),
        ))
    })?;
    let kind = KINDS
        .iter()
        .find(|(_, name)| name == kind_text)
        .map(|(kind, _)| *kind)
        .ok_or_else(|| {
            err(
                *kind_line,
                format!("unknown tool kind '{kind_text}' for tool {id}"),
            )
        })?;
    let tool = ToolSpec {
        id,
        kind,
        diameter_mm: number(keys, "diameter_mm").map_err(context)?,
        flute_length_mm: number(keys, "flute_length_mm").map_err(context)?,
        corner_radius_mm: number(keys, "corner_radius_mm").map_err(context)?,
        shank_diameter_mm: number(keys, "shank_diameter_mm").map_err(context)?,
        stickout_mm: number(keys, "stickout_mm").map_err(context)?,
        holder_diameter_mm: number(keys, "holder_diameter_mm").map_err(context)?,
        rpm: number(keys, "rpm").map_err(context)?,
        feed_mm_min: number(keys, "feed_mm_min").map_err(context)?,
        plunge_mm_min: number(keys, "plunge_mm_min").map_err(context)?,
        point_angle_deg: optional_number(keys, "point_angle_deg").map_err(context)?,
        thread_pitch_mm: optional_number(keys, "thread_pitch_mm").map_err(context)?,
        insert_width_mm: optional_number(keys, "insert_width_mm").map_err(context)?,
    };
    tool.validate().map_err(context)?;
    Ok(tool)
}

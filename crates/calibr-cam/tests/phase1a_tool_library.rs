//! Tool library text file tests for `calibr-cam`.

use calibr_cam::{CamError, TOOL_LIBRARY_FORMAT_VERSION, ToolKind, ToolLibrary, ToolSpec};

fn base(kind: ToolKind, id: u32) -> calibr_cam::ToolSpecBuilder {
    ToolSpec::builder(kind)
        .id(id)
        .diameter_mm(8.0)
        .flute_length_mm(20.0)
        .rpm(4_000.5)
        .feed_mm_min(400.0)
        .plunge_mm_min(150.0)
}

fn sample_tools() -> Result<Vec<ToolSpec>, CamError> {
    Ok(vec![
        base(ToolKind::FlatEndMill, 7).validate()?,
        base(ToolKind::Tap, 2).thread_pitch_mm(1.25).validate()?,
        base(ToolKind::SpotDrill, 5)
            .point_angle_deg(90.0)
            .validate()?,
        ToolSpec::flat_endmill(1, 6.0, 20.0, 10_000.0, 1_200.0, 300.0),
    ])
}

fn message(result: Result<ToolLibrary, CamError>) -> String {
    match result {
        Ok(_) => "ok".to_string(),
        Err(e) => e.to_string(),
    }
}

#[test]
fn tool_library_round_trips_text_byte_for_byte() -> Result<(), CamError> {
    let library = ToolLibrary::new(sample_tools()?)?;
    let text = library.to_text();
    let parsed = ToolLibrary::parse(&text)?;
    assert_eq!(parsed, library);
    assert_eq!(parsed.to_text(), text);
    assert!(text.starts_with("format_version = 1\n\n[tool 1]\n"));
    assert!(text.contains("rpm = 4000.5\n"));
    assert!(text.contains("thread_pitch_mm = 1.25\n"));
    assert!(!text.contains("insert_width_mm"));
    Ok(())
}

#[test]
fn tool_library_text_order_is_stable() -> Result<(), CamError> {
    let mut tools = sample_tools()?;
    let forward = ToolLibrary::new(tools.clone())?.to_text();
    tools.reverse();
    let backward = ToolLibrary::new(tools)?.to_text();
    assert_eq!(forward, backward);
    let ids: Vec<u32> = ToolLibrary::parse(&forward)?
        .tools
        .iter()
        .map(|t| t.id)
        .collect();
    assert_eq!(ids, vec![1, 2, 5, 7]);
    let first = forward
        .find("[tool 1]")
        .ok_or(CamError::PostProcess("x".into()))?;
    let last = forward
        .find("[tool 7]")
        .ok_or(CamError::PostProcess("x".into()))?;
    assert!(first < last);
    Ok(())
}

#[test]
fn tool_library_rejects_duplicate_ids() -> Result<(), CamError> {
    let tool = ToolSpec::flat_endmill(3, 6.0, 20.0, 10_000.0, 1_200.0, 300.0);
    assert!(ToolLibrary::new(vec![tool.clone(), tool]).is_err());
    let text = ToolLibrary::new(vec![ToolSpec::flat_endmill(
        3, 6.0, 20.0, 10_000.0, 1_200.0, 300.0,
    )])?
    .to_text();
    let block = text.split_once("\n[tool 3]").map_or("", |(_, rest)| rest);
    let doubled = format!("{text}\n[tool 3]{block}");
    let msg = message(ToolLibrary::parse(&doubled));
    assert!(msg.contains("tool id 3 twice"), "{msg}");
    Ok(())
}

#[test]
fn tool_library_rejects_unknown_kind_and_future_version() -> Result<(), CamError> {
    let text = ToolLibrary::new(sample_tools()?)?.to_text();
    let unknown = text.replace("kind = Tap", "kind = Reamer");
    let msg = message(ToolLibrary::parse(&unknown));
    assert!(
        msg.contains("unknown tool kind 'Reamer'") && msg.contains("tool 2"),
        "{msg}"
    );

    let future = text.replacen("format_version = 1", "format_version = 2", 1);
    let msg = message(ToolLibrary::parse(&future));
    assert!(
        msg.contains("format_version 2") && msg.contains("up to 1"),
        "{msg}"
    );
    assert_eq!(TOOL_LIBRARY_FORMAT_VERSION, 1);
    Ok(())
}

#[test]
fn tool_library_rejects_bad_files_without_defaulting() -> Result<(), CamError> {
    let text = ToolLibrary::new(sample_tools()?)?.to_text();
    assert!(ToolLibrary::parse("").is_err());
    assert!(ToolLibrary::parse("[tool 1]\n").is_err());
    assert!(ToolLibrary::parse(&text.replace("rpm = 4000.5\n", "")).is_err());
    assert!(ToolLibrary::parse(&text.replace("rpm = 4000.5", "rpm = fast")).is_err());
    assert!(ToolLibrary::parse(&text.replace("rpm = 4000.5", "rpm = NaN")).is_err());
    assert!(ToolLibrary::parse(&text.replace("diameter_mm = 8", "diameter_mm = -8")).is_err());
    assert!(ToolLibrary::parse(&text.replace("thread_pitch_mm = 1.25\n", "")).is_err());
    assert!(ToolLibrary::parse(&format!("{text}\nbogus = 1\n")).is_err());
    assert!(ToolLibrary::parse(&text.replace("[tool 2]", "[tool two]")).is_err());
    assert!(
        ToolLibrary::parse(&text.replacen(
            "flute_length_mm",
            "flute_length_mm = 1\nflute_length_mm",
            1
        ))
        .is_err()
    );
    Ok(())
}

#[test]
fn tool_library_get_finds_tool_by_id() -> Result<(), CamError> {
    let library = ToolLibrary::new(sample_tools()?)?;
    assert_eq!(library.get(5).map(|t| t.kind), Some(ToolKind::SpotDrill));
    assert!(library.get(99).is_none());
    Ok(())
}

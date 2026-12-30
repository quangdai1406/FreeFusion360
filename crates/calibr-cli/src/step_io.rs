//! STEP file support for the CLI: reads `.step`/`.stp` documents and writes STEP that keeps history.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use crate::commands::Command;
use crate::finish_cmd::FinishCommand;
use crate::forming_cmd::FormingCommand;
use calibr::features::{
    EvaluatorConfig, FeatureError, Opened, carry_retired_history, evaluate_document,
    export_geometry_only, open_step, save_step_file_with_copy, write_keeping_copy,
    write_plain_step_file,
};
use calibr::model::CstDocument;

use crate::commands::{CliError, read_and_parse, report_warnings};

/// True when `path` ends in `.step` or `.stp`, ignoring case.
pub(crate) fn is_step_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("step") || ext.eq_ignore_ascii_case("stp"))
}

/// Reads a STEP file as a document; a geometry-only file is reported on stderr and still opens.
pub(crate) fn read_step_document(path: &Path) -> Result<CstDocument, CliError> {
    match read_opened(path)? {
        Opened::History(doc) => Ok(doc),
        Opened::GeometryOnly { doc, reason } => {
            report_geometry_only(path, &reason);
            Ok(doc)
        }
    }
}

/// Returns the document saved in a STEP file's history, or `None` when the file has no usable history.
pub(crate) fn read_step_history(path: &Path) -> Result<Option<CstDocument>, CliError> {
    match read_opened(path)? {
        Opened::History(doc) => Ok(Some(doc)),
        Opened::GeometryOnly { reason, .. } => {
            report_geometry_only(path, &reason);
            Ok(None)
        }
    }
}

/// Saves `doc` to `path` as STEP with its history, printing any save warning; returns the bytes on disk.
pub(crate) fn write_step_document(path: &Path, doc: &CstDocument) -> Result<usize, CliError> {
    create_parent(path)?;
    if let Some(warning) = save_step_file_with_copy(path, doc)? {
        eprintln!("warning: `{}`: {warning}", path.display());
    }
    file_len(path)
}

/// Writes history-free STEP text to `path`, keeping a copy of any file there; writes nothing if Calibr cannot open and regenerate `text`, and `made` names it in that error.
pub(crate) fn write_step_text(path: &Path, text: &str, made: &str) -> Result<usize, CliError> {
    refuse_unimportable(text, made)?;
    create_parent(path)?;
    write_plain_step_file(path, text)?;
    Ok(text.len())
}

/// Refuses `text` when Calibr cannot open and regenerate it, naming it `made` in the error.
pub(crate) fn refuse_unimportable(text: &str, made: &str) -> Result<(), CliError> {
    regenerate(text).map_err(|err| {
        CliError::CheckFailed(format!(
            "nothing written: {made}, which Calibr cannot re-import from one STEP file: {err}"
        ))
    })
}

/// Opens `text` and evaluates it as `calibr regen` does.
fn regenerate(text: &str) -> Result<(), FeatureError> {
    let (Opened::History(doc) | Opened::GeometryOnly { doc, .. }) = open_step(text)?;
    evaluate_document(&doc, None, &BTreeMap::new(), &EvaluatorConfig::default())?;
    Ok(())
}

/// Writes geometry produced from the STEP text `raw`, carrying `raw`'s retired history into the output.
pub(crate) fn write_step_text_from(
    raw: &str,
    path: &Path,
    text: &str,
    made: &str,
) -> Result<usize, CliError> {
    let carried = carry_retired_history(raw, text)?;
    write_step_text(path, &carried, made)
}

/// True when `path` ends in `.calibr`, ignoring case.
pub(crate) fn is_calibr_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("calibr"))
}

/// Writes bytes to a `.step` or `.calibr` target, keeping a copy of any file it replaces when the bytes differ.
pub(crate) fn write_with_copy_bytes(path: &Path, bytes: &[u8]) -> Result<usize, CliError> {
    create_parent(path)?;
    write_keeping_copy(path, bytes)?;
    Ok(bytes.len())
}

/// Refuses a command whose output file is one of its input files, through any spelling or symlink.
pub(crate) fn refuse_output_is_input(command: &Command) -> Result<(), CliError> {
    let pairs: Vec<(&Path, &Path)> = match command {
        Command::Convert { input, output, .. }
        | Command::Heal { input, output, .. }
        | Command::Draw { input, output, .. }
        | Command::Cam { input, output, .. }
        | Command::Export { input, output, .. }
        | Command::Forming {
            command: FormingCommand::Tool { input, output, .. },
        } => vec![(input.as_path(), output.as_path())],
        Command::Finish {
            command: FinishCommand::Raster(args),
        } => vec![
            (args.input.as_path(), args.output.as_path()),
            (args.tools.as_path(), args.output.as_path()),
        ],
        Command::Fea {
            input,
            export_msh,
            export_inp,
            ..
        } => export_msh
            .iter()
            .chain(export_inp.iter())
            .map(|output| (input.as_path(), output.as_path()))
            .collect(),
        _ => Vec::new(),
    };
    for (input, output) in pairs {
        let creates_directory = matches!(command, Command::Export { .. } | Command::Forming { .. });
        if creates_directory && in_missing_directory(output) {
            continue;
        }
        if same_file(input, output)? {
            return Err(CliError::InvalidArgs(format!(
                "output `{}` is the input file",
                output.display()
            )));
        }
    }
    Ok(())
}

/// Writes the geometry of a `.step` or `.calibr` input to a STEP output with no history.
pub(crate) fn cmd_export(
    geometry_only: bool,
    input: &Path,
    output: &Path,
) -> Result<String, CliError> {
    if !geometry_only {
        return Err(CliError::InvalidArgs(
            "export needs --geometry-only; no other export is available".to_string(),
        ));
    }
    if !is_step_path(output) {
        return Err(CliError::InvalidArgs(format!(
            "output `{}` must end in .step or .stp",
            output.display()
        )));
    }
    refuse_output_is_input(&Command::Export {
        geometry_only,
        input: input.to_path_buf(),
        output: output.to_path_buf(),
    })?;
    let doc = read_and_parse(input)?;
    let name = output
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("Part");
    let (text, warnings) = export_geometry_only(&doc, name)?;
    report_warnings(&warnings);
    let bytes = write_step_text(output, &text, "export produced geometry")?;
    Ok(format!(
        "exported geometry {} -> {} (bytes_written={bytes})\n",
        input.display(),
        output.display()
    ))
}

/// True when `output` has no `..` and its directory does not exist yet, so it cannot be an existing file.
fn in_missing_directory(output: &Path) -> bool {
    !output.components().any(|part| part == Component::ParentDir)
        && output.parent().is_some_and(|parent| {
            !parent.as_os_str().is_empty()
                && fs::symlink_metadata(parent).is_err_and(|err| err.kind() == ErrorKind::NotFound)
        })
}

fn same_file(input: &Path, output: &Path) -> Result<bool, CliError> {
    if let Ok(output_meta) = fs::metadata(output) {
        let input_meta = fs::metadata(input).map_err(|source| CliError::Io {
            path: input.display().to_string(),
            source,
        })?;
        if same_inode(&input_meta, &output_meta) {
            return Ok(true);
        }
    }
    let input_path = canonical(input)?;
    let output_path = match fs::symlink_metadata(output) {
        Ok(_) => canonical(output)?,
        Err(err) if err.kind() == ErrorKind::NotFound => {
            let parent = output
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let name = output.file_name().ok_or_else(|| {
                CliError::InvalidArgs(format!("output `{}` has no file name", output.display()))
            })?;
            canonical(parent)?.join(name)
        }
        Err(source) => {
            return Err(CliError::Io {
                path: output.display().to_string(),
                source,
            });
        }
    };
    Ok(input_path == output_path)
}

#[cfg(unix)]
fn same_inode(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    a.dev() == b.dev() && a.ino() == b.ino()
}

#[cfg(not(unix))]
fn same_inode(_: &fs::Metadata, _: &fs::Metadata) -> bool {
    false
}

fn canonical(path: &Path) -> Result<PathBuf, CliError> {
    fs::canonicalize(path).map_err(|source| CliError::Io {
        path: path.display().to_string(),
        source,
    })
}

fn read_opened(path: &Path) -> Result<Opened, CliError> {
    let text = fs::read_to_string(path).map_err(|source| CliError::Io {
        path: path.display().to_string(),
        source,
    })?;
    Ok(open_step(&text)?)
}

fn report_geometry_only(path: &Path, reason: &str) {
    eprintln!(
        "note: `{}` opened as geometry only: {reason}",
        path.display()
    );
}

fn create_parent(path: &Path) -> Result<(), CliError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|source| CliError::Io {
            path: parent.display().to_string(),
            source,
        })?;
    }
    Ok(())
}

fn file_len(path: &Path) -> Result<usize, CliError> {
    let len = fs::metadata(path)
        .map_err(|source| CliError::Io {
            path: path.display().to_string(),
            source,
        })?
        .len();
    Ok(usize::try_from(len).unwrap_or(usize::MAX))
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;
    use std::path::{Path, PathBuf};

    use calibr::features::{Opened, open_step, save_step_file};
    use calibr::model::CstDocument;

    use super::{cmd_export, read_step_history};
    use clap::Parser;

    use crate::commands::{
        Cli, CliLod, CliUnit, cmd_check, cmd_convert, cmd_heal, cmd_new, cmd_regen, dispatch,
        read_and_parse,
    };

    const CUBE_CALIBR: &str = concat!(
        "calibr 1\n",
        "units in\n",
        "lifecycle in_work\n",
        "param size = 1 in\n",
        "body 1 \"Cube\"\n",
        "feature 1 box \"Base\" body=1 {\n",
        "    width = size\n",
        "    depth = size\n",
        "    height = size\n",
        "}\n"
    );

    struct TempDirGuard(PathBuf);

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn make_temp_dir(tag: &str) -> Result<TempDirGuard, Box<dyn Error>> {
        let dir =
            std::env::temp_dir().join(format!("calibr_step_io_{}_{}", tag, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir)?;
        Ok(TempDirGuard(dir))
    }

    fn write_cube_step(dir: &Path) -> Result<PathBuf, Box<dyn Error>> {
        let step = dir.join("cube.step");
        save_step_file(&step, &CstDocument::parse(CUBE_CALIBR)?)?;
        Ok(step)
    }

    fn has_history(path: &Path) -> Result<bool, Box<dyn Error>> {
        let text = fs::read_to_string(path)?;
        Ok(matches!(open_step(&text)?, Opened::History(_)))
    }

    fn volume_mm3(path: &Path) -> Result<f64, Box<dyn Error>> {
        let json = cmd_regen(path, None, Some(1), true)?;
        let value: serde_json::Value = serde_json::from_str(&json)?;
        Ok(value["bodies"][0]["volume_mm3"]
            .as_f64()
            .ok_or("missing volume_mm3")?)
    }

    fn kept_copy(dir: &Path, target: &Path, original: &str) -> Result<bool, Box<dyn Error>> {
        Ok(fs::read_dir(dir)?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|candidate| candidate != target)
            .any(|candidate| fs::read_to_string(&candidate).is_ok_and(|text| text == original)))
    }

    #[test]
    fn check_accepts_a_step_file() -> Result<(), Box<dyn Error>> {
        let guard = make_temp_dir("check")?;
        let step = write_cube_step(&guard.0)?;
        let json = cmd_check(&step, None, true)?;
        let value: serde_json::Value = serde_json::from_str(&json)?;
        assert_eq!(value["passed"], serde_json::json!(true));
        Ok(())
    }

    #[test]
    fn new_writes_a_step_file() -> Result<(), Box<dyn Error>> {
        let guard = make_temp_dir("new")?;
        let path = guard.0.join("block.step");
        cmd_new(&path, CliUnit::Mm, "Block")?;
        let text = fs::read_to_string(&path)?;
        assert!(text.starts_with("ISO-10303-21;"));
        Ok(())
    }

    #[test]
    fn new_over_a_user_step_file_keeps_a_backup() -> Result<(), Box<dyn Error>> {
        let guard = make_temp_dir("backup")?;
        let path = guard.0.join("user.step");
        let original = "ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\nENDSEC;\nEND-ISO-10303-21;\n";
        fs::write(&path, original)?;
        cmd_new(&path, CliUnit::Mm, "Block")?;
        let kept = fs::read_dir(&guard.0)?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|candidate| *candidate != path)
            .any(|candidate| fs::read_to_string(&candidate).is_ok_and(|text| text == original));
        assert!(kept);
        Ok(())
    }

    #[test]
    fn inch_step_keeps_its_size() -> Result<(), Box<dyn Error>> {
        let guard = make_temp_dir("inch")?;
        let step = write_cube_step(&guard.0)?;
        let volume = volume_mm3(&step)?;
        assert!((volume - 16387.064).abs() < 1e-3, "volume {volume}");
        let again = guard.0.join("cube_again.step");
        save_step_file(&again, &read_and_parse(&step)?)?;
        let volume_again = volume_mm3(&again)?;
        assert!(
            (volume_again - 16387.064).abs() < 1e-3,
            "volume {volume_again}"
        );
        Ok(())
    }

    #[test]
    fn heal_and_convert_keep_history() -> Result<(), Box<dyn Error>> {
        let guard = make_temp_dir("history")?;
        let calibr = guard.0.join("cube.calibr");
        fs::write(&calibr, CUBE_CALIBR)?;
        let converted = guard.0.join("converted.step");
        cmd_convert(&calibr, &converted, None, CliLod::Fine, None, None, true)?;
        assert!(has_history(&converted)?);
        let healed = guard.0.join("healed.step");
        cmd_heal(&converted, &healed, None, true)?;
        assert!(has_history(&healed)?);
        let restepped = guard.0.join("restepped.step");
        cmd_convert(&converted, &restepped, None, CliLod::Fine, None, None, true)?;
        assert!(has_history(&restepped)?);
        Ok(())
    }

    #[test]
    fn export_geometry_only_has_no_history() -> Result<(), Box<dyn Error>> {
        let guard = make_temp_dir("export")?;
        let step = write_cube_step(&guard.0)?;
        let out = guard.0.join("plain.step");
        cmd_export(true, &step, &out)?;
        let text = fs::read_to_string(&out)?;
        assert!(text.starts_with("ISO-10303-21;"));
        assert!(!text.contains("CALIBR1"));
        assert!(matches!(open_step(&text)?, Opened::GeometryOnly { .. }));
        assert!((volume_mm3(&out)? - 16387.064).abs() < 1e-3);
        Ok(())
    }

    #[test]
    fn export_geometry_only_has_no_history_to_keep() -> Result<(), Box<dyn Error>> {
        let guard = make_temp_dir("export_plain")?;
        let step = write_cube_step(&guard.0)?;
        let out = guard.0.join("plain.step");
        cmd_export(true, &step, &out)?;
        assert!(read_step_history(&out)?.is_none());
        Ok(())
    }

    #[test]
    fn export_requires_the_geometry_only_flag() -> Result<(), Box<dyn Error>> {
        let guard = make_temp_dir("export_flag")?;
        let step = write_cube_step(&guard.0)?;
        let out = guard.0.join("plain.step");
        assert!(cmd_export(false, &step, &out).is_err());
        assert!(!out.exists());
        Ok(())
    }

    #[test]
    fn export_refuses_a_non_step_output() -> Result<(), Box<dyn Error>> {
        let guard = make_temp_dir("export_ext")?;
        let step = write_cube_step(&guard.0)?;
        let out = guard.0.join("plain.calibr");
        assert!(cmd_export(true, &step, &out).is_err());
        assert!(!out.exists());
        Ok(())
    }

    #[test]
    fn export_refuses_an_output_that_is_the_input() -> Result<(), Box<dyn Error>> {
        let guard = make_temp_dir("export_same")?;
        let step = write_cube_step(&guard.0)?;
        let original = fs::read(&step)?;
        assert!(cmd_export(true, &step, &step).is_err());
        let respelled = guard.0.join(".").join("cube.step");
        assert!(cmd_export(true, &step, &respelled).is_err());
        #[cfg(unix)]
        {
            let link = guard.0.join("link.step");
            std::os::unix::fs::symlink(&step, &link)?;
            assert!(cmd_export(true, &step, &link).is_err());
        }
        assert_eq!(fs::read(&step)?, original);
        Ok(())
    }

    #[test]
    fn export_fails_when_nothing_evaluates() -> Result<(), Box<dyn Error>> {
        let guard = make_temp_dir("export_empty")?;
        let calibr = guard.0.join("empty.calibr");
        fs::write(&calibr, "calibr 1\nunits mm\nlifecycle in_work\n")?;
        let out = guard.0.join("empty.step");
        assert!(cmd_export(true, &calibr, &out).is_err());
        assert!(!out.exists());
        Ok(())
    }

    #[test]
    fn convert_mesh_over_a_user_step_keeps_a_copy() -> Result<(), Box<dyn Error>> {
        let guard = make_temp_dir("mesh_copy")?;
        let step = write_cube_step(&guard.0)?;
        let stl = guard.0.join("cube.stl");
        cmd_convert(&step, &stl, None, CliLod::Fine, None, None, true)?;
        let user = guard.0.join("user.step");
        let original = "ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\nENDSEC;\nEND-ISO-10303-21;\n";
        fs::write(&user, original)?;
        cmd_convert(&stl, &user, None, CliLod::Fine, None, None, true)?;
        assert!(kept_copy(&guard.0, &user, original)?);
        Ok(())
    }

    #[test]
    fn new_over_a_calibr_step_keeps_a_copy() -> Result<(), Box<dyn Error>> {
        let guard = make_temp_dir("new_copy")?;
        let step = write_cube_step(&guard.0)?;
        let before = fs::read_to_string(&step)?;
        cmd_new(&step, CliUnit::Mm, "Block")?;
        assert!(kept_copy(&guard.0, &step, &before)?);
        Ok(())
    }

    #[test]
    fn convert_calibr_over_a_calibr_step_keeps_a_copy() -> Result<(), Box<dyn Error>> {
        let guard = make_temp_dir("calibr_copy")?;
        let target = write_cube_step(&guard.0)?;
        let before = fs::read_to_string(&target)?;
        let other = guard.0.join("other.calibr");
        fs::write(
            &other,
            CUBE_CALIBR.replace("param size = 1 in", "param size = 2 in"),
        )?;
        cmd_convert(&other, &target, None, CliLod::Fine, None, None, true)?;
        assert!(kept_copy(&guard.0, &target, &before)?);
        Ok(())
    }

    #[test]
    fn damaged_history_keeps_retired_history_in_heal_and_convert() -> Result<(), Box<dyn Error>> {
        let guard = make_temp_dir("retired")?;
        let step = write_cube_step(&guard.0)?;
        let damaged_text = fs::read_to_string(&step)?.replacen("/* CALIBR1 ", "/* CALIBR1 0", 1);
        let damaged = guard.0.join("damaged.step");
        fs::write(&damaged, damaged_text)?;
        let healed = guard.0.join("healed.step");
        cmd_heal(&damaged, &healed, None, true)?;
        let converted = guard.0.join("converted.step");
        cmd_convert(&damaged, &converted, None, CliLod::Fine, None, None, true)?;
        for out in [&healed, &converted] {
            let text = fs::read_to_string(out)?;
            assert!(text.contains("CALIBR1-OLD"));
            assert!(!text.contains("/* CALIBR1 "));
        }
        Ok(())
    }

    #[test]
    fn convert_step_to_calibr_writes_a_document() -> Result<(), Box<dyn Error>> {
        let guard = make_temp_dir("step_to_calibr")?;
        let step = write_cube_step(&guard.0)?;
        let out = guard.0.join("back.calibr");
        cmd_convert(&step, &out, None, CliLod::Fine, None, None, true)?;
        assert!((volume_mm3(&out)? - 16387.064).abs() < 1e-3);
        Ok(())
    }

    #[test]
    fn commands_refuse_an_output_that_is_the_input() -> Result<(), Box<dyn Error>> {
        let guard = make_temp_dir("refuse_same")?;
        let step = write_cube_step(&guard.0)?;
        let original = fs::read(&step)?;
        let path = step.display().to_string();
        assert!(dispatch(Cli::try_parse_from(["calibr", "convert", &path, &path])?).is_err());
        assert!(dispatch(Cli::try_parse_from(["calibr", "heal", &path, &path])?).is_err());
        assert!(
            dispatch(Cli::try_parse_from([
                "calibr",
                "export",
                "--geometry-only",
                &path,
                &path
            ])?)
            .is_err()
        );
        assert_eq!(fs::read(&step)?, original);
        Ok(())
    }

    #[test]
    fn new_over_a_calibr_file_keeps_a_copy() -> Result<(), Box<dyn Error>> {
        let guard = make_temp_dir("calibr_new_copy")?;
        let path = guard.0.join("mine.calibr");
        cmd_new(&path, CliUnit::Mm, "First")?;
        let before = fs::read_to_string(&path)?;
        cmd_new(&path, CliUnit::Mm, "Second")?;
        assert!(kept_copy(&guard.0, &path, &before)?);
        Ok(())
    }

    #[test]
    fn convert_step_over_a_calibr_file_keeps_a_copy() -> Result<(), Box<dyn Error>> {
        let guard = make_temp_dir("calibr_convert_copy")?;
        let step = write_cube_step(&guard.0)?;
        let existing = guard.0.join("existing.calibr");
        fs::write(
            &existing,
            CUBE_CALIBR.replace("param size = 1 in", "param size = 3 in"),
        )?;
        let before = fs::read_to_string(&existing)?;
        cmd_convert(&step, &existing, None, CliLod::Fine, None, None, true)?;
        assert!(kept_copy(&guard.0, &existing, &before)?);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn commands_refuse_an_output_that_is_a_hard_link_of_the_input() -> Result<(), Box<dyn Error>> {
        let guard = make_temp_dir("hard_link")?;
        let step = write_cube_step(&guard.0)?;
        let original = fs::read(&step)?;
        let link = guard.0.join("hard.nc");
        fs::hard_link(&step, &link)?;
        let input = step.display().to_string();
        let output = link.display().to_string();
        assert!(
            dispatch(Cli::try_parse_from([
                "calibr", "cam", &input, "-o", &output
            ])?)
            .is_err()
        );
        assert_eq!(fs::read(&step)?, original);
        Ok(())
    }
}

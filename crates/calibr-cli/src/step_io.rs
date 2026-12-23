//! STEP file support for the CLI: reads `.step`/`.stp` documents and writes STEP that keeps history.

use std::fs;
use std::path::Path;

use calibr::features::{Opened, open_step, save_step_file, write_plain_step_file};
use calibr::model::CstDocument;

use crate::commands::CliError;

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
    if let Some(warning) = save_step_file(path, doc)? {
        eprintln!("warning: `{}`: {warning}", path.display());
    }
    file_len(path)
}

/// Writes STEP text that has no history to `path`, keeping a copy of any file already there.
pub(crate) fn write_step_text(path: &Path, text: &str) -> Result<usize, CliError> {
    create_parent(path)?;
    write_plain_step_file(path, text)?;
    Ok(text.len())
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

    use crate::commands::{
        CliLod, CliUnit, cmd_check, cmd_convert, cmd_heal, cmd_new, cmd_regen, read_and_parse,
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
}

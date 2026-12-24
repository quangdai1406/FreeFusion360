//! CAM must not mesh a solid anywhere but in the checked function.

use std::path::Path;

fn visit(dir: &Path, found: &mut Vec<(String, usize)>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            visit(&path, found)?;
            continue;
        }
        let text = std::fs::read_to_string(&path)?;
        let calls = text.matches("tessellate_").count() + text.matches("from_cadr_mesh").count();
        if calls > 0 {
            let name = path.file_name().unwrap_or_default();
            found.push((name.to_string_lossy().into_owned(), calls));
        }
    }
    Ok(())
}

#[test]
fn only_the_checked_function_tessellates() -> std::io::Result<()> {
    let mut found = Vec::new();
    visit(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut found,
    )?;
    assert_eq!(found, [("mesh_check.rs".to_owned(), 2)]);
    Ok(())
}

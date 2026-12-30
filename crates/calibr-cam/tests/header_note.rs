//! A header note is one comment line that adds no code word.

use calibr_cam::{CamError, PostDialect, add_header_note, validate_gcode};

#[test]
fn a_hostile_note_stays_one_comment_line() -> Result<(), CamError> {
    let note = "NOT CHECKED: A (B) ; % G00 X1\nM30";
    for dialect in [
        PostDialect::Fanuc,
        PostDialect::Haas,
        PostDialect::Siemens,
        PostDialect::Grbl,
        PostDialect::LinuxCnc,
    ] {
        for body in ["%\nG21\nM30\n%\n", "G21\nM30\n"] {
            let marked = add_header_note(body, dialect, note);
            let line = marked
                .lines()
                .find(|line| line.contains("NOT CHECKED"))
                .unwrap_or_default();
            let wrapped = match dialect {
                PostDialect::Siemens => line.starts_with("; "),
                _ => line.starts_with('(') && line.ends_with(')') && line.matches('(').count() == 1,
            };
            assert!(wrapped, "{dialect:?}: {line}");
            assert_eq!(marked.lines().count(), body.lines().count() + 1);
            assert_eq!(marked.starts_with('%'), body.starts_with('%'));
            let (before, after) = (validate_gcode(body)?, validate_gcode(&marked)?);
            assert_eq!(before.g_codes, after.g_codes, "{dialect:?}");
            assert_eq!(before.m_codes, after.m_codes, "{dialect:?}");
        }
    }
    Ok(())
}

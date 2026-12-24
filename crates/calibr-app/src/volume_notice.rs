//! Text shown beside a kernel volume or mass that the mesh cross-check flagged.

use calibr::features::VolumeWarning;

/// Extra readout rows for a flagged value: mesh volume, mesh mass and the warning itself.
pub(crate) fn warning_rows(
    warning: Option<&VolumeWarning>,
    volume: impl Fn(f64) -> String,
    mass: impl Fn(f64) -> String,
) -> Vec<(&'static str, String)> {
    let Some(warning) = warning else {
        return Vec::new();
    };
    let mesh_volume = warning.mesh_volume_mm3.map(|v| ("Mesh volume", volume(v)));
    let mesh_mass = warning.mesh_mass_kg.map(|m| ("Mesh mass", mass(m)));
    mesh_volume
        .into_iter()
        .chain(mesh_mass)
        .chain([("Warning", warning.message())])
        .collect()
}

/// Suffix for a one-line readout, empty when there is no warning.
pub(crate) fn suffix(
    warning: Option<&VolumeWarning>,
    mesh: impl Fn(&VolumeWarning) -> Option<String>,
) -> String {
    warning.map_or_else(String::new, |w| {
        let mesh = mesh(w).map_or_else(String::new, |m| format!(" ({m})"));
        format!(" · {}{mesh}", w.label)
    })
}

/// Mesh mass of a flagged value in kilograms, for [`suffix`].
pub(crate) fn mesh_mass_note(warning: &VolumeWarning) -> Option<String> {
    warning.mesh_mass_kg.map(|m| format!("mesh {m:.3}"))
}

/// Name of a kernel row, saying so when a mesh value is shown beside it.
pub(crate) fn kernel_label(
    warning: Option<&VolumeWarning>,
    plain: &'static str,
    flagged: &'static str,
) -> &'static str {
    if warning.is_some_and(|w| w.mesh_volume_mm3.is_some()) {
        flagged
    } else {
        plain
    }
}

#[cfg(test)]
mod tests {
    use calibr::features::VolumeCheck;

    use super::*;

    #[test]
    fn rows_and_labels_change_only_for_flagged_values() {
        let fmt = |v: f64| format!("{v:.0}");
        let good = VolumeCheck::from_volumes(100.0, 1.0, Some(100.0)).warning();
        assert!(warning_rows(good.as_ref(), fmt, fmt).is_empty());
        assert_eq!(suffix(good.as_ref(), |_| None), "");
        assert_eq!(kernel_label(good.as_ref(), "Volume", "K"), "Volume");

        let bad = VolumeCheck::from_volumes(100.0, 1.0, Some(300.0)).warning();
        let rows = warning_rows(bad.as_ref(), fmt, fmt);
        assert_eq!(rows[0], ("Mesh volume", "300".to_owned()));
        assert_eq!(rows[1], ("Mesh mass", "3".to_owned()));
        assert!(
            rows[2]
                .1
                .starts_with("volume not reliable: kernel and mesh")
        );
        assert_eq!(kernel_label(bad.as_ref(), "Volume", "K"), "K");

        let open = VolumeCheck::from_volumes(100.0, 1.0, None).warning();
        let rows = warning_rows(open.as_ref(), fmt, fmt);
        assert_eq!(rows, vec![("Warning", "volume not checked".to_owned())]);
    }
}

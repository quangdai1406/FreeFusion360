use calibr::features::{NOT_RELIABLE, VolumeStatus};
use calibr::model::CstDocument;

use crate::error::AppError;
use crate::state::{InspectorPanel, StudioState};

const SHELLED: &str = "calibr 1\nunits mm\nlifecycle in_work\nbody 1 \"B1\"\nfeature 1 cylinder \"F1\" body=1 {\n    radius = 5 mm\n    height = 10 mm\n}\nfeature 2 shell \"F2\" body=1 deps=1 {\n    thickness = 1 mm\n}\n";

fn shelled_state() -> Result<StudioState, AppError> {
    let mut state = StudioState::default();
    let doc = CstDocument::parse(SHELLED).map_err(|e| AppError::Render(e.to_string()))?;
    state.set_cst_document(doc);
    Ok(state)
}

#[test]
fn shelled_part_warns_in_measure_label_bom_and_diff() -> Result<(), AppError> {
    let mut state = shelled_state()?;
    let check = state.active_measure_volume_check();
    assert_eq!(check.map(|c| c.status), Some(VolumeStatus::NotReliable));
    assert!(state.live_mass_props_label().contains(NOT_RELIABLE));

    let bom = state.refresh_assembly_bom()?;
    assert!(bom.volume_warning.is_some());
    assert!(bom.lines.iter().any(|l| l.volume_warning.is_some()));
    assert!(
        state
            .toast
            .as_ref()
            .is_some_and(|t| t.1.contains(NOT_RELIABLE))
    );

    state.open_cst_diff_inspector();
    assert!(matches!(
        state.inspector,
        InspectorPanel::CstDiff {
            volume_warning: Some(_),
            ..
        }
    ));
    Ok(())
}

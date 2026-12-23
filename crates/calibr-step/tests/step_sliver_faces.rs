//! Real faces must survive sliver removal.

use calibr_step::{StepImportConfig, import_step};

#[test]
fn a_tube_with_no_seam_edges_keeps_all_its_faces() -> Result<(), Box<dyn std::error::Error>> {
    let text = include_str!("fixtures/seamless_tube.step");
    let document = import_step(text, &StepImportConfig::default())?;
    assert_eq!(document.report.removed_slivers, 0, "{:?}", document.report);
    assert_eq!(document.model.faces.len(), 4);
    assert_eq!(document.bodies.len(), 1);
    Ok(())
}

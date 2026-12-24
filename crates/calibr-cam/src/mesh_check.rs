//! The only place CAM turns a B-Rep solid into a mesh, and the check that the two match.

use cadr::brep::{
    BrepError, BrepModel, SolidId, TessellatedMesh, TessellationLod, tessellate_solid,
};
use calibr_model::{VolumeStatus, closed_triangle_volume, compare_volumes};

use crate::error::CamError;

/// Tessellates `solid` and refuses a mesh that is open or does not match the kernel volume.
pub(crate) fn checked_solid_mesh(
    model: &BrepModel,
    solid: SolidId,
    lod: TessellationLod,
) -> Result<TessellatedMesh, CamError> {
    let mesh = tessellate_solid(model, solid, lod)?;
    let kernel = model.mass_properties(solid, 1.0).map(|mass| mass.volume);
    check_mesh_volume(kernel, &mesh.welded_positions, &mesh.welded_triangles)?;
    Ok(mesh)
}

fn check_mesh_volume(
    kernel_mm3: Result<f64, BrepError>,
    positions: &[[f64; 3]],
    triangles: &[[usize; 3]],
) -> Result<(), CamError> {
    let refuse = |why: String| {
        Err(CamError::MeshMismatch(format!(
            "the part's mesh does not match its solid, so CAM is refused: {why}"
        )))
    };
    let Some(mesh) = closed_triangle_volume(positions, triangles) else {
        return refuse("the mesh is open".to_owned());
    };
    let kernel = match kernel_mm3 {
        Ok(kernel) => kernel,
        Err(err) => return refuse(format!("the solid's volume cannot be computed ({err})")),
    };
    match compare_volumes(kernel, Some(mesh)) {
        VolumeStatus::Reliable => Ok(()),
        VolumeStatus::NotReliable => refuse(format!(
            "solid volume {kernel:.3} mm^3 and mesh volume {mesh:.3} mm^3 differ by {:.2} %",
            (kernel - mesh).abs() / kernel * 100.0
        )),
        VolumeStatus::NotChecked => refuse(format!(
            "solid volume {kernel:.3} mm^3 and mesh volume {mesh:.3} mm^3 cannot be compared"
        )),
    }
}

#[cfg(test)]
mod tests;

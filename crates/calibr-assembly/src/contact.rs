//! First contact between two moving triangle meshes by conservative advancement.

use cadr::brep::TessellatedMesh;

use crate::error::AssemblyError;
use crate::interference::{
    WorldTriMesh, any_shell_inside, min_mesh_distance, transform_tessellated_mesh,
};
use crate::math::{add3, cross3, dot3, norm3, scale3};
use crate::scene::Se3;

/// Largest mesh gap in mm that can count as touching; under half of it always counts.
pub const CONTACT_TOLERANCE_MM: f64 = 0.01;

const MAX_FRAME_ROTATION_RAD: f64 = 1.6;
const MIN_DISTANCE_CHECKS: usize = 100;
const MAX_DISTANCE_CHECKS: usize = 20_000;
const MAX_TRIANGLE_VISITS: usize = 50_000_000;

/// Outcome of [`first_mesh_contact`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MeshContact {
    /// The gap stays open over the whole motion.
    Clear,
    /// The meshes touch or overlap in the first pose, or one lies inside the other.
    AtStart,
    /// The meshes touch after pose `frame`.
    After {
        /// Index of the last pose with a gap.
        frame: usize,
        /// Position of the contact between `frame` and the next pose (`0..=1`).
        fraction: f64,
    },
}

/// Finds the first contact of `mesh_a`, moved through `poses`, with the resting `mesh_b`.
///
/// Each pose maps `mesh_a` into the frame of `mesh_b`. Between poses the motion is one screw motion.
///
/// # Errors
///
/// Returns [`AssemblyError`] for an empty or non-finite mesh, a turn above 1.6 rad between two
/// poses, or a motion that the distance check limit cannot decide.
pub fn first_mesh_contact(
    mesh_a: &TessellatedMesh,
    mesh_b: &TessellatedMesh,
    poses: &[Se3],
) -> Result<MeshContact, AssemblyError> {
    for mesh in [mesh_a, mesh_b] {
        if mesh.welded_positions.is_empty() || mesh.welded_triangles.is_empty() {
            return Err(invalid("a contact body has no mesh"));
        }
        if !mesh
            .welded_positions
            .iter()
            .flatten()
            .all(|c| c.is_finite())
        {
            return Err(invalid("a contact body has a non-finite mesh"));
        }
    }
    let Some(first) = poses.first() else {
        return Err(invalid("contact check has no poses"));
    };
    let fixed = transform_tessellated_mesh(mesh_b, &Se3::identity());
    let start = transform_tessellated_mesh(mesh_a, first);
    let gap = mesh_gap(&start, &fixed)?;
    if gap <= CONTACT_TOLERANCE_MM
        || any_shell_inside(&start, &fixed)
        || any_shell_inside(&fixed, &start)
    {
        return Ok(MeshContact::AtStart);
    }
    let triangles = mesh_a.welded_triangles.len() + mesh_b.welded_triangles.len();
    let max_checks =
        (MAX_TRIANGLE_VISITS / triangles).clamp(MIN_DISTANCE_CHECKS, MAX_DISTANCE_CHECKS);
    let mut checks = 0_usize;
    let mut free_travel = gap - 0.5 * CONTACT_TOLERANCE_MM;
    for (frame, pair) in poses.windows(2).enumerate() {
        let twist = twist_between(&pair[0], &pair[1])?;
        let travel = mesh_a
            .welded_positions
            .iter()
            .map(|&p| {
                let q = pair[0].apply_point(p);
                norm3(add3(cross3(twist.0, q), twist.1))
            })
            .fold(0.0, f64::max);
        let mut fraction = 0.0_f64;
        loop {
            let remaining = travel * (1.0 - fraction);
            if remaining <= free_travel {
                free_travel -= remaining;
                break;
            }
            if checks >= max_checks {
                return Err(invalid(&format!(
                    "contact not decided after {max_checks} distance checks: the bodies move \
                     close together for too long"
                )));
            }
            checks += 1;
            fraction = (fraction + free_travel / travel).min(1.0);
            let w = scale3(twist.0, fraction);
            let v = scale3(twist.1, fraction);
            let pose = Se3::exp_twist([w[0], w[1], w[2], v[0], v[1], v[2]])?.compose(&pair[0]);
            let gap = mesh_gap(&transform_tessellated_mesh(mesh_a, &pose), &fixed)?;
            if gap <= CONTACT_TOLERANCE_MM {
                return Ok(MeshContact::After { frame, fraction });
            }
            free_travel = gap - 0.5 * CONTACT_TOLERANCE_MM;
        }
    }
    Ok(MeshContact::Clear)
}

fn invalid(message: &str) -> AssemblyError {
    AssemblyError::InvalidParameter(message.to_owned())
}

fn mesh_gap(a: &WorldTriMesh, b: &WorldTriMesh) -> Result<f64, AssemblyError> {
    let gap = min_mesh_distance(a, b, f64::INFINITY);
    if gap.is_finite() {
        Ok(gap)
    } else {
        Err(invalid(
            "the distance between two contact bodies is unknown",
        ))
    }
}

fn twist_between(from: &Se3, to: &Se3) -> Result<([f64; 3], [f64; 3]), AssemblyError> {
    let step = to.compose(&from.inverse());
    let r = &step.rot;
    let half_vee = [
        0.5 * (r[2][1] - r[1][2]),
        0.5 * (r[0][2] - r[2][0]),
        0.5 * (r[1][0] - r[0][1]),
    ];
    let sin = norm3(half_vee);
    let cos = 0.5 * (r[0][0] + r[1][1] + r[2][2] - 1.0);
    let angle = sin.atan2(cos);
    if !angle.is_finite() || !step.trans.iter().all(|c| c.is_finite()) {
        return Err(invalid("contact check has a non-finite pose"));
    }
    if angle > MAX_FRAME_ROTATION_RAD {
        return Err(invalid(&format!(
            "the bodies turn {angle:.2} rad against each other in one time step; use a smaller time step"
        )));
    }
    let w = if sin > 1.0e-12 {
        scale3(half_vee, angle / sin)
    } else {
        half_vee
    };
    let angle_sq = dot3(w, w);
    let c = if angle < 1.0e-3 {
        1.0 / 12.0 + angle_sq / 720.0
    } else {
        (1.0 - 0.5 * angle * (0.5 * angle).cos() / (0.5 * angle).sin()) / angle_sq
    };
    let t = step.trans;
    let wt = cross3(w, t);
    let v = add3(add3(t, scale3(wt, -0.5)), scale3(cross3(w, wt), c));
    Ok((w, v))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn mesh(positions: Vec<[f64; 3]>, triangles: Vec<[usize; 3]>) -> TessellatedMesh {
        TessellatedMesh {
            welded_positions: positions,
            welded_triangles: triangles,
            face_normals: Vec::new(),
            triangle_faces: Vec::new(),
            edges: Vec::new(),
            vertices: BTreeMap::new(),
        }
    }

    fn cuboid(min: [f64; 3], max: [f64; 3]) -> TessellatedMesh {
        let world = crate::interference::build_world_box_mesh((min, max), &Se3::identity());
        mesh(world.positions, world.triangles)
    }

    fn turn_about(pivot: [f64; 3], angle: f64) -> Result<Se3, AssemblyError> {
        let turn = Se3::rotation_axis_angle([0.0, 0.0, 1.0], angle)?;
        Ok(Se3::translation(pivot)
            .compose(&turn)
            .compose(&Se3::translation(scale3(pivot, -1.0))))
    }

    #[test]
    fn thin_wall_between_two_poses_is_found() -> Result<(), AssemblyError> {
        let ball = cuboid([0.0; 3], [1.0; 3]);
        let wall = cuboid([50.0, -5.0, -5.0], [50.001, 5.0, 5.0]);
        let poses = [
            Se3::identity(),
            Se3::translation([10.0, 0.0, 0.0]),
            Se3::translation([110.0, 0.0, 0.0]),
        ];
        let MeshContact::After { frame, fraction } = first_mesh_contact(&ball, &wall, &poses)?
        else {
            return Err(invalid("contact missed"));
        };
        assert_eq!(frame, 1);
        assert!((fraction - 0.39).abs() <= 1.0e-4, "{fraction}");
        let aside = cuboid([50.0, 1.1, -5.0], [50.001, 5.0, 5.0]);
        assert_eq!(
            first_mesh_contact(&ball, &aside, &poses)?,
            MeshContact::Clear
        );
        let near = cuboid([111.0049, -5.0, -5.0], [112.0, 5.0, 5.0]);
        assert!(matches!(
            first_mesh_contact(&ball, &near, &poses)?,
            MeshContact::After { frame: 1, .. }
        ));
        let beyond = cuboid([111.0101, -5.0, -5.0], [112.0, 5.0, 5.0]);
        assert_eq!(
            first_mesh_contact(&ball, &beyond, &poses)?,
            MeshContact::Clear
        );
        Ok(())
    }

    #[test]
    fn swinging_arm_follows_the_arc_between_poses() -> Result<(), AssemblyError> {
        let arm = cuboid([90.0, -0.5, 0.0], [100.0, 0.5, 1.0]);
        let poses = [turn_about([0.0; 3], 0.0)?, turn_about([0.0; 3], 1.5)?];
        let (sin, cos) = 0.75_f64.sin_cos();
        let post = |radius: f64| {
            let (x, y) = (radius * cos, radius * sin);
            cuboid([x, y, 0.0], [x + 0.01, y + 0.01, 1.0])
        };
        let hit = first_mesh_contact(&arm, &post(99.5), &poses)?;
        assert!(matches!(
            hit,
            MeshContact::After { frame: 0, fraction } if (fraction - 0.5).abs() < 0.01
        ));
        assert_eq!(
            first_mesh_contact(&arm, &post(100.1), &poses)?,
            MeshContact::Clear
        );
        assert_eq!(
            first_mesh_contact(&arm, &post(89.9), &poses)?,
            MeshContact::Clear
        );
        Ok(())
    }

    #[test]
    fn twist_reproduces_the_next_pose() -> Result<(), AssemblyError> {
        for angle in [0.0, 1.0e-9, 1.0e-5, 9.0e-4, 1.1e-3, 0.4, 1.5] {
            let from = turn_about([3.0, -2.0, 5.0], 0.7)?;
            let to =
                Se3::translation([1.0, 2.0, 3.0]).compose(&turn_about([40.0, 7.0, 0.0], angle)?);
            let to = to.compose(&from);
            let (w, v) = twist_between(&from, &to)?;
            let back = Se3::exp_twist([w[0], w[1], w[2], v[0], v[1], v[2]])?.compose(&from);
            let p = [11.0, 13.0, -17.0];
            let (x, y) = (back.apply_point(p), to.apply_point(p));
            assert!(
                x.iter().zip(y).all(|(a, b)| (a - b).abs() < 1.0e-9),
                "{angle}"
            );
        }
        Ok(())
    }

    #[test]
    fn start_contact_and_containment_are_reported() -> Result<(), AssemblyError> {
        let outer = cuboid([0.0; 3], [10.0; 3]);
        let rest = [Se3::identity(), Se3::identity()];
        for other in [
            cuboid([10.0, 0.0, 0.0], [20.0, 10.0, 10.0]),
            cuboid([10.005, 0.0, 0.0], [20.0, 10.0, 10.0]),
            cuboid([9.0, 0.0, 0.0], [20.0, 10.0, 10.0]),
            cuboid([4.0; 3], [6.0; 3]),
        ] {
            assert_eq!(
                first_mesh_contact(&outer, &other, &rest)?,
                MeshContact::AtStart
            );
            assert_eq!(
                first_mesh_contact(&other, &outer, &rest)?,
                MeshContact::AtStart
            );
        }
        let apart = cuboid([10.02, 0.0, 0.0], [20.0, 10.0, 10.0]);
        assert_eq!(
            first_mesh_contact(&outer, &apart, &rest)?,
            MeshContact::Clear
        );
        Ok(())
    }

    #[test]
    fn undecided_motion_is_an_error() -> Result<(), AssemblyError> {
        let slab = cuboid([0.0; 3], [10.0; 3]);
        let floor = cuboid([-10.0, -10.0, -5.0], [9000.0, 20.0, -0.011]);
        let slide = [Se3::identity(), Se3::translation([8000.0, 0.0, 0.0])];
        assert!(first_mesh_contact(&slab, &floor, &slide).is_err());
        assert!(first_mesh_contact(&slab, &mesh(Vec::new(), Vec::new()), &slide).is_err());
        assert!(first_mesh_contact(&slab, &floor, &[]).is_err());
        let spin = [Se3::identity(), turn_about([0.0; 3], 2.0)?];
        assert!(first_mesh_contact(&slab, &floor, &spin).is_err());
        Ok(())
    }
}

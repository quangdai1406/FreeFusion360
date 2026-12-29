//! Orientation residual, start poses and URDF fixed joints of rigid mates.

use std::collections::{BTreeMap, BTreeSet};

use crate::error::AssemblyError;
use crate::ids::{InstanceId, JointId};
use crate::mate::{KinematicJoint, KinematicJointKind, MateFrame, MateKind, MateSpec};
use crate::math::{add3, cross3, norm3, normalize3, orthonormal_complement, scale3};
use crate::scene::{AssemblyScene, Se3};
use crate::solver::{MateStatus, diagnose_mates};

/// World rotation vector (radians) from frame `a` to frame `b`, each given as `[axis, e1]`.
pub(crate) fn frame_rotation_error(a: [[f64; 3]; 2], b: [[f64; 3]; 2]) -> [f64; 3] {
    let fa = [a[0], a[1], cross3(a[0], a[1])];
    let fb = [b[0], b[1], cross3(b[0], b[1])];
    let mut r = [[0.0_f64; 3]; 3];
    for (va, vb) in fa.iter().zip(&fb) {
        for i in 0..3 {
            for j in 0..3 {
                r[i][j] += vb[i] * va[j];
            }
        }
    }
    let skew = [r[2][1] - r[1][2], r[0][2] - r[2][0], r[1][0] - r[0][1]];
    let trace = r[0][0] + r[1][1] + r[2][2];
    let (w, v) = if trace > 0.0 {
        (1.0 + trace, skew)
    } else {
        let i = (1..3).fold(0, |m, k| if r[k][k] > r[m][m] { k } else { m });
        let mut v = [0.0; 3];
        for (j, out) in v.iter_mut().enumerate() {
            *out = r[i][j] + r[j][i];
        }
        v[i] = 1.0 + 2.0 * r[i][i] - trace;
        (skew[i], v)
    };
    let n = norm3(v);
    if n <= f64::MIN_POSITIVE {
        return [0.0; 3];
    }
    let sign = if w < 0.0 { -1.0 } else { 1.0 };
    scale3(v, sign * 2.0 * n.atan2(w.abs()) / n)
}

/// Pushes the three rotation-vector rows that lock the orientation of frame `b` to frame `a`.
pub(crate) fn push_rigid_rotation_rows(
    a: [[f64; 3]; 2],
    b: [[f64; 3]; 2],
    push_row: &mut impl FnMut(f64, [f64; 6], [f64; 6]),
) {
    let r = frame_rotation_error(a, b);
    let theta = norm3(r);
    let k = if theta < 1e-4 {
        1.0 / 12.0
    } else {
        let half = 0.5 * theta;
        (1.0 - half * half.cos() / half.sin()) / (theta * theta)
    };
    for (i, &res) in r.iter().enumerate() {
        let mut e = [0.0; 3];
        e[i] = 1.0;
        let first = scale3(cross3(r, e), 0.5);
        let even = add3(e, scale3(cross3(r, cross3(r, e)), k));
        let gb = add3(even, first);
        let ga = scale3(add3(even, scale3(first, -1.0)), -1.0);
        push_row(
            res,
            [ga[0], ga[1], ga[2], 0.0, 0.0, 0.0],
            [gb[0], gb[1], gb[2], 0.0, 0.0, 0.0],
        );
    }
}

fn frame_pose(frame: &MateFrame) -> Result<Se3, AssemblyError> {
    let axis = normalize3(frame.axis, "rigid mate frame axis")?;
    let (e1, _) = orthonormal_complement(axis)?;
    let e2 = cross3(axis, e1);
    Ok(Se3 {
        rot: [0, 1, 2].map(|i| [axis[i], e1[i], e2[i]]),
        trans: frame.origin,
    })
}

/// Moves free instances so that rigid mates start met, spreading from grounded parts first and
/// then from parts that other mates tie to the ground.
pub(crate) fn seed_rigid_poses(
    scene: &AssemblyScene,
    worlds: &mut BTreeMap<InstanceId, Se3>,
) -> Result<(), AssemblyError> {
    let on = || scene.mates.values().filter(|m| m.enabled);
    let rigid: Vec<&MateSpec> = on().filter(|m| m.kind == MateKind::Rigid).collect();
    let grounded = |id: InstanceId| scene.instances.get(&id).is_some_and(|n| n.grounded);
    let held: BTreeSet<InstanceId> = on()
        .filter(|m| m.kind != MateKind::Rigid)
        .flat_map(|m| [(m.instance_a, m.instance_b), (m.instance_b, m.instance_a)])
        .filter(|&(_, other)| grounded(other))
        .map(|(id, _)| id)
        .collect();
    let mut starts: Vec<InstanceId> = rigid
        .iter()
        .flat_map(|m| [m.instance_a, m.instance_b])
        .collect();
    starts.sort_by_key(|&id| (!grounded(id), !held.contains(&id), id));

    let mut placed = BTreeSet::new();
    for start in starts {
        if !placed.insert(start) {
            continue;
        }
        let mut queue = vec![start];
        while let Some(cur) = queue.pop() {
            for m in &rigid {
                let (to, from_frame, to_frame) = if m.instance_a == cur {
                    (m.instance_b, &m.frame_a, &m.frame_b)
                } else if m.instance_b == cur {
                    (m.instance_a, &m.frame_b, &m.frame_a)
                } else {
                    continue;
                };
                let Some(&pose) = worlds.get(&cur) else {
                    continue;
                };
                if grounded(to) || !worlds.contains_key(&to) || !placed.insert(to) {
                    continue;
                }
                let target = pose
                    .compose(&frame_pose(from_frame)?)
                    .compose(&frame_pose(to_frame)?.inverse());
                worlds.insert(to, target);
                queue.push(to);
            }
        }
    }
    Ok(())
}

fn root(group: &BTreeMap<InstanceId, InstanceId>, id: InstanceId) -> InstanceId {
    group.get(&id).copied().unwrap_or(id)
}

fn join(group: &mut BTreeMap<InstanceId, InstanceId>, a: InstanceId, b: InstanceId) {
    let (ra, rb) = (root(group, a), root(group, b));
    group.insert(a, ra);
    group.insert(b, rb);
    for r in group.values_mut() {
        if *r == rb {
            *r = ra;
        }
    }
}

/// Kinematic joints of `scene` plus one fixed joint for each rigid mate that is not redundant.
pub(crate) fn joints_with_rigid_mates(
    scene: &AssemblyScene,
    worlds: &BTreeMap<InstanceId, Se3>,
) -> Result<Vec<KinematicJoint>, AssemblyError> {
    let mut joints: Vec<KinematicJoint> = scene.joints.values().cloned().collect();
    let own = joints.len();
    let mut next_id = joints.iter().map(|j| j.id.0).max().unwrap_or(0);
    let mut names: BTreeSet<String> = joints.iter().map(|j| j.name.clone()).collect();
    let mut linked = BTreeMap::new();
    let mut welded = BTreeMap::new();
    for j in &joints {
        join(&mut linked, j.parent, j.child);
        if j.kind == KinematicJointKind::Fixed {
            join(&mut welded, j.parent, j.child);
        }
    }

    let unmet: BTreeSet<_> = diagnose_mates(scene, worlds, 1e-3, 1e-2)
        .into_iter()
        .filter(|d| d.status == MateStatus::Conflicting)
        .map(|d| d.mate_id)
        .collect();
    for mate in scene.mates.values() {
        if !mate.enabled || mate.kind != MateKind::Rigid {
            continue;
        }
        let (a, b) = (mate.instance_a, mate.instance_b);
        let refuse = |why: &str| {
            Err(AssemblyError::InvalidParameter(format!(
                "rigid mate {} ('{}') {why}",
                mate.id.0, mate.name
            )))
        };
        if !worlds.contains_key(&a) || !worlds.contains_key(&b) {
            return refuse("references a missing or suppressed instance");
        }
        if unmet.contains(&mate.id) {
            return refuse("is not met by the current poses; solve the assembly first");
        }
        if root(&welded, a) == root(&welded, b) {
            continue;
        }
        if root(&linked, a) == root(&linked, b) {
            return refuse("closes a loop through a moving joint, which URDF cannot describe");
        }
        let b_grounded = scene.instances.get(&b).is_some_and(|n| n.grounded);
        let (parent, child) = if b_grounded { (b, a) } else { (a, b) };
        let (parent, child) = if make_root(&mut joints, own, child) {
            (parent, child)
        } else if make_root(&mut joints, own, parent) {
            (child, parent)
        } else {
            return refuse("joins two parts that both already hang from moving joints");
        };
        join(&mut linked, a, b);
        join(&mut welded, a, b);
        next_id = next_id.saturating_add(1);
        let mut name = mate.name.trim().to_string();
        while name.is_empty() || !names.insert(name.clone()) {
            name = format!("{name}_rigid_{}", mate.id.0);
        }
        joints.push(KinematicJoint {
            id: JointId(next_id),
            name,
            parent,
            child,
            origin_local_mm: [0.0; 3],
            axis_local: [0.0, 0.0, 1.0],
            kind: KinematicJointKind::Fixed,
        });
    }
    Ok(joints)
}

/// Turns the rigid-mate joints above `id` around so that `id` has no parent joint.
fn make_root(joints: &mut [KinematicJoint], own: usize, id: InstanceId) -> bool {
    let mut path = Vec::new();
    let mut cur = id;
    while let Some(i) = joints.iter().position(|j| j.child == cur) {
        if i < own {
            return false;
        }
        path.push(i);
        cur = joints[i].parent;
    }
    for i in path {
        let j = &mut joints[i];
        std::mem::swap(&mut j.parent, &mut j.child);
    }
    true
}

//! Lower and upper limits of bounded assembly joints in the Motion study.

use std::collections::BTreeSet;

use calibr::assembly::{KinematicJoint, KinematicJointKind};
use calibr::mbd::{JointLimit, JointMotorKind, LimitSide, LimitStop, MbdSystem};
use calibr::model::BodyId;
use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::motion::{MotionJointEntry, MotionJointKind, normalize_axis_or};
use crate::state::StudioState;

const GEOMETRY_TOLERANCE_MM: f64 = 1.0e-6;

/// Report of a Motion run that ended early at a joint limit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionLimitStop {
    /// Joint name.
    pub joint: String,
    /// `lower` or `upper`.
    pub side: String,
    /// Limit value in `unit`.
    pub limit: f64,
    /// `rad` or `m`.
    pub unit: String,
    /// Time of the last simulated frame in seconds.
    pub time_s: f64,
}

impl MotionLimitStop {
    pub(crate) fn new(system: &MbdSystem, stop: &LimitStop) -> Self {
        let joint = system.joints.get(stop.joint_index);
        let slider = joint.is_some_and(|j| matches!(j.kind, JointMotorKind::SliderForce { .. }));
        Self {
            joint: joint.map(|j| j.name.clone()).unwrap_or_default(),
            side: match stop.side {
                LimitSide::Lower => "lower",
                LimitSide::Upper => "upper",
            }
            .to_owned(),
            limit: stop.limit,
            unit: if slider { "m" } else { "rad" }.to_owned(),
            time_s: stop.time_s,
        }
    }

    pub(crate) fn describe(&self, duration_s: f64) -> String {
        format!(
            "Stopped at t = {:.3} s of {duration_s:.3} s: joint '{}' reached its {} limit ({} {})",
            self.time_s, self.joint, self.side, self.limit, self.unit
        )
    }
}

#[derive(Default)]
pub(crate) struct LimitPlan {
    enforced: Vec<(usize, f64, f64)>,
    pub(crate) not_applied: Vec<String>,
}

impl LimitPlan {
    pub(crate) fn limits_for(
        &self,
        entry_idx: usize,
        joint_index: usize,
    ) -> impl Iterator<Item = JointLimit> {
        self.enforced
            .iter()
            .filter(move |(idx, _, _)| *idx == entry_idx)
            .map(move |&(_, lower, upper)| JointLimit {
                joint_index,
                lower,
                upper,
            })
    }
}

fn bounds(joint: &KinematicJoint) -> Option<(f64, f64, MotionJointKind)> {
    match joint.kind {
        KinematicJointKind::Revolute { lower, upper, .. } => {
            Some((lower, upper, MotionJointKind::RevoluteMotor))
        }
        KinematicJointKind::Prismatic { lower, upper, .. } => {
            Some((lower, upper, MotionJointKind::SliderForce))
        }
        KinematicJointKind::Fixed | KinematicJointKind::Continuous { .. } => None,
    }
}

fn close(a: [f64; 3], b: [f64; 3], tolerance: f64) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tolerance)
}

impl StudioState {
    pub(crate) fn bounded_joint_geometry(
        &self,
        joint: &KinematicJoint,
    ) -> ([f64; 3], [f64; 3], [f64; 3]) {
        let child = BodyId(joint.child.0);
        let anchor_parent_mm = self.joint_anchor_in_parent_mm(
            Some(BodyId(joint.parent.0)),
            child,
            joint.origin_local_mm,
        );
        let axis = self
            .assembly_instance_transforms
            .get(&child)
            .map_or(joint.axis_local, |se3| se3.apply_dir(joint.axis_local));
        (
            anchor_parent_mm,
            joint.origin_local_mm,
            normalize_axis_or(axis, [0.0, 0.0, 1.0]),
        )
    }

    fn entry_matches_joint(&self, entry: &MotionJointEntry, joint: &KinematicJoint) -> bool {
        let (anchor_parent, anchor_child, axis) = self.bounded_joint_geometry(joint);
        bounds(joint).is_some_and(|(_, _, kind)| entry.kind == kind)
            && entry.parent_body == Some(BodyId(joint.parent.0))
            && entry.child_body == BodyId(joint.child.0)
            && close(entry.anchor_parent_mm, anchor_parent, GEOMETRY_TOLERANCE_MM)
            && close(entry.anchor_child_mm, anchor_child, GEOMETRY_TOLERANCE_MM)
            && close(normalize_axis_or(entry.axis, [0.0, 0.0, 1.0]), axis, 1.0e-9)
    }

    pub(crate) fn plan_joint_limits(
        &mut self,
        bodies: &BTreeSet<BodyId>,
    ) -> Result<LimitPlan, AppError> {
        let mut plan = LimitPlan::default();
        if !self.assembly_joints.iter().any(|j| bounds(j).is_some()) {
            return Ok(plan);
        }
        self.sync_motion_from_assembly(false);
        for joint in &self.assembly_joints {
            let Some((lower, upper, _)) = bounds(joint) else {
                continue;
            };
            let name = &joint.name;
            let refusal = if !lower.is_finite() || !upper.is_finite() {
                Some(format!("has non-finite limits [{lower}, {upper}]"))
            } else if lower > upper {
                Some(format!("has lower limit {lower} above upper limit {upper}"))
            } else if lower > 0.0 || upper < 0.0 {
                Some(format!(
                    "starts at 0, outside its limits [{lower}, {upper}]"
                ))
            } else if joint.parent == joint.child
                || !bodies.contains(&BodyId(joint.parent.0))
                || !bodies.contains(&BodyId(joint.child.0))
            {
                Some("cannot be built: its parent or child body is missing".to_owned())
            } else if joint.axis_local.iter().all(|c| c.abs() <= 1.0e-9)
                || !joint.axis_local.iter().all(|c| c.is_finite())
                || !joint.origin_local_mm.iter().all(|c| c.is_finite())
            {
                Some("has an invalid axis or origin".to_owned())
            } else {
                let matching: Vec<usize> = self
                    .motion
                    .joints
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| e.enabled && self.entry_matches_joint(e, joint))
                    .map(|(idx, _)| idx)
                    .collect();
                if !matching.is_empty() {
                    plan.enforced
                        .extend(matching.into_iter().map(|idx| (idx, lower, upper)));
                    None
                } else if self
                    .motion
                    .joints
                    .iter()
                    .any(|e| !e.enabled && e.name == *name)
                {
                    plan.not_applied.push(format!(
                        "limit of joint '{name}' not applied: its motion entry is disabled"
                    ));
                    None
                } else {
                    Some(
                        "has no motion entry with its bodies, kind, pivot and axis; sync mates"
                            .to_owned(),
                    )
                }
            };
            if let Some(reason) = refusal {
                let message = format!("Motion not run: joint '{name}' {reason}");
                self.motion.result = None;
                self.motion.playback_step = 0;
                self.motion.status = None;
                self.motion.error = Some(message.clone());
                self.toast = Some((true, message.clone()));
                return Err(AppError::Cli(message));
            }
        }
        Ok(plan)
    }

    pub(crate) fn refuse_ignored_joint_limits(&self) -> Result<(), AppError> {
        match self.assembly_joints.iter().find(|j| bounds(j).is_some()) {
            Some(joint) => Err(AppError::Cli(format!(
                "MBD simulation uses mates only and would ignore the limits of joint '{}'; use Motion Simulate",
                joint.name
            ))),
            None => Ok(()),
        }
    }
}

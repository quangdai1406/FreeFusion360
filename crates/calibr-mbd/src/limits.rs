//! Position limits on revolute and slider joints: the trajectory ends at the last frame inside them.

use std::f64::consts::TAU;

use serde::{Deserialize, Serialize};

use crate::dynamics::{JointMotorKind, MbdSystem, MbdTimeStep};
use crate::error::{MbdError, dot3, mul_mat3, mul_mat3_vec3, normalize3, sub3, transpose3};

const LIMIT_TOLERANCE: f64 = 1.0e-9;

/// Position limits of one joint, in radians (revolute) or metres (slider) from its start pose.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct JointLimit {
    /// Index of the joint in `MbdSystem::joints`.
    pub joint_index: usize,
    /// Lowest allowed position (`<= 0`).
    pub lower: f64,
    /// Highest allowed position (`>= 0`).
    pub upper: f64,
}

/// Which bound of a [`JointLimit`] ended a simulation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LimitSide {
    /// The joint would have passed `lower`.
    Lower,
    /// The joint would have passed `upper`.
    Upper,
}

/// Early end of a simulation at a joint limit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LimitStop {
    /// Index of the joint in `MbdSystem::joints`.
    pub joint_index: usize,
    /// Bound that the next step would have passed.
    pub side: LimitSide,
    /// Value of that bound.
    pub limit: f64,
    /// Time of the last returned frame in seconds.
    pub time_s: f64,
}

struct Tracked {
    limit: JointLimit,
    parent: Option<usize>,
    child: usize,
    anchor_parent: [f64; 3],
    anchor_child: [f64; 3],
    axis: [f64; 3],
    rotary: bool,
    start_offset: [f64; 3],
    start_rel_rot: [[f64; 3]; 3],
    q: f64,
    rate: f64,
    time_s: f64,
}

struct Frame {
    offset: [f64; 3],
    rel_rot: [[f64; 3]; 3],
    rate: f64,
}

impl Tracked {
    fn frame(&self, step: &MbdTimeStep) -> Frame {
        let identity = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let (parent_rot, parent_pos, parent_omega) = match self.parent {
            Some(p) => (
                step.poses[p].rot,
                step.poses[p].trans,
                step.angular_velocities_rad_s[p],
            ),
            None => (identity, [0.0; 3], [0.0; 3]),
        };
        let child = &step.poses[self.child];
        let xc = child.apply_point(self.anchor_child);
        let rp = mul_mat3_vec3(&parent_rot, self.anchor_parent);
        let d = sub3(sub3(xc, parent_pos), rp);
        let to_parent = transpose3(&parent_rot);
        Frame {
            offset: mul_mat3_vec3(&to_parent, d),
            rel_rot: mul_mat3(&to_parent, &child.rot),
            rate: dot3(
                sub3(step.angular_velocities_rad_s[self.child], parent_omega),
                mul_mat3_vec3(&parent_rot, self.axis),
            ),
        }
    }

    fn advance(&mut self, step: &MbdTimeStep) {
        let frame = self.frame(step);
        if self.rotary {
            let turn = mul_mat3(&frame.rel_rot, &transpose3(&self.start_rel_rot));
            let vee = [
                turn[2][1] - turn[1][2],
                turn[0][2] - turn[2][0],
                turn[1][0] - turn[0][1],
            ];
            let sin = 0.5 * dot3(vee, self.axis);
            let cos = 0.5 * (turn[0][0] + turn[1][1] + turn[2][2] - 1.0);
            let wrapped = sin.atan2(cos);
            let expected = self.q + 0.5 * (self.rate + frame.rate) * (step.time_s - self.time_s);
            self.q = wrapped + TAU * ((expected - wrapped) / TAU).round();
        } else {
            self.q = dot3(sub3(frame.offset, self.start_offset), self.axis);
        }
        self.rate = frame.rate;
        self.time_s = step.time_s;
    }
}

pub(crate) struct LimitTracker(Vec<Tracked>);

impl LimitTracker {
    pub(crate) fn new(
        system: &MbdSystem,
        limits: &[JointLimit],
        start: &MbdTimeStep,
    ) -> Result<Self, MbdError> {
        let mut tracked = Vec::with_capacity(limits.len());
        for &limit in limits {
            let ji = limit.joint_index;
            let Some(joint) = system.joints.get(ji) else {
                return Err(MbdError::InvalidParameter(format!(
                    "limit names unknown joint {ji}"
                )));
            };
            if !limit.lower.is_finite()
                || !limit.upper.is_finite()
                || limit.lower > 0.0
                || limit.upper < 0.0
            {
                return Err(MbdError::InvalidParameter(format!(
                    "joint '{}' limits [{}, {}] must be finite and contain 0",
                    joint.name, limit.lower, limit.upper
                )));
            }
            let (parent, child, anchor_parent, anchor_child, axis, rotary) = match joint.kind {
                JointMotorKind::RevoluteMotor {
                    parent_body,
                    child_body,
                    anchor_parent,
                    anchor_child,
                    axis_parent,
                    ..
                } => (
                    parent_body,
                    child_body,
                    anchor_parent,
                    anchor_child,
                    axis_parent,
                    true,
                ),
                JointMotorKind::SliderForce {
                    parent_body,
                    child_body,
                    anchor_parent,
                    anchor_child,
                    axis_parent,
                    ..
                } => (
                    parent_body,
                    child_body,
                    anchor_parent,
                    anchor_child,
                    axis_parent,
                    false,
                ),
                JointMotorKind::Fixed { .. } => {
                    return Err(MbdError::InvalidParameter(format!(
                        "joint '{}' is fixed and cannot have position limits",
                        joint.name
                    )));
                }
                JointMotorKind::SpringDamper { .. } => {
                    return Err(MbdError::InvalidParameter(format!(
                        "joint '{}' is a spring-damper and cannot have position limits",
                        joint.name
                    )));
                }
            };
            let mut item = Tracked {
                limit,
                parent,
                child,
                anchor_parent,
                anchor_child,
                axis: normalize3(axis, "limited joint axis_parent")?,
                rotary,
                start_offset: [0.0; 3],
                start_rel_rot: [[0.0; 3]; 3],
                q: 0.0,
                rate: 0.0,
                time_s: start.time_s,
            };
            let frame = item.frame(start);
            item.start_offset = frame.offset;
            item.start_rel_rot = frame.rel_rot;
            item.rate = frame.rate;
            tracked.push(item);
        }
        Ok(Self(tracked))
    }

    pub(crate) fn passed(&mut self, step: &MbdTimeStep) -> Option<(usize, LimitSide, f64)> {
        for item in &mut self.0 {
            item.advance(step);
            let limit = item.limit;
            if item.q < limit.lower - LIMIT_TOLERANCE {
                return Some((limit.joint_index, LimitSide::Lower, limit.lower));
            }
            if item.q > limit.upper + LIMIT_TOLERANCE {
                return Some((limit.joint_index, LimitSide::Upper, limit.upper));
            }
        }
        None
    }
}

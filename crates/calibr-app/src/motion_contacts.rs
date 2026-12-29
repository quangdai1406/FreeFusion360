//! Contact set of the Motion study: chosen body pairs whose first contact ends the run.

use std::collections::BTreeSet;

use calibr::assembly::Se3;
use calibr::assembly::contact::{MeshContact, first_mesh_contact};
use calibr::mbd::MbdSimulationResult;
use calibr::model::BodyId;
use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::state::StudioState;

const MAX_STEP_ROTATION_RAD: f64 = 1.5;

/// Report of a Motion run that ended early at a contact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionContactStop {
    /// Identifier of the first body.
    pub body_a: u64,
    /// Identifier of the second body.
    pub body_b: u64,
    /// Name of the first body.
    pub name_a: String,
    /// Name of the second body.
    pub name_b: String,
    /// Time of the last frame with a gap in seconds.
    pub time_s: f64,
}

impl MotionContactStop {
    pub(crate) fn describe(&self, duration_s: f64) -> String {
        format!(
            "Stopped at t = {:.3} s of {duration_s:.3} s: bodies '{}' (#{}) and '{}' (#{}) touch before the next frame",
            self.time_s, self.name_a, self.body_a, self.name_b, self.body_b
        )
    }
}

impl StudioState {
    /// Adds or removes the body pair `a`, `b` in the contact set and drops the previous run.
    ///
    /// # Errors
    ///
    /// Returns [`AppError`] when both bodies are the same or an added body does not exist.
    pub fn set_motion_contact_pair(
        &mut self,
        a: BodyId,
        b: BodyId,
        enabled: bool,
    ) -> Result<(), AppError> {
        if a == b {
            return Err(AppError::Cli(
                "a contact pair needs two different bodies".to_owned(),
            ));
        }
        let pair = (a.min(b), a.max(b));
        if enabled {
            for bid in [a, b] {
                if !self.scene.bodies.contains_key(&bid) {
                    return Err(AppError::Cli(format!(
                        "motion body {} does not exist in active scene",
                        bid.0
                    )));
                }
            }
            self.motion.contact_pairs.insert(pair);
        } else {
            self.motion.contact_pairs.remove(&pair);
        }
        self.reset_motion_playback();
        self.motion.result = None;
        self.motion.limit_stop = None;
        self.motion.contact_stop = None;
        self.motion.status = None;
        self.motion.error = None;
        Ok(())
    }

    pub(crate) fn refuse_motion(&mut self, reason: &str) -> AppError {
        let message = format!("Motion not run: {reason}");
        self.motion.result = None;
        self.motion.limit_stop = None;
        self.motion.contact_stop = None;
        self.motion.playback_step = 0;
        self.motion.status = None;
        self.motion.error = Some(message.clone());
        self.toast = Some((true, message.clone()));
        AppError::Cli(message)
    }

    fn motion_body_label(&self, bid: BodyId) -> String {
        let name = self.scene.bodies.get(&bid).map_or("", |b| b.name.as_str());
        format!("'{name}' (#{})", bid.0)
    }

    pub(crate) fn check_contact_bodies(
        &mut self,
        simulated: &BTreeSet<BodyId>,
    ) -> Result<(), AppError> {
        if self.motion.contact_pairs.is_empty() {
            return Ok(());
        }
        if self.exploded_view {
            return Err(self.refuse_motion("close the exploded view to use the contact set"));
        }
        let missing = self
            .motion
            .contact_pairs
            .iter()
            .flat_map(|&(a, b)| [a, b])
            .find(|bid| !simulated.contains(bid) || !self.scene.bodies.contains_key(bid));
        match missing {
            Some(bid) => Err(self.refuse_motion(&format!(
                "contact set body #{} is missing (removed or suppressed); remove its pair or restore it",
                bid.0
            ))),
            None => Ok(()),
        }
    }

    pub(crate) fn find_first_motion_contact(
        &mut self,
        result: &MbdSimulationResult,
        simulated: &[BodyId],
        base_coms_mm: &[[f64; 3]],
        base_rots: &[[[f64; 3]; 3]],
    ) -> Result<Option<(usize, MotionContactStop)>, AppError> {
        let mut first: Option<(usize, f64, BodyId, BodyId)> = None;
        for &(a, b) in &self.motion.contact_pairs.clone() {
            let outcome =
                self.motion_pair_contact(result, simulated, base_coms_mm, base_rots, a, b);
            let labels = format!(
                "bodies {} and {}",
                self.motion_body_label(a),
                self.motion_body_label(b)
            );
            match outcome {
                Ok(MeshContact::Clear) => {}
                Ok(MeshContact::AtStart) => {
                    return Err(self.refuse_motion(&format!(
                        "{labels} in the contact set touch or overlap at the start"
                    )));
                }
                Ok(MeshContact::After { frame, fraction }) => {
                    if first.is_none_or(|(k, s, _, _)| (frame, fraction) < (k, s)) {
                        first = Some((frame, fraction, a, b));
                    }
                }
                Err(err) => {
                    return Err(
                        self.refuse_motion(&format!("contact of {labels} not checked: {err}"))
                    );
                }
            }
        }
        let name = |bid: BodyId| {
            self.scene
                .bodies
                .get(&bid)
                .map(|b| b.name.clone())
                .unwrap_or_default()
        };
        Ok(first.map(|(frame, _, a, b)| {
            let stop = MotionContactStop {
                body_a: a.0,
                body_b: b.0,
                name_a: name(a),
                name_b: name(b),
                time_s: result.steps.get(frame).map_or(0.0, |s| s.time_s),
            };
            (frame, stop)
        }))
    }

    fn motion_pair_contact(
        &self,
        result: &MbdSimulationResult,
        simulated: &[BodyId],
        base_coms_mm: &[[f64; 3]],
        base_rots: &[[[f64; 3]; 3]],
        a: BodyId,
        b: BodyId,
    ) -> Result<MeshContact, AppError> {
        let missing = || AppError::Render("a body has no simulated pose or mesh".to_owned());
        let index = |bid: BodyId| simulated.iter().position(|&x| x == bid);
        let (ia, ib) = index(a).zip(index(b)).ok_or_else(missing)?;
        let mesh = |bid: BodyId| self.motion.base_meshes.get(&bid).map(|(mesh, _)| mesh);
        let (mesh_a, mesh_b) = mesh(a).zip(mesh(b)).ok_or_else(missing)?;
        let base = |idx: usize| {
            Some(Se3 {
                rot: *base_rots.get(idx)?,
                trans: *base_coms_mm.get(idx)?,
            })
        };
        let (base_a, base_b) = base(ia).zip(base(ib)).ok_or_else(missing)?;
        let (from_a, from_b) = (base_a.inverse(), base_b.inverse());
        let mut poses = Vec::with_capacity(result.steps.len());
        let mut previous: Option<(f64, f64)> = None;
        for step in &result.steps {
            let moved = |idx: usize, from: &Se3| {
                let pose = step.poses.get(idx)?;
                let world = Se3 {
                    rot: pose.rot,
                    trans: pose.trans.map(|c| c * 1000.0),
                };
                Some(world.compose(from))
            };
            let (move_a, move_b) = moved(ia, &from_a)
                .zip(moved(ib, &from_b))
                .ok_or_else(missing)?;
            poses.push(move_b.inverse().compose(&move_a));
            let omega = |idx: usize| step.angular_velocities_rad_s.get(idx);
            let (wa, wb) = omega(ia).zip(omega(ib)).ok_or_else(missing)?;
            let spin = wa
                .iter()
                .zip(wb)
                .map(|(x, y)| (x - y) * (x - y))
                .sum::<f64>()
                .sqrt();
            if let Some((time_s, last_spin)) = previous {
                let turn = spin.max(last_spin) * (step.time_s - time_s);
                if !turn.is_finite() || turn > MAX_STEP_ROTATION_RAD {
                    return Err(AppError::Render(format!(
                        "the bodies turn about {turn:.2} rad against each other in one time step; use a smaller time step"
                    )));
                }
            }
            previous = Some((step.time_s, spin));
        }
        first_mesh_contact(mesh_a, mesh_b, &poses).map_err(|e| AppError::Render(e.to_string()))
    }
}

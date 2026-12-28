//! Bunker-relative placement using explicit operator-supplied transforms and offsets.
//! This module contains no map positions, rotations, or model exit catalog defaults.
use crate::replication::CharacterPosition;
use serde::Deserialize;
use std::{io, path::Path};

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BunkerTransform {
    pub position: CharacterPosition,
    pub rotation_xyzw: [f32; 4],
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExitCandidate {
    /// Model-local direction used to choose the exit facing the requested camera.
    pub ranking_offset: [f32; 3],
    /// Model-local settled position; the operator owns terrain/clearance validation.
    pub position_offset: [f32; 3],
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BunkerExitPolicy {
    pub transform: BunkerTransform,
    pub candidates: Vec<ExitCandidate>,
}

#[derive(Clone, Copy, Debug)]
pub struct BunkerExit {
    pub candidate_index: usize,
    pub position: CharacterPosition,
    pub packed_yaw: u16,
}

impl BunkerTransform {
    pub(crate) fn rotate(&self, [x, y, z]: [f32; 3]) -> [f32; 3] {
        let [qx, qy, qz, qw] = self.rotation_xyzw;
        let t = [
            2.0 * (qy * z - qz * y),
            2.0 * (qz * x - qx * z),
            2.0 * (qx * y - qy * x),
        ];
        [
            x + qw * t[0] + qy * t[2] - qz * t[1],
            y + qw * t[1] + qz * t[0] - qx * t[2],
            z + qw * t[2] + qx * t[1] - qy * t[0],
        ]
    }
}

impl BunkerExitPolicy {
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let value: Self = serde_json::from_reader(std::fs::File::open(path)?)?;
        value.validate().map_err(io::Error::other)?;
        Ok(value)
    }
    pub fn validate(&self) -> Result<(), &'static str> {
        self.validate_layout()?;
        self.candidate_positions()
            .try_for_each(|position| position.validate())
    }
    /// The same for a vehicle on the move: at the edge of the world some of its
    /// exits can be beyond it.
    fn validate_layout(&self) -> Result<(), &'static str> {
        self.transform.position.validate()?;
        let quaternion = self.transform.rotation_xyzw;
        let norm = quaternion.iter().map(|v| v * v).sum::<f32>();
        if quaternion.iter().any(|v| !v.is_finite())
            || (norm - 1.).abs() > 0.001
            || self.candidates.is_empty()
            || self.candidates.len() > 32
        {
            return Err("invalid_bunker_exit_policy");
        }
        for candidate in &self.candidates {
            if candidate
                .ranking_offset
                .iter()
                .chain(&candidate.position_offset)
                .any(|v| !v.is_finite() || v.abs() >= 2048.)
                || candidate.ranking_offset.iter().map(|v| v * v).sum::<f32>() <= f32::EPSILON
            {
                return Err("invalid_bunker_exit_candidate");
            }
        }
        Ok(())
    }
    fn position(&self, local: [f32; 3]) -> CharacterPosition {
        let offset = self.transform.rotate(local);
        CharacterPosition {
            x: self.transform.position.x + offset[0],
            y: self.transform.position.y + offset[1],
            z: self.transform.position.z + offset[2],
        }
    }
    /// Every candidate's settled world position, in authored order.
    pub(crate) fn candidate_positions(&self) -> impl Iterator<Item = CharacterPosition> + '_ {
        self.candidates
            .iter()
            .map(|candidate| self.position(candidate.position_offset))
    }
    /// How far from the vehicle's origin each candidate is, in the world's axes.
    pub(crate) fn offsets(&self) -> Vec<[f64; 3]> {
        let candidates = self.candidates.iter();
        candidates
            .map(|candidate| self.transform.rotate(candidate.ranking_offset))
            .map(|offset| offset.map(f64::from))
            .collect()
    }
    /// How far the view is turned away from a candidate, in degrees. The camera
    /// looks along +z at 0 degrees and along +x at 90.
    fn degrees_from_view(&self, candidate: &ExitCandidate, camera_degrees: u32) -> f32 {
        let d = self.transform.rotate(candidate.ranking_offset);
        let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let mut angle = (d[2] / length).clamp(-1.0, 1.0).acos();
        if d[0] < 0.0 {
            angle = -angle;
        }
        let degrees = (angle * 57.295_78_f32).rem_euclid(360.0);
        let delta = (camera_degrees as f32 - degrees).abs();
        delta.min(360.0 - delta)
    }
    /// The candidates in the order they are tried: nearest to the view first,
    /// the earlier of two equally near ones first. A camera angle above 360
    /// degrees is no view and keeps the authored order.
    pub(crate) fn exit_order(&self, camera_degrees: u32) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.candidates.len()).collect();
        if camera_degrees <= 360 {
            let away =
                |index: usize| self.degrees_from_view(&self.candidates[index], camera_degrees);
            order.sort_by(|&a, &b| away(a).total_cmp(&away(b)));
        }
        order
    }
    /// The first candidate in [`Self::exit_order`], at its supplied settled
    /// offset. The player goes on looking where the camera looks.
    pub fn exit(&self, camera_degrees: u32) -> Result<BunkerExit, &'static str> {
        self.validate()?;
        self.exit_unplaced(camera_degrees)
    }
    /// [`Self::exit`] of a vehicle on the move, for a caller that looks for the
    /// place itself: the exit's own can be beyond the edge of the world.
    pub(crate) fn exit_unplaced(&self, camera_degrees: u32) -> Result<BunkerExit, &'static str> {
        self.validate_layout()?;
        let selected = self.exit_order(camera_degrees)[0];
        let [x, y, z, w] = self.transform.rotation_xyzw;
        let radians = if camera_degrees <= 360 {
            camera_degrees as f32 * 0.017_453_292_f32
        } else {
            (2.0 * (w * y - x * z))
                .atan2(1.0 - 2.0 * (x * x + y * y))
                .rem_euclid(std::f32::consts::TAU)
        };
        Ok(BunkerExit {
            candidate_index: selected,
            position: self.position(self.candidates[selected].position_offset),
            packed_yaw: ((radians / std::f32::consts::TAU * 1024.0) as u16) & 1023,
        })
    }
}

//! Where an occupant leaves a ground vehicle when no exit point beside it is
//! clear, so that a wedged APC or Escort never keeps anyone inside:
//! docs/seat-exits.md.
use crate::{
    bunker_seats::{
        ALTERNATE_INSERTION, EXIT_SEARCH_RADII_M, ExitWorld, chest, compass, occupied_by_body,
    },
    replication::CharacterPosition,
    *,
};

/// A ground vehicle exit chosen by [`Engine::current_ground_exit`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct QualifiedGroundExit {
    pub(crate) exit: vehicle_exit::BunkerExit,
    /// Why the exit is not a clear authored point, if it is not.
    pub(crate) fallback: Option<&'static str>,
}

impl QualifiedGroundExit {
    pub(crate) fn audit(&self) -> Value {
        let p = self.exit.position;
        let candidate =
            (self.fallback != Some(ALTERNATE_INSERTION)).then_some(self.exit.candidate_index);
        json!({"candidate_index":candidate,"position":[p.x,p.y,p.z],"fallback":self.fallback})
    }
}

impl<W: Write> Engine<W> {
    /// The vehicle's clear authored exit point, or else the nearest clear
    /// standing place found around those points and in the open from the
    /// vehicle, or else the squad's alternate insertion. Refused only when
    /// geometry resources are missing or even the insertion is blocked.
    pub(crate) fn current_ground_exit(
        &self,
        vehicle: &ground_vehicles::Creation,
        actor: &Active,
    ) -> Result<QualifiedGroundExit, &'static str> {
        const BLOCKED: &str = "ground_exit_no_qualified_current_candidate";
        let player = actor.reservation.player;
        match self.ground_exit(vehicle, player) {
            Err(BLOCKED) => {}
            exit => {
                return exit.map(|exit| QualifiedGroundExit {
                    exit,
                    fallback: None,
                });
            }
        }
        let policy = vehicle.exit_policy().ok_or("ground_exit_policy_required")?;
        let preferred = policy.exit(u32::MAX)?;
        // `ground_exit` has checked that this is the current map's scene.
        let world = self.exit_world(
            self.collision_world
                .as_ref()
                .ok_or("ground_exit_current_geometry_required")?,
        );
        let bodies = self
            .dynamic_body_resources
            .as_ref()
            .map(|_| self.owned_dynamic_collision_snapshot(u32::MAX, Some(player)))
            .transpose()?;
        let occupied = |position, characters| {
            bodies.as_ref().map_or(Ok(false), |bodies| {
                occupied_by_body(bodies, player, position, characters)
            })
        };
        let pose = [vehicle.position.x, vehicle.position.y, vehicle.position.z].map(f64::from);
        let offsets: Vec<[f64; 3]> = policy
            .candidates
            .iter()
            .map(|candidate| {
                policy
                    .transform
                    .rotate(candidate.ranking_offset)
                    .map(f64::from)
            })
            .collect();
        if let Some((candidate_index, position)) = beside(&world, pose, &offsets, &occupied)? {
            return Ok(QualifiedGroundExit {
                exit: vehicle_exit::BunkerExit {
                    candidate_index,
                    position,
                    ..preferred
                },
                fallback: Some("nearby_search"),
            });
        }
        let position = actor
            .squad_catalog
            .alternate_position()
            .map(|insertion| world.at_insertion(insertion, &occupied))
            .transpose()?
            .flatten()
            .ok_or(BLOCKED)?;
        Ok(QualifiedGroundExit {
            exit: vehicle_exit::BunkerExit {
                position,
                ..preferred
            },
            fallback: Some(ALTERNATE_INSERTION),
        })
    }
}

/// A clear, unoccupied standing place near the vehicle's exit points and the
/// exit point it belongs to. It is never nearer to the vehicle than its
/// closest exit point, which keeps it off the hull where no bodies are
/// loaded, and nothing solid separates it from the vehicle's origin or from
/// 1 m above that, which uneven ground hides less.
pub(crate) fn beside(
    world: &ExitWorld<'_>,
    pose: [f64; 3],
    offsets: &[[f64; 3]],
    occupied: &impl Fn(CharacterPosition, bool) -> Result<bool, &'static str>,
) -> Result<Option<(usize, CharacterPosition)>, &'static str> {
    let closest = offsets
        .iter()
        .map(|[x, _, z]| x.hypot(*z))
        .fold(f64::INFINITY, f64::min);
    // The points themselves, then rings around them, nearest first.
    let rings = std::iter::once((0., 0.)).chain(
        EXIT_SEARCH_RADII_M
            .into_iter()
            .flat_map(|radius| compass().map(move |(dx, dz)| (radius * dx, radius * dz))),
    );
    let [x, y, z] = pose;
    let above = [x, y + 1., z];
    for (dx, dz) in rings {
        for (index, offset) in offsets.iter().enumerate() {
            let (x, z) = (offset[0] + dx, offset[2] + dz);
            if x.hypot(z) < closest - 1e-3 {
                continue;
            }
            if let Some(position) = world.stand_at(pose[0] + x, pose[2] + z, pose[1] + offset[1])?
                && !occupied(position, true)?
                && (world.open_between(chest(position), pose)?
                    || world.open_between(chest(position), above)?)
            {
                return Ok(Some((index, position)));
            }
        }
    }
    Ok(None)
}

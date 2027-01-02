//! Per-emplacement hospital seating, distinct from the legacy Alpha turret.
use crate::{character_seats::Count, seated_death::SeatIdentity, *};

impl<W: Write> Engine<W> {
    /// Hospital points seat a life in their own indexed emplacement: always in
    /// Domination, and in Acquisition once the profile binds its field
    /// hospitals' emplacements. Otherwise the legacy single Alpha bunker rules.
    pub(crate) fn indexed_hospital_seats(&self) -> bool {
        let profile = self.match_profile();
        (profile.game_type == 2 && profile.auto_assign_teams)
            || self
                .bunker_world
                .as_ref()
                .is_some_and(structures::BunkerWorld::has_indexed_hospitals)
    }

    /// A missing 1793 completer must remain unowned for both the seat
    /// deaths and the destroy blast. The objective still owns the hull update.
    pub(crate) fn hospital_destruction_attacker(
        &self,
        objective: u32,
        completer: Option<u16>,
    ) -> u32 {
        if self.v212.is_some() {
            completer.map_or(u32::MAX, |player| 0x0380_0000 | u32::from(player))
        } else {
            objective
        }
    }

    pub(crate) fn bunker_ownership_after(
        &self,
        index: u16,
        player: u16,
        seat: Option<u8>,
    ) -> replication::AlphaVehicleOwnership {
        let owner = self
            .seat_holders()
            .filter(|holder| holder.character != player)
            .filter_map(|holder| match holder.seat {
                SeatIdentity::Bunker { index: own, seat } if own.unwrap_or(0) == index => {
                    Some((holder.character, seat))
                }
                _ => None,
            })
            .chain(seat.map(|seat| (player, seat)))
            .min_by_key(|(player, seat)| (*seat != 0, *player));
        replication::AlphaVehicleOwnership {
            owner: owner.map_or(0x105, |(player, _)| player),
            turret_owner: owner
                .filter(|(_, seat)| *seat == 0)
                .map_or(u16::MAX, |(player, _)| player),
        }
    }

    pub(crate) fn queue_bunker_ownership(
        &mut self,
        index: u16,
        now: Duration,
    ) -> Result<(), &'static str> {
        let packet = self
            .bunker_ownership_after(index, u16::MAX, None)
            .encode_bunker_update_with_profile(
                index,
                1,
                now.as_millis() as u32,
                self.wire_profile,
            )?;
        for actor in self
            .peers
            .values_mut()
            .chain(self.active.iter_mut())
            .filter(|actor| actor.initial_objects.is_some())
        {
            actor.queue_shared(packet.clone());
        }
        Ok(())
    }

    /// Prepare real current hospital occupants through the existing normal
    /// character-damage/death/reward transaction. No authority is installed here.
    pub fn prepare_hospital_occupants(
        &mut self,
        index: u16,
        last_attacker: u32,
        native: &std::collections::BTreeMap<u32, acquisition_character_effects::NativeState>,
        now: Duration,
    ) -> Result<acquisition_character_effects::Candidate, &'static str> {
        self.prepare_acquisition_character_callback(native, now, |engine, native| {
            engine.stage_bunker_occupants(index, last_attacker, None, native, now)
        })
    }

    /// Kill everyone in hospital `index`, or only its gunner (`only_seat`), in
    /// seat order. Each death shows its own seat exit; the ownership that is
    /// left is queued once, after the last.
    pub(crate) fn stage_bunker_occupants(
        &mut self,
        index: u16,
        last_attacker: u32,
        only_seat: Option<u8>,
        native: &mut std::collections::BTreeMap<u32, acquisition_character_effects::NativeState>,
        now: Duration,
    ) -> Result<(Vec<Value>, Vec<OutboundMessage>), &'static str> {
        use acquisition_character_effects::{Request, Target};
        let bunker = self
            .bunker_world
            .as_ref()
            .and_then(|world| world.hospital(index))
            .ok_or("bunker_occupant_body_required")?;
        let vehicle_vector = [bunker.position.x, bunker.position.y, bunker.position.z];
        let mut occupants: Vec<_> = self
            .active
            .iter()
            .chain(self.peers.values())
            .filter(|actor| actor.mounted_bunker == Some(index))
            .filter(|actor| only_seat.is_none_or(|seat| actor.mounted_seat == Some(seat)))
            .filter_map(|actor| {
                Some((
                    actor.mounted_seat?,
                    Target {
                        character_id: 0x0380_0000 | u32::from(actor.reservation.player),
                        generation: actor.life.damage_health()?.0,
                        world: actor.reservation.world,
                    },
                ))
            })
            .chain(self.seated_bot_targets(index, only_seat))
            .collect();
        occupants.sort_by_key(|(seat, target)| (*seat, target.character_id));
        let before = self.bunker_ownership_after(index, u16::MAX, None);
        let mut audit = Vec::new();
        let mut messages = Vec::new();
        for (seat, target) in occupants {
            let state = native
                .get_mut(&target.character_id)
                .ok_or("bunker_occupant_native_state_missing")?;
            let plan = self.plan_acquisition_character_effect(
                target,
                Request::VehicleDeathOccupant {
                    last_attacker,
                    vehicle_vector,
                },
                *state,
                now,
            )?;
            audit.push(
                json!({"op":"hospital_occupant_damage","bunker_index":index,"seat":seat,
                "character_id":target.character_id,"generation":target.generation,
                "last_attacker":last_attacker,"effect":plan.audit()}),
            );
            messages.extend(self.commit_acquisition_character_effect(plan, state)?);
        }
        let after = self.bunker_ownership_after(index, u16::MAX, None);
        if (before.owner, before.turret_owner) != (after.owner, after.turret_owner) {
            self.queue_bunker_ownership(index, now)?;
        }
        Ok((audit, messages))
    }

    /// The living bots of [`Self::stage_bunker_occupants`], with their seats.
    fn seated_bot_targets(
        &self,
        index: u16,
        only_seat: Option<u8>,
    ) -> impl Iterator<Item = (u8, acquisition_character_effects::Target)> + '_ {
        self.seat_holders()
            .filter(|holder| holder.bot)
            .filter_map(move |holder| {
                let SeatIdentity::Bunker {
                    index: Some(own),
                    seat,
                } = holder.seat
                else {
                    return None;
                };
                let bot = &self.bot_registry.bots[&holder.character];
                let taken = own == index && only_seat.is_none_or(|only| only == seat);
                (taken && bot.health > 0).then_some((
                    seat,
                    acquisition_character_effects::Target {
                        character_id: 0x0380_0000 | u32::from(holder.character),
                        generation: bot.target.runtime?.generation,
                        world: holder.world,
                    },
                ))
            })
    }

    pub(crate) fn bunker_passenger_seat(
        &self,
        bunker: &structures::IndexedHospital<'_>,
        player: u16,
    ) -> Result<u8, &'static str> {
        let occupied: Vec<_> = self
            .bunker_occupants(bunker.index, Count::Everyone)
            .filter(|(_, character)| *character != player)
            .map(|(seat, _)| seat)
            .collect();
        if occupied.len() >= usize::from(bunker.max_occupancy) {
            return Err("bunker_seats_full");
        }
        (1..=bunker.passenger_seats)
            .rev()
            .find(|seat| !occupied.contains(seat))
            .ok_or("bunker_seats_full")
    }

    /// The solid world a standing place is looked for in: `scene` and the
    /// structures the mode has placed in it.
    pub(crate) fn exit_world<'a>(&'a self, scene: &'a collision::CollisionWorld) -> ExitWorld<'a> {
        ExitWorld {
            scene,
            structures: self
                .domination_gameplay
                .as_ref()
                .map(|gameplay| &gameplay.state.collisions),
            acquisition: self
                .acquisition_gameplay
                .as_ref()
                .and_then(|runtime| runtime.blast_collision())
                .map(|collision| collision.sequences),
        }
    }

    /// The map's solid scene, if places to stand can be looked for in it.
    pub(crate) fn bunker_exit_scene(&self) -> Result<&collision::CollisionWorld, &'static str> {
        let scene = self
            .collision_world
            .as_ref()
            .filter(|scene| {
                scene.stats().triangles != 0 && scene.metadata().map_name == self.map_name()
            })
            .ok_or("bunker_exit_current_geometry_required")?;
        if self.dynamic_body_resources.is_none() {
            return Err("bunker_exit_dynamic_geometry_required");
        }
        Ok(scene)
    }

    /// Find where an occupant leaves a hospital. Each authored exit point only
    /// says roughly where to stand: the feet go just above the walkable surface
    /// found on that vertical (scene, placed structures), the standing body
    /// above it must be free, and the player must be able to step away from it.
    /// Points needing at most a small step are preferred over higher landings.
    /// See [`ExitWorld::choose`] for what happens when none is free: an occupant
    /// is never kept inside a hospital by geometry or other bodies. Missing
    /// geometry resources still refuse.
    pub(crate) fn current_bunker_exit(
        &self,
        index: u16,
        player: u16,
        camera: u32,
    ) -> Result<QualifiedBunkerExit, &'static str> {
        let bunker = self
            .bunker_world
            .as_ref()
            .and_then(|world| world.hospital(index))
            .ok_or("bunker_exit_policy_required")?;
        let policy = bunker.exit_policy;
        let preferred = policy.exit(camera)?;
        let scene = self.bunker_exit_scene()?;
        let snapshot = self.owned_dynamic_collision_snapshot(u32::MAX, Some(player))?;
        let world = self.exit_world(scene);
        let order = policy.exit_order(camera);
        let authored: Vec<[f64; 3]> = (0..policy.candidates.len())
            .map(|candidate| {
                let offset = policy
                    .transform
                    .rotate(policy.candidates[candidate].position_offset);
                [
                    f64::from(policy.transform.position.x + offset[0]),
                    f64::from(policy.transform.position.y + offset[1]),
                    f64::from(policy.transform.position.z + offset[2]),
                ]
            })
            .collect();
        // The player's squad's on-foot alternate insertion: where a life starts
        // when its hospital cannot seat it. The last place an occupant is put
        // when no exit point near the hospital can take them.
        let alternate = self
            .active
            .iter()
            .chain(self.peers.values())
            .find(|actor| actor.reservation.player == player)
            .and_then(|actor| actor.squad_catalog.alternate_position());
        // MAG_GAMEPLAY_V212_DEV_FORCE_BUNKER_EXIT_FALLBACK: a test world shows
        // the last step on every exit.
        let forced = self
            .v212
            .is_some_and(|dialect| dialect.config().dev.force_bunker_exit_fallback);
        let choice = match alternate.filter(|_| forced) {
            Some(alternate) => ExitChoice {
                candidate: preferred.candidate_index,
                position: correction_ack::quantized(alternate)?,
                fallback: Some("alternate_insertion_forced"),
            },
            None => world.choose(&order, &authored, alternate, |position, characters| {
                occupied_by_body(&snapshot, player, position, characters)
            })?,
        };
        Ok(QualifiedBunkerExit {
            exit: vehicle_exit::BunkerExit {
                candidate_index: choice.candidate,
                position: choice.position,
                packed_yaw: preferred.packed_yaw,
            },
            lift_m: (f64::from(choice.position.y) - authored[choice.candidate][1]) as f32,
            fallback: choice.fallback,
        })
    }
}

/// A hospital exit chosen by [`Engine::current_bunker_exit`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct QualifiedBunkerExit {
    pub(crate) exit: vehicle_exit::BunkerExit,
    /// Feet height above the authored exit point (negative: below it).
    pub(crate) lift_m: f32,
    /// Why the exit is not a clear authored point, if it is not.
    pub(crate) fallback: Option<&'static str>,
}

impl QualifiedBunkerExit {
    pub(crate) fn audit(&self) -> Value {
        let p = self.exit.position;
        json!({"candidate_index":self.exit.candidate_index,"position":[p.x,p.y,p.z],
            "lift_m":self.lift_m,"fallback":self.fallback})
    }
}

/// How far above an authored exit point a standing surface is looked for.
const EXIT_STEP_UP_M: f64 = 1.0;
/// How far below it.
const EXIT_DROP_M: f64 = 2.0;
/// Points needing at most this step up are tried before higher landings.
const EXIT_PREFERRED_LIFT_M: f64 = 0.3;
/// Feet are placed this far above the surface (before wire rounding, which
/// only ever lowers a positive height by under 1/32 m).
const EXIT_FEET_GAP_M: f64 = 0.05;
/// The standing body is checked from this height above the feet. The feet
/// already clear every sampled surface under the footprint; this only allows
/// for unsampled roughness between the samples.
pub(crate) const EXIT_BODY_CLEARANCE_M: f64 = 0.05;
/// A step the player can walk up: the room-to-step-away check starts here.
const EXIT_STEP_HEIGHT_M: f64 = 0.35;
const EXIT_BODY_HEIGHT_M: f64 = 1.8;
const EXIT_HALF_WIDTH_M: f64 = 0.35;
/// The player must have room to step this far in at least one direction.
const EXIT_STEP_AWAY_M: f64 = 0.75;
pub(crate) const EXIT_SEARCH_RADII_M: [f64; 4] = [0.75, 1.5, 2.25, 3.0];

pub(crate) fn compass() -> impl Iterator<Item = (f64, f64)> {
    (0..8).map(|k| {
        let angle = f64::from(k) * std::f64::consts::FRAC_PI_4;
        (angle.cos(), angle.sin())
    })
}

pub(crate) struct ExitWorld<'a> {
    scene: &'a collision::CollisionWorld,
    structures: Option<&'a domination_structural_world::SequenceCollisionState>,
    acquisition: Option<&'a domination_structural_world::SequenceCollisionState>,
}

/// Where an exit search put the occupant.
#[derive(Clone, Copy, Debug)]
struct ExitChoice {
    candidate: usize,
    position: replication::CharacterPosition,
    fallback: Option<&'static str>,
}

impl ExitWorld<'_> {
    /// The highest surface met going down one vertical, from any solid source.
    fn surface(&self, x: f64, z: f64, top: f64, bottom: f64) -> Result<Option<f64>, &'static str> {
        let mut budget = 1_000_000;
        let mut highest = self
            .scene
            .raycast_segment_bounded([x, top, z], [x, bottom, z], &mut budget)
            .map_err(|_| "bunker_exit_static_query_failed")?
            .nearest
            .map(|hit| hit.position[1]);
        for sequences in [self.structures, self.acquisition].into_iter().flatten() {
            if let Some(y) = sequences.highest_surface_below(x, z, top, bottom, &mut budget)? {
                highest = Some(highest.map_or(y, |h| h.max(y)));
            }
        }
        Ok(highest)
    }

    /// The highest surface under the body's footprint (its centre, corners
    /// and edge midpoints), so the feet clear a lip or slope under any part
    /// of it, not only under its centre.
    fn footprint_surface(
        &self,
        x: f64,
        z: f64,
        top: f64,
        bottom: f64,
    ) -> Result<Option<f64>, &'static str> {
        let mut highest: Option<f64> = None;
        for dx in [-EXIT_HALF_WIDTH_M, 0., EXIT_HALF_WIDTH_M] {
            for dz in [-EXIT_HALF_WIDTH_M, 0., EXIT_HALF_WIDTH_M] {
                if let Some(y) = self.surface(x + dx, z + dz, top, bottom)? {
                    highest = Some(highest.map_or(y, |h| h.max(y)));
                }
            }
        }
        Ok(highest)
    }

    /// No scene or structure surface meets the body standing on `feet`,
    /// checked from `clearance` above the feet up to the body's height.
    pub(crate) fn body_clear(
        &self,
        x: f64,
        feet: f64,
        z: f64,
        clearance: f64,
    ) -> Result<bool, &'static str> {
        let half_height = (EXIT_BODY_HEIGHT_M - clearance) / 2.;
        let centre = [x, feet + clearance + half_height, z];
        let half = [EXIT_HALF_WIDTH_M, half_height, EXIT_HALF_WIDTH_M];
        let mut budget = 1_000_000;
        if self
            .scene
            .sweep_aabb(centre, centre, half, &mut budget)
            .map_err(|_| "bunker_exit_static_query_failed")?
            .is_some()
        {
            return Ok(false);
        }
        for sequences in [self.structures, self.acquisition].into_iter().flatten() {
            if sequences.positive_box_hit(centre, half, &mut budget)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// A wire position with the feet just above the highest surface under the
    /// footprint at (x, z), a clear body and room to step away (up at most a
    /// step); None when there is no such place.
    pub(crate) fn stand_at(
        &self,
        x: f64,
        z: f64,
        authored_y: f64,
    ) -> Result<Option<replication::CharacterPosition>, &'static str> {
        let Some(floor) =
            self.footprint_surface(x, z, authored_y + EXIT_STEP_UP_M, authored_y - EXIT_DROP_M)?
        else {
            return Ok(None);
        };
        let position = correction_ack::quantized(replication::CharacterPosition {
            x: x as f32,
            y: (floor + EXIT_FEET_GAP_M) as f32,
            z: z as f32,
        })?;
        let [x, feet, z] = [position.x, position.y, position.z].map(f64::from);
        if !self.body_clear(x, feet, z, EXIT_BODY_CLEARANCE_M)? {
            return Ok(None);
        }
        for (dx, dz) in compass() {
            let (x, z) = (x + EXIT_STEP_AWAY_M * dx, z + EXIT_STEP_AWAY_M * dz);
            if self.body_clear(x, feet, z, EXIT_STEP_HEIGHT_M)? {
                return Ok(Some(position));
            }
        }
        Ok(None)
    }

    /// Whether nothing solid lies between two places (a thin body against the
    /// scene, a line against placed structures).
    pub(crate) fn open_between(&self, from: [f64; 3], to: [f64; 3]) -> Result<bool, &'static str> {
        let mut budget = 1_000_000;
        if self
            .scene
            .sweep_aabb(from, to, [0.25; 3], &mut budget)
            .map_err(|_| "bunker_exit_static_query_failed")?
            .is_some()
        {
            return Ok(false);
        }
        for sequences in [self.structures, self.acquisition].into_iter().flatten() {
            if sequences.blocks_ray(from, to, u32::MAX, None, &mut budget)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Authored points with a clear standing place (small steps first, then
    /// camera preference), then a place found around them that is in the open
    /// from one of those, then the best such point even with another
    /// character on it. Otherwise the squad's on-foot alternate insertion (no
    /// death, no ticket), and only without one the best such point with a
    /// vehicle on it, or the preferred authored point on its highest surface.
    fn choose(
        &self,
        order: &[usize],
        authored: &[[f64; 3]],
        alternate: Option<replication::CharacterPosition>,
        occupied: impl Fn(replication::CharacterPosition, bool) -> Result<bool, &'static str>,
    ) -> Result<ExitChoice, &'static str> {
        let choice = |candidate, position, fallback| ExitChoice {
            candidate,
            position,
            fallback,
        };
        let mut standing = Vec::new();
        for (rank, &candidate) in order.iter().enumerate() {
            let [x, y, z] = authored[candidate];
            if let Some(position) = self.stand_at(x, z, y)? {
                let high = f64::from(position.y) - y > EXIT_PREFERRED_LIFT_M;
                standing.push((high, rank, candidate, position));
            }
        }
        standing.sort_by_key(|(high, rank, ..)| (*high, *rank));
        for &(_, _, candidate, position) in &standing {
            if !occupied(position, true)? {
                return Ok(choice(candidate, position, None));
            }
        }
        // The bunker is hollow and has room to stand in: only a clear exit
        // point shows which places are outside.
        let outside = |position| {
            for &(_, _, _, point) in &standing {
                if self.open_between(ground_exits::chest(position), ground_exits::chest(point))? {
                    return Ok(true);
                }
            }
            Ok::<_, &'static str>(false)
        };
        for &candidate in order {
            let [x, y, z] = authored[candidate];
            for radius in EXIT_SEARCH_RADII_M {
                for (dx, dz) in compass() {
                    if let Some(position) = self.stand_at(x + radius * dx, z + radius * dz, y)?
                        && !occupied(position, true)?
                        && outside(position)?
                    {
                        return Ok(choice(candidate, position, Some("nearby_search")));
                    }
                }
            }
        }
        for &(_, _, candidate, position) in &standing {
            if !occupied(position, false)? {
                return Ok(choice(candidate, position, Some("occupied_point")));
            }
        }
        let candidate = *order.first().ok_or("bunker_exit_policy_required")?;
        if let Some(alternate) = alternate {
            return Ok(choice(
                candidate,
                correction_ack::quantized(alternate)?,
                Some("alternate_insertion"),
            ));
        }
        if let Some(&(_, _, candidate, position)) = standing.first() {
            return Ok(choice(candidate, position, Some("occupied_point")));
        }
        let [x, y, z] = authored[candidate];
        let feet = self
            .surface(x, z, y + EXIT_STEP_UP_M, y - EXIT_DROP_M)?
            .map_or(y, |floor| floor + EXIT_FEET_GAP_M);
        let position = correction_ack::quantized(replication::CharacterPosition {
            x: x as f32,
            y: feet as f32,
            z: z as f32,
        })?;
        Ok(choice(
            candidate,
            position,
            Some("unqualified_authored_point"),
        ))
    }
}

/// Another character (unless `characters` is false) or a vehicle body
/// overlaps the standing body.
pub(crate) fn occupied_by_body(
    snapshot: &dynamic_collision::Snapshot,
    player: u16,
    position: replication::CharacterPosition,
    characters: bool,
) -> Result<bool, &'static str> {
    let half_extents = [
        EXIT_HALF_WIDTH_M,
        EXIT_BODY_HEIGHT_M / 2.,
        EXIT_HALF_WIDTH_M,
    ];
    let centre = [
        f64::from(position.x),
        f64::from(position.y) + half_extents[1],
        f64::from(position.z),
    ];
    let shape = dynamic_collision::Geometry::Box {
        half_extents,
        radius: 0.,
    };
    let limits = dynamic_collision::QueryLimits::default();
    let mut support_budget = limits.max_support_points;
    let actor = u64::from(0x0380_0000 | u32::from(player));
    for body in snapshot.bodies().iter().filter(|body| {
        body.target.key.id != actor
            && (characters || body.target.kind != acquisition_volume_damage::TargetKind::Character)
    }) {
        if dynamic_collision::geometry::penetrates(
            &shape,
            dynamic_collision::Pose::at(centre),
            &body.shape,
            body.pose,
            limits,
            &mut support_budget,
        )? {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
#[path = "bunker_exit_tests.rs"]
mod exit_tests;

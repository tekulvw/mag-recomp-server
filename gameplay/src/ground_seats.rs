//! Source-bound ground seating. All model seats and exit offsets are external.
use crate::{character_seats::Count, seated_death::SeatIdentity, *};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PassengerSeat {
    pub vehicle_index: u16,
    pub seat: u8,
}
impl PassengerSeat {
    pub(crate) fn character_state(self) -> replication::CharacterState {
        replication::CharacterState {
            state: 14,
            stance: 0,
            user_data: [1, self.vehicle_index as u8, self.seat],
        }
    }
}
impl Active {
    pub(crate) fn is_mounted(&self) -> bool {
        self.mounted_seat.is_some() || self.ground_seat.is_some() || self.helo_seat.is_some()
    }
}
/// No exit of a vehicle has room for anyone now.
pub(crate) const EXIT_BLOCKED: &str = "ground_exit_no_qualified_current_candidate";

impl<W: Write> Engine<W> {
    /// A terminal owned redeploy does not need a physical manual-exit route.
    /// Resolve the current Ground allocation before sampling its notice flag.
    pub(crate) fn ground_redeploy_association(
        &self,
        actor: &Active,
    ) -> Result<protocol::VictimWasMounted, &'static str> {
        let seat = actor.ground_seat.ok_or("ground_redeploy_seat_required")?;
        if actor.mounted_seat.is_some()
            || actor.mounted_bunker.is_some()
            || actor.helo_seat.is_some()
        {
            return Err("ground_redeploy_conflicting_mount");
        }
        let catalog = self
            .ground_vehicles
            .as_ref()
            .ok_or("ground_redeploy_catalog_required")?;
        let vehicle = catalog
            .vehicle(seat.vehicle_index)
            .ok_or("ground_redeploy_vehicle_missing")?;
        let supported = vehicle.passenger_seats.contains(&seat.seat)
            || catalog
                .driver_seat(seat.vehicle_index)
                .is_some_and(|driver| driver.seat == seat.seat)
            || catalog
                .seat_gun(seat.vehicle_index, seat.seat.into())
                .is_some();
        if !supported
            || !self.ground_vehicle_creation_complete(actor.ground_vehicle_batch)
            || self.current_ground_vehicle(seat.vehicle_index).is_none()
            || self
                .seat_holders()
                .filter(|other| {
                    other.world == actor.reservation.world
                        && other.seat == SeatIdentity::Ground(seat)
                })
                .count()
                != 1
        {
            return Err("ground_redeploy_occupant_unbound");
        }
        // Retail GetAssociatedVehicle requires state14 and a current allocation,
        // independently of its HP, operational state or occupant visibility.
        Ok(
            if actor
                .owner_fields
                .state
                .is_some_and(|state| state.state == 14)
            {
                protocol::VictimWasMounted::AssociatedVehicle
            } else {
                protocol::VictimWasMounted::NoAssociatedVehicle
            },
        )
    }

    pub(crate) fn ground_seat_position(
        &self,
        seat: PassengerSeat,
    ) -> Result<replication::CharacterPosition, &'static str> {
        let runtime = self
            .ground_runtime
            .as_ref()
            .ok_or("dynamic_body_mount_vehicle_unavailable")?;
        self.ground_seat_position_in(seat, runtime)
    }

    pub(crate) fn ground_seat_position_in(
        &self,
        seat: PassengerSeat,
        runtime: &crate::acquisition_ground_runtime::Runtime,
    ) -> Result<replication::CharacterPosition, &'static str> {
        let vehicle = self
            .current_ground_vehicle_in(seat.vehicle_index, runtime)
            .ok_or("dynamic_body_mount_vehicle_unavailable")?;
        if let Some(turret) = seat
            .gun_key()
            .and_then(|key| self.ground_turret_policy(key))
        {
            return turret.position(&vehicle);
        }
        Ok(vehicle.position)
    }

    pub(crate) fn ground_exit(
        &self,
        vehicle: &ground_vehicles::Creation,
        actor_player: u16,
    ) -> Result<vehicle_exit::BunkerExit, &'static str> {
        self.ground_exit_with_reserved(vehicle, actor_player, &[])
    }

    pub(crate) fn ground_exit_with_reserved(
        &self,
        vehicle: &ground_vehicles::Creation,
        actor_player: u16,
        reserved: &[replication::CharacterPosition],
    ) -> Result<vehicle_exit::BunkerExit, &'static str> {
        let exit = vehicle.exit_policy().ok_or("ground_exit_policy_required")?;
        let mut selected = exit.exit_unplaced(u32::MAX)?;
        // Existing stationary offsets only identify model candidates. At an
        // Escort's current pose, independently ground and qualify each one.
        let world = self.collision_world.as_ref().filter(|scene| {
            scene.stats().triangles != 0
                && self
                    .spawn_catalog
                    .as_ref()
                    .is_some_and(|spawn| spawn.map_name() == scene.metadata().map_name)
        });
        // Nobody drives this one, so its authored exit serves until bots have
        // sat in vehicles: they may stand there, or leave with others. Without
        // the map's geometry it still does: nobody is kept in.
        if self.ground_driver_seat(vehicle.index).is_none()
            && (world.is_none() || !self.bot_registry.ground_seats_used)
        {
            let inside = selected.position.validate();
            return inside.map(|()| selected).map_err(|_| EXIT_BLOCKED);
        }
        let world = world.ok_or("ground_exit_current_geometry_required")?;
        let dynamic = self
            .dynamic_body_resources
            .as_ref()
            .map(|_| self.dynamic_collision_snapshot(u32::MAX))
            .transpose()?;
        let pose = [vehicle.position.x, vehicle.position.y, vehicle.position.z].map(f64::from);
        let limits = dynamic_collision::QueryLimits::default();
        let mut dynamic_budget = limits.max_support_points;
        let mut static_budget = 1_000_000;
        let character_half_extents = [0.35, 0.9, 0.35];

        for (index, candidate) in exit.candidates.iter().enumerate() {
            let offset = exit
                .transform
                .rotate(candidate.ranking_offset)
                .map(f64::from);
            let [x, y, z] = std::array::from_fn(|axis| pose[axis] + offset[axis]);
            // Beyond the edge of the world there is no place.
            if [x, z].iter().any(|v| !(0. ..2048.).contains(v)) {
                continue;
            }
            let Some(floor) = world
                .raycast_segment_bounded([x, y + 1.8, z], [x, y - 50., z], &mut static_budget)
                .map_err(|_| "ground_exit_static_query_failed")?
                .nearest
            else {
                continue;
            };
            if (floor.position[1] - y).abs() > 2.5 {
                continue;
            }
            let grounded = correction_ack::quantized(replication::CharacterPosition {
                x: x as f32,
                y: (floor.position[1] + 0.1) as f32,
                z: z as f32,
            })?;
            let [x_wire, y_wire, z_wire] = [grounded.x, grounded.y, grounded.z].map(f64::from);
            let Some(wire_floor) = world
                .raycast_segment_bounded(
                    [x_wire, y_wire + 1.8, z_wire],
                    [x_wire, y_wire - 50., z_wire],
                    &mut static_budget,
                )
                .map_err(|_| "ground_exit_static_query_failed")?
                .nearest
            else {
                continue;
            };
            if !(0. ..=0.2).contains(&(y_wire - wire_floor.position[1])) {
                continue;
            }
            if reserved
                .iter()
                .any(|other| ground_exits::overlaps(*other, grounded))
            {
                continue;
            }
            let centre = [x_wire, y_wire + character_half_extents[1], z_wire];
            // AABBs conservatively enclose the selected standing body and
            // native LOS sphere. Borders and unresolved geometry deny exits.
            if world
                .sweep_aabb(centre, centre, character_half_extents, &mut static_budget)
                .map_err(|_| "ground_exit_static_query_failed")?
                .is_some()
                || world
                    .sweep_aabb([x, y, z], pose, [0.25; 3], &mut static_budget)
                    .map_err(|_| "ground_exit_static_query_failed")?
                    .is_some()
            {
                continue;
            }
            if let Some(dynamic) = &dynamic {
                let actor = u64::from(0x0380_0000 | u32::from(actor_player));
                let upright = dynamic_collision::Geometry::Box {
                    half_extents: character_half_extents,
                    radius: 0.,
                };
                let mut occupied = false;
                for body in dynamic
                    .bodies()
                    .iter()
                    .filter(|body| body.target.key.id != actor)
                {
                    if self.touching_is_occupied(dynamic_collision::geometry::penetrates(
                        &upright,
                        dynamic_collision::Pose::at(centre),
                        &body.shape,
                        body.pose,
                        limits,
                        &mut dynamic_budget,
                    ))? {
                        occupied = true;
                        break;
                    }
                }
                if occupied {
                    continue;
                }
            }
            selected.candidate_index = index;
            selected.position = grounded;
            return Ok(selected);
        }
        Err(EXIT_BLOCKED)
    }

    // Ground's original cap is bounded by passenger slots. With all physical
    // seats qualified, use the APC occupancy validated by the turret rules.
    fn seating_capacity(&self, vehicle: &ground_vehicles::Creation) -> Option<u8> {
        if self
            .ground_vehicles
            .as_ref()?
            .seat_gun(vehicle.index, 2)
            .is_some()
        {
            Some(16)
        } else {
            vehicle.maximum_occupancy
        }
    }

    pub(crate) fn ground_occupancy_full(
        &self,
        vehicle: &ground_vehicles::Creation,
        count: Count,
    ) -> bool {
        let occupants = self
            .ground_occupants(vehicle.index, count)
            .filter(|holder| !holder.unseen)
            .count();
        occupants >= usize::from(self.seating_capacity(vehicle).unwrap_or(1))
    }

    /// The squads whose spawn points include `vehicle`.
    pub(crate) fn ground_vehicle_squads(
        &self,
        vehicle: &ground_vehicles::Creation,
    ) -> std::collections::BTreeSet<u16> {
        self.spawn_catalog
            .iter()
            .flat_map(|spawns| &spawns.map_pool().squads)
            .filter(|squad| squad.available.contains(&vehicle.spawn_point_index))
            .map(|squad| squad.index)
            .collect()
    }

    /// A vehicle that is a squad's spawn point holds eight seats for every
    /// squad whose spawn points include it. A character of one of those squads
    /// may always take a free seat. Anyone else may take one only while more
    /// seats are free than the squads still hold, counting the seats their
    /// members already fill. The client applies the same rule before it offers
    /// "enter vehicle", so this refuses only requests the client would not send.
    pub(crate) fn ground_seat_reserved_for_other_squads(
        &self,
        vehicle: &ground_vehicles::Creation,
        actor: &Active,
        count: Count,
    ) -> bool {
        const SEATS_PER_SQUAD: usize = 8;
        let Some(cap) = self.seating_capacity(vehicle) else {
            return false;
        };
        let squads = self.ground_vehicle_squads(vehicle);
        if squads.is_empty() || squads.contains(&actor.squad_catalog.squad_index()) {
            return false;
        }
        let occupants: Vec<_> = self
            .ground_occupants(vehicle.index, count)
            .filter(|holder| !holder.unseen)
            .collect();
        let squad_occupants = occupants
            .iter()
            .filter(|other| squads.contains(&other.squad))
            .count();
        let free = usize::from(cap).saturating_sub(occupants.len());
        let held = (SEATS_PER_SQUAD * squads.len()).saturating_sub(squad_occupants);
        free <= held
    }

    /// Before combat or without port rules, substitute the lowest free
    /// passenger seat. Otherwise the client keeps requesting the same port.
    ///
    /// Active ports pass through. For an unserved port, `None` leaves
    /// the request to be refused when no passenger seat is free or
    /// the actor is already a passenger. The client asks from a passenger seat
    /// only when no wheel or gun is open to it, and another passenger seat
    /// would be a pointless move.
    pub(crate) fn ground_gunport_substitute(
        &self,
        actor: &Active,
        vehicle_index: u16,
        requested: u32,
        now: Duration,
    ) -> Option<u8> {
        let catalog = self.ground_vehicles.as_ref()?;
        let inactive = (2..=4).contains(&requested)
            && catalog.seat_gun(vehicle_index, requested).is_some()
            && (!self.match_started || !self.round_combat_allowed(now));
        if !inactive && !catalog.is_unserved_gunport(vehicle_index, requested) {
            return None;
        }
        let seats = &catalog.vehicle(vehicle_index)?.passenger_seats;
        if actor
            .ground_seat
            .is_some_and(|own| own.vehicle_index == vehicle_index && seats.contains(&own.seat))
        {
            return None;
        }
        let taken = |seat: u8| {
            let seat = PassengerSeat {
                vehicle_index,
                seat,
            };
            self.seat_holders()
                .any(|other| other.seat == SeatIdentity::Ground(seat))
        };
        seats.iter().copied().filter(|seat| !taken(*seat)).min()
    }

    pub(crate) fn ground_passenger_seat(
        &self,
        vehicle: &ground_vehicles::Creation,
    ) -> Option<PassengerSeat> {
        vehicle.maximum_occupancy?;
        if self.ground_occupancy_full(vehicle, Count::Everyone) {
            return None;
        }
        let occupants: Vec<u8> = self
            .ground_occupants(vehicle.index, Count::Everyone)
            .map(|holder| holder.seat.number())
            .collect();
        vehicle
            .passenger_seats
            .iter()
            .copied()
            .filter(|seat| !occupants.contains(seat))
            .max()
            .map(|seat| PassengerSeat {
                vehicle_index: vehicle.index,
                seat,
            })
    }
}

/// Shared mounted state plus an optional common owner grant or revocation.
pub(crate) fn transition(
    sequence: u32,
    timestamp_ms: u32,
    player: u16,
    state: replication::CharacterState,
    exit: Option<vehicle_exit::BunkerExit>,
    authority: Option<(u16, u16)>,
    profile: wire_profile::WireProfile,
) -> Result<Vec<u8>, &'static str> {
    transition_with_turret(
        sequence,
        timestamp_ms,
        player,
        state,
        exit,
        (authority, None),
        profile,
    )
}

pub(crate) fn transition_with_turret(
    sequence: u32,
    timestamp_ms: u32,
    player: u16,
    state: replication::CharacterState,
    exit: Option<vehicle_exit::BunkerExit>,
    owners: (Option<(u16, u16)>, Option<ground_vehicles::TurretUpdate>),
    profile: wire_profile::WireProfile,
) -> Result<Vec<u8>, &'static str> {
    transition_guns(
        sequence,
        timestamp_ms,
        player,
        state,
        exit,
        (owners.0, owners.1, None),
        profile,
    )
}

type GunChanges = (
    Option<(u16, u16)>,
    Option<ground_vehicles::TurretUpdate>,
    Option<u16>,
);

pub(crate) fn transition_guns(
    sequence: u32,
    timestamp_ms: u32,
    player: u16,
    state: replication::CharacterState,
    exit: Option<vehicle_exit::BunkerExit>,
    (authority, turret, release): GunChanges,
    profile: wire_profile::WireProfile,
) -> Result<Vec<u8>, &'static str> {
    if sequence <= 1 || player >= 256 {
        return Err("invalid_ground_seat_transition");
    }
    let mut bits = replication::BitWriter::with_profile(profile);
    replication::UpdateHeader {
        sequence,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: (1 << 3) | (u32::from(authority.is_some() || turret.is_some()) << 1),
        timestamp_ms,
    }
    .encode(&mut bits)?;
    if let Some(mut turret) = turret {
        if let Some(old) = release {
            ground_vehicles::TurretUpdate {
                index: old,
                turret_owner: Some(u16::MAX),
                ..Default::default()
            }
            .write_row(&mut bits)?;
        }
        if let Some((index, owner)) = authority {
            if index != ground_turrets::vehicle_of(turret.index) {
                return Err("ground_seat_authority_index_mismatch");
            }
            if index == turret.index {
                turret.driver_owner = Some(owner);
            } else {
                ground_vehicles::TurretUpdate {
                    index,
                    driver_owner: Some(owner),
                    ..Default::default()
                }
                .write_row(&mut bits)?;
            }
        }
        turret.write_row(&mut bits)?;
        bits.write(0, 1)?;
    } else if let Some((vehicle, owner)) = authority {
        ground_vehicles::write_owner_field(&mut bits, vehicle, owner)?;
    }
    bits.write(1, 1)?;
    bits.write(player.into(), 16)?;
    for field in 0..22 {
        bits.write(
            u32::from(field == 4 || (exit.is_some() && [5, 7].contains(&field))),
            1,
        )?;
        match field {
            4 => state.encode(&mut bits)?,
            5 => {
                if let Some(exit) = exit {
                    exit.position.encode(&mut bits)?;
                }
            }
            7 => {
                if let Some(exit) = exit {
                    bits.write(exit.packed_yaw.into(), 10)?;
                }
            }
            _ => (),
        }
    }
    bits.write(0, 1)?;
    Ok(bits.finish())
}

/// How long after a client's last update its position still counts as current
/// for a mount, where idle updates confirm it. A client that stands still
/// sends one update about every 1,050 ms, so this allows for one lost update.
/// It is this server's policy, not a retail constant.
pub(crate) const MAXIMUM_MOUNT_UPDATE_AGE_MS: u64 = 2_500;

/// Manual remounting has no implicit model radius or freshness timeout.
///
/// With `idle_updates_confirm` the age counts from the client's last update
/// instead of its last position, because a client that stands still leaves
/// the position out. The vehicle's own limit applies only where it is longer
/// than `MAXIMUM_MOUNT_UPDATE_AGE_MS`. A position the server set does not
/// count until the client reports one.
pub(crate) fn authorize_mount_position(
    active: &Active,
    vehicle: &ground_vehicles::Creation,
    now: Duration,
    idle_updates_confirm: bool,
) -> Result<(), &'static str> {
    let distance = vehicle
        .maximum_mount_distance_m
        .ok_or("ground_mount_distance_policy_required")?;
    let policy_age = vehicle
        .maximum_mount_position_age_ms
        .ok_or("ground_mount_freshness_policy_required")?;
    let sample = active
        .tracking
        .sample
        .ok_or("ground_mount_position_unavailable")?;
    let (current_at_ms, maximum_age) = if idle_updates_confirm {
        (
            active
                .tracking
                .client_confirmed_at_ms()
                .ok_or("ground_mount_position_stale")?,
            policy_age.max(MAXIMUM_MOUNT_UPDATE_AGE_MS),
        )
    } else {
        (sample.received_at_ms, policy_age)
    };
    let age = (now.as_millis() as u64)
        .checked_sub(current_at_ms)
        .ok_or("ground_mount_position_stale")?;
    if age > maximum_age
        || (matches!(
            sample.origin,
            player_tracking::PositionOrigin::ClientReported
        ) && (sample.client_sequence != Some(active.tracking.accepted_position_sequence)
            || sample
                .client_sequence
                .is_none_or(|sequence| sequence > active.latest_owner_sequence)))
    {
        return Err("ground_mount_position_stale");
    }
    sample.position.validate()?;
    let delta = [
        sample.position.x - vehicle.position.x,
        sample.position.y - vehicle.position.y,
        sample.position.z - vehicle.position.z,
    ];
    let squared = delta
        .iter()
        .map(|value| f64::from(*value).powi(2))
        .sum::<f64>();
    if squared > f64::from(distance).powi(2) {
        return Err("ground_mount_out_of_range");
    }
    Ok(())
}

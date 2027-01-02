//! Native seats event planning; authoritative state is read-only.
use super::*;
use crate::character_seats::Count;

pub(super) fn mount_seat<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    request: protocol::MountSeat,
) -> Result<Value, &'static str> {
    if request.vehicle_id >> 24 == 1 {
        return ground_mount(ctx, plan, request);
    }
    if ctx.engine.indexed_hospital_seats() {
        return super::bunker_seats::mount(ctx, plan, request);
    }
    let active = ctx.active;
    let now = ctx.now;
    let next_sequence = ctx.next_sequence;
    let history_available = ctx.history_available;
    let eligible = active.entered_game
        && active.ready_for_updates
        && active.life.is_alive()
        && active.emplacement_creation.is_some()
        && ctx
            .engine
            .bunker_world
            .as_ref()
            .and_then(structures::BunkerWorld::canonical_alpha_team)
            .is_some_and(|team| team == active.team());
    let valid = request.vehicle_id == 0x0d000000
        && request.character_id == (0x03800000 | u32::from(active.reservation.player))
        && request.seat_id <= 8;
    if active.ground_seat.is_some() {
        plan.gameplay_denial = Some("must_exit_current_seat");
    } else if eligible && valid && ctx.engine.bunker_exit_policy.is_none() {
        plan.gameplay_denial = Some("bunker_exit_policy_required");
    } else if eligible && valid {
        let seat = request.seat_id as u8;
        if active.mounted_seat == Some(seat) {
            plan.outgoing = active.last_seat_transition();
        } else if ctx
            .engine
            .peers
            .values()
            .any(|p| p.mounted_seat == Some(seat))
        {
            plan.gameplay_denial = Some(if seat == 0 {
                "alpha_turret_occupied"
            } else {
                "alpha_passenger_seat_occupied"
            });
        } else if ctx.engine.maximum_players == 1 && active.is_mounted() {
            plan.gameplay_denial = Some("must_exit_current_seat");
        } else if !history_available {
            plan.gameplay_denial = Some("replication_history_limit");
        } else {
            let delta = replication::AlphaSeatTransition {
                sequence: next_sequence,
                timestamp_ms: now.as_millis() as u32,
                action: replication::AlphaSeatAction::Mount {
                    seat,
                    client_index: active.reservation.player,
                },
            }
            .encode_for_player_with_ownership_with_profile(
                active.reservation.player,
                Some(
                    ctx.engine
                        .alpha_ownership_after(active.reservation.player, Some(seat)),
                ),
                ctx.engine.wire_profile,
            )?;
            plan.outgoing = Some(delta.clone());
            plan.replication.seat_transition = Some(delta);
            plan.session.new_mounted_seat = Some(Some(seat));
        }
    } else if !valid {
        plan.gameplay_denial = Some("invalid_alpha_mount_target");
    }
    Ok(json!({"type":"mount_seat","vehicle_id":request.vehicle_id,
        "seat_id":request.seat_id,"character_id":request.character_id,
        "eligible":eligible,"transition_sent":plan.replication.seat_transition.is_some(),
        "already_mounted":active.mounted_seat}))
}

/// How long after a player is put in a seat an exit that names another seat of
/// that vehicle is taken for a leftover from the earlier seat. A client whose
/// exit is not answered repeats it once a second (docs/seated-death-dismount.md),
/// so its last repeat reaches the server within about a second, plus the round
/// trip, of the update that seats it anew; two periods cover that. A client
/// that really shows another seat keeps showing it (over 20 s in a lab run), so
/// its player gets out on a later press.
const EARLIER_SEAT_EXIT_WINDOW: Duration = Duration::from_secs(2);

pub(super) fn dismount_seat<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    request: protocol::DismountSeat,
) -> Result<Value, &'static str> {
    // The seat the server holds this character in, in the vehicle it asks to
    // leave. Exits act on this seat only. The client may show another one: a
    // gunport request can be given a different seat than it named, and the
    // client stays where it was if that seat looks taken to it.
    // A dead occupant is answered for the seat its death released.
    let in_vehicle = |seat: &crate::seated_death::SeatIdentity| seat.in_vehicle_of(&request);
    let terminal = ctx
        .active
        .terminal_seat
        .filter(|_| !ctx.active.life.is_alive())
        .filter(in_vehicle);
    let server_seat = terminal.or(ctx.active.seat_identity().filter(in_vehicle));
    let earlier_seat = terminal.is_none()
        && request.character_id == (0x0380_0000 | u32::from(ctx.active.reservation.player))
        && server_seat.is_some_and(|seat| u32::from(seat.number()) != request.seat_id)
        // While the update of its seat waits to be sent, the client cannot
        // mean the seat it was given.
        && (ctx.active.seat_update_waiting()
            || ctx.active.seat_since.is_some_and(|since| {
                ctx.now.saturating_sub(since) < EARLIER_SEAT_EXIT_WINDOW
            }));
    let mut decoded = if earlier_seat {
        plan.gameplay_denial = Some("exit_names_earlier_seat");
        json!({"type":"dismount_seat","vehicle_id":request.vehicle_id,
            "seat_id":request.seat_id,"transition_sent":false})
    } else if let Some(seat) = terminal {
        replay_terminal_exit(ctx, plan, request, seat)?
    } else if request.vehicle_id >> 24 == 2 {
        helo_dismount(ctx, plan, request)?
    } else if request.vehicle_id >> 24 == 1 {
        ground_dismount(ctx, plan, request)?
    } else if ctx.engine.indexed_hospital_seats() {
        super::bunker_seats::dismount(ctx, plan, request)?
    } else {
        alpha_dismount(ctx, plan, request)?
    };
    if let Some(seat) = server_seat.map(crate::seated_death::SeatIdentity::number)
        && u32::from(seat) != request.seat_id
    {
        // `seat_id` is the seat the request named.
        decoded["server_seat"] = json!(seat);
    }
    Ok(decoded)
}

fn alpha_dismount<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    request: protocol::DismountSeat,
) -> Result<Value, &'static str> {
    let active = ctx.active;
    let now = ctx.now;
    let next_sequence = ctx.next_sequence;
    let history_available = ctx.history_available;
    let exit = ctx
        .engine
        .bunker_exit_policy
        .as_ref()
        .map(|policy| policy.exit(request.camera_yaw))
        .transpose()?;
    let eligible = active.entered_game
        && active.ready_for_updates
        && active.life.is_alive()
        && active.emplacement_creation.is_some();
    let valid = request.vehicle_id == 0x0d000000
        && request.character_id == (0x03800000 | u32::from(active.reservation.player));
    if eligible && valid && exit.is_none() {
        plan.gameplay_denial = Some("bunker_exit_policy_required");
    } else if eligible && valid {
        let exit = exit.unwrap();
        if active.mounted_seat.is_some() {
            if !history_available {
                plan.gameplay_denial = Some("replication_history_limit");
            } else {
                let delta = replication::AlphaSeatTransition {
                    sequence: next_sequence,
                    timestamp_ms: now.as_millis() as u32,
                    action: replication::AlphaSeatAction::Exit {
                        yaw: exit.packed_yaw,
                        position: exit.position,
                    },
                }
                .encode_for_player_with_ownership_with_profile(
                    active.reservation.player,
                    Some(
                        ctx.engine
                            .alpha_ownership_after(active.reservation.player, None),
                    ),
                    ctx.engine.wire_profile,
                )?;
                plan.outgoing = Some(delta.clone());
                plan.replication.seat_transition = Some(delta);
                plan.session.new_mounted_seat = Some(None);
                plan.session.last_exit = Some(request);
                plan.session.exit_yaw = Some(exit.packed_yaw);
                plan.session.server_position =
                    Some((exit.position, player_tracking::PositionOrigin::ServerExit));
            }
        } else if !active.is_mounted() && active.last_exit == Some(request) {
            plan.outgoing = active.last_seat_transition();
        } else {
            plan.gameplay_denial = Some("alpha_seat_not_owned");
        }
    } else if !valid {
        plan.gameplay_denial = Some("invalid_alpha_exit_target");
    }
    Ok(
        json!({"type":"dismount_seat","vehicle_id":request.vehicle_id,
        "seat_id":request.seat_id,"character_id":request.character_id,
        "camera_yaw":request.camera_yaw,"eligible":eligible,
        "transition_sent":plan.replication.seat_transition.is_some(),"exit_policy":"operator_supplied_model_relative_clearance_deferred",
        "exit_candidate":exit.map(|value| value.candidate_index)}),
    )
}

fn helo_dismount<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    request: protocol::DismountSeat,
) -> Result<Value, &'static str> {
    let active = ctx.active;
    if !ctx.accepted_client_route || !ctx.history_available {
        plan.gameplay_denial = Some("domination_helo_exit_route_unavailable");
    } else if !active.is_mounted() && active.last_exit == Some(request) {
        plan.outgoing = active.last_seat_transition();
    } else {
        match ctx
            .engine
            .prepare_manual_helo_exit(active, request, ctx.next_sequence, ctx.now)
        {
            Ok(exit) => {
                plan.helo_runtime = Some(exit.fleet);
                if let Some((pose, packet)) = exit.transition {
                    plan.outgoing = Some(packet.clone());
                    plan.replication.seat_transition = Some(packet);
                    plan.session.new_helo_seat = Some(None);
                    plan.session.last_exit = Some(request);
                    plan.session.exit_yaw = Some(pose.packed_yaw);
                    plan.session.server_position =
                        Some((pose.position, player_tracking::PositionOrigin::ServerExit));
                } else {
                    plan.gameplay_denial = Some("domination_helo_disembark_unresolved");
                }
            }
            Err(code) => plan.gameplay_denial = Some(code),
        }
    }
    Ok(
        json!({"type":"helo_dismount", "vehicle_id":request.vehicle_id, "seat_id":request.seat_id,
        "transition_sent":plan.replication.seat_transition.is_some()}),
    )
}

/// A request for a seat of a ground vehicle, as the admission rule reads it.
pub(crate) struct GroundMountRequest {
    pub vehicle: u16,
    pub seat: u8,
    pub character: u32,
    pub accepted_route: bool,
    pub history_available: bool,
}

impl GroundMountRequest {
    /// A number that names no vehicle becomes a request of nobody's, and a seat
    /// number too high for a byte one no vehicle has.
    pub(super) fn new(
        request: protocol::MountSeat,
        accepted_route: bool,
        history_available: bool,
    ) -> Self {
        let vehicle = request.vehicle_id as u16;
        let named = request.vehicle_id == 0x0100_0000 | u32::from(vehicle);
        Self {
            vehicle,
            seat: u8::try_from(request.seat_id).unwrap_or(u8::MAX),
            character: if named { request.character_id } else { 0 },
            accepted_route,
            history_available,
        }
    }
}

/// The control roles of one physical seat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct GroundRoles {
    pub driver: bool,
    pub gunner: bool,
}

impl<W: Write> Engine<W> {
    pub(crate) fn ground_roles(&self, vehicle: u16, seat: u32) -> GroundRoles {
        GroundRoles {
            driver: self
                .ground_driver_seat(vehicle)
                .is_some_and(|driver| u32::from(driver.seat) == seat),
            gunner: self
                .ground_vehicles
                .as_ref()
                .is_some_and(|catalog| catalog.seat_gun(vehicle, seat).is_some()),
        }
    }

    /// Why `actor` is refused the seat it asks for, if it is, with the
    /// occupants in `count` taking up room.
    pub(crate) fn ground_mount_denial(
        &self,
        actor: &Active,
        request: &GroundMountRequest,
        count: Count,
        now: Duration,
    ) -> Option<&'static str> {
        if let Some(denial) = self.ground_seat_denial(actor, request, count, now) {
            return Some(denial);
        }
        let aboard = actor
            .ground_seat
            .is_some_and(|seat| seat.vehicle_index == request.vehicle);
        if !aboard
            && let Some(vehicle) = self.current_ground_vehicle(request.vehicle)
            && let Err(code) = ground_seats::authorize_mount_position(
                actor,
                &vehicle,
                now,
                self.idle_updates_confirm_mount_position(),
            )
        {
            return Some(code);
        }
        (!request.history_available).then_some("replication_history_limit")
    }

    /// Whether `actor` could have `seat` of `vehicle` if it were at the door
    /// and any bot in its way had moved: [`Self::ground_mount_denial`] without
    /// where the player is and what its client still has to confirm.
    pub(crate) fn may_have_ground_seat(
        &self,
        actor: &Active,
        vehicle: u16,
        seat: u8,
        now: Duration,
    ) -> bool {
        let request = GroundMountRequest {
            vehicle,
            seat,
            character: 0x0380_0000 | u32::from(actor.reservation.player),
            accepted_route: true,
            history_available: true,
        };
        self.ground_seat_denial(actor, &request, Count::PlayersOnly, now)
            .is_none()
    }

    fn ground_seat_denial(
        &self,
        actor: &Active,
        request: &GroundMountRequest,
        count: Count,
        now: Duration,
    ) -> Option<&'static str> {
        let &GroundMountRequest {
            vehicle: index,
            seat,
            accepted_route,
            ..
        } = request;
        let taken = self.ground_roles(index, seat.into());
        let own = actor
            .ground_seat
            .filter(|seat| seat.vehicle_index == index)
            .map(|seat| seat.seat);
        let left = own
            .map(|seat| self.ground_roles(index, seat.into()))
            .unwrap_or_default();
        if (taken.gunner || left.gunner) && (!accepted_route || !self.round_combat_allowed(now)) {
            return Some("ground_turret_mount_not_allowed");
        }
        if (taken.driver || left.driver) && (!accepted_route || self.match_terminal.is_some()) {
            return Some("ground_driver_mount_not_allowed");
        }
        let sender = 0x0380_0000 | u32::from(actor.reservation.player);
        let Some(vehicle) = self
            .current_ground_vehicle(index)
            .filter(|vehicle| {
                taken.driver || taken.gunner || vehicle.passenger_seats.contains(&seat)
            })
            .filter(|_| seat < 16 && request.character == sender)
        else {
            let gunport = self
                .ground_vehicles
                .as_ref()
                .is_some_and(|catalog| catalog.is_unserved_gunport(index, seat.into()));
            return Some(if gunport {
                "ground_gunport_not_served"
            } else {
                "invalid_ground_mount_target"
            });
        };
        // Already in the vehicle, and asking for another of its seats.
        let changes = own.is_some_and(|own| own != seat);
        if !self.ground_vehicle_is_operational(index) {
            Some("ground_vehicle_not_operational")
        } else if !actor.entered_game || !actor.ready_for_updates || !actor.life.is_alive() {
            Some("ground_mount_requires_living_actor")
        } else if actor.is_mounted() && !changes {
            Some("must_exit_current_seat")
        } else if actor.ground_vehicle_batch < self.ground_vehicles.as_ref()?.batch_count() {
            Some("ground_vehicle_creation_required")
        } else if vehicle.team != actor.team()
            || vehicle.faction != actor.reservation.character.faction
        {
            Some("passenger_vehicle_side_mismatch")
        } else if taken.driver && self.wheel_is_another_squads(&vehicle, actor) {
            Some("ground_wheel_of_another_squad")
        } else if vehicle.exit_policy().is_none() {
            Some("ground_exit_policy_required")
        } else if self.wheel_is_promised(actor, index, seat)
            || self
                .ground_occupants(index, count)
                .any(|holder| holder.seat.number() == seat)
        {
            Some("ground_passenger_seat_occupied")
        } else if !changes && self.ground_occupancy_full(&vehicle, count) {
            Some("ground_passenger_seats_full")
        } else if !changes && self.ground_seat_reserved_for_other_squads(&vehicle, actor, count) {
            Some("ground_seats_reserved_for_other_squads")
        } else {
            None
        }
    }
}

fn ground_mount<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    requested: protocol::MountSeat,
) -> Result<Value, &'static str> {
    let active = ctx.active;
    if ctx.accepted_client_route
        && let Some(wait) = ctx.engine.wheel_waits(requested, ctx.now)
    {
        plan.wheel_pause = Some(requested.vehicle_id as u16);
        return Ok(
            json!({"type":"mount_seat","vehicle_id":requested.vehicle_id,
            "seat_id":requested.seat_id,"transition_sent":false,"wheel_pause_ms":wait}),
        );
    }
    // Every check below applies to the seat the player would be given.
    let substitute = ctx.engine.ground_gunport_substitute(
        active,
        requested.vehicle_id as u16,
        requested.seat_id,
    );
    let request = protocol::MountSeat {
        seat_id: substitute.map_or(requested.seat_id, u32::from),
        ..requested
    };
    let index = request.vehicle_id as u16;
    let taken = ctx.engine.ground_roles(index, request.seat_id);
    let left = active
        .ground_seat
        .filter(|seat| seat.vehicle_index == index)
        .map(|seat| ctx.engine.ground_roles(index, seat.seat.into()))
        .unwrap_or_default();
    let denial = ctx.engine.ground_mount_denial(
        active,
        &GroundMountRequest::new(request, ctx.accepted_client_route, ctx.history_available),
        Count::Everyone,
        ctx.now,
    );
    if let Some(denial) = denial {
        plan.gameplay_denial = Some(denial);
    } else {
        let seat = ground_seats::PassengerSeat {
            vehicle_index: index,
            seat: request.seat_id as u8,
        };
        let turret = if taken.gunner || left.gunner {
            let gun = if taken.gunner {
                Some(seat)
            } else {
                active.ground_seat
            };
            let key = gun
                .and_then(|s| s.gun_key())
                .ok_or("ground_turret_seat_required")?;
            match stage_ground_turret_seat(ctx, plan, key, taken.gunner) {
                Ok(update) => Some(update),
                Err(reason) => {
                    plan.gameplay_denial = Some(reason);
                    return Ok(
                        json!({"type":"mount_seat","vehicle_id":request.vehicle_id,"seat_id":requested.seat_id,"transition_sent":false}),
                    );
                }
            }
        } else {
            None
        };
        let authority = if taken.driver {
            // In this server the authenticated reservation slot is also the
            // assigned connection client index.
            let mut runtime = ctx
                .engine
                .ground_runtime
                .clone()
                .ok_or("ground_vehicle_runtime_required")?;
            runtime.begin_driver(seat.vehicle_index, ctx.now.as_millis() as u64)?;
            plan.ground_runtime = Some(runtime);
            Some((seat.vehicle_index, active.reservation.player))
        } else if left.driver {
            Some((seat.vehicle_index, ground_vehicles::SERVER_OWNER))
        } else {
            None
        };
        // Both grants change in the same recorded transition. A refused move
        // never takes the old gun away.
        if left.gunner && taken.gunner {
            plan.ground_gun_left = active.ground_seat.and_then(|s| s.gun_key());
        }
        let packet = ground_seats::transition_guns(
            ctx.next_sequence,
            ctx.now.as_millis() as u32,
            active.reservation.player,
            seat.character_state(),
            None,
            (authority, turret, plan.ground_gun_left),
            ctx.engine.wire_profile,
        )?;
        plan.outgoing = Some(packet.clone());
        plan.replication.seat_transition = Some(packet);
        plan.session.new_ground_seat = Some(Some(seat));
        if taken.gunner {
            plan.session.server_position = Some((
                ctx.engine.ground_seat_position(seat)?,
                player_tracking::PositionOrigin::ServerMount,
            ));
        }
    }
    let transition_sent = plan.replication.seat_transition.is_some();
    let mut decoded = json!({"type":"mount_seat","vehicle_id":request.vehicle_id,"seat_id":requested.seat_id,"transition_sent":transition_sent});
    if let Some(seat) = substitute.filter(|_| transition_sent) {
        decoded["seat_given"] = json!(seat);
    }
    Ok(decoded)
}
fn stage_ground_turret_seat<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    index: u16,
    entering: bool,
) -> Result<ground_vehicles::TurretUpdate, &'static str> {
    // Only taking the gun waits for room in every queue. Leaving it publishes
    // one update per player like any other exit, and one slow player's full
    // queue must not hold the gunner in the vehicle.
    if entering {
        ctx.engine
            .check_hospital_turret_queue(
                ctx.engine
                    .peers
                    .values()
                    .filter(|peer| peer.initial_objects.is_some()),
                1,
                |_| 0,
            )
            .map_err(|_| "ground_turret_publication_budget_exceeded")?;
    }
    let (turret, definition) = ctx
        .engine
        .ground_turret_seat_change(ctx.active, index, entering)?;
    plan.ground_turret = Some((index, turret));
    Ok(ground_vehicles::TurretUpdate {
        index,
        driver_owner: None,
        turret_owner: Some(if entering {
            ctx.active.reservation.player
        } else {
            u16::MAX
        }),
        definition,
        fields: Default::default(),
    })
}

fn ground_dismount<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    request: protocol::DismountSeat,
) -> Result<Value, &'static str> {
    let active = ctx.active;
    // Everything released below follows the server's seat, never the
    // request's: another player may hold the seat the request names.
    let owned = active
        .ground_seat
        .filter(|seat| (0x01000000 | u32::from(seat.vehicle_index)) == request.vehicle_id);
    let driver = owned.and_then(|seat| {
        ctx.engine
            .ground_driver_seat(seat.vehicle_index)
            .filter(|d| d.seat == seat.seat)
    });
    let gunner = owned.is_some() && ctx.engine.is_ground_gunner(active);
    let mut exit_audit = None;
    if (driver.is_some() || gunner) && !ctx.accepted_client_route {
        plan.gameplay_denial = Some("ground_driver_dismount_not_allowed");
    } else if request.character_id != (0x03800000 | u32::from(active.reservation.player)) {
        plan.gameplay_denial = Some("invalid_ground_exit_target");
    } else if !active.entered_game || !active.ready_for_updates || !active.life.is_alive() {
        plan.gameplay_denial = Some("ground_exit_requires_living_actor");
    } else if owned.is_none() {
        if !active.is_mounted() && active.last_exit == Some(request) {
            plan.outgoing = active.last_seat_transition();
        } else {
            plan.gameplay_denial = Some("ground_passenger_seat_not_owned");
        }
    } else if !ctx.history_available {
        plan.gameplay_denial = Some("replication_history_limit");
    } else {
        let exit = ctx
            .engine
            .current_ground_vehicle(request.vehicle_id as u16)
            .ok_or("ground_exit_policy_required")
            .and_then(|vehicle| {
                let catalog = active.squad_catalog.as_ref();
                ctx.engine.current_ground_exit(
                    &vehicle,
                    active.reservation.player,
                    catalog,
                    catalog.squad_index(),
                )
            });
        if let Ok(qualified) = exit {
            exit_audit = Some(qualified.audit());
            let mut exit = qualified.exit;
            let turret = if gunner {
                match stage_ground_turret_seat(
                    ctx,
                    plan,
                    owned
                        .and_then(|s| s.gun_key())
                        .ok_or("ground_turret_seat_required")?,
                    false,
                ) {
                    Ok(update) => Some(update),
                    Err(reason) => {
                        plan.gameplay_denial = Some(reason);
                        return Ok(
                            json!({"type":"dismount_seat","vehicle_id":request.vehicle_id,"seat_id":request.seat_id,"transition_sent":false}),
                        );
                    }
                }
            } else {
                None
            };
            if request.camera_yaw <= 360 {
                exit.packed_yaw = request.packed_yaw();
            }
            let state = replication::CharacterState {
                state: 1,
                stance: 0,
                user_data: [0; 3],
            };
            let packet = ground_seats::transition_with_turret(
                ctx.next_sequence,
                ctx.now.as_millis() as u32,
                active.reservation.player,
                state,
                Some(exit),
                (
                    driver.map(|d| (d.vehicle_index, ground_vehicles::SERVER_OWNER)),
                    turret,
                ),
                ctx.engine.wire_profile,
            )?;
            plan.outgoing = Some(packet.clone());
            plan.replication.seat_transition = Some(packet);
            plan.session.new_ground_seat = Some(None);
            plan.session.last_exit = Some(request);
            plan.session.exit_yaw = Some(exit.packed_yaw);
            plan.session.server_position =
                Some((exit.position, player_tracking::PositionOrigin::ServerExit));
        } else {
            plan.gameplay_denial = exit.err();
        }
    }
    let transition_sent = plan.replication.seat_transition.is_some();
    let mut decoded = json!({"type":"dismount_seat","vehicle_id":request.vehicle_id,"seat_id":request.seat_id,"transition_sent":transition_sent});
    if let Some(mut exit) = exit_audit.filter(|_| transition_sent) {
        exit["map"] = json!(ctx.engine.map_name());
        decoded["exit"] = exit;
    }
    Ok(decoded)
}

/// A dead occupant still asking to leave the seat its death released gets
/// the terminal exit again, freshly sequenced; see docs/seated-death-dismount.md.
fn replay_terminal_exit<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    request: protocol::DismountSeat,
    seat: crate::seated_death::SeatIdentity,
) -> Result<Value, &'static str> {
    let active = ctx.active;
    let exit = ctx
        .engine
        .seat_exit(active.reservation.player, active.tracked_pose(), seat);
    if request.character_id != (0x0380_0000 | u32::from(active.reservation.player)) {
        plan.gameplay_denial = Some("invalid_terminal_exit_target");
    } else if exit.is_none() {
        plan.gameplay_denial = Some("terminal_exit_pose_unavailable");
    } else if !ctx.history_available {
        plan.gameplay_denial = Some("replication_history_limit");
    } else {
        let update = replication::CharacterDamageUpdate {
            sequence: ctx.next_sequence,
            timestamp_ms: ctx.now.as_millis() as u32,
            object_index: active.reservation.player,
            damage: active.last_damage,
            // The owner's form; `character_packets` adds the peers'.
            forced_state: Some(crate::weapon_scavenge::death_state(false, true)),
            seated_exit: exit,
        };
        let update = plan.replication.character_packet(
            ctx.engine.character_packets(update)?,
            active.reservation.player,
        );
        plan.outgoing = Some(update.clone());
        plan.replication.damage_delta = Some(update);
    }
    Ok(
        json!({"type":"dismount_seat","vehicle_id":request.vehicle_id,
        "seat_id":request.seat_id,"terminal_exit_replayed":plan.replication.damage_delta.is_some()}),
    )
}

#[cfg(test)]
#[path = "../seat_exit_tests.rs"]
mod exit_tests;

//! Source-bound family13 hospital mount/dismount planning.
use super::*;
use crate::character_seats::Count;

/// A request for a hospital seat, as the admission rule reads it.
pub(crate) struct MountRequest {
    pub index: u16,
    pub seat: u8,
    pub accepted_route: bool,
    pub history_available: bool,
}

impl MountRequest {
    /// Numbers that name no hospital or seat, or another character than the
    /// sender, become an index or a seat no hospital has.
    fn new(
        request: protocol::MountSeat,
        actor: &Active,
        accepted_route: bool,
        history_available: bool,
    ) -> Self {
        let sender = 0x0380_0000 | u32::from(actor.reservation.player);
        let named = request.vehicle_id >> 16 == 0x0d00 && request.character_id == sender;
        Self {
            index: if named {
                request.vehicle_id as u16
            } else {
                u16::MAX
            },
            seat: u8::try_from(request.seat_id).unwrap_or(u8::MAX),
            accepted_route,
            history_available,
        }
    }
}

/// Whether `actor` is in a seat of hospital `index`.
fn aboard(actor: &Active, index: u16) -> bool {
    actor.is_mounted() && actor.mounted_bunker == Some(index)
}

impl<W: Write> Engine<W> {
    /// Why `actor` is refused the seat it asks for, if it is, with the
    /// occupants in `count` taking up room. None also for the seat it holds.
    pub(crate) fn bunker_mount_denial(
        &self,
        actor: &Active,
        request: &MountRequest,
        count: Count,
        now: Duration,
    ) -> Option<&'static str> {
        let &MountRequest { index, seat, .. } = request;
        if !request.accepted_route {
            return Some("bunker_mount_not_allowed");
        }
        if let Err(denial) = self.bunker_seat_standing(actor, index, seat, now) {
            return Some(denial);
        }
        let bunker = self.bunker_world.as_ref()?.hospital(index)?;
        let aboard = aboard(actor, index);
        if aboard && actor.mounted_seat == Some(seat) {
            None
        } else if actor.is_mounted() && !aboard {
            Some("must_exit_current_seat")
        } else if self
            .bunker_occupants(index, count)
            .any(|(taken, _)| taken == seat)
        {
            Some("bunker_seat_occupied")
        } else if !aboard
            && self.bunker_occupants(index, count).count() >= usize::from(bunker.max_occupancy)
        {
            Some("bunker_seats_full")
        } else if !aboard
            && !actor.tracking.sample.is_some_and(|sample| {
                sample.received_at_ms <= now.as_millis() as u64
                    && bunker.within_mount_range(sample.position)
                    && (!matches!(
                        sample.origin,
                        player_tracking::PositionOrigin::ClientReported
                    ) || sample.client_sequence
                        == Some(actor.tracking.accepted_position_sequence)
                        && sample
                            .client_sequence
                            .is_some_and(|s| s <= actor.latest_owner_sequence))
            })
        {
            Some("bunker_mount_position_unavailable_or_out_of_range")
        } else if !request.history_available {
            Some("replication_history_limit")
        } else {
            None
        }
    }

    /// Whether `actor` may ever sit in `seat` of hospital `index` as things
    /// are: the part of [`Self::bunker_mount_denial`] that does not depend on
    /// where the player is or on who is seated.
    pub(crate) fn bunker_seat_standing(
        &self,
        actor: &Active,
        index: u16,
        seat: u8,
        now: Duration,
    ) -> Result<(), &'static str> {
        if !self.round_combat_allowed(now) {
            return Err("bunker_mount_not_allowed");
        }
        let bunker = self
            .bunker_world
            .as_ref()
            .and_then(|world| world.hospital(index))
            .filter(|_| seat <= 16)
            .ok_or("invalid_bunker_mount_target")?;
        if !actor.entered_game
            || !actor.ready_for_updates
            || !actor.life.is_alive()
            || actor.emplacement_creation.is_none()
        {
            Err("bunker_mount_requires_ready_living_actor")
        } else if !bunker.operational {
            Err("bunker_not_operational")
        } else if seat == 0 && !bunker.turret_operational {
            Err("bunker_turret_destroyed")
        } else if bunker.team != actor.team()
            || bunker.faction != actor.reservation.character.faction
        {
            Err("bunker_mount_side_mismatch")
        } else if seat == 0 && !bunker.turret_qualified {
            Err("bunker_turret_authority_unavailable")
        } else if seat > bunker.passenger_seats {
            Err("invalid_bunker_seat")
        } else {
            Ok(())
        }
    }

    /// If only a bot keeps the active player from the seat it asks for, or
    /// from the hospital its due life starts in, move that bot now. The bot's
    /// update is recorded and queued on its own before the player's event is
    /// planned, so the player's grant waits behind it. A life starts only from
    /// an update on the owner's route.
    pub(crate) fn make_room_for_player(
        &mut self,
        decoded: &DecodedEvent<'_>,
        accepted_owner_route: bool,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        if !self.v212_bot_crews().turrets || !self.indexed_hospital_seats() {
            return Ok(());
        }
        match &decoded.message {
            Ok(protocol::GameMessage::MountSeat(request)) => {
                if let Some((index, bot, may_stay)) = self.bot_in_requested_seat(*request, now) {
                    if request.seat_id == 0
                        && let Err(code) = self.room_for_bot_and_gun_updates()
                    {
                        self.note_refused_request(bot, code, now, wall)?;
                    } else {
                        self.bot_makes_room(bot, index, may_stay, now, wall)?;
                    }
                }
            }
            _ if accepted_owner_route => {
                if let Some((update, _)) = decoded.owner_update()
                    && let Some((index, bot)) = self.bot_in_due_life_place(update.header, now)
                {
                    self.bot_makes_room(bot, index, false, now, wall)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn bot_makes_room(
        &mut self,
        bot: u16,
        index: u16,
        may_stay: bool,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let reason = "player_took_seat";
        match self.plan_giving_way(bot, index, may_stay, now) {
            Ok(way) => {
                self.record_requested_yield(bot, &way, reason, now, wall)?;
                self.give_way(way, reason, now, wall)?;
                self.bot_crews.gave_way(bot, now);
                Ok(())
            }
            Err(code) => self.note_refused_request(bot, code, now, wall),
        }
    }

    /// Whether every other client's queue takes the bot's update and then the
    /// turret's grant.
    fn room_for_bot_and_gun_updates(&self) -> Result<(), &'static str> {
        self.check_hospital_turret_queue(
            self.peers
                .values()
                .filter(|peer| peer.initial_objects.is_some()),
            2,
            |_| 0,
        )
    }

    /// (hospital, bot, whether it may take another seat there): the bot to
    /// move for a request that is refused only because of bots.
    fn bot_in_requested_seat(
        &self,
        request: protocol::MountSeat,
        now: Duration,
    ) -> Option<(u16, u16, bool)> {
        let active = self.active.as_ref()?;
        let request = MountRequest::new(request, active, true, self.history_available(active));
        let denial = |count| self.bunker_mount_denial(active, &request, count, now);
        if !matches!(
            denial(Count::Everyone),
            Some("bunker_seat_occupied" | "bunker_seats_full")
        ) || denial(Count::PlayersOnly).is_some()
        {
            return None;
        }
        let bunker = self.bunker_world.as_ref()?.hospital(request.index)?;
        let has_room = aboard(active, request.index)
            || self
                .bunker_occupants(request.index, Count::Everyone)
                .count()
                < usize::from(bunker.max_occupancy);
        let bot = self
            .bunker_bots(request.index)
            .find(|(seat, _)| *seat == request.seat)
            .or_else(|| self.bunker_bots(request.index).max())
            .map(|(_, bot)| bot)?;
        Some((request.index, bot, has_room))
    }

    /// (hospital, bot): the bot to move for the active player's life that is
    /// due with the update of header `h`, when the hospital it starts in is
    /// full.
    fn bot_in_due_life_place(
        &self,
        h: replication::UpdateHeader,
        now: Duration,
    ) -> Option<(u16, u16)> {
        let active = self.active.as_ref()?;
        if !owner::respawn_due(self, active, h, now, self.history_available(active))
            || self.v212_mount_hidden(true)
        {
            return None;
        }
        let point = active
            .squad_catalog
            .alpha(update_actions::respawn_point(self, active)?)
            .filter(|point| matches!(point.kind, spawn_catalog::SpawnKind::BunkerPassenger))?;
        if update_actions::hospital_spawn_seat(self, active, point.index).err()
            != Some("bunker_seats_full")
        {
            return None;
        }
        let index = self
            .bunker_world
            .as_ref()?
            .hospital_at_spawn(point.index)?
            .index;
        // A passenger if there is one. The gunner's place helps only while a
        // passenger seat is free.
        let (_, bot) = self
            .bunker_bots(index)
            .max()
            .filter(|(seat, _)| *seat != 0 || self.free_bunker_passenger_seat(index).is_some())?;
        Some((index, bot))
    }

    /// The bots in hospital `index`, as (seat, bot).
    fn bunker_bots(&self, index: u16) -> impl Iterator<Item = (u8, u16)> + '_ {
        self.bunker_occupants(index, Count::Everyone)
            .filter(|(_, character)| self.bot_registry.bots.contains_key(character))
    }
}

/// The stored update that answers a repeated request may name a gunner who has
/// left since, or miss a new one: bots change seats as soon as somebody boards.
/// Have the player told whose the gun of hospital `index` is now, behind it.
fn tell_owner_after_repeat<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    index: u16,
) {
    if plan.outgoing.is_some() && ctx.engine.v212_bot_crews().turrets {
        plan.repeated_bunker = Some(index);
    }
}

pub(super) fn mount<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    request: protocol::MountSeat,
) -> Result<Value, &'static str> {
    let active = ctx.active;
    let index = request.vehicle_id as u16;
    let world = ctx.engine.bunker_world.as_ref();
    let bunker = world.and_then(|world| world.hospital(index));
    let seat = request.seat_id as u8;
    let duplicate = active.mounted_bunker == Some(index) && active.mounted_seat == Some(seat);
    // A seated occupant's MountSeat for another seat of the same hospital is a
    // seat change (the 2.12 client's [C] sends no DisMountSeat first).
    let switching = aboard(active, index) && !duplicate;
    let denial = ctx.engine.bunker_mount_denial(
        active,
        &MountRequest::new(
            request,
            active,
            ctx.accepted_client_route,
            ctx.history_available,
        ),
        Count::Everyone,
        ctx.now,
    );
    if let Some(denial) = denial {
        plan.gameplay_denial = Some(denial);
    } else if duplicate {
        plan.outgoing = active.last_seat_transition();
        // A player at the gun is its owner still.
        if seat != 0 {
            tell_owner_after_repeat(ctx, plan, index);
        }
    } else {
        let mut definition = None;
        if switching
            && active.mounted_seat == Some(0)
            && let Some(mut turret) = world
                .and_then(|world| world.hospital_turrets.get(&index))
                .cloned()
        {
            // Leaving the gunner seat releases the turret, as an exit does.
            turret.revoke();
            plan.hospital_turret = Some((index, turret));
        }
        if seat == 0 {
            let staged = ctx
                .engine
                .check_hospital_turret_queue(
                    ctx.engine
                        .peers
                        .values()
                        .filter(|peer| peer.initial_objects.is_some()),
                    1,
                    |_| 0,
                )
                .and_then(|_| world.unwrap().hospital_turrets[&index].mount(active));
            match staged {
                Ok((next, items)) => {
                    definition = Some(items);
                    plan.hospital_turret = Some((index, next));
                }
                Err(error) => {
                    plan.gameplay_denial = Some(error);
                    return Ok(json!({"type":"mount_seat","vehicle_id":request.vehicle_id,
                        "seat_id":request.seat_id,"indexed_hospital":true,"transition_sent":false}));
                }
            }
        }
        let packet = replication::AlphaSeatTransition {
            sequence: ctx.next_sequence,
            timestamp_ms: ctx.now.as_millis() as u32,
            action: replication::AlphaSeatAction::Mount {
                seat,
                client_index: active.reservation.player,
            },
        }
        .encode_bunker_with_definition(
            index,
            active.reservation.player,
            Some(
                ctx.engine
                    .bunker_ownership_after(index, active.reservation.player, Some(seat)),
            ),
            definition,
            ctx.engine.wire_profile,
        )?;
        plan.outgoing = Some(packet.clone());
        plan.replication.seat_transition = Some(packet);
        plan.session.new_mounted_seat = Some(Some(seat));
        plan.session.new_mounted_bunker = Some(index);
        let position = bunker
            .as_ref()
            .unwrap()
            .seat_position(seat)
            .ok_or("bunker_passenger_pose_unqualified")?;
        plan.session.server_position =
            Some((position, player_tracking::PositionOrigin::ServerMount));
    }
    Ok(
        json!({"type":"mount_seat","vehicle_id":request.vehicle_id,"seat_id":request.seat_id,
        "character_id":request.character_id,"indexed_hospital":true,"seat_change":switching,
        "transition_sent":plan.replication.seat_transition.is_some()}),
    )
}

pub(super) fn dismount<W: Write>(
    ctx: &PlanningContext<'_, W>,
    plan: &mut EventPlan,
    request: protocol::DismountSeat,
) -> Result<Value, &'static str> {
    let active = ctx.active;
    let index = request.vehicle_id as u16;
    let mut exit_audit = None;
    if !ctx.accepted_client_route
        || request.vehicle_id != 0x0d00_0000 | u32::from(index)
        || request.character_id != 0x0380_0000 | u32::from(active.reservation.player)
    {
        plan.gameplay_denial = Some("invalid_bunker_exit_target");
    } else if !active.is_mounted() && active.last_exit == Some(request) {
        plan.outgoing = active.last_seat_transition();
        tell_owner_after_repeat(ctx, plan, index);
    } else if active.mounted_bunker != Some(index) || active.mounted_seat.is_none() {
        // The seat number is not compared; see `seats::dismount_seat`.
        plan.gameplay_denial = Some("bunker_seat_not_owned");
    } else if !active.entered_game || !active.ready_for_updates || !active.life.is_alive() {
        plan.gameplay_denial = Some("bunker_exit_requires_ready_living_actor");
    } else if !ctx.history_available {
        plan.gameplay_denial = Some("replication_history_limit");
    } else {
        match ctx
            .engine
            .current_bunker_exit(index, active.reservation.player, request.camera_yaw)
        {
            Err(reason) => plan.gameplay_denial = Some(reason),
            Ok(qualified) => {
                exit_audit = Some(qualified.audit());
                let exit = qualified.exit;
                if active.mounted_seat == Some(0)
                    && let Some(mut turret) = ctx
                        .engine
                        .bunker_world
                        .as_ref()
                        .and_then(|world| world.hospital_turrets.get(&index))
                        .cloned()
                {
                    turret.revoke();
                    plan.hospital_turret = Some((index, turret));
                }
                let packet = replication::AlphaSeatTransition {
                    sequence: ctx.next_sequence,
                    timestamp_ms: ctx.now.as_millis() as u32,
                    action: replication::AlphaSeatAction::Exit {
                        yaw: exit.packed_yaw,
                        position: exit.position,
                    },
                }
                .encode_for_bunker_with_profile(
                    index,
                    active.reservation.player,
                    Some(
                        ctx.engine
                            .bunker_ownership_after(index, active.reservation.player, None),
                    ),
                    ctx.engine.wire_profile,
                )?;
                plan.outgoing = Some(packet.clone());
                plan.replication.seat_transition = Some(packet);
                plan.session.new_mounted_seat = Some(None);
                plan.session.last_exit = Some(request);
                plan.session.exit_yaw = Some(exit.packed_yaw);
                plan.session.server_position =
                    Some((exit.position, player_tracking::PositionOrigin::ServerExit));
            }
        }
    }
    let mut decoded = json!({"type":"dismount_seat","vehicle_id":request.vehicle_id,
        "seat_id":request.seat_id,"indexed_hospital":true,
        "transition_sent":plan.replication.seat_transition.is_some()});
    if let Some(mut exit) = exit_audit.filter(|_| plan.replication.seat_transition.is_some()) {
        exit["map"] = json!(ctx.engine.map_name());
        exit["bunker_index"] = json!(index);
        decoded["exit"] = exit;
    }
    Ok(decoded)
}

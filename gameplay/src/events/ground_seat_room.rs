//! A bot gives a player its place in a ground vehicle.
use super::*;
use crate::{character_seats::Count, seated_death::SeatIdentity};

/// Why a bot moved, in its `bot_seat` record.
const REASON: &str = "player_took_seat";

/// What the bot in a player's way does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// Leave the seat for another of the vehicle, or get out if none is free.
    Aside,
    /// Get out: the vehicle holds as many as it can.
    Out,
    /// Keep the wheel, but be shown elsewhere.
    Hide,
}

impl<W: Write> Engine<W> {
    /// If only bots keep the active player from the ground seat it asks for, or
    /// from the vehicle its due life starts in, move them now, as few as it
    /// takes. As at a hospital ([`Engine::make_room_for_player`]), each bot's
    /// update is recorded and queued on its own before the player's event is
    /// planned, so the player's grant waits behind it. This needs no setting:
    /// it does nothing while no bot sits in that vehicle.
    pub(crate) fn make_ground_room_for_player(
        &mut self,
        decoded: &DecodedEvent<'_>,
        accepted_owner_route: bool,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        match &decoded.message {
            Ok(protocol::GameMessage::MountSeat(request)) => {
                self.bots_give_requested_seat(*request, now, wall)
            }
            _ if accepted_owner_route => match decoded.owner_update() {
                Some((update, _)) => self.bot_gives_due_life_place(update.header, now, wall),
                None => Ok(()),
            },
            _ => Ok(()),
        }
    }

    fn bots_give_requested_seat(
        &mut self,
        request: protocol::MountSeat,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        if self.wheel_waits(request, now).is_some() {
            return Ok(());
        }
        let vehicle = request.vehicle_id as u16;
        let steps = self.bots_aboard(vehicle).count();
        // Each step takes one bot further away from the player's seat: aside,
        // then out.
        for step in 0..2 * steps {
            let Some((bot, way)) = self.bot_in_requested_ground_seat(request, now) else {
                break;
            };
            if step == 0
                && let Some(key) = ground_turrets::gun_key(vehicle, request.seat_id)
                && self.ground_turret_policy(key).is_some()
                && let Err(code) = self.room_for_ground_gun_updates(key)
            {
                return self.note_ground_refusal(bot, vehicle, code, now, wall);
            }
            if !self.bot_makes_ground_room(bot, vehicle, way, now, wall)? {
                break;
            }
        }
        Ok(())
    }

    /// Whether the active player would have the seat it asks for if no bots
    /// were in its way, and one is.
    pub(crate) fn only_bots_hold_seat(&self, request: protocol::MountSeat, now: Duration) -> bool {
        self.bot_in_requested_ground_seat(request, now).is_some()
    }

    /// The next bot to move for a request that is refused only because of
    /// bots, and where.
    fn bot_in_requested_ground_seat(
        &self,
        request: protocol::MountSeat,
        now: Duration,
    ) -> Option<(u16, Way)> {
        let active = self.active.as_ref()?;
        let index = request.vehicle_id as u16;
        // As `ground_mount` reads it.
        let seat = self
            .ground_gunport_substitute(active, index, request.seat_id)
            .map_or(request.seat_id, u32::from);
        let request = seats::GroundMountRequest::new(
            protocol::MountSeat {
                seat_id: seat,
                ..request
            },
            true,
            self.history_available(active),
        );
        let denial = |count| self.ground_mount_denial(active, &request, count, now);
        if !matches!(
            denial(Count::Everyone),
            Some(
                "ground_passenger_seat_occupied"
                    | "ground_passenger_seats_full"
                    | "ground_seats_reserved_for_other_squads"
            )
        ) || denial(Count::PlayersOnly).is_some()
        {
            return None;
        }
        let vehicle = self.current_ground_vehicle(index)?;
        if active
            .ground_seat
            .is_none_or(|own| own.vehicle_index != index)
        {
            if self.ground_seat_reserved_for_other_squads(&vehicle, active, Count::Everyone) {
                // Another bot of those squads leaving would free no place: the
                // one it had would be held for its squad.
                let squads = self.ground_vehicle_squads(&vehicle);
                let bot = self
                    .first_bot_out(index, Some(request.seat), |squad| !squads.contains(&squad))?;
                return Some((bot, Way::Out));
            }
            if self.ground_occupancy_full(&vehicle, Count::Everyone) {
                let bot = self.first_bot_out(index, Some(request.seat), |_| true)?;
                return Some((bot, Way::Out));
            }
        }
        let holder = self
            .ground_occupants(index, Count::Everyone)
            .find(|holder| holder.bot && holder.seat.number() == request.seat)?;
        let held = self.bot_registry.bots[&holder.character].seat?.ground()?;
        let way = if held.seat == request.seat {
            Way::Aside
        } else {
            Way::Hide
        };
        Some((holder.character, way))
    }

    /// The bot whose place in full vehicle `index` a player gets: a passenger,
    /// the one in `asked` before the others, then whoever holds `asked`, then
    /// the gunner, then the driver.
    fn first_bot_out(
        &self,
        index: u16,
        asked: Option<u8>,
        may_go: impl Fn(u16) -> bool,
    ) -> Option<u16> {
        self.bots_aboard(index)
            .filter(|(bot, _)| may_go(self.bot_registry.bots[bot].target.squad.squad_index()))
            .min_by_key(|&(_, seat)| {
                let role = self.ground_roles(index, seat.seat.into());
                (
                    role.driver || role.gunner,
                    asked != Some(seat.seat),
                    role.driver,
                    std::cmp::Reverse(seat.seat),
                )
            })
            .map(|(bot, _)| bot)
    }

    /// Record and make a bot's move. False if it has none.
    fn bot_makes_ground_room(
        &mut self,
        bot: u16,
        vehicle: u16,
        way: Way,
        now: Duration,
        wall: u64,
    ) -> Result<bool, &'static str> {
        let Some(held) = self.bot_registry.bots[&bot].seat else {
            return Ok(false);
        };
        let place = |seat| ground_seats::PassengerSeat {
            vehicle_index: vehicle,
            seat,
        };
        let free = self.free_ground_passenger_seat(vehicle);
        let boarding = match way {
            Way::Out => None,
            Way::Aside => {
                let shown = held.shown_at.map(SeatIdentity::number);
                shown
                    .or(free)
                    .map(|seat| self.plan_ground_boarding(bot, place(seat), None, now))
            }
            Way::Hide => {
                let wheel = place(held.seat.number());
                Some(self.plan_ground_boarding(bot, wheel, free, now))
            }
        };
        if let Some(Ok(boarding)) = boarding {
            self.take_ground_seat(boarding, REASON, now, wall)?;
            return Ok(true);
        }
        match self.plan_ground_leaving(bot, &[], now) {
            Ok(leaving) => {
                self.leave_ground_seat(leaving, REASON, now, wall)?;
                Ok(true)
            }
            Err(code) => {
                self.note_ground_refusal(bot, vehicle, code, now, wall)?;
                Ok(false)
            }
        }
    }

    /// If the active player's life is due with the update of header `h` in a
    /// vehicle only bots fill, one of them gets out.
    fn bot_gives_due_life_place(
        &mut self,
        h: replication::UpdateHeader,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let Some((vehicle, bot)) = self.bot_in_due_life_vehicle(h, now) else {
            return Ok(());
        };
        self.bot_makes_ground_room(bot, vehicle, Way::Out, now, wall)
            .map(|_| ())
    }

    fn bot_in_due_life_vehicle(
        &self,
        h: replication::UpdateHeader,
        now: Duration,
    ) -> Option<(u16, u16)> {
        let active = self.active.as_ref()?;
        if !owner::respawn_due(self, active, h, now, self.history_available(active))
            || self.v212_mount_hidden(false)
            || active.is_mounted()
        {
            return None;
        }
        let point = active
            .squad_catalog
            .alpha(update_actions::respawn_point(self, active)?)
            .filter(|point| matches!(point.kind, spawn_catalog::SpawnKind::VehiclePassenger))?;
        let grounds = self.ground_vehicles.as_ref()?;
        let vehicle = grounds.passenger_vehicle(point.index)?.index;
        if active.ground_vehicle_batch < grounds.batch_count()
            || self.v212_ground_hidden(vehicle)
            || update_actions::ground_spawn_seat(self, active, point.index).err()
                != Some("ground_passenger_seats_full")
        {
            return None;
        }
        Some((vehicle, self.first_bot_out(vehicle, None, |_| true)?))
    }

    /// Whether the gun can be granted to the active player once its bot is out
    /// of the way: every other client's queue takes the updates of two bots
    /// that move and then the grant.
    fn room_for_ground_gun_updates(&self, vehicle: u16) -> Result<(), &'static str> {
        if let (Some(active), Some(_)) = (&self.active, self.ground_turret_policy(vehicle)) {
            self.ground_turret_seat_change(active, vehicle, true)?;
        }
        self.check_hospital_turret_queue(
            self.peers
                .values()
                .filter(|peer| peer.initial_objects.is_some()),
            3,
            |_| 0,
        )
    }

    /// Record why `bot` cannot make room for the player who asked.
    fn note_ground_refusal(
        &mut self,
        bot: u16,
        vehicle: u16,
        code: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let held = &self.bot_registry.bots[&bot];
        let row = json!({"op":"bot_seat_refused","timestamp_ms":now.as_millis() as u64,
            "object_index":bot,"generation":held.target.runtime.map(|r| r.generation),
            "vehicle_index":vehicle,"from_seat":held.seat.map(|held| held.seat.number()),
            "to_seat":Value::Null,"reason":REASON,"code":code});
        self.record(row, wall)
    }
}

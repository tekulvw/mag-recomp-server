//! What a trip does for the players round its vehicle.
//!
//! Players come first. One who may have the wheel and is aboard, or within
//! [`COMPANY_M`] on foot, sees the driver in a seat in the back, because a
//! client asks for no seat that is taken. One who comes nearer on foot brings
//! the vehicle to walking pace, at most [`SLOWS_AT_MOST`] per approach, and one
//! who was just given a seat holds it still for [`BOARDING`]. A player who
//! takes the wheel ends the trip in the same event.
use super::*;

/// A player on foot this near may want the wheel.
const COMPANY_M: f32 = 10.0;
/// The driver is shown at the wheel again this long after the last of them.
const ALONE_AFTER: Duration = Duration::from_secs(3);
/// A player who walks towards the vehicle this fast (m/s) is coming.
const COMES_MPS: f32 = 1.0;
/// One who stands this near the body may be about to get in.
const BOARDS_FROM_M: f64 = 2.0;
/// How long it is measured over.
const MEASURED_OVER: Duration = Duration::from_millis(250);
/// How long it goes at walking pace for one approach. The next one begins when
/// the player has been farther than [`COMPANY_M`] for [`ALONE_AFTER`].
const SLOWS_AT_MOST: Duration = Duration::from_secs(10);
/// How long it stands for a player who was just given a seat.
const BOARDING: Duration = Duration::from_secs(2);

/// A player on foot near the vehicle who may have its wheel.
pub(super) struct Near {
    seen_at: Duration,
    /// When and where it was at the last measurement.
    measured: (Duration, CharacterPosition),
    /// When it last walked towards the vehicle.
    pub(super) came_at: Option<Duration>,
    /// Whether it is within [`BOARDS_FROM_M`] now.
    beside: bool,
    /// When it was first one or the other.
    slows_since: Option<Duration>,
}

impl Near {
    fn slows(&self, now: Duration) -> bool {
        let within = |since: Option<Duration>, time| {
            since.is_some_and(|since| now.saturating_sub(since) < time)
        };
        within(self.slows_since, SLOWS_AT_MOST)
            && (self.beside || within(self.came_at, ALONE_AFTER))
    }
}

/// The players near a vehicle, or aboard, who may have its wheel.
#[derive(Default)]
pub(super) struct Company {
    pub(super) near: BTreeMap<u16, Near>,
    /// When one of them was last there.
    at: Option<Duration>,
}

impl Company {
    pub(super) fn present(&self, now: Duration) -> bool {
        self.at
            .is_some_and(|at| now.saturating_sub(at) < ALONE_AFTER)
    }
}

impl<W: Write> Engine<W> {
    /// A player was given a seat in this event: the wheel ends the trip, any
    /// other holds the vehicle until the player is in.
    pub(crate) fn player_took_vehicle_seat(
        &mut self,
        seat: PassengerSeat,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let vehicle = seat.vehicle_index;
        let wheel = self.ground_driver_seat(vehicle).map(|wheel| wheel.seat);
        let player = self.active.as_ref().map(|actor| actor.reservation.player);
        if wheel == Some(seat.seat) {
            self.bot_vehicles.starting.retain(|s| s.vehicle != vehicle);
            // Bots take it again from where the player leaves it.
            self.bot_vehicles.left.remove(&vehicle);
            if self.bot_vehicles.trips.contains_key(&vehicle) {
                self.end_trip(vehicle, "player_took_wheel", now, wall)?;
            }
        } else if let Some(player) = player {
            let boarding = &mut self.bot_vehicles.boarding;
            boarding.retain(|_, (_, until)| now < *until);
            boarding.insert(vehicle, (player, now + BOARDING));
        }
        Ok(())
    }

    /// As [`Self::player_took_vehicle_seat`], for a player who had the seat
    /// `before` until this event. One who was in this vehicle already holds it
    /// for nothing: a client reaches the wheel through the free seats, and is
    /// to find it at full speed.
    pub(crate) fn player_changed_vehicle_seat(
        &mut self,
        before: Option<PassengerSeat>,
        seat: PassengerSeat,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let vehicle = seat.vehicle_index;
        let inside = before.is_some_and(|before| before.vehicle_index == vehicle);
        let wheel = self.ground_driver_seat(vehicle).map(|wheel| wheel.seat);
        if inside && wheel != Some(seat.seat) {
            return Ok(());
        }
        self.player_took_vehicle_seat(seat, now, wall)
    }

    /// Look which players who may have the wheel are aboard or near, and
    /// return the one it goes slowly for.
    pub(super) fn look_for_players(
        &self,
        vehicle: Key,
        body: &road::Outline,
        company: &mut Company,
        now: Duration,
    ) -> Option<u16> {
        let index = vehicle.index;
        let wheel = self.ground_driver_seat(index)?.seat;
        let place = self.current(vehicle)?.pose.position;
        let far = |at: CharacterPosition| {
            let across = (at.x - place.x).hypot(at.z - place.z);
            across.hypot(at.y - place.y)
        };
        for near in company.near.values_mut() {
            near.beside = false;
        }
        for actor in self.active.iter().chain(self.peers.values()) {
            let aboard = actor
                .ground_seat
                .is_some_and(|seat| seat.vehicle_index == index);
            let on_foot = actor
                .tracking
                .sample
                .filter(|_| events::on_foot_in_the_world(actor))
                .map(|sample| sample.position)
                .filter(|at| far(*at) <= COMPANY_M);
            if !aboard && on_foot.is_none() || !self.may_have_ground_seat(actor, index, wheel, now)
            {
                continue;
            }
            company.at = Some(now);
            let Some(at) = on_foot else { continue };
            let near = company
                .near
                .entry(actor.reservation.player)
                .or_insert(Near {
                    seen_at: now,
                    measured: (now, at),
                    came_at: None,
                    beside: false,
                    slows_since: None,
                });
            near.seen_at = now;
            let over = now.saturating_sub(near.measured.0);
            if over >= MEASURED_OVER {
                // Both to where the vehicle is now, so its own way is no part of it.
                let nearer = (far(near.measured.1) - far(at)) / over.as_secs_f32();
                near.measured = (now, at);
                if nearer >= COMES_MPS {
                    near.came_at = Some(now);
                }
            }
            near.beside = f64::from((at.y - place.y).abs()) <= road::LEVEL_M
                && gap(body, [at.x.into(), at.z.into()]) <= BOARDS_FROM_M;
            if near.beside || near.came_at == Some(now) {
                near.slows_since.get_or_insert(now);
            }
        }
        company
            .near
            .retain(|_, near| now.saturating_sub(near.seen_at) < ALONE_AFTER);
        let mut near = company.near.iter();
        near.find(|(_, near)| near.slows(now))
            .map(|(&player, _)| player)
    }

    /// Show the driver in the back while a player might want the wheel. If it
    /// can't be shown there now, it is tried again in the next tick.
    pub(super) fn show_driver(
        &mut self,
        index: u16,
        driver: u16,
        company: bool,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let known = self.bot_registry.bots.get(&driver);
        let Some(held) = known.and_then(|bot| bot.seat) else {
            return Ok(());
        };
        let Some(wheel) = held.ground().filter(|_| held.shown_at.is_some() != company) else {
            return Ok(());
        };
        let back = self.free_ground_passenger_seat(index).filter(|_| company);
        if back.is_some() != company {
            return Ok(());
        }
        let Ok(change) = self.plan_ground_boarding(driver, wheel, back, now) else {
            return Ok(());
        };
        let reason = if company {
            "player_near"
        } else {
            "nobody_near"
        };
        self.take_ground_seat(change, reason, now, wall)
    }
}

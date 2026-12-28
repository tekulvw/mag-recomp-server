//! A short wait before a player aboard gets the wheel of a rolling vehicle.
//!
//! A 2.12 client follows the positions of a vehicle somebody else drives. If it
//! takes in the last of them together with the grant of the wheel, it seems to
//! put the vehicle, now its own, right onto that place: in the lab the drive then
//! often started from a standstill. So whoever asks for the wheel while a bot drives at
//! [`ROLLS_MPS`] or faster gets it
//! [`WHEEL_PAUSE_ENV`](crate::protocol_v212::live::WHEEL_PAUSE_ENV) later, and
//! its client is told no position and no rotation of the vehicle from the
//! request on. The bot drives on for that long, and everyone else sees it.
//!
//! One [`WheelPause`] per vehicle holds the request. When the time is over the
//! same request is handled once more, and this time the bot makes room as it
//! does without a wait. The wait counts from the last moment the client could
//! have been sent a place: the request, or later the last reply that carried
//! something the 2.12 layer had held for it.
//!
//! It ends early with the wheel once the bot is gone or the vehicle is slow, and
//! without it once the player is no longer where it asked from, or the vehicle
//! or the match is over. Then the client is told at once where the vehicle is.
use super::*;
use crate::{events::EventInput, ground_vehicles};

/// Below this a vehicle that starts from standstill is hardly noticed.
const ROLLS_MPS: f64 = 1.0;

/// A player aboard who has asked for the wheel, and gets it soon.
pub(super) struct WheelPause {
    vehicle: Key,
    driver: Crew,
    /// The player by its reservation: its number can be somebody else's later.
    reservation: String,
    player: u16,
    life: Option<u32>,
    /// Where it sat when it asked.
    seat: PassengerSeat,
    /// What it asked, to be handled again.
    request: EventInput,
    /// The throttle its client was told last.
    throttle: Option<f32>,
    speed: f64,
    asked_at: Duration,
    /// Until when its client may have been sent a place of the vehicle.
    told_until: Duration,
    /// The request is being handled again.
    giving: bool,
}

pub(super) type Pauses = BTreeMap<u16, WheelPause>;

impl WheelPause {
    fn receipt(&self, given: bool, ended: &str, now: Duration) -> Value {
        json!({"op":"wheel_pause","timestamp_ms":now.as_millis() as u64,
            "vehicle_index":self.vehicle.index,"generation":self.vehicle.generation,
            "player":self.player,"speed_mps":rounded(self.speed),
            "lasted_ms":now.saturating_sub(self.asked_at).as_millis() as u64,
            "given":given,"ended":ended})
    }
}

impl Vehicles {
    /// The player whose client is told no place of `vehicle` now.
    pub(super) fn paused_player(&self, vehicle: u16) -> Option<u16> {
        self.pauses.get(&vehicle).map(|pause| pause.player)
    }

    /// What a player who has waited for the wheel of `vehicle` was told of its
    /// throttle before that.
    pub(super) fn told_before_pause(&self, vehicle: u16) -> Option<Option<f32>> {
        let pause = self.pauses.get(&vehicle).filter(|pause| pause.giving);
        pause.map(|pause| pause.throttle)
    }

    /// The reply about to go out can carry what the 2.12 layer `holds` for a
    /// reservation, and that can name a place.
    pub(crate) fn held_updates_leave(&mut self, now: Duration, holds: impl Fn(&str) -> bool) {
        for pause in self.pauses.values_mut() {
            if holds(&pause.reservation) {
                pause.told_until = now;
            }
        }
    }
}

impl Active {
    /// Take the place and the turn of `vehicle` out of the updates that wait for
    /// this client, and of those it can ask for again. Each keeps its number and
    /// its turn.
    fn withdraw_places(&mut self, vehicle: u16) {
        let sent = self.replication_history.iter_mut();
        let waiting = self
            .pending_direct
            .iter_mut()
            .chain(&mut self.pending_shared);
        for wire in waiting.chain(sent) {
            if let Some(rest) = ground_vehicles::without_pose(wire, vehicle, self.wire_profile) {
                *wire = rest;
            }
        }
    }
}

/// What a request for the wheel met: its error, whether it was given or not, and
/// else why it was denied. `denial` is that of an earlier request if this one was
/// given.
pub(super) fn code(
    given: bool,
    error: Option<&'static str>,
    denial: Option<&'static str>,
) -> Option<&'static str> {
    error.or(denial.filter(|_| !given))
}

impl<W: Write> Engine<W> {
    fn wheel_pause_ms(&self) -> u16 {
        self.v212
            .map(|dialect| dialect.config().wheel_pause_ms)
            .unwrap_or_default()
    }

    /// How long the active player has to wait for the wheel it asks for, from
    /// when it asked first. `None` if its request is to be handled now.
    pub(crate) fn wheel_waits(&self, request: protocol::MountSeat, now: Duration) -> Option<u16> {
        let active = self.active.as_ref()?;
        let index = request.vehicle_id as u16;
        let asks = request.vehicle_id == 0x0100_0000 | u32::from(index)
            && request.character_id == 0x0380_0000 | u32::from(active.reservation.player)
            && self.ground_roles(index, request.seat_id).driver;
        let wait = self.wheel_pause_ms();
        if !asks || wait == 0 {
            return None;
        }
        if let Some(pause) = self.bot_vehicles.pauses.get(&index)
            && pause.reservation == active.reservation.id
        {
            return (!pause.giving).then_some(wait);
        }
        let aboard = active.ground_seat?.vehicle_index == index;
        let rolls = self.rolling_speed(index).is_some();
        (aboard && rolls && self.only_bots_hold_seat(request, now)).then_some(wait)
    }

    /// How fast the bot at the wheel drives, if that is fast enough to matter.
    fn rolling_speed(&self, vehicle: u16) -> Option<f64> {
        let trip = self.bot_vehicles.trips.get(&vehicle)?;
        let speed = trip.drive.speed();
        (self.bot_driver(vehicle) == Some(trip.driver) && speed >= ROLLS_MPS).then_some(speed)
    }

    /// Whether another player than `actor` is about to get this seat.
    pub(crate) fn wheel_is_promised(&self, actor: &Active, vehicle: u16, seat: u8) -> bool {
        let pause = self.bot_vehicles.pauses.get(&vehicle);
        pause.is_some_and(|pause| pause.reservation != actor.reservation.id)
            && self.ground_roles(vehicle, seat.into()).driver
    }

    /// The active player waits for the wheel from now on; its `request` has been
    /// recorded. Nothing changes if it waits already.
    pub(crate) fn begin_wheel_pause(&mut self, vehicle: u16, request: EventInput, now: Duration) {
        if self.bot_vehicles.pauses.contains_key(&vehicle) {
            return;
        }
        let Some(speed) = self.rolling_speed(vehicle) else {
            return;
        };
        let trip = &self.bot_vehicles.trips[&vehicle];
        let (key, driver) = (trip.vehicle, trip.driver);
        let throttle = trip.shown.and_then(|shown| shown.throttle);
        let Some(active) = &mut self.active else {
            return;
        };
        let Some(seat) = active.ground_seat else {
            return;
        };
        active.withdraw_places(vehicle);
        let player = active.reservation.player;
        let pause = WheelPause {
            vehicle: key,
            driver,
            reservation: active.reservation.id.clone(),
            player,
            life: active.life.damage_health().map(|(life, _)| life),
            seat,
            request,
            throttle,
            speed,
            asked_at: now,
            told_until: now,
            giving: false,
        };
        self.bot_vehicles.pauses.insert(vehicle, pause);
        // If it comes to nothing, its client is told where the vehicle is.
        let missed = self.bot_vehicles.missed.entry(player).or_default();
        missed.insert(vehicle);
    }

    /// Why a wait is over without the wheel, if it is.
    fn pause_is_void(&self, pause: &WheelPause) -> Option<&'static str> {
        if self.match_terminal.is_some() {
            return Some("match_ended");
        }
        let Some(actor) = self.reservation_actor(&pause.reservation) else {
            return Some("disconnected");
        };
        if self.current(pause.vehicle).is_none() {
            return Some("vehicle_gone");
        }
        let life = actor.life.damage_health().map(|(life, _)| life);
        if !actor.life.is_alive() || life != pause.life {
            return Some("died");
        }
        match actor.ground_seat {
            Some(seat) if seat == pause.seat => None,
            Some(seat) if seat.vehicle_index == pause.seat.vehicle_index => Some("other_seat"),
            _ => Some("left_vehicle"),
        }
    }

    /// End every wait that can't bring the wheel any more. Their clients are
    /// told where the vehicles are.
    pub(crate) fn end_void_wheel_pauses(
        &mut self,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let pauses = self.bot_vehicles.pauses.iter();
        let void: Vec<_> = pauses
            .filter(|(_, pause)| !pause.giving)
            .filter_map(|(&vehicle, pause)| Some((vehicle, self.pause_is_void(pause)?)))
            .collect();
        for (vehicle, ended) in &void {
            let receipt = self.bot_vehicles.pauses[vehicle].receipt(false, ended, now);
            self.record(receipt, wall)?;
            self.bot_vehicles.pauses.remove(vehicle);
        }
        if void.is_empty() {
            return Ok(());
        }
        self.tell_returned(now)
    }

    /// Give the wheel to everyone whose wait is over. The replies are those of
    /// the requests.
    pub(crate) fn tick_wheel_pauses(
        &mut self,
        now: Duration,
        wall: u64,
    ) -> Result<Vec<OutboundMessage>, &'static str> {
        self.end_void_wheel_pauses(now, wall)?;
        let pauses = self.bot_vehicles.pauses.iter();
        let due: Vec<_> = pauses
            .filter_map(|(&vehicle, pause)| Some((vehicle, self.pause_is_due(pause, now)?)))
            .collect();
        let mut messages = Vec::new();
        for (vehicle, ended) in due {
            messages.extend(self.give_wheel(vehicle, ended, now, wall)?);
        }
        Ok(messages)
    }

    /// Why the wheel can be given now, if it can.
    fn pause_is_due(&self, pause: &WheelPause, now: Duration) -> Option<&'static str> {
        let index = pause.vehicle.index;
        if self.bot_driver(index) != Some(pause.driver) {
            return Some("driver_gone");
        }
        if self.rolling_speed(index).is_none() {
            return Some("slow");
        }
        let holds = self.v212_holds.as_ref();
        let held = holds.is_some_and(|holds| holds.waits_for(&pause.reservation))
            || self.v212_surplus.waits_for(&pause.reservation);
        let wait = Duration::from_millis(self.wheel_pause_ms().into());
        (!held && now.saturating_sub(pause.told_until) >= wait).then_some("time")
    }

    /// Handle the request once more, as if it came now.
    fn give_wheel(
        &mut self,
        vehicle: u16,
        ended: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<Vec<OutboundMessage>, &'static str> {
        let Some(pause) = self.bot_vehicles.pauses.get_mut(&vehicle) else {
            return Ok(Vec::new());
        };
        pause.giving = true;
        let (id, request) = (pause.reservation.clone(), pause.request.clone());
        // As for every request, its player is the active one.
        if let Some(actor) = self.peers.remove(&id)
            && let Some(last) = self.active.replace(actor)
        {
            self.peers.insert(last.reservation.id.clone(), last);
        }
        let number = |engine: &Self| engine.active.as_ref().map(|actor| actor.outbound_sequence);
        let before = number(self);
        let bytes = protocol::decode_hex(&request.payload_hex);
        let player = request.player_id;
        // It is no owner update, so nothing depends on what the player owns.
        let decoded = DecodedEvent::with_vehicle_ownership(
            &bytes,
            player,
            self.wire_profile,
            false,
            false,
            false,
        );
        let handled = self.handle_event(request, &decoded, now, wall);
        if number(self) > before
            && let Some(own) = self.active.as_ref()
            && let Some(packet) = own.replication_history.last().cloned()
        {
            // It went out at once instead of through the queue, and the others
            // are told the same.
            let peers = self.peers.values_mut();
            peers
                .filter(|peer| peer.initial_objects.is_some())
                .for_each(|peer| peer.queue_shared(packet.clone()));
        }
        let given = self.ground_driver_owner(vehicle) == Some(player);
        let pause = &self.bot_vehicles.pauses[&vehicle];
        let mut receipt = pause.receipt(given, ended, now);
        let error = handled.as_ref().err().copied();
        if let Some(code) = code(given, error, self.last_gameplay_denial) {
            receipt["code"] = json!(code);
        }
        self.record(receipt, wall)?;
        self.bot_vehicles.pauses.remove(&vehicle);
        if !given {
            self.tell_returned(now)?;
        }
        Ok(handled.unwrap_or_default())
    }

    /// The world is cleared, and every wait with it.
    pub(super) fn drop_wheel_pauses(&mut self) {
        for (_, pause) in std::mem::take(&mut self.bot_vehicles.pauses) {
            let ended = self.pause_is_void(&pause).unwrap_or("match_ended");
            let now = self.last_world_tick.unwrap_or_default().max(pause.asked_at);
            // A full log already stops the engine.
            let _ = self.record(pause.receipt(false, ended, now), self.last_wall_secs);
        }
    }
}

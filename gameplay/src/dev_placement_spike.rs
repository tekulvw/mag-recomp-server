//! THROWAWAY LAB SPIKE (branch `spike/bot-seats`, never merged): three more
//! request types for `MAG_GAMEPLAY_V212_DEV_PLACEMENT_FILE`. See "Lab spike
//! requests" in docs/retail-v212-integration.md.
//!
//! - `bot_seat`: shows a living bot in a seat of a ground vehicle or hospital.
//!   Only the bot's Character state says so. Seats are granted to humans from
//!   the humans' own records, so the shown seat is never taken on the server.
//! - `drive`: moves a vehicle nobody drives along points on the ground.
//! - `gun`: aims a turret nobody mans and counts its ammunition down.
//!
//! A client that becomes ready later (a joiner, or one back from its deploy
//! screen) gets the current pose of every vehicle and the current state of
//! every turret these requests ever touched. A seated bot is in its ordinary
//! snapshot.
use super::*;
use crate::{
    development_target::BotPhase,
    ground_seats::PassengerSeat,
    ground_vehicles::OwnerDynamics,
    hospital_turret_wire::{Fields, InventoryDefinition, Pitch, Yaw},
    protocol_v212::live_vehicles::{KIT_DETACH, KIT_REATTACH},
    replication::CharacterPosition,
};
use std::collections::BTreeSet;

/// A ground vehicle or a hospital, by index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Mount {
    Vehicle(u16),
    Hospital(u16),
}
impl Mount {
    fn of(vehicle: Option<u16>, hospital: Option<u16>) -> Result<Self, &'static str> {
        match (vehicle, hospital) {
            (Some(index), None) => Ok(Self::Vehicle(index)),
            (None, Some(index)) => Ok(Self::Hospital(index)),
            _ => Err("one_of_vehicle_or_hospital_required"),
        }
    }
    fn state(self, seat: u8) -> replication::CharacterState {
        let (kind, index) = match self {
            Self::Vehicle(index) => (1, index),
            Self::Hospital(index) => (13, index),
        };
        replication::CharacterState {
            state: 14,
            stance: 0,
            user_data: [kind, index as u8, seat],
        }
    }
    fn gun_seat(self) -> u8 {
        match self {
            Self::Vehicle(_) => 1,
            Self::Hospital(_) => 0,
        }
    }
    fn json(self) -> Value {
        match self {
            Self::Vehicle(index) => json!({"vehicle":index}),
            Self::Hospital(index) => json!({"hospital":index}),
        }
    }
    fn seat_of(self, actor: &Active) -> Option<u8> {
        match self {
            Self::Vehicle(index) => actor
                .ground_seat
                .filter(|s| s.vehicle_index == index)
                .map(|s| s.seat),
            Self::Hospital(index) => actor
                .mounted_seat
                .filter(|_| actor.mounted_bunker == Some(index)),
        }
    }
}

/// The seat a bot is shown in; kept on the bot so its snapshot says it too.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ShownSeat {
    mount: Mount,
    seat: u8,
}
impl ShownSeat {
    pub(crate) fn state(self) -> replication::CharacterState {
        self.mount.state(self.seat)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BotSeatRequest {
    pub bot: u16,
    #[serde(default)]
    pub vehicle: Option<u16>,
    #[serde(default)]
    pub hospital: Option<u16>,
    #[serde(default)]
    pub shown_seat: Option<u8>,
    #[serde(default)]
    pub release: bool,
}
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DriveRequest {
    pub vehicle: u16,
    /// `[x, z]` points; the height is the ground's.
    #[serde(default)]
    pub points: Vec<[f32; 2]>,
    #[serde(default = "default_speed")]
    pub speed_mps: f32,
    /// 10 or 20 updates a second.
    #[serde(default = "default_rate")]
    pub rate_hz: u8,
    #[serde(default)]
    pub pose: PoseFields,
    /// The throttle value to send while moving; absent sends none.
    #[serde(default)]
    pub throttle: Option<f32>,
    /// Also send the brake bool: false while moving, true at the end.
    #[serde(default)]
    pub brake: bool,
    #[serde(default = "default_turn")]
    pub turn_deg_per_second: f32,
    /// Origin height above the ground; measured at the start when absent.
    #[serde(default)]
    pub clearance_m: Option<f32>,
    #[serde(default)]
    pub stop: bool,
}
/// Which writer sends the pose. On the 2.12 wire both are f16 and f17.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PoseFields {
    /// As a human driver's relayed report.
    #[default]
    Driver,
    /// As a respawn's forced pose.
    Forced,
    /// The driver's report without its rotation.
    PositionOnly,
}
fn default_speed() -> f32 {
    6.
}
fn default_rate() -> u8 {
    20
}
fn default_turn() -> f32 {
    120.
}
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GunRequest {
    #[serde(default)]
    pub vehicle: Option<u16>,
    #[serde(default)]
    pub hospital: Option<u16>,
    /// The bot named as the turret's gunner (f2); absent sends 0xffff.
    #[serde(default)]
    pub gunner: Option<u16>,
    #[serde(default)]
    pub kit: Kit,
    /// Sweep limits relative to the turret's zero, in the wire's sign.
    #[serde(default)]
    pub yaw_deg: [f32; 2],
    #[serde(default)]
    pub pitch_deg: [f32; 2],
    #[serde(default = "default_sweep")]
    pub sweep_seconds: f32,
    #[serde(default = "default_rounds")]
    pub rounds_per_second: f32,
    #[serde(default = "default_ammo")]
    pub ammo: u8,
    #[serde(default = "default_seconds")]
    pub seconds: f32,
    #[serde(default)]
    pub stop: bool,
}
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kit {
    /// As the parent's creation left it (attached with create-first).
    #[default]
    Attached,
    /// Names the live Turret in the parent's `turret_0` again first.
    Reattach,
    /// Sets the parent's `turret_0` to 0xffff until the action ends.
    Detached,
}
fn default_sweep() -> f32 {
    4.
}
fn default_rounds() -> f32 {
    10.
}
fn default_ammo() -> u8 {
    250
}
fn default_seconds() -> f32 {
    15.
}

fn within(value: f32, range: std::ops::RangeInclusive<f32>) -> bool {
    value.is_finite() && range.contains(&value)
}
impl Request {
    pub(super) fn is_spike(&self) -> bool {
        self.bot_seat.is_some() || self.drive.is_some() || self.gun.is_some()
    }
    pub(super) fn check_spike(&self) -> Result<(), &'static str> {
        let kinds = [
            self.bot_seat.is_some(),
            self.drive.is_some(),
            self.gun.is_some(),
        ];
        if kinds.into_iter().filter(|k| *k).count() != 1
            || self.player.is_some()
            || self.reservation_prefix.is_some()
            || self.position.is_some()
            || self.yaw_deg.is_some()
            || self.snap_to_ground
            || self.vehicle.is_some()
            || self.bot.is_some()
            || self.in_front_of_player.is_some()
        {
            return Err("one_request_type_only");
        }
        if let Some(seat) = &self.bot_seat {
            if seat.release {
                if seat.vehicle.is_some() || seat.hospital.is_some() || seat.shown_seat.is_some() {
                    return Err("release_takes_nothing_else");
                }
                return Ok(());
            }
            Mount::of(seat.vehicle, seat.hospital)?;
            if seat.shown_seat.is_none_or(|s| s > 16) {
                return Err("invalid_shown_seat");
            }
        }
        if let Some(drive) = self.drive.as_ref().filter(|d| !d.stop) {
            if drive.points.is_empty()
                || drive.points.len() > 64
                || drive.points.iter().flatten().any(|v| !v.is_finite())
            {
                return Err("invalid_points");
            }
            if !within(drive.speed_mps, 0.1..=40.)
                || !within(drive.turn_deg_per_second, 1.0..=3600.)
                || !matches!(drive.rate_hz, 10 | 20)
                || drive.throttle.is_some_and(|t| !within(t, -1.0..=1.))
                || drive.clearance_m.is_some_and(|c| !within(c, -2.0..=5.))
            {
                return Err("invalid_drive");
            }
        }
        if let Some(gun) = &self.gun {
            Mount::of(gun.vehicle, gun.hospital)?;
            if !gun.stop
                && (gun.yaw_deg.iter().any(|v| !within(*v, -180.0..=180.))
                    || gun.pitch_deg.iter().any(|v| !within(*v, -89.0..=89.))
                    || !within(gun.sweep_seconds, 0.1..=120.)
                    || !within(gun.rounds_per_second, 0.0..=100.)
                    || !within(gun.seconds, 0.1..=300.)
                    || gun.ammo < 2)
            {
                return Err("invalid_gun");
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
struct Seat {
    request_id: String,
    allocation: u32,
    generation: u32,
    shown: ShownSeat,
    vehicle: Option<acquisition_ground_runtime::Key>,
    started: Duration,
    boarded_from: CharacterPosition,
    /// Humans on the same mount at the last look: seat and player.
    humans: Vec<(u8, u16)>,
}
#[derive(Clone, Debug)]
struct Drive {
    request_id: String,
    request: DriveRequest,
    key: acquisition_ground_runtime::Key,
    /// Unrounded: the wire's 1/32 m steps would shorten every update.
    at: [f32; 3],
    yaw: f32,
    leg: usize,
    clearance: f32,
    started: Duration,
    last: Duration,
    travelled: f32,
    updates: u32,
}
#[derive(Clone, Debug)]
struct Gun {
    request_id: String,
    request: GunRequest,
    started: Duration,
    ammo: u8,
    rounds: u32,
    updates: u32,
}
/// What the spike requests are doing.
#[derive(Clone, Debug, Default)]
pub(super) struct State {
    seats: BTreeMap<u16, Seat>,
    drives: BTreeMap<u16, Drive>,
    guns: BTreeMap<Mount, Gun>,
    /// Everything ever moved or fired, for clients that become ready later.
    vehicles: BTreeSet<u16>,
    turrets: BTreeMap<Mount, u8>,
    /// Reservations that were ready at the last tick.
    ready: BTreeSet<String>,
}

/// One sparse turret row of a v1.0 vehicle (1) or emplacement (13) list. The
/// transcoder turns it into the 2.12 Turret, and `kit` into `turret_0`.
#[derive(Clone, Copy, Debug, Default)]
struct TurretRow {
    owner: Option<u16>,
    kit: Option<u16>,
    definition: Option<InventoryDefinition>,
    fields: Fields,
}
fn encode_turret(
    profile: wire_profile::WireProfile,
    timestamp_ms: u32,
    mount: Mount,
    row: TurretRow,
) -> Result<Vec<u8>, &'static str> {
    let (kind, index, count) = match mount {
        Mount::Vehicle(index) => (1, index, 30),
        Mount::Hospital(index) => (13, index, 25),
    };
    let mut bits = replication::BitWriter::with_profile(profile);
    replication::UpdateHeader {
        sequence: 1,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 1 << kind,
        timestamp_ms,
    }
    .encode(&mut bits)?;
    bits.write(1, 1)?;
    bits.write(index.into(), 16)?;
    for field in 0..count {
        let own = match field {
            6 => row.owner,
            7 => row.kit,
            _ => {
                if !row.fields.write_field(field, row.definition, &mut bits)? {
                    bits.write(0, 1)?;
                }
                continue;
            }
        };
        bits.write(u32::from(own.is_some()), 1)?;
        if let Some(value) = own {
            bits.write(value.into(), 16)?;
        }
    }
    bits.write(0, 1)?;
    Ok(bits.finish())
}
/// The wire's sign bit and magnitude for `degrees`.
fn packed_angle(degrees: f32, sign_bit: u16, scale: f32) -> u16 {
    let magnitude = ((degrees.abs().to_radians() * scale) as u16).min(sign_bit - 1);
    if degrees < 0. && magnitude != 0 {
        magnitude | sign_bit
    } else {
        magnitude
    }
}
fn aim(yaw_deg: f32, pitch_deg: f32) -> Result<(Yaw, Pitch), &'static str> {
    Ok((
        Yaw::new(packed_angle(yaw_deg, 1 << 10, 128.))?,
        Pitch::new(packed_angle(pitch_deg, 1 << 9, 256.))?,
    ))
}
/// The heading of a rotation, radians from +z towards +x.
fn heading([x, y, z, w]: [f32; 4]) -> f32 {
    (2. * (x * z + w * y)).atan2(1. - 2. * (x * x + y * y))
}
fn spin(yaw: f32) -> [f32; 4] {
    [0., (yaw / 2.).sin(), 0., (yaw / 2.).cos()]
}

impl Gun {
    fn aim_at(&self, now: Duration) -> Result<(Yaw, Pitch), &'static str> {
        let t = now.saturating_sub(self.started).as_secs_f32() / self.request.sweep_seconds % 2.;
        let t = if t > 1. { 2. - t } else { t };
        let at = |[from, to]: [f32; 2]| from + (to - from) * t;
        aim(at(self.request.yaw_deg), at(self.request.pitch_deg))
    }
}

impl<W: Write> Engine<W> {
    fn spike(&self) -> Result<&State, &'static str> {
        Ok(&self
            .dev_placement
            .as_ref()
            .ok_or("dev_placement_off")?
            .spike)
    }
    fn spike_mut(&mut self) -> Result<&mut State, &'static str> {
        Ok(&mut self
            .dev_placement
            .as_mut()
            .ok_or("dev_placement_off")?
            .spike)
    }
    fn spike_humans(&self) -> impl Iterator<Item = &Active> {
        self.active.iter().chain(self.peers.values())
    }
    /// Queues `packet` to every client past its creations, except `skip`.
    fn spike_send(&mut self, packet: &[u8], skip: Option<u16>) {
        let gate = self.shared_drain_gate();
        for actor in self
            .active
            .iter_mut()
            .chain(self.peers.values_mut())
            .filter(|a| {
                a.initial_objects.is_some() && gate.admits(a) && Some(a.reservation.player) != skip
            })
        {
            actor.queue_shared(packet.to_vec());
        }
    }
    fn spike_human_in(&self, mount: Mount, seat: u8) -> Option<u16> {
        self.spike_humans()
            .find(|a| mount.seat_of(a) == Some(seat))
            .map(|a| a.reservation.player)
    }
    fn spike_wheel(&self, index: u16) -> Option<u16> {
        let seat = self.ground_driver_seat(index)?.seat;
        self.spike_human_in(Mount::Vehicle(index), seat)
    }
    /// The mount exists, works and is sent to clients: its team and faction.
    fn spike_mount(&self, mount: Mount) -> Result<(u8, u8), &'static str> {
        match mount {
            Mount::Vehicle(index) => {
                let vehicle = self
                    .current_ground_vehicle(index)
                    .ok_or("vehicle_not_found")?;
                if !self.ground_vehicle_is_operational(index) {
                    return Err("vehicle_not_operational");
                }
                if self.unsent_ground(index) || self.v212_mount_hidden(false) {
                    return Err("vehicle_not_sent_to_clients");
                }
                Ok((vehicle.team, vehicle.faction))
            }
            Mount::Hospital(index) => {
                let hospital = self
                    .bunker_world
                    .as_ref()
                    .and_then(|world| world.hospital(index))
                    .ok_or("hospital_not_found")?;
                if !hospital.operational {
                    return Err("hospital_not_operational");
                }
                if self.v212_mount_hidden(true) {
                    return Err("hospital_not_sent_to_clients");
                }
                Ok((hospital.team, hospital.faction))
            }
        }
    }
    fn spike_key(&self, mount: Mount) -> Option<acquisition_ground_runtime::Key> {
        match mount {
            Mount::Vehicle(index) => Some(self.ground_runtime.as_ref()?.get(index)?.key),
            Mount::Hospital(_) => None,
        }
    }
    fn spike_seat_position(&self, shown: ShownSeat) -> Result<CharacterPosition, &'static str> {
        match shown.mount {
            Mount::Vehicle(vehicle_index) => self.ground_seat_position(PassengerSeat {
                vehicle_index,
                seat: shown.seat,
            }),
            Mount::Hospital(index) => Ok(self
                .bunker_world
                .as_ref()
                .and_then(|world| world.hospital(index))
                .ok_or("hospital_not_found")?
                .position),
        }
    }
    fn spike_turret(&self, mount: Mount) -> Result<hospital_turrets::Runtime, &'static str> {
        match mount {
            Mount::Vehicle(index) => self
                .ground_runtime
                .as_ref()
                .and_then(|r| r.get(index))
                .and_then(|v| v.turret.clone()),
            Mount::Hospital(index) => self
                .bunker_world
                .as_ref()
                .filter(|w| w.hospital(index).is_some_and(|h| h.turret_operational))
                .and_then(|w| w.hospital_turrets.get(&index).cloned()),
        }
        .ok_or("turret_not_found")
    }
    fn spike_install_turret(&mut self, mount: Mount, turret: hospital_turrets::Runtime) {
        match mount {
            Mount::Vehicle(index) => {
                if let Some(runtime) = self.ground_runtime.as_mut() {
                    runtime.install_turret(index, turret);
                }
            }
            Mount::Hospital(index) => {
                if let Some(world) = self.bunker_world.as_mut() {
                    world.hospital_turrets.insert(index, turret);
                }
            }
        }
    }

    pub(super) fn apply_spike(
        &mut self,
        request: &Request,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let mut record = json!({"op":"dev_placement","request_id":request.id,
            "timestamp_ms":now.as_millis() as u64});
        let done = if let Some(seat) = &request.bot_seat {
            record["kind"] = json!("bot_seat");
            if seat.release {
                self.spike_release_request(seat.bot, &mut record, now, wall)
            } else {
                self.spike_board(&request.id, seat, &mut record, now, wall)
            }
        } else if let Some(drive) = &request.drive {
            record["kind"] = json!("drive");
            self.spike_start_drive(&request.id, drive, &mut record, now, wall)
        } else if let Some(gun) = &request.gun {
            record["kind"] = json!("gun");
            self.spike_start_gun(&request.id, gun, &mut record, now, wall)
        } else {
            Err("empty_request")
        };
        match done {
            Ok(()) => record["outcome"] = json!("applied"),
            Err(reason) => {
                record["outcome"] = json!("refused");
                record["reason"] = json!(reason);
            }
        }
        self.record(record, wall)
    }

    // ---- bot_seat ----

    fn spike_board(
        &mut self,
        id: &str,
        request: &BotSeatRequest,
        record: &mut Value,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let index = request.bot;
        let mount = Mount::of(request.vehicle, request.hospital)?;
        let seat = request.shown_seat.ok_or("invalid_shown_seat")?;
        record["object_index"] = json!(index);
        record["mount"] = mount.json();
        record["shown_seat"] = json!(seat);
        let side = self.spike_mount(mount)?;
        let known = match mount {
            Mount::Vehicle(vehicle) => {
                let catalog = self.ground_vehicles.as_ref().ok_or("no_ground_vehicles")?;
                catalog.driver_seat(vehicle).is_some_and(|d| d.seat == seat)
                    || (seat == 1 && catalog.turret_policy(vehicle).is_some())
                    || catalog.is_unserved_gunport(vehicle, seat.into())
                    || catalog
                        .vehicle(vehicle)
                        .is_some_and(|v| v.passenger_seats.contains(&seat))
            }
            Mount::Hospital(hospital) => self
                .bunker_world
                .as_ref()
                .and_then(|w| w.hospital(hospital))
                .is_some_and(|h| seat <= h.passenger_seats),
        };
        if !known {
            return Err("invalid_shown_seat");
        }
        let found = self.bot_registry.bots.get(&index).ok_or("bot_not_found")?;
        let runtime = found.target.runtime.ok_or("bot_not_alive")?;
        if found.health == 0
            || found.downed.is_some()
            || matches!(runtime.phase, BotPhase::Dead)
            || runtime.physics_motion.is_none()
        {
            return Err("bot_not_alive");
        }
        if found.dev_seat.is_some() {
            return Err("bot_already_seated");
        }
        if found.climb.is_some() || found.descent.is_some() {
            return Err("bot_not_on_foot");
        }
        if let Some(busy) = bot::busy_with(found) {
            record["busy_with"] = json!(busy);
            return Err("bot_busy");
        }
        if (found.target.squad.team(), found.target.faction) != side {
            return Err("side_mismatch");
        }
        let allocation = found.allocation_generation;
        let generation = runtime.generation;
        let shown = ShownSeat { mount, seat };
        let position = self.spike_seat_position(shown)?;
        let packet = self.spike_character(
            index,
            now,
            player_tracking::ClientCharacterFields {
                state: Some(shown.state()),
                ..Default::default()
            },
        )?;
        record["from"] = json!(runtime.position);
        record["seat_position"] = json!(position);
        record["character_state"] = json!([14, shown.state().user_data]);
        self.end_dev_bot_hold(index, "replaced", now, wall)?;
        self.preempt_cover(index, now, wall)?;
        if self.bot_registry.bots[&index].medic_approach.is_some() {
            let receipt = self.end_medic_approach(index, "dev_hold", now);
            self.record(receipt, wall)?;
        }
        self.bot_registry
            .correct_character_position(index, generation, position, now)?;
        let bot = self
            .bot_registry
            .bots
            .get_mut(&index)
            .ok_or("bot_not_found")?;
        bot.dev_held = true;
        bot.dev_seat = Some(shown);
        bot.stance = 0;
        self.broadcast_bot_state_packet(index, packet);
        let vehicle = self.spike_key(mount);
        self.spike_mut()?.seats.insert(
            index,
            Seat {
                request_id: id.to_owned(),
                allocation,
                generation,
                shown,
                vehicle,
                started: now,
                boarded_from: runtime.position,
                humans: Vec::new(),
            },
        );
        Ok(())
    }
    fn spike_character(
        &self,
        player: u16,
        now: Duration,
        fields: player_tracking::ClientCharacterFields,
    ) -> Result<Vec<u8>, &'static str> {
        replication::multiplayer::CharacterOwnerDelta {
            sequence: 2,
            timestamp_ms: now.as_millis() as u32,
            player,
            fields: &fields,
        }
        .encode_with_profile(self.wire_profile)
    }
    fn spike_release_request(
        &mut self,
        index: u16,
        record: &mut Value,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        record["object_index"] = json!(index);
        record["action"] = json!("release");
        if !self.spike()?.seats.contains_key(&index) {
            return Err("bot_not_seated");
        }
        self.spike_end_seat(index, "released", now, wall)
    }
    /// Takes the bot out of its shown seat: on foot at a clear spot while it
    /// lives; a dead or downed one only gets its body's position corrected.
    fn spike_end_seat(
        &mut self,
        index: u16,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let Some(seat) = self.spike_mut()?.seats.remove(&index) else {
            return Ok(());
        };
        let bot = self
            .bot_registry
            .bots
            .get_mut(&index)
            .filter(|b| b.allocation_generation == seat.allocation);
        let same_life = bot.as_ref().is_some_and(|b| {
            b.target
                .runtime
                .is_some_and(|r| r.generation == seat.generation)
        });
        let standing = same_life && bot.as_ref().is_some_and(|b| b.health > 0);
        if let Some(bot) = bot {
            bot.dev_seat = None;
            bot.dev_held = false;
        }
        let mut place = None;
        if standing {
            let exit = match seat.shown.mount {
                Mount::Vehicle(vehicle) => self
                    .current_ground_vehicle(vehicle)
                    .ok_or("vehicle_not_found")
                    .and_then(|v| self.ground_exit(&v, index)),
                Mount::Hospital(hospital) => self
                    .current_bunker_exit(hospital, index, u32::MAX)
                    .map(|exit| exit.exit),
            };
            let (position, yaw, how) = match exit {
                Ok(exit) => (exit.position, Some(exit.packed_yaw), "seat_exit"),
                Err(why) => (seat.boarded_from, None, why),
            };
            let position = correction_ack::quantized(position)?;
            self.bot_registry
                .correct_character_position(index, seat.generation, position, now)?;
            if let (Some(bot), Some(yaw)) = (self.bot_registry.bots.get_mut(&index), yaw) {
                bot.yaw = yaw;
            }
            let packet = self.spike_character(
                index,
                now,
                player_tracking::ClientCharacterFields {
                    state: Some(replication::CharacterState {
                        state: 1,
                        stance: 0,
                        user_data: [0; 3],
                    }),
                    position: Some(position),
                    yaw,
                    ..Default::default()
                },
            )?;
            self.broadcast_bot_state_packet(index, packet);
            place = Some(json!({"position":position,
                "from":if how == "seat_exit" {"seat_exit"} else {"boarded_from"},
                "seat_exit_refused":(how != "seat_exit").then_some(how)}));
        } else if same_life && let Some(runtime) = self.bot_registry.bots[&index].target.runtime {
            let packet = self.spike_character(
                index,
                now,
                player_tracking::ClientCharacterFields {
                    position: Some(runtime.position),
                    ..Default::default()
                },
            )?;
            self.broadcast_bot_state_packet(index, packet);
        }
        self.record(
            json!({"op":"dev_bot_seat_ended","request_id":seat.request_id,
                "object_index":index,"mount":seat.shown.mount.json(),
                "shown_seat":seat.shown.seat,"reason":reason,"on_foot":place,
                "seated_ms":now.saturating_sub(seat.started).as_millis() as u64,
                "timestamp_ms":now.as_millis() as u64}),
            wall,
        )
    }
    fn spike_follow_seats(&mut self, now: Duration, wall: u64) -> Result<(), &'static str> {
        for (index, seat) in self.spike()?.seats.clone() {
            let bot = self
                .bot_registry
                .bots
                .get(&index)
                .filter(|b| b.allocation_generation == seat.allocation);
            let ended = match bot {
                None => Some("bot_removed"),
                Some(b) if b.downed.is_some() => Some("downed"),
                Some(b)
                    if b.health == 0
                        || b.target
                            .runtime
                            .is_none_or(|r| r.generation != seat.generation) =>
                {
                    Some("killed")
                }
                _ if self.spike_mount(seat.shown.mount).is_err()
                    || self.spike_key(seat.shown.mount) != seat.vehicle =>
                {
                    Some("mount_lost")
                }
                _ => None,
            };
            if let Some(reason) = ended {
                self.spike_end_seat(index, reason, now, wall)?;
                continue;
            }
            let position = self.spike_seat_position(seat.shown)?;
            if let Some(runtime) = self
                .bot_registry
                .bots
                .get_mut(&index)
                .and_then(|b| b.target.runtime.as_mut())
            {
                runtime.position = position;
                runtime.last_update = now;
                if let Some(motion) = runtime.physics_motion.as_mut() {
                    motion.position = [position.x.into(), position.y.into(), position.z.into()];
                }
            }
            let mut humans: Vec<_> = self
                .spike_humans()
                .filter_map(|a| Some((seat.shown.mount.seat_of(a)?, a.reservation.player)))
                .collect();
            humans.sort_unstable();
            if humans != seat.humans {
                let driver = match seat.shown.mount {
                    Mount::Vehicle(v) => self.ground_driver_seat(v).map(|d| d.seat),
                    Mount::Hospital(_) => None,
                };
                let rows: Vec<_> = humans
                    .iter()
                    .map(|&(s, player)| {
                        json!({"seat":s,"player_id":player,
                            "role":if Some(s) == driver {"driver"}
                                else if s == seat.shown.mount.gun_seat() {"gunner"}
                                else {"passenger"},
                            "same_seat_as_bot":s == seat.shown.seat})
                    })
                    .collect();
                self.record(
                    json!({"op":"dev_bot_seat_humans","request_id":seat.request_id,
                        "object_index":index,"mount":seat.shown.mount.json(),
                        "shown_seat":seat.shown.seat,"humans":rows,
                        "timestamp_ms":now.as_millis() as u64}),
                    wall,
                )?;
                if let Some(state) = self.spike_mut()?.seats.get_mut(&index) {
                    state.humans = humans;
                }
            }
        }
        Ok(())
    }

    // ---- drive ----

    fn spike_ground(
        &self,
        x: f32,
        y: f32,
        z: f32,
        clearance: f32,
    ) -> Result<(CharacterPosition, f32), &'static str> {
        let mut found = json!({});
        let position =
            self.dev_placement_point([x, y + 0.5, z], true, clearance, false, &mut found)?;
        let surface = found["ground_snap"]["surface_y"]
            .as_f64()
            .ok_or("no_ground_below")? as f32;
        Ok((position, surface))
    }
    fn spike_start_drive(
        &mut self,
        id: &str,
        request: &DriveRequest,
        record: &mut Value,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let index = request.vehicle;
        record["vehicle_index"] = json!(index);
        if request.stop {
            record["action"] = json!("stop");
            if !self.spike()?.drives.contains_key(&index) {
                return Err("vehicle_not_driven_by_server");
            }
            return self.spike_end_drive(index, "stopped", now, wall);
        }
        self.spike_mount(Mount::Vehicle(index))?;
        if let Some(player) = self.spike_wheel(index) {
            record["driver"] = json!(player);
            return Err("vehicle_has_human_driver");
        }
        let vehicle = self
            .ground_runtime
            .as_ref()
            .and_then(|r| r.get(index))
            .ok_or("vehicle_not_found")?;
        let (key, pose) = (vehicle.key, vehicle.pose);
        let at = [pose.position.x, pose.position.y, pose.position.z];
        let (_, surface) = self.spike_ground(at[0], at[1], at[2], 0.)?;
        let measured = at[1] - surface;
        let clearance = request
            .clearance_m
            .unwrap_or(if within(measured, -0.5..=2.) {
                measured
            } else {
                VEHICLE_CLEARANCE_M
            });
        record["from"] = json!(pose.position);
        record["clearance_m"] = json!(clearance);
        record["pose"] = json!(request.pose);
        record["throttle"] = json!(request.throttle);
        record["rate_hz"] = json!(request.rate_hz);
        record["speed_mps"] = json!(request.speed_mps);
        self.spike_end_drive(index, "replaced", now, wall)?;
        let state = self.spike_mut()?;
        state.vehicles.insert(index);
        state.drives.insert(
            index,
            Drive {
                request_id: id.to_owned(),
                request: request.clone(),
                key,
                at,
                yaw: heading(pose.rotation),
                leg: 0,
                clearance,
                started: now,
                last: now,
                travelled: 0.,
                updates: 0,
            },
        );
        Ok(())
    }
    /// Installs the vehicle's pose and controls. Seated humans move along.
    fn spike_set_pose(
        &mut self,
        key: acquisition_ground_runtime::Key,
        pose: acquisition_ground_runtime::Pose,
        now: Duration,
    ) -> Result<(), &'static str> {
        self.ground_runtime
            .as_mut()
            .ok_or("no_ground_vehicles")?
            .force_pose(key, pose)?;
        let seated: Vec<_> = self
            .spike_humans()
            .filter_map(|a| Some((a.reservation.id.clone(), a.ground_seat?)))
            .filter(|(_, seat)| seat.vehicle_index == key.index)
            .collect();
        for (id, seat) in seated {
            let position = self.ground_seat_position(seat)?;
            let Some(actor) = self.dev_placement_actor_mut(&id) else {
                continue;
            };
            if let CharacterLife::Alive { generation, .. } = actor.life {
                actor.fall_tracker.reset(
                    generation,
                    actor.tracking.accepted_position_sequence,
                    position.y,
                )?;
            }
            if let Some(origin) = actor.tracking.sample.map(|s| s.origin).filter(|origin| {
                matches!(
                    origin,
                    player_tracking::PositionOrigin::ServerMount
                        | player_tracking::PositionOrigin::ServerSpawn
                )
            }) {
                actor
                    .tracking
                    .server_position(position, origin, now.as_millis() as u64);
            }
        }
        Ok(())
    }
    fn spike_follow_drives(&mut self, now: Duration, wall: u64) -> Result<(), &'static str> {
        for (index, mut drive) in self.spike()?.drives.clone() {
            let ended = if self.spike_mount(Mount::Vehicle(index)).is_err()
                || self.spike_key(Mount::Vehicle(index)) != Some(drive.key)
            {
                Some("vehicle_lost")
            } else if self.spike_wheel(index).is_some() {
                Some("human_took_wheel")
            } else {
                None
            };
            if let Some(reason) = ended {
                self.spike_end_drive(index, reason, now, wall)?;
                continue;
            }
            let interval = Duration::from_millis(1000 / u64::from(drive.request.rate_hz));
            let elapsed = now.saturating_sub(drive.last);
            // World ticks are 50 ms apart, a little early or late.
            if elapsed + Duration::from_millis(5) < interval {
                continue;
            }
            drive.last = now;
            let dt = elapsed.as_secs_f32().min(0.5);
            let mut left = drive.request.speed_mps * dt;
            let mut towards = None;
            while left > 0.
                && let Some(&[x, z]) = drive.request.points.get(drive.leg)
            {
                let (dx, dz) = (x - drive.at[0], z - drive.at[2]);
                let distance = dx.hypot(dz);
                if distance > 1e-3 {
                    towards = Some(dx.atan2(dz));
                }
                if distance <= left {
                    (drive.at[0], drive.at[2]) = (x, z);
                    drive.leg += 1;
                    left -= distance;
                    drive.travelled += distance;
                } else {
                    drive.at[0] += dx / distance * left;
                    drive.at[2] += dz / distance * left;
                    drive.travelled += left;
                    left = 0.;
                }
            }
            if let Some(towards) = towards {
                let full = std::f32::consts::TAU;
                let turn = (towards - drive.yaw + full / 2.).rem_euclid(full) - full / 2.;
                let most = drive.request.turn_deg_per_second.to_radians() * dt;
                drive.yaw += turn.clamp(-most, most);
            }
            let position =
                match self.spike_ground(drive.at[0], drive.at[1], drive.at[2], drive.clearance) {
                    Ok((position, surface)) => {
                        drive.at[1] = surface + drive.clearance;
                        position
                    }
                    Err(reason) => {
                        self.spike_end_drive(index, reason, now, wall)?;
                        continue;
                    }
                };
            let pose = acquisition_ground_runtime::Pose {
                position,
                rotation: spin(drive.yaw),
            };
            self.spike_set_pose(drive.key, pose, now)?;
            let (throttle, brake) = (drive.request.throttle, drive.request.brake.then_some(false));
            self.spike_controls(index, throttle, brake);
            let packets = match drive.request.pose {
                PoseFields::Forced => {
                    let mut packets = vec![ground_vehicles::encode_runtime_delta(
                        self.ground_vehicles.as_ref().ok_or("no_ground_vehicles")?,
                        self.ground_runtime.as_ref().ok_or("no_ground_vehicles")?,
                        &[(index, (1 << 25) | (1 << 26))],
                        2,
                        now.as_millis() as u32,
                    )?];
                    if throttle.is_some() || brake.is_some() {
                        packets.push(self.spike_dynamics(
                            OwnerDynamics {
                                index,
                                throttle,
                                brake,
                                ..Default::default()
                            },
                            now,
                        )?);
                    }
                    packets
                }
                fields => vec![self.spike_dynamics(
                    OwnerDynamics {
                        index,
                        position: Some(position),
                        rotation_xyzw: (fields == PoseFields::Driver).then_some(pose.rotation),
                        brake,
                        throttle,
                        smoke_screen: None,
                    },
                    now,
                )?],
            };
            for packet in packets {
                self.spike_send(&packet, None);
            }
            drive.updates += 1;
            let finished = drive.leg >= drive.request.points.len();
            self.spike_mut()?.drives.insert(index, drive);
            if finished {
                self.spike_end_drive(index, "finished", now, wall)?;
            }
        }
        Ok(())
    }
    fn spike_dynamics(
        &self,
        report: OwnerDynamics,
        now: Duration,
    ) -> Result<Vec<u8>, &'static str> {
        report.encode_relay(self.wire_profile, now.as_millis() as u32)
    }
    fn spike_controls(&mut self, index: u16, throttle: Option<f32>, brake: Option<bool>) {
        if let Some(runtime) = self.ground_runtime.as_mut() {
            runtime.dev_set_controls(index, throttle, brake);
        }
    }
    /// The vehicle's whole current pose and controls, from the server.
    fn spike_vehicle_state(&self, index: u16, now: Duration) -> Result<Vec<u8>, &'static str> {
        let vehicle = self
            .ground_runtime
            .as_ref()
            .and_then(|r| r.get(index))
            .ok_or("vehicle_not_found")?;
        self.spike_dynamics(
            OwnerDynamics {
                index,
                position: Some(vehicle.pose.position),
                rotation_xyzw: Some(vehicle.pose.rotation),
                brake: vehicle.driver_controls.brake,
                throttle: vehicle.driver_controls.throttle,
                smoke_screen: None,
            },
            now,
        )
    }
    fn spike_end_drive(
        &mut self,
        index: u16,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let Some(drive) = self.spike_mut()?.drives.remove(&index) else {
            return Ok(());
        };
        let driver = self.spike_wheel(index);
        let mut last = None;
        if reason != "vehicle_lost" {
            self.spike_controls(
                index,
                drive.request.throttle.map(|_| 0.),
                (drive.request.brake && driver.is_none()).then_some(true),
            );
            if driver.is_none() {
                let packet = self.spike_vehicle_state(index, now)?;
                self.spike_send(&packet, None);
            } else if drive.request.throttle.is_some() {
                // The new driver owns the pose now; the others only need the
                // server's throttle taken back until it reports its own.
                let packet = self.spike_dynamics(
                    OwnerDynamics {
                        index,
                        throttle: Some(0.),
                        ..Default::default()
                    },
                    now,
                )?;
                self.spike_send(&packet, driver);
            }
            last = self
                .ground_runtime
                .as_ref()
                .and_then(|r| r.get(index))
                .map(|v| json!({"position":v.pose.position,"rotation":v.pose.rotation}));
        }
        self.record(
            json!({"op":"dev_drive_ended","request_id":drive.request_id,
                "vehicle_index":index,"reason":reason,"driver":driver,"pose":last,
                "points_reached":drive.leg,"travelled_m":drive.travelled,
                "updates":drive.updates,
                "driven_ms":now.saturating_sub(drive.started).as_millis() as u64,
                "timestamp_ms":now.as_millis() as u64}),
            wall,
        )
    }

    // ---- gun ----

    fn spike_start_gun(
        &mut self,
        id: &str,
        request: &GunRequest,
        record: &mut Value,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let mount = Mount::of(request.vehicle, request.hospital)?;
        record["mount"] = mount.json();
        if request.stop {
            record["action"] = json!("stop");
            if !self.spike()?.guns.contains_key(&mount) {
                return Err("turret_not_fired_by_server");
            }
            return self.spike_end_gun(mount, "stopped", now, wall);
        }
        self.spike_mount(mount)?;
        let mut turret = self.spike_turret(mount)?;
        if let Some(player) = self.spike_human_in(mount, mount.gun_seat()) {
            record["gunner"] = json!(player);
            return Err("turret_has_human_gunner");
        }
        let vehicles = self
            .v212
            .ok_or("not_a_2_12_world")?
            .config()
            .indices
            .vehicles();
        if !vehicles.turrets() {
            return Err("turrets_not_sent_to_clients");
        }
        if let Some(gunner) = request.gunner {
            let bot = self
                .bot_registry
                .bots
                .get(&gunner)
                .filter(|b| b.health > 0)
                .ok_or("gunner_not_a_living_bot")?;
            record["gunner_shown_in_gun_seat"] = json!(
                bot.dev_seat
                    == Some(ShownSeat {
                        mount,
                        seat: mount.gun_seat()
                    })
            );
        }
        record["turret_owner"] = json!(request.gunner.unwrap_or(u16::MAX));
        record["kit"] = json!(request.kit);
        // Off, no turret of this world had a kit attached at its creation.
        record["turret_create_first"] = json!(vehicles.turret_create_first());
        record["inventory_sent"] = json!(vehicles.turret_inventory_slots().is_some());
        self.spike_end_gun(mount, "replaced", now, wall)?;
        // A mount publishes the next inventory version; so does this.
        let definition = turret.dev_arm()?;
        record["inventory_version"] = json!(definition.version);
        self.spike_install_turret(mount, turret);
        let state = self.spike_mut()?;
        state.turrets.insert(mount, request.ammo);
        state.guns.insert(
            mount,
            Gun {
                request_id: id.to_owned(),
                request: request.clone(),
                started: now,
                ammo: request.ammo,
                rounds: 0,
                updates: 0,
            },
        );
        self.spike_aim(mount, now)?;
        let kit = match request.kit {
            Kit::Attached => None,
            Kit::Reattach => Some(KIT_REATTACH),
            Kit::Detached => Some(KIT_DETACH),
        };
        let packet = self.spike_turret_state(mount, kit, now)?;
        self.spike_send(&packet, None);
        Ok(())
    }
    /// Moves the server's own aim along the sweep; the changed fields.
    fn spike_aim(&mut self, mount: Mount, now: Duration) -> Result<Fields, &'static str> {
        let (yaw, pitch) = self
            .spike()?
            .guns
            .get(&mount)
            .ok_or("turret_not_fired_by_server")?
            .aim_at(now)?;
        let mut turret = self.spike_turret(mount)?;
        let changed = turret.dev_aim(yaw, pitch);
        self.spike_install_turret(mount, turret);
        Ok(changed)
    }
    /// Everything about a turret no human mans: owner, aim, inventory, item.
    fn spike_turret_state(
        &self,
        mount: Mount,
        kit: Option<u16>,
        now: Duration,
    ) -> Result<Vec<u8>, &'static str> {
        let turret = self.spike_turret(mount)?;
        let state = self.spike()?;
        let gun = state.guns.get(&mount);
        let full = state.turrets.get(&mount).copied().unwrap_or(250);
        let mut fields = turret.snapshot(None, true);
        fields.primary = Some(turret.dev_item(gun.map_or(full, |g| g.ammo)));
        encode_turret(
            self.wire_profile,
            now.as_millis() as u32,
            mount,
            TurretRow {
                owner: Some(gun.and_then(|g| g.request.gunner).unwrap_or(u16::MAX)),
                kit,
                definition: Some(turret.definition(true)),
                fields,
            },
        )
    }
    fn spike_follow_guns(&mut self, now: Duration, wall: u64) -> Result<(), &'static str> {
        for (mount, mut gun) in self.spike()?.guns.clone() {
            let elapsed = now.saturating_sub(gun.started).as_secs_f32();
            let ended = if self.spike_mount(mount).is_err() || self.spike_turret(mount).is_err() {
                Some("turret_lost")
            } else if self.spike_human_in(mount, mount.gun_seat()).is_some() {
                Some("human_took_gun")
            } else if gun.request.gunner.is_some_and(|bot| {
                self.bot_registry
                    .bots
                    .get(&bot)
                    .is_none_or(|b| b.health == 0)
            }) {
                Some("gunner_lost")
            } else if elapsed >= gun.request.seconds {
                Some("finished")
            } else {
                None
            };
            if let Some(reason) = ended {
                self.spike_end_gun(mount, reason, now, wall)?;
                continue;
            }
            let mut fields = self.spike_aim(mount, now)?;
            let turret = self.spike_turret(mount)?;
            // Never sent empty: the round that would empty it refills it.
            gun.rounds = (elapsed * gun.request.rounds_per_second) as u32;
            let ammo = gun.request.ammo - (gun.rounds % u32::from(gun.request.ammo)) as u8;
            if ammo != gun.ammo {
                gun.ammo = ammo;
                fields.primary = Some(turret.dev_item(ammo));
            }
            if fields.has_changes() {
                gun.updates += 1;
                let packet = encode_turret(
                    self.wire_profile,
                    now.as_millis() as u32,
                    mount,
                    TurretRow {
                        fields,
                        ..Default::default()
                    },
                )?;
                self.spike_send(&packet, None);
            }
            self.spike_mut()?.guns.insert(mount, gun);
        }
        Ok(())
    }
    fn spike_end_gun(
        &mut self,
        mount: Mount,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let Some(gun) = self.spike_mut()?.guns.remove(&mount) else {
            return Ok(());
        };
        let kit = (gun.request.kit == Kit::Detached).then_some(KIT_REATTACH);
        let human = self.spike_human_in(mount, mount.gun_seat());
        // A human's own mount already published the turret; a lost turret's
        // equipment is the ordinary damage path's.
        let packet = if human.is_none() && self.spike_turret(mount).is_ok() {
            Some(self.spike_turret_state(mount, kit, now)?)
        } else if human.is_none() || kit.is_some() {
            Some(encode_turret(
                self.wire_profile,
                now.as_millis() as u32,
                mount,
                TurretRow {
                    owner: human.is_none().then_some(u16::MAX),
                    kit,
                    ..Default::default()
                },
            )?)
        } else {
            None
        };
        if let Some(packet) = packet {
            self.spike_send(&packet, None);
        }
        self.record(
            json!({"op":"dev_gun_ended","request_id":gun.request_id,"mount":mount.json(),
                "reason":reason,"gunner":human,"rounds":gun.rounds,"updates":gun.updates,
                "kit_restored":kit.is_some(),
                "fired_ms":now.saturating_sub(gun.started).as_millis() as u64,
                "timestamp_ms":now.as_millis() as u64}),
            wall,
        )
    }

    // ---- every tick ----

    pub(super) fn follow_spike(&mut self, now: Duration, wall: u64) -> Result<(), &'static str> {
        self.spike_follow_drives(now, wall)?;
        self.spike_follow_guns(now, wall)?;
        self.spike_follow_seats(now, wall)?;
        // Clients past their creations since the last tick.
        let gate = self.shared_drain_gate();
        let ready: BTreeSet<String> = self
            .spike_humans()
            .filter(|a| a.initial_objects.is_some() && gate.admits(a))
            .map(|a| a.reservation.id.clone())
            .collect();
        let before = std::mem::replace(&mut self.spike_mut()?.ready, ready.clone());
        let new: Vec<_> = ready.difference(&before).cloned().collect();
        let state = self.spike()?;
        if new.is_empty() || (state.vehicles.is_empty() && state.turrets.is_empty()) {
            return Ok(());
        }
        let mut packets = Vec::new();
        for &index in &state.vehicles {
            if self.spike_mount(Mount::Vehicle(index)).is_ok() && self.spike_wheel(index).is_none()
            {
                packets.push(self.spike_vehicle_state(index, now)?);
            }
        }
        for &mount in state.turrets.keys() {
            if self.spike_mount(mount).is_ok()
                && self.spike_turret(mount).is_ok()
                && self.spike_human_in(mount, mount.gun_seat()).is_none()
            {
                let detached = state
                    .guns
                    .get(&mount)
                    .is_some_and(|g| g.request.kit == Kit::Detached);
                packets.push(self.spike_turret_state(
                    mount,
                    detached.then_some(KIT_DETACH),
                    now,
                )?);
            }
        }
        for id in new {
            if let Some(actor) = self.dev_placement_actor_mut(&id) {
                for packet in &packets {
                    actor.queue_shared(packet.clone());
                }
            }
        }
        Ok(())
    }
}

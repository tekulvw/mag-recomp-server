//! `MAG_GAMEPLAY_V212_DEV_PLACEMENT_FILE`: a test-world aid that moves a
//! player, or a ground vehicle, where a small JSON file asks.
//!
//! Off by default. Without the setting nothing here runs: no file is read and
//! the log and messages are unchanged. It is for test worlds only, and it acts
//! only while the worker serves a 2.12 (protocol 1793) world.
//!
//! With the setting, each world tick looks at the file's modification time and
//! size and reads it only when either changed. The file holds one request or
//! an array of up to [`MAX_REQUESTS`]. Each request has an `id`; an id this
//! worker has seen is never applied again, and the ids in the file when the
//! worker starts count as seen, so a file left behind by an earlier run does
//! nothing. Every request gets one `op: dev_placement` record saying what was
//! done or why it was refused.
//!
//! Five modes, each through a placement the server already uses:
//!
//! - On foot (no `vehicle`): the same push the Acquisition spawn blockers and
//!   `--development-spawn-correction` send, one ordinary Character update
//!   with field 5 (position), and field 7 (yaw) with `yaw_deg`, to every
//!   client in the world, the owner included. The server takes the position
//!   at once as a server correction: owner reports wait for the owner's
//!   CorrectionAck, the fall tracker restarts from the new height, and the
//!   client-sample pair used for motion is cleared. A push the owner has not
//!   acknowledged after [`ACK_TIMEOUT`] is abandoned as the spawn correction
//!   does, so the owner's newest report wins again. Those follow-ups are
//!   recorded as `op: dev_placement_ack`.
//! - `"vehicle": {"mode": "driven"}`: the ground vehicle the target drives.
//!   Its pose is forced (the respawn path's `ForcePosition`/`ForceRotation`,
//!   fields 25 and 26) and sent to every ready client, the driver included;
//!   driver ownership is left as it is. The driver's movement credit restarts
//!   at the new pose, as when a driver takes the seat, so the jump is not
//!   motion. Occupants sit on the vehicle's pose, so they move with it; their
//!   fall trackers restart, and a seat position the server set (a mounted
//!   spawn, a gunner's turret) follows.
//! - `"vehicle": {"mode": "empty", "index": N}`: an operational ground vehicle
//!   nobody sits in, forced the same way.
//! - `"bot": {"index": N, "hold_seconds": S}`: holds one bot still, placed
//!   first if asked (see [`bot`]).
//! - `"drive": {"vehicle": V, "route": "NAME"}`: a bot drives a vehicle down a
//!   prepared road (see [`drive`]).
//!
//! Map axes: north is +z and west is +x. `yaw_deg` is the facing in degrees
//! from +z (north) towards +x (west): 0 north, 90 west, 180 south, 270 east.
//! That is the wire's packed yaw (`yaw_deg / 360 * 1024`) and a rotation of
//! the vehicle's +z forward about +y.
//!
//! `snap_to_ground` casts straight down from [`SNAP_LOOK_ABOVE_M`] above the
//! requested height and places the feet (or the vehicle's origin) on the
//! first collision-world surface hit, plus a small clearance. To land on the
//! highest surface at x,z, give a height above it.
use crate::*;
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::time::SystemTime;

/// The setting: an absolute path to the request file.
pub const FILE_ENV: &str = "MAG_GAMEPLAY_V212_DEV_PLACEMENT_FILE";
/// How long a pushed on-foot placement may wait for the owner's ACK.
pub const ACK_TIMEOUT: Duration = Duration::from_secs(5);
/// Height above a snapped surface for a character's feet.
pub const CHARACTER_CLEARANCE_M: f32 = 0.25;
/// Height above a snapped surface for a vehicle's origin.
pub const VEHICLE_CLEARANCE_M: f32 = 0.5;
/// How far above the requested height the ground cast starts.
pub const SNAP_LOOK_ABOVE_M: f32 = 2.0;
/// The most requests one file may hold.
pub const MAX_REQUESTS: usize = 8;
/// A larger file is refused unread.
const MAX_FILE_BYTES: u64 = 16 * 1024;
/// Request ids remembered, newest last.
const REMEMBERED_IDS: usize = 256;
/// Work bound for one ground cast.
const RAY_BUDGET: usize = 1 << 20;

/// Parses the setting: unset or empty is off; otherwise an absolute path.
pub fn setting(value: Option<&str>) -> Result<Option<PathBuf>, &'static str> {
    let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    let path = PathBuf::from(value);
    if !path.is_absolute() {
        return Err("invalid_v212_dev_placement_file");
    }
    Ok(Some(path))
}

/// One placement request.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// Applied once per worker; 1-64 bytes.
    pub id: String,
    /// The target's player (Character object) index, `player_id` in records.
    #[serde(default)]
    pub player: Option<u16>,
    /// The start of the target's reservation id.
    #[serde(default)]
    pub reservation_prefix: Option<String>,
    /// World position in metres: feet, or the vehicle's origin. Required
    /// except in bot mode, where it is optional.
    #[serde(default)]
    pub position: Option<[f32; 3]>,
    /// Facing in degrees from +z (north) towards +x (west).
    #[serde(default)]
    pub yaw_deg: Option<f32>,
    /// Place on the collision-world surface below the position.
    #[serde(default)]
    pub snap_to_ground: bool,
    #[serde(default)]
    pub vehicle: Option<VehicleRequest>,
    /// Bot mode: the bot to hold (and place), to put at a gun, or to release.
    #[serde(default)]
    pub bot: Option<bot::BotRequest>,
    /// Bot mode: place the bot ahead of a player instead of at `position`.
    #[serde(default)]
    pub in_front_of_player: Option<bot::InFrontOf>,
    /// Drive mode: a bot drives a vehicle down a prepared road.
    #[serde(default)]
    pub drive: Option<drive::DriveRequest>,
}
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct VehicleRequest {
    pub mode: VehicleMode,
    /// Required for `empty`; for `driven`, when given, the vehicle the target
    /// must be driving.
    #[serde(default)]
    pub index: Option<u16>,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VehicleMode {
    Driven,
    Empty,
}
impl Request {
    /// Checks what can be checked without the world.
    pub fn check(&self) -> Result<(), &'static str> {
        if self.id.is_empty() || self.id.len() > 64 {
            return Err("invalid_request_id");
        }
        if self
            .position
            .is_some_and(|p| p.iter().any(|v| !v.is_finite()))
        {
            return Err("position_invalid");
        }
        if self.yaw_deg.is_some_and(|yaw| !yaw.is_finite()) {
            return Err("invalid_yaw");
        }
        if self
            .reservation_prefix
            .as_ref()
            .is_some_and(|prefix| prefix.is_empty())
        {
            return Err("invalid_reservation_prefix");
        }
        let targeted = self.player.is_some() || self.reservation_prefix.is_some();
        if let Some(drive) = &self.drive {
            return drive.check(self, targeted);
        }
        if let Some(bot) = self.bot {
            return bot.check(self, targeted);
        }
        if self.in_front_of_player.is_some() {
            return Err("in_front_of_player_needs_bot");
        }
        match self.vehicle {
            Some(VehicleRequest {
                mode: VehicleMode::Empty,
                index,
            }) => {
                if index.is_none() {
                    return Err("empty_vehicle_index_required");
                }
                if targeted {
                    return Err("empty_vehicle_takes_no_target");
                }
            }
            _ if !targeted => return Err("target_required"),
            _ => (),
        }
        if self.position.is_none() {
            return Err("position_required");
        }
        Ok(())
    }
    /// The wire's packed yaw, 0-1023.
    pub fn packed_yaw(&self) -> Option<u16> {
        self.yaw_deg
            .map(|deg| ((deg.rem_euclid(360.) / 360. * 1024.).round() as u32 % 1024) as u16)
    }
    /// The rotation (x, y, z, w) turning +z to the requested facing.
    pub fn rotation(&self) -> Option<[f32; 4]> {
        self.yaw_deg.map(|deg| {
            let half = deg.rem_euclid(360.).to_radians() / 2.;
            [0., half.sin(), 0., half.cos()]
        })
    }
}

/// One request of a file, or its id (if readable) and why it was refused.
pub type Item = Result<Request, (Option<String>, String)>;

/// A file's requests, or why the file as a whole was refused.
pub fn parse(text: &str) -> Result<Vec<Item>, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| format!("file_invalid: {e}"))?;
    let items = match value {
        Value::Array(items) => items,
        item @ Value::Object(_) => vec![item],
        _ => return Err("file_invalid: not an object or array".into()),
    };
    if items.len() > MAX_REQUESTS {
        return Err("file_too_many_requests".into());
    }
    Ok(items
        .into_iter()
        .map(|item| {
            let id = item.get("id").and_then(Value::as_str).map(str::to_owned);
            let request = serde_json::from_value::<Request>(item)
                .map_err(|e| (id.clone(), format!("request_invalid: {e}")))?;
            request.check().map_err(|reason| (id, reason.to_owned()))?;
            Ok(request)
        })
        .collect())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
}
fn stamp(path: &std::path::Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    Some(Stamp {
        modified: meta.modified().ok(),
        len: meta.len(),
    })
}

/// An on-foot push waiting for its owner's ACK.
#[derive(Clone, Debug)]
struct PendingAck {
    request_id: String,
    reservation_id: String,
    generation: u32,
    at: Duration,
    position: replication::CharacterPosition,
}

/// The watcher's state.
#[derive(Clone, Debug)]
pub(crate) struct State {
    path: PathBuf,
    seen: Option<Stamp>,
    done: VecDeque<String>,
    pending: Vec<PendingAck>,
    /// Bots held still, by object index.
    holds: BTreeMap<u16, bot::BotHold>,
}
impl State {
    /// Starts watching `path`. Requests already in the file count as seen.
    pub(crate) fn new(path: PathBuf) -> Self {
        let mut state = Self {
            seen: stamp(&path),
            path,
            done: VecDeque::new(),
            pending: Vec::new(),
            holds: BTreeMap::new(),
        };
        if let Some(Ok(items)) = state.read() {
            for item in items {
                let id = match item {
                    Ok(request) => Some(request.id),
                    Err((id, _)) => id,
                };
                if let Some(id) = id {
                    state.remember(id);
                }
            }
        }
        state
    }
    pub(crate) fn path(&self) -> &std::path::Path {
        &self.path
    }
    /// The ids already seen, oldest first.
    pub(crate) fn seen_ids(&self) -> impl Iterator<Item = &str> {
        self.done.iter().map(String::as_str)
    }
    fn remember(&mut self, id: String) {
        if self.done.contains(&id) {
            return;
        }
        if self.done.len() == REMEMBERED_IDS {
            self.done.pop_front();
        }
        self.done.push_back(id);
    }
    /// The file's requests when it changed since the last look.
    fn poll(&mut self) -> Option<Result<Vec<Item>, String>> {
        let now = stamp(&self.path);
        if now == self.seen {
            return None;
        }
        self.seen = now;
        now?;
        self.read()
    }
    fn read(&self) -> Option<Result<Vec<Item>, String>> {
        use std::io::Read as _;
        let file = std::fs::File::open(&self.path).ok()?;
        let mut text = String::new();
        if file
            .take(MAX_FILE_BYTES + 1)
            .read_to_string(&mut text)
            .is_err()
        {
            return Some(Err("file_unreadable".into()));
        }
        if text.len() as u64 > MAX_FILE_BYTES {
            return Some(Err("file_too_large".into()));
        }
        if text.trim().is_empty() {
            return None;
        }
        Some(parse(&text))
    }
}

/// The target human, as found.
#[derive(Clone, Debug)]
struct Target {
    id: String,
    generation: u32,
}

/// A placement ready to commit once its record is written.
enum Plan {
    OnFoot {
        target: Target,
        position: replication::CharacterPosition,
        yaw: Option<u16>,
        fall: fall_damage::Tracker,
        packet: Vec<u8>,
        world: u32,
    },
    Vehicle {
        runtime: acquisition_ground_runtime::Runtime,
        occupants: Vec<Occupant>,
        bots: Vec<(u16, replication::CharacterPosition)>,
        packet: Vec<u8>,
    },
    Bot(bot::BotPlan),
    Drive(drive::DrivePlan),
}
struct Occupant {
    id: String,
    fall: fall_damage::Tracker,
    /// A server-set seat position (spawned into the seat, or a gunner's
    /// turret), which follows the vehicle; a client report stays.
    seat_position: Option<(
        replication::CharacterPosition,
        player_tracking::PositionOrigin,
    )>,
}

impl<W: Write> Engine<W> {
    /// Watches `path` for placement requests (`MAG_GAMEPLAY_V212_DEV_PLACEMENT_FILE`).
    pub fn with_dev_placement_file(mut self, path: PathBuf) -> Self {
        self.dev_placement = Some(State::new(path));
        self
    }
    /// The watched file and the ids taken as seen at startup, for the
    /// startup record; `None` while off.
    pub fn dev_placement_describe(&self) -> Option<Value> {
        self.dev_placement.as_ref().map(|state| {
            json!({"path":state.path().display().to_string(),
                "seen_ids":state.seen_ids().collect::<Vec<_>>()})
        })
    }
    /// Runs every world tick; a no-op while off or outside a 2.12 world.
    pub(crate) fn tick_dev_placement(
        &mut self,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        if self.dev_placement.is_none() || self.v212.is_none() {
            return Ok(());
        }
        self.follow_dev_placement_acks(now, wall)?;
        self.follow_dev_bot_holds(now, wall)?;
        let Some(polled) = self.dev_placement.as_mut().and_then(State::poll) else {
            return Ok(());
        };
        let base = |id: Option<&str>| json!({"op":"dev_placement","request_id":id,"timestamp_ms":now.as_millis() as u64});
        let items = match polled {
            Ok(items) => items,
            Err(reason) => {
                let mut record = base(None);
                record["outcome"] = json!("refused");
                record["reason"] = json!(reason);
                return self.record(record, wall);
            }
        };
        for item in items {
            let id = match &item {
                Ok(request) => Some(request.id.clone()),
                Err((id, _)) => id.clone(),
            };
            if id.as_ref().is_some_and(|id| {
                self.dev_placement
                    .as_ref()
                    .is_some_and(|state| state.done.contains(id))
            }) {
                continue;
            }
            match item {
                Ok(request) => self.apply_dev_placement(&request, now, wall)?,
                Err((_, reason)) => {
                    let mut record = base(id.as_deref());
                    record["outcome"] = json!("refused");
                    record["reason"] = json!(reason);
                    self.record(record, wall)?;
                }
            }
            if let (Some(id), Some(state)) = (id, self.dev_placement.as_mut()) {
                state.remember(id);
            }
        }
        Ok(())
    }

    /// Plans, records and commits one request.
    fn apply_dev_placement(
        &mut self,
        request: &Request,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let mut record = json!({"op":"dev_placement","request_id":request.id,
            "target":{"player":request.player,"reservation_prefix":request.reservation_prefix},
            "requested_position":request.position,"yaw_deg":request.yaw_deg,
            "snap_to_ground":request.snap_to_ground,
            "vehicle":request.vehicle.map(|v| json!({"mode":v.mode,"index":v.index})),
            "timestamp_ms":now.as_millis() as u64});
        let planned = match (request.bot, &request.drive) {
            (_, Some(drive)) => {
                record["drive"] = json!(drive);
                self.plan_dev_drive(drive, now, &mut record)
            }
            (Some(bot), None) => {
                record["bot"] = json!({"index":bot.index,"hold_seconds":bot.hold_seconds,
                    "release":bot.release});
                if let Some(gun) = bot.gun {
                    record["bot"]["gun"] = json!(gun);
                }
                record["in_front_of_player"] = json!(
                    request
                        .in_front_of_player
                        .map(|f| json!({"player":f.player,"distance_m":f.distance_m}))
                );
                self.plan_dev_bot(request, bot, now, &mut record)
            }
            (None, None) => self.plan_dev_placement(request, now, &mut record),
        };
        match planned {
            Err(reason) => {
                record["outcome"] = json!("refused");
                record["reason"] = json!(reason);
                self.record(record, wall)?;
            }
            Ok(Plan::Bot(plan)) => {
                record["outcome"] = json!("applied");
                self.record(record, wall)?;
                self.commit_dev_bot(plan, request, now, wall)?;
            }
            Ok(Plan::Drive(plan)) => {
                record["outcome"] = json!("applied");
                self.record(record, wall)?;
                self.commit_dev_drive(plan, now, wall)?;
            }
            Ok(plan) => {
                record["outcome"] = json!("applied");
                self.record(record, wall)?;
                self.commit_dev_placement(plan, request, now);
            }
        }
        Ok(())
    }

    fn dev_placement_target(&self, request: &Request) -> Result<&Active, &'static str> {
        let mut found = self.active.iter().chain(self.peers.values()).filter(|a| {
            request.player.is_none_or(|p| a.reservation.player == p)
                && request
                    .reservation_prefix
                    .as_ref()
                    .is_none_or(|prefix| a.reservation.id.starts_with(prefix.as_str()))
        });
        let first = found.next().ok_or("target_not_found")?;
        if found.next().is_some() {
            return Err("target_ambiguous");
        }
        Ok(first)
    }
    fn dev_placement_actor_mut(&mut self, id: &str) -> Option<&mut Active> {
        if self.active.as_ref().is_some_and(|a| a.reservation.id == id) {
            self.active.as_mut()
        } else {
            self.peers.get_mut(id)
        }
    }
    fn dev_placement_actor(&self, id: &str) -> Option<&Active> {
        self.active
            .as_ref()
            .filter(|a| a.reservation.id == id)
            .or_else(|| self.peers.get(id))
    }

    /// The final position: snapped and inside the collision world if asked,
    /// quantized to the wire's 1/32 m.
    fn dev_placement_point(
        &self,
        requested: [f32; 3],
        snap_to_ground: bool,
        clearance: f32,
        movement: bool,
        record: &mut Value,
    ) -> Result<replication::CharacterPosition, &'static str> {
        let [x, mut y, z] = requested;
        let world = self.collision_world.as_ref().filter(|scene| {
            scene.stats().triangles != 0
                && self
                    .spawn_catalog
                    .as_ref()
                    .is_none_or(|spawn| spawn.map_name() == scene.metadata().map_name)
        });
        let bounds = world.and_then(|scene| scene.stats().bounds);
        if let Some(bounds) = bounds {
            let (x, z) = (f64::from(x), f64::from(z));
            if x < bounds.min[0] || x > bounds.max[0] || z < bounds.min[2] || z > bounds.max[2] {
                return Err("outside_collision_world");
            }
        }
        if snap_to_ground {
            let (Some(scene), Some(bounds)) = (world, bounds) else {
                return Err("no_collision_world");
            };
            let start = [f64::from(x), f64::from(y + SNAP_LOOK_ABOVE_M), f64::from(z)];
            let end = [f64::from(x), bounds.min[1] - 1., f64::from(z)];
            if start[1] <= end[1] {
                return Err("no_ground_below");
            }
            let mut budget = RAY_BUDGET;
            let hit = if movement {
                scene.movement_raycast_bounded(start, end, &mut budget)
            } else {
                scene.raycast_segment_bounded(start, end, &mut budget)
            }
            .map_err(|_| "ground_query_failed")?
            .nearest
            .ok_or("no_ground_below")?;
            let surface = hit.position[1] as f32;
            y = surface + clearance;
            record["ground_snap"] = json!({"surface_y":surface,"clearance_m":clearance});
        }
        correction_ack::quantized(replication::CharacterPosition { x, y, z })
            .map_err(|_| "position_invalid")
    }

    fn plan_dev_placement(
        &self,
        request: &Request,
        now: Duration,
        record: &mut Value,
    ) -> Result<Plan, &'static str> {
        let now_ms = now.as_millis() as u64;
        let target = match request.vehicle {
            Some(VehicleRequest {
                mode: VehicleMode::Empty,
                ..
            }) => None,
            _ => {
                let actor = self.dev_placement_target(request)?;
                record["reservation_id"] = json!(actor.reservation.id);
                record["player_id"] = json!(actor.reservation.player);
                let CharacterLife::Alive { generation, .. } = actor.life else {
                    return Err("not_alive");
                };
                if !actor.entered_game
                    || !actor.ready_for_updates
                    || actor.initial_objects.is_none()
                {
                    return Err("not_in_game");
                }
                Some((actor, generation))
            }
        };
        let Some(vehicle) = request.vehicle else {
            let (actor, generation) = target.ok_or("target_required")?;
            if actor.is_mounted() {
                return Err("mounted");
            }
            let position = self.dev_placement_point(
                request.position.ok_or("position_required")?,
                request.snap_to_ground,
                CHARACTER_CLEARANCE_M,
                true,
                record,
            )?;
            let yaw = request.packed_yaw();
            let player = actor.reservation.player;
            let fields = player_tracking::ClientCharacterFields {
                position: Some(position),
                yaw,
                ..Default::default()
            };
            let packet = replication::multiplayer::CharacterOwnerDelta {
                // Each recipient's own sequence replaces this on drain.
                sequence: 1,
                timestamp_ms: now.as_millis() as u32,
                player,
                fields: &fields,
            }
            .encode_with_profile(self.wire_profile)?;
            let mut fall = actor.fall_tracker.clone();
            fall.reset(
                generation,
                actor.tracking.accepted_position_sequence,
                position.y,
            )?;
            record["from"] = json!(actor.tracking.sample.map(|s| s.position));
            record["final_position"] = json!(position);
            record["packed_yaw"] = json!(yaw);
            record["mechanism"] = json!("character_position_correction");
            return Ok(Plan::OnFoot {
                target: Target {
                    id: actor.reservation.id.clone(),
                    generation,
                },
                position,
                yaw,
                fall,
                packet,
                world: actor.reservation.world,
            });
        };
        let index = match (vehicle.mode, target) {
            (VehicleMode::Empty, _) => vehicle.index.ok_or("empty_vehicle_index_required")?,
            (VehicleMode::Driven, Some((actor, _))) => {
                let Some(seat) = actor.ground_seat else {
                    return Err(if actor.is_mounted() {
                        "not_in_ground_vehicle"
                    } else {
                        "not_mounted"
                    });
                };
                let driving = self
                    .ground_driver_seat_index(actor)
                    .ok_or("mounted_but_not_driver")?;
                if vehicle
                    .index
                    .is_some_and(|index| index != seat.vehicle_index)
                {
                    return Err("not_driving_that_vehicle");
                }
                driving
            }
            (VehicleMode::Driven, None) => return Err("target_required"),
        };
        record["vehicle_index"] = json!(index);
        let catalog = self.ground_vehicles.as_ref().ok_or("no_ground_vehicles")?;
        let mut runtime = self.ground_runtime.clone().ok_or("no_ground_vehicles")?;
        let current = runtime.get(index).ok_or("vehicle_not_found")?;
        let (key, from) = (current.key, current.pose);
        if !self.ground_vehicle_is_operational(index) {
            return Err("vehicle_not_operational");
        }
        if self.unsent_ground(index) || self.v212_mount_hidden(false) {
            return Err("vehicle_not_sent_to_clients");
        }
        let occupants: Vec<&Active> = self
            .active
            .iter()
            .chain(self.peers.values())
            .filter(|a| a.ground_seat.is_some_and(|s| s.vehicle_index == index))
            .collect();
        if vehicle.mode == VehicleMode::Empty
            && self
                .ground_occupants(index, crate::character_seats::Count::Everyone)
                .next()
                .is_some()
        {
            return Err("vehicle_occupied");
        }
        let position = self.dev_placement_point(
            request.position.ok_or("position_required")?,
            request.snap_to_ground,
            VEHICLE_CLEARANCE_M,
            false,
            record,
        )?;
        let pose = acquisition_ground_runtime::Pose {
            position,
            rotation: request.rotation().unwrap_or(from.rotation),
        };
        runtime.force_pose(key, pose)?;
        if vehicle.mode == VehicleMode::Driven {
            // The driver's next report is judged from the new pose, and the
            // jump is not motion for vehicle collision.
            runtime.begin_driver(index, now_ms)?;
        }
        let packet = ground_vehicles::encode_runtime_delta(
            catalog,
            &runtime,
            &[(index, (1 << 25) | (1 << 26))],
            2,
            now.as_millis() as u32,
        )?;
        let mut moved = Vec::with_capacity(occupants.len());
        for actor in &occupants {
            let seat = actor.ground_seat.ok_or("ground_seat_missing")?;
            let seat_position = self.ground_seat_position_in(seat, &runtime)?;
            let mut fall = actor.fall_tracker.clone();
            if let CharacterLife::Alive { generation, .. } = actor.life {
                fall.reset(
                    generation,
                    actor.tracking.accepted_position_sequence,
                    seat_position.y,
                )?;
            }
            let origin = actor.tracking.sample.map(|s| s.origin).filter(|origin| {
                matches!(
                    origin,
                    player_tracking::PositionOrigin::ServerMount
                        | player_tracking::PositionOrigin::ServerSpawn
                )
            });
            moved.push(Occupant {
                id: actor.reservation.id.clone(),
                fall,
                seat_position: origin.map(|origin| (seat_position, origin)),
            });
        }
        record["from"] = json!(from.position);
        record["from_rotation"] = json!(from.rotation);
        record["final_position"] = json!(pose.position);
        record["final_rotation"] = json!(pose.rotation);
        record["occupants"] = json!(
            occupants
                .iter()
                .map(|a| json!({"player_id":a.reservation.player,
                    "seat":a.ground_seat.map(|s| s.seat)}))
                .collect::<Vec<_>>()
        );
        record["mechanism"] = json!("ground_vehicle_force_pose");
        record["publication_hex"] = json!(protocol::encode_hex(&packet));
        let bots = self.bot_places(index, &runtime);
        Ok(Plan::Vehicle {
            runtime,
            occupants: moved,
            bots,
            packet,
        })
    }

    /// Infallible after the plan: only state the plan prepared is installed.
    fn commit_dev_placement(&mut self, plan: Plan, request: &Request, now: Duration) {
        let now_ms = now.as_millis() as u64;
        match plan {
            Plan::OnFoot {
                target,
                position,
                yaw,
                fall,
                packet,
                world,
            } => {
                if let Some(actor) = self.dev_placement_actor_mut(&target.id) {
                    actor.fall_tracker = fall;
                    actor.tracking.server_position(
                        position,
                        player_tracking::PositionOrigin::ServerCorrection,
                        now_ms,
                    );
                    actor.owner_fields.position = Some(position);
                    if yaw.is_some() {
                        actor.owner_fields.yaw = yaw;
                    }
                }
                for recipient in self
                    .active
                    .iter_mut()
                    .chain(self.peers.values_mut())
                    .filter(|a| a.reservation.world == world && a.initial_objects.is_some())
                {
                    recipient.queue_shared(packet.clone());
                }
                if let Some(state) = self.dev_placement.as_mut() {
                    state.pending.retain(|p| p.reservation_id != target.id);
                    state.pending.push(PendingAck {
                        request_id: request.id.clone(),
                        reservation_id: target.id,
                        generation: target.generation,
                        at: now,
                        position,
                    });
                }
            }
            Plan::Vehicle {
                runtime,
                occupants,
                bots,
                packet,
            } => {
                self.ground_runtime = Some(runtime);
                self.place_carried(bots);
                for occupant in occupants {
                    if let Some(actor) = self.dev_placement_actor_mut(&occupant.id) {
                        actor.fall_tracker = occupant.fall;
                        if let Some((position, origin)) = occupant.seat_position {
                            actor.tracking.server_position(position, origin, now_ms);
                        }
                    }
                }
                self.broadcast_ground_packet(packet);
            }
            // Committed by `commit_dev_bot` and `commit_dev_drive`.
            Plan::Bot(_) | Plan::Drive(_) => (),
        }
    }

    /// Resolves or abandons on-foot pushes waiting for their owner's ACK.
    fn follow_dev_placement_acks(&mut self, now: Duration, wall: u64) -> Result<(), &'static str> {
        let pending = match self.dev_placement.as_mut() {
            Some(state) if !state.pending.is_empty() => std::mem::take(&mut state.pending),
            _ => return Ok(()),
        };
        let mut keep = Vec::new();
        for push in pending {
            let base = json!({"op":"dev_placement_ack","request_id":push.request_id,
                "reservation_id":push.reservation_id,"position":push.position,
                "timestamp_ms":now.as_millis() as u64});
            let with = |mut base: Value, extra: Value| {
                if let (Some(base), Value::Object(extra)) = (base.as_object_mut(), extra) {
                    base.extend(extra);
                }
                base
            };
            let Some(actor) = self.dev_placement_actor(&push.reservation_id) else {
                self.record(
                    with(base, json!({"phase":"dropped","reason":"target_left"})),
                    wall,
                )?;
                continue;
            };
            if !matches!(actor.life, CharacterLife::Alive { generation, .. } if generation == push.generation)
            {
                self.record(
                    with(base, json!({"phase":"dropped","reason":"life_ended"})),
                    wall,
                )?;
                continue;
            }
            let ours = actor.tracking.pending_correction.as_ref().map(|c| {
                correction_ack::quantized(c.expected_position).ok() == Some(push.position)
            });
            match ours {
                None => {
                    let sample = actor.tracking.sample;
                    self.record(
                        with(
                            base,
                            json!({"phase":"resolved","tracked_position":sample.map(|s| s.position),
                            "tracked_origin":sample.map(|s| s.origin),
                            "accepted_position_sequence":actor.tracking.accepted_position_sequence}),
                        ),
                        wall,
                    )?;
                }
                Some(false) => {
                    self.record(
                        with(base, json!({"phase":"dropped","reason":"superseded"})),
                        wall,
                    )?;
                }
                Some(true) if now < push.at.saturating_add(ACK_TIMEOUT) => keep.push(push),
                Some(true) => {
                    let player = actor.reservation.player;
                    let world = actor.reservation.world;
                    let mut tracking = actor.tracking.clone();
                    // Like an ACK that releases a queued report, an abandoned
                    // push hands peers the owner's own newest position.
                    let adopted = tracking.abandon_correction();
                    let publication = adopted
                        .map(|sample| {
                            let fields = player_tracking::ClientCharacterFields {
                                position: Some(sample.position),
                                ..Default::default()
                            };
                            replication::multiplayer::CharacterOwnerDelta {
                                sequence: 1,
                                timestamp_ms: now.as_millis() as u32,
                                player,
                                fields: &fields,
                            }
                            .encode_with_profile(self.wire_profile)
                        })
                        .transpose()?;
                    self.record(
                        with(
                            base,
                            json!({"phase":"abandoned",
                            "adopted_owner_report":adopted.map(|s| json!({"position":s.position,"client_sequence":s.client_sequence}))}),
                        ),
                        wall,
                    )?;
                    let actor = self
                        .dev_placement_actor_mut(&push.reservation_id)
                        .ok_or("dev_placement_actor_missing")?;
                    actor.tracking = tracking;
                    if let Some(sample) = adopted {
                        actor.owner_fields.position = Some(sample.position);
                    }
                    if let Some(packet) = publication {
                        for recipient in self
                            .active
                            .iter_mut()
                            .chain(self.peers.values_mut())
                            .filter(|a| {
                                a.reservation.world == world
                                    && a.reservation.player != player
                                    && a.initial_objects.is_some()
                            })
                        {
                            recipient.queue_shared(packet.clone());
                        }
                    }
                }
            }
        }
        if let Some(state) = self.dev_placement.as_mut() {
            state.pending = keep;
        }
        Ok(())
    }
}

#[path = "dev_placement_bot.rs"]
pub mod bot;
#[path = "dev_placement_drive.rs"]
pub mod drive;

#[cfg(test)]
#[path = "dev_placement_tests.rs"]
pub(crate) mod tests;

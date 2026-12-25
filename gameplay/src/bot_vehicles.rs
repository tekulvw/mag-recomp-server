//! A bot drives a vehicle along a prepared road.
//!
//! A [`Trip`] is one vehicle with the bot at its wheel and the road it follows.
//! `vehicle_driving` says how the vehicle moves; this decides each tick what it
//! must stop or slow down for, moves it in the world and tells the clients.
//!
//! It stops [`STANDS_SHORT_M`] short of a closed gate, of any other structure
//! and of a teammate on foot, and [`VEHICLE_SHORT_M`] short of another vehicle.
//! Enemies on foot are run over.
//!
//! Players come first. One who may have the wheel and is aboard, or within
//! [`COMPANY_M`] on foot, sees the driver in a seat in the back, because a
//! client asks for no seat that is taken. One who comes nearer on foot brings
//! the vehicle to walking pace, at most [`SLOWS_AT_MOST`] per approach, and one
//! who was just given a seat holds it still for [`BOARDING`]. A player who
//! takes the wheel ends the trip in the same event.
//!
//! The server moves the vehicle, so each client that has it is sent one pose a
//! tick, and none while it stands. One on its deploy screen gets the present
//! pose when it is back.
//!
//! A trip names its vehicle and its driver with their generations and ends when
//! either is gone. Every step that something depends on is recorded before it is
//! taken; the poses are not. Nothing moves once the match has ended.
use crate::{
    acquisition_ground_runtime::{self as ground, Key, Pose},
    bot_crews::Crew,
    ground_seats::PassengerSeat,
    ground_vehicles::OwnerDynamics,
    protocol_v212::live::BotCrews,
    replication::CharacterPosition,
    vehicle_contacts::{RunOver, gap},
    vehicle_driving::{Allowed, Body, CRUISE_MPS, Drive, Moved, Track, WALKING_MPS},
    vehicle_routes::{Goal, Route},
    *,
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
};

#[path = "bot_vehicles_road.rs"]
mod road;
#[path = "bot_vehicles_survey.rs"]
mod survey;

/// Where the origin of an Escort or an APC is above the road it stands on.
pub(crate) const CLEARANCE_M: f64 = 1.0;
/// How far short of a gate, a structure or a teammate the front stands.
const STANDS_SHORT_M: f64 = 2.0;
/// The same for another vehicle.
const VEHICLE_SHORT_M: f64 = 3.0;
/// It looks this much farther than it needs to stop in.
const LOOKS_BEYOND_M: f64 = 3.0;
/// Half width and half length of a vehicle no road is prepared for.
const UNKNOWN_BODY: [f64; 2] = [1.8, 3.7];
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
/// How often a delivery is asked for.
const ASKS_EVERY: Duration = Duration::from_secs(1);
/// The least time between two records of what a trip waits for.
const TELLS_EVERY: Duration = Duration::from_secs(1);
/// The work all trips together may spend in a tick on rays, as the collision
/// world counts it.
const WORK_PER_TICK: usize = 200_000;
/// The same for finding one closed gate, which takes a look along a whole road
/// but is done only when a gate or a structure changes.
const GATE_WORK: usize = 4_000_000;
/// What stands in the way has no number to name.
const NAMELESS: u16 = u16::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    /// The placement file of a test world asked for it.
    Requested,
    #[allow(dead_code)] // Bots that choose to drive come next.
    Crew,
}

impl Why {
    fn name(self) -> &'static str {
        match self {
            Self::Requested => "requested",
            Self::Crew => "crew",
        }
    }
}

/// What a trip stands or goes slowly for: a player who gets in, the objective
/// of a closed gate, another vehicle, a teammate, a player who comes, or the
/// delivery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wait {
    Boarding(u16),
    Road(u16),
    Vehicle(u16),
    Teammate(u16),
    Player(u16),
    /// At the end of its road an Escort waits to be delivered.
    Delivery,
}

impl Wait {
    fn receipt(self) -> Value {
        let (what, index) = match self {
            Self::Boarding(player) => ("boarding", player),
            Self::Road(objective) => ("road", objective),
            Self::Vehicle(vehicle) => ("vehicle", vehicle),
            Self::Teammate(character) => ("teammate", character),
            Self::Player(player) => ("player", player),
            Self::Delivery => ("delivery", NAMELESS),
        };
        json!({"for":what,"index":(index != NAMELESS).then_some(index)})
    }
}

/// A player on foot near the vehicle who may have its wheel.
struct Near {
    seen_at: Duration,
    /// When and where it was at the last measurement.
    measured: (Duration, CharacterPosition),
    /// When it last walked towards the vehicle.
    came_at: Option<Duration>,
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

pub(crate) struct Trip {
    pub vehicle: Key,
    pub driver: Crew,
    pub route: Arc<Route>,
    pub drive: Drive,
    pub why: Why,
    pub waits_for: Option<Wait>,
    pub waiting_since: Option<Duration>,
    gates: road::Gates,
    stepped_at: Duration,
    /// What the clients were last sent.
    shown: Option<OwnerDynamics>,
    /// What the last record said it waits for, and when.
    told: (Option<Wait>, Duration),
    near: BTreeMap<u16, Near>,
    company_at: Option<Duration>,
    /// When the delivery was last asked for, and the answer.
    asked: Option<(Duration, Result<(), &'static str>)>,
}

/// A trip that begins in one of the next ticks.
struct Start {
    vehicle: u16,
    driver: u16,
    route: Arc<Route>,
    why: Why,
}

#[derive(Default)]
pub(crate) struct Vehicles {
    pub(crate) trips: BTreeMap<u16, Trip>,
    starting: VecDeque<Start>,
    /// The trip that is served first in the next tick.
    first: u16,
    /// The player who was given a seat last and until when the vehicle stands
    /// for it, by vehicle, whether or not that is on a trip.
    boarding: BTreeMap<u16, (u16, Duration)>,
    /// Vehicles that moved while a client could not be told, by player.
    missed: BTreeMap<u16, BTreeSet<u16>>,
}

impl Vehicles {
    fn idle(&self) -> bool {
        self.trips.is_empty() && self.starting.is_empty() && self.missed.is_empty()
    }

    /// Whether a bot drives this vehicle, or is about to.
    pub(crate) fn drives(&self, vehicle: u16) -> bool {
        self.trips.contains_key(&vehicle) || self.starting.iter().any(|s| s.vehicle == vehicle)
    }

    /// Begin a trip as soon as its turn comes: one starts per tick, because
    /// laying out the way onto a road takes a while.
    pub(crate) fn queue(&mut self, vehicle: u16, driver: u16, route: Arc<Route>, why: Why) {
        self.starting.push_back(Start {
            vehicle,
            driver,
            route,
            why,
        });
    }
}

/// The body a road was prepared for.
pub(crate) fn body(route: &Route) -> Body {
    let [half_width, half_length] = route.half_extents;
    Body {
        half_width,
        half_length,
        clearance: CLEARANCE_M,
    }
}

/// The line of a road for [`Drive`], which stops with the front at its end. The
/// prepared points are where the origin goes, so half a body is added to them.
/// The roads to a delivery end a little before the trigger box. There the front
/// goes on `to` the middle of the box, if that is ahead: the Escort is delivered
/// as soon as it touches the box, so it never gets that far.
fn track(route: &Route, to: Option<[f64; 2]>) -> Result<Arc<Track>, &'static str> {
    let mut points = route.points.to_vec();
    if let [.., before, last] = points[..] {
        let way = [last[0] - before[0], last[2] - before[2]];
        let part = route.half_extents[1] / way[0].hypot(way[1]);
        let straight = [last[0] + way[0] * part, last[2] + way[1] * part];
        let ahead = |at: &[f64; 2]| {
            let off = [at[0] - last[0], at[1] - last[2]];
            let far = off[0].hypot(off[1]);
            far >= route.half_extents[1] && way[0] * off[0] + way[1] * off[1] > 0.
        };
        let [x, z] = to.filter(ahead).unwrap_or(straight);
        points.push([x, last[1], z]);
    }
    Ok(Arc::new(Track::new(points.into())?))
}

fn rounded(value: f64) -> f64 {
    (value * 100.).round() / 100.
}

impl<W: Write> Engine<W> {
    /// `match_configured` says which Escorts of an Acquisition map have a road
    /// to their delivery.
    pub(crate) fn describe_bot_escorts(&self, crews: BotCrews, configured: &mut Value) {
        if !crews.escorts || self.match_profile().game_type != 1 {
            return;
        }
        let routes = self.vehicle_routes.as_ref();
        let Some(routes) = routes.filter(|routes| routes.all().next().is_some()) else {
            configured["v212_bot_escorts"] = json!("no_routes");
            return;
        };
        let delivers = |vehicle| {
            let mut routes = routes.of(vehicle);
            routes.any(|route| matches!(route.goal, Goal::Delivery(_)))
        };
        let without: Vec<_> = self
            .ground_vehicles
            .iter()
            .flat_map(|catalog| {
                let escorts = catalog.creations();
                escorts.filter(|creation| catalog.source_spawn_type(creation) == Some(9))
            })
            .map(|escort| escort.index)
            .filter(|&index| !delivers(index))
            .collect();
        configured["v212_bot_escorts"] = json!("on");
        configured["vehicles_without_route"] = json!(without);
    }

    /// Whether every gate and bridge of a route is as it must be, or the first
    /// objective whose isn't. One nobody knows counts as closed.
    pub(crate) fn road_open(&self, route: &Route) -> Result<(), u16> {
        let closed = self.closed_needs(route);
        closed.first().map_or(Ok(()), |need| Err(need.objective))
    }

    /// Send a bot that is at the wheel of `vehicle` down a road. A closed road
    /// doesn't keep it from setting off: it goes as far as it can and waits.
    pub(crate) fn start_trip(
        &mut self,
        vehicle: u16,
        driver: u16,
        route: &Arc<Route>,
        why: Why,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let trip = self.plan_trip(vehicle, driver, route, why, now)?;
        let start = trip.drive.along();
        let mut record = trip.receipt("started", now);
        record["length_m"] = json!(rounded(trip.drive.track().length()));
        record["clearance_m"] = json!(CLEARANCE_M);
        record["closed_by"] = json!(self.road_open(route).err());
        // A vehicle that is turned round here has a wrong rotation or road.
        let [_, front, rear, _] = trip.drive.outline(start);
        let (track, start) = (trip.drive.track(), start.max(0.));
        let (from, to) = (
            track.at(start),
            track.at(start + 2. * route.half_extents[1]),
        );
        let (nose, line) = (
            [front[0] - rear[0], front[1] - rear[1]],
            [to[0] - from[0], to[2] - from[2]],
        );
        let across = nose[0] * line[1] - nose[1] * line[0];
        let ahead = nose[0] * line[0] + nose[1] * line[1];
        record["off_the_line_deg"] = json!(rounded(across.atan2(ahead).to_degrees().abs()));
        self.record(record, wall)?;
        self.bot_vehicles.trips.insert(trip.vehicle.index, trip);
        Ok(())
    }

    fn track(&self, route: &Route) -> Result<Arc<Track>, &'static str> {
        let Goal::Delivery(token) = route.goal else {
            return track(route, None);
        };
        track(route, self.arrival_middle(token))
    }

    /// Lay the way of `vehicle` from where it stands onto a road.
    pub(crate) fn plan_road(
        &self,
        vehicle: u16,
        route: &Arc<Route>,
    ) -> Result<(Key, Drive), &'static str> {
        if self.match_terminal.is_some() {
            return Err("match_ended");
        }
        if route.vehicle != vehicle {
            return Err("route_of_another_vehicle");
        }
        let current = self
            .ground_runtime
            .as_ref()
            .and_then(|runtime| runtime.get(vehicle))
            .ok_or("vehicle_not_found")?;
        if !self.ground_vehicle_is_operational(vehicle) {
            return Err("vehicle_not_operational");
        }
        let drive = Drive::start(self.track(route)?, body(route), current.pose)?;
        Ok((current.key, drive))
    }

    fn plan_trip(
        &self,
        vehicle: u16,
        driver: u16,
        route: &Arc<Route>,
        why: Why,
        now: Duration,
    ) -> Result<Trip, &'static str> {
        if self.bot_vehicles.trips.contains_key(&vehicle) {
            return Err("vehicle_already_driven");
        }
        let driver = self
            .bot_driver(vehicle)
            .filter(|crew| crew.bot == driver)
            .ok_or("bot_not_at_the_wheel")?;
        let (key, drive) = self.plan_road(vehicle, route)?;
        Ok(Trip {
            vehicle: key,
            driver,
            route: route.clone(),
            drive,
            why,
            waits_for: None,
            waiting_since: None,
            gates: Default::default(),
            stepped_at: now,
            shown: None,
            told: (None, now.saturating_sub(TELLS_EVERY)),
            near: BTreeMap::new(),
            company_at: None,
            asked: None,
        })
    }

    /// End a trip. The bot stays where it is; the vehicle stands, and the
    /// clients are told that nobody presses its pedals.
    pub(crate) fn end_trip(
        &mut self,
        vehicle: u16,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let trip = self
            .bot_vehicles
            .trips
            .get(&vehicle)
            .ok_or("vehicle_not_driven")?;
        let mut record = trip.receipt("ended", now);
        record["reason"] = json!(reason);
        self.record(record, wall)?;
        let Some(trip) = self.bot_vehicles.trips.remove(&vehicle) else {
            return Ok(());
        };
        if self.bot_vehicles.trips.is_empty() {
            self.bot_vehicles.first = 0;
        }
        let Some(current) = self.current(trip.vehicle).map(|current| current.pose) else {
            return Ok(()); // Its death told the clients.
        };
        if let Some(runtime) = &mut self.ground_runtime {
            runtime.drive(trip.vehicle, current, 0., false, now.as_millis() as u64)?;
        }
        let pressed =
            |shown: OwnerDynamics| shown.throttle != Some(0.) || shown.brake == Some(true);
        if trip.shown.is_some_and(pressed) {
            let rests = OwnerDynamics {
                index: vehicle,
                throttle: Some(0.),
                brake: Some(false),
                ..Default::default()
            };
            self.show_vehicle(rests, self.ground_driver_owner(vehicle), now)?;
        }
        Ok(())
    }

    /// End the trip of a vehicle, or the one it is about to begin.
    pub(crate) fn stop_vehicle(
        &mut self,
        vehicle: u16,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        self.bot_vehicles.starting.retain(|s| s.vehicle != vehicle);
        if self.bot_vehicles.trips.contains_key(&vehicle) {
            self.end_trip(vehicle, "stopped", now, wall)?;
        }
        Ok(())
    }

    /// No vehicle is driven any more, and nobody is told.
    pub(crate) fn forget_vehicles(&mut self) {
        self.bot_vehicles = Vehicles::default();
    }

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

    /// The vehicle of a trip while it can be driven.
    fn current(&self, vehicle: Key) -> Option<&ground::Vehicle> {
        let current = self.ground_runtime.as_ref()?.get(vehicle.index)?;
        (current.key == vehicle && self.ground_vehicle_is_operational(vehicle.index))
            .then_some(current)
    }

    /// Drive every trip on by a tick.
    pub(crate) fn tick_bot_vehicles(
        &mut self,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        if self.bot_vehicles.idle() {
            return Ok(());
        }
        if self.match_terminal.is_some() {
            self.bot_vehicles.starting.clear();
            for vehicle in self.trips_in_turn() {
                // The last delivery ends the match before its trip is over.
                let over = self.why_over(&self.bot_vehicles.trips[&vehicle]);
                let delivered = over.filter(|reason| *reason == "delivered");
                self.end_trip(vehicle, delivered.unwrap_or("match_ended"), now, wall)?;
            }
            return self.tell_returned(now);
        }
        for vehicle in self.trips_in_turn() {
            let trip = &self.bot_vehicles.trips[&vehicle];
            if let Some(reason) = self.why_over(trip) {
                self.end_trip(vehicle, reason, now, wall)?;
            }
        }
        if let Some(start) = self.bot_vehicles.starting.pop_front() {
            let Start {
                vehicle,
                driver,
                route,
                why,
            } = start;
            // If it was its record that failed, so does this one.
            if let Err(reason) = self.start_trip(vehicle, driver, &route, why, now, wall) {
                self.record(
                    json!({"op":"bot_drive","timestamp_ms":now.as_millis() as u64,
                        "state":"refused","vehicle_index":vehicle,"driver":driver,
                        "route":route.name,"why":why.name(),"reason":reason}),
                    wall,
                )?;
            }
        }
        let mut work = WORK_PER_TICK;
        for vehicle in self.trips_in_turn() {
            let Some(mut trip) = self.bot_vehicles.trips.remove(&vehicle) else {
                continue;
            };
            let driven = self.drive_on(&mut trip, &mut work, now, wall);
            self.bot_vehicles.trips.insert(vehicle, trip);
            match driven? {
                Driven::On => {}
                Driven::OutOfWork => {
                    self.bot_vehicles.first = vehicle;
                    break;
                }
                Driven::There(reason) => self.end_trip(vehicle, reason, now, wall)?,
            }
        }
        self.tell_returned(now)
    }

    /// The vehicles on a trip, the one whose turn it is first.
    fn trips_in_turn(&self) -> Vec<u16> {
        let Vehicles { trips, first, .. } = &self.bot_vehicles;
        let later = trips.range(first..).chain(trips.range(..first));
        later.map(|(&vehicle, _)| vehicle).collect()
    }

    fn why_over(&self, trip: &Trip) -> Option<&'static str> {
        let index = trip.vehicle.index;
        if self.current(trip.vehicle).is_none() {
            let runtime = self.ground_runtime.as_ref();
            let same = runtime
                .and_then(|runtime| runtime.get(index))
                .filter(|vehicle| vehicle.key == trip.vehicle);
            return Some(match same {
                Some(vehicle) if vehicle.state == 8 => "delivered",
                _ => "vehicle_gone",
            });
        }
        if self.bot_driver(index) != Some(trip.driver) {
            return Some("driver_gone");
        }
        None
    }

    fn drive_on(
        &mut self,
        trip: &mut Trip,
        work: &mut usize,
        now: Duration,
        wall: u64,
    ) -> Result<Driven, &'static str> {
        let index = trip.vehicle.index;
        let slows_for = self.look_for_players(trip, now);
        self.show_driver(trip, now, wall)?;

        let half_length = trip.route.half_extents[1];
        let closed = self.closed_needs(&trip.route);
        let level = self.level();
        trip.gates.look(level, &trip.drive, half_length, closed);
        // The first of a tick has all the work there is. If that isn't enough
        // it stands, rather than hold up the others.
        let all = *work == WORK_PER_TICK;
        let (stop, blind) = match self.stops_ahead(trip, work) {
            Ok(stop) => (stop, false),
            Err(_) if all => (None, true),
            Err(_) => return Ok(Driven::OutOfWork),
        };
        let boarding = self.bot_vehicles.boarding.get(&index).copied();
        let boarding = boarding.filter(|(_, until)| now < *until);
        let holds = if let Some((player, _)) = boarding {
            Some(Wait::Boarding(player))
        } else if let Some(objective) = trip.gates.nowhere() {
            Some(Wait::Road(objective))
        } else {
            blind.then_some(Wait::Road(NAMELESS))
        };
        let allowed = Allowed {
            stop_at: stop.map(|(place, _)| place),
            top_speed: match (holds, slows_for) {
                (Some(_), _) => 0.,
                (None, Some(_)) => WALKING_MPS,
                (None, None) => CRUISE_MPS,
            },
        };

        let before = trip.drive.clone();
        let from = trip.drive.along();
        let swept_from = trip.drive.outline(from);
        let elapsed = now.saturating_sub(trip.stepped_at);
        let mut short = false;
        let stepped = trip.drive.step(allowed, elapsed, |point| {
            level.ground(point, |_| true, work).unwrap_or_else(|_| {
                short = true;
                None
            })
        });
        if short && !all {
            trip.drive = before;
            return Ok(Driven::OutOfWork);
        }
        trip.stepped_at = now;
        let moved = stepped.ok();
        let stands = trip.drive.speed() == 0.;
        let waits_for = match moved {
            None => Some(Wait::Road(NAMELESS)),
            Some(moved) if moved.arrived => match trip.route.goal {
                Goal::Delivery(_) => Some(Wait::Delivery),
                _ => None,
            },
            Some(_) => holds
                .or(stop.map(|(_, wait)| wait).filter(|_| stands))
                .or(slows_for.map(Wait::Player)),
        };

        let (pose, throttle, brake) = match moved {
            Some(Moved {
                pose,
                throttle,
                brake,
                ..
            }) => (pose, throttle, brake),
            None => {
                let current = self.current(trip.vehicle).ok_or("vehicle_gone")?;
                (current.pose, 0., false)
            }
        };
        if let Some(runtime) = &mut self.ground_runtime {
            let at = now.as_millis() as u64;
            if let Err(reason) = runtime.drive(trip.vehicle, pose, throttle, brake, at) {
                return Ok(Driven::There(reason));
            }
        }
        self.carry_occupants(index, now)?;
        let shown = OwnerDynamics {
            index,
            position: Some(pose.position),
            rotation_xyzw: Some(pose.rotation),
            brake: Some(brake),
            throttle: Some(throttle),
            smoke_screen: None,
        };
        if trip.shown != Some(shown) {
            self.show_vehicle(shown, None, now)?;
            trip.shown = Some(shown);
        }
        if let Some(moved) = moved.filter(|moved| moved.speed > 0.) {
            self.run_enemies_over(trip, swept_from, moved.speed, now, wall)?;
        }
        self.note_wait(trip, waits_for, now, wall)?;
        let arrived = moved.is_some_and(|moved| moved.arrived);
        self.ask_for_delivery(trip, pose, arrived, now, wall)
    }

    /// Whoever isn't a teammate and was touched on the way of this tick.
    fn run_enemies_over(
        &mut self,
        trip: &Trip,
        from: road::Outline,
        speed: f64,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        if self.vehicle_collision_rules.is_none() {
            return Ok(());
        }
        let along = trip.drive.along();
        let to = trip.drive.outline(along);
        let floor = trip.drive.track().at(along)[1];
        let index = trip.vehicle.index;
        for person in self.people_in_the_way(index, from, to, floor, road::BODY_HEIGHT_M) {
            if !person.teammate {
                let hit = RunOver {
                    vehicle: index,
                    driver: trip.driver,
                    victim: person.character,
                    speed_mps: speed as f32,
                };
                self.run_over(hit, now, wall)?;
            }
        }
        Ok(())
    }

    /// Look which players who may have the wheel are aboard or near, and
    /// return the one it goes slowly for.
    fn look_for_players(&self, trip: &mut Trip, now: Duration) -> Option<u16> {
        let index = trip.vehicle.index;
        let wheel = self.ground_driver_seat(index)?.seat;
        let place = self.current(trip.vehicle)?.pose.position;
        let body = trip.drive.outline(trip.drive.along());
        let far = |at: CharacterPosition| {
            let across = (at.x - place.x).hypot(at.z - place.z);
            across.hypot(at.y - place.y)
        };
        for near in trip.near.values_mut() {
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
            trip.company_at = Some(now);
            let Some(at) = on_foot else { continue };
            let near = trip.near.entry(actor.reservation.player).or_insert(Near {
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
                && gap(&body, [at.x.into(), at.z.into()]) <= BOARDS_FROM_M;
            if near.beside || near.came_at == Some(now) {
                near.slows_since.get_or_insert(now);
            }
        }
        trip.near
            .retain(|_, near| now.saturating_sub(near.seen_at) < ALONE_AFTER);
        let mut near = trip.near.iter();
        near.find(|(_, near)| near.slows(now))
            .map(|(&player, _)| player)
    }

    /// Show the driver in the back while a player might want the wheel. If it
    /// can't be shown there now, it is tried again in the next tick.
    fn show_driver(&mut self, trip: &Trip, now: Duration, wall: u64) -> Result<(), &'static str> {
        let index = trip.vehicle.index;
        let company = trip
            .company_at
            .is_some_and(|at| now.saturating_sub(at) < ALONE_AFTER);
        let driver = self.bot_registry.bots.get(&trip.driver.bot);
        let Some(held) = driver.and_then(|bot| bot.seat) else {
            return Ok(());
        };
        let Some(wheel) = held.ground().filter(|_| held.shown_at.is_some() != company) else {
            return Ok(());
        };
        let back = self.free_ground_passenger_seat(index).filter(|_| company);
        if back.is_some() != company {
            return Ok(());
        }
        let Ok(change) = self.plan_ground_boarding(trip.driver.bot, wheel, back, now) else {
            return Ok(());
        };
        let reason = if company {
            "player_near"
        } else {
            "nobody_near"
        };
        self.take_ground_seat(change, reason, now, wall)
    }

    /// Ask for the delivery as soon as the front or the origin is in the trigger
    /// box, as the client of a player does when its vehicle touches it, and at
    /// the end of the road. The delivery itself checks where the vehicle is.
    fn ask_for_delivery(
        &mut self,
        trip: &mut Trip,
        pose: Pose,
        arrived: bool,
        now: Duration,
        wall: u64,
    ) -> Result<Driven, &'static str> {
        let Goal::Delivery(token) = trip.route.goal else {
            return Ok(if arrived {
                Driven::There("arrived")
            } else {
                Driven::On
            });
        };
        if !arrived && !self.touches_arrival(token, &trip.drive, pose) {
            return Ok(Driven::On);
        }
        let last = trip.asked;
        if last.is_some_and(|(at, _)| now.saturating_sub(at) < ASKS_EVERY) {
            return Ok(Driven::On);
        }
        let first = last.map(|(_, answer)| answer);
        let answer = self.file_bot_arrival(token, trip.vehicle, trip.driver, first, now, wall)?;
        trip.asked = Some((now, answer));
        Ok(Driven::On)
    }

    fn touches_arrival(&self, token: u32, drive: &Drive, pose: Pose) -> bool {
        let [left, right, ..] = drive.outline(drive.along());
        let middle = [(left[0] + right[0]) / 2., (left[1] + right[1]) / 2.];
        let at = [pose.position.x, pose.position.y, pose.position.z].map(f64::from);
        let floor = at[1] - CLEARANCE_M;
        self.arrival_box_meets(token, at, 0.)
            || [left, middle, right]
                .iter()
                .any(|[x, z]| self.arrival_box_meets(token, [*x, floor, *z], road::BODY_HEIGHT_M))
    }

    fn note_wait(
        &mut self,
        trip: &mut Trip,
        waits_for: Option<Wait>,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        if trip.waits_for != waits_for {
            trip.waits_for = waits_for;
            trip.waiting_since = waits_for.map(|_| now);
        }
        let (told, at) = trip.told;
        if told == waits_for || now.saturating_sub(at) < TELLS_EVERY {
            return Ok(());
        }
        let mut record = trip.receipt(
            if waits_for.is_some() {
                "waiting"
            } else {
                "moving"
            },
            now,
        );
        record["waits"] = json!(waits_for.map(Wait::receipt));
        self.record(record, wall)?;
        trip.told = (waits_for, now);
        Ok(())
    }

    /// Queue one update of a vehicle for every client that has it, except the
    /// one of player `but`. The others are told when they are back.
    fn show_vehicle(
        &mut self,
        update: OwnerDynamics,
        but: Option<u16>,
        now: Duration,
    ) -> Result<(), &'static str> {
        let packet = update.encode_relay(self.wire_profile, now.as_millis() as u32)?;
        let batches = self.ground_batches();
        for actor in self.active.iter_mut().chain(self.peers.values_mut()) {
            let player = actor.reservation.player;
            if Some(player) == but {
                continue;
            }
            if has_vehicles(actor, batches) {
                actor.queue_shared(packet.clone());
            } else {
                let missed = self.bot_vehicles.missed.entry(player).or_default();
                missed.insert(update.index);
            }
        }
        Ok(())
    }

    fn ground_batches(&self) -> usize {
        let catalog = self.ground_vehicles.as_ref();
        catalog.map_or(0, |catalog| catalog.batch_count())
    }

    /// Send the players who are back where the vehicles they missed are now.
    fn tell_returned(&mut self, now: Duration) -> Result<(), &'static str> {
        if self.bot_vehicles.missed.is_empty() {
            return Ok(());
        }
        let batches = self.ground_batches();
        let mut missed = std::mem::take(&mut self.bot_vehicles.missed);
        let actors = || self.active.iter().chain(self.peers.values());
        missed.retain(|&player, _| actors().any(|actor| actor.reservation.player == player));
        let drivers: BTreeMap<_, _> = missed
            .values()
            .flatten()
            .map(|&index| (index, self.ground_driver_owner(index)))
            .collect();
        for actor in self.active.iter_mut().chain(self.peers.values_mut()) {
            let player = actor.reservation.player;
            if !missed.contains_key(&player) || !has_vehicles(actor, batches) {
                continue;
            }
            for index in missed.remove(&player).into_iter().flatten() {
                let runtime = self.ground_runtime.as_ref();
                let Some(vehicle) = runtime.and_then(|runtime| runtime.get(index)) else {
                    continue;
                };
                // Its own client knows better where a vehicle it drives is.
                if drivers.get(&index) == Some(&Some(player)) {
                    continue;
                }
                let present = OwnerDynamics {
                    index,
                    position: Some(vehicle.pose.position),
                    rotation_xyzw: Some(vehicle.pose.rotation),
                    brake: vehicle.driver_controls.brake,
                    throttle: vehicle.driver_controls.throttle,
                    smoke_screen: None,
                };
                let packet = present.encode_relay(self.wire_profile, now.as_millis() as u32)?;
                actor.queue_shared(packet);
            }
        }
        self.bot_vehicles.missed = missed;
        Ok(())
    }
}

/// What became of a trip in a tick.
enum Driven {
    On,
    /// The others go first in the next tick.
    OutOfWork,
    /// It is over, for this reason.
    There(&'static str),
}

/// Whether a client has every vehicle and takes updates.
fn has_vehicles(actor: &Active, batches: usize) -> bool {
    actor.initial_objects.is_some()
        && actor.ready_for_updates
        && actor.ground_vehicle_batch >= batches
}

impl Trip {
    fn receipt(&self, state: &'static str, now: Duration) -> Value {
        json!({"op":"bot_drive","timestamp_ms":now.as_millis() as u64,"state":state,
            "vehicle_index":self.vehicle.index,"generation":self.vehicle.generation,
            "driver":self.driver.bot,"driver_generation":self.driver.generation,
            "route":self.route.name,"why":self.why.name(),
            "along_m":rounded(self.drive.along()),"speed_mps":rounded(self.drive.speed())})
    }
}

#[cfg(test)]
#[path = "bot_vehicles_tests.rs"]
mod tests;

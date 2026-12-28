//! A bot drives a vehicle along a prepared road.
//!
//! A [`Trip`] is one vehicle with the bot at its wheel and the road it follows.
//! `vehicle_driving` says how the vehicle moves; this decides each tick what it
//! must stop or slow down for, moves it in the world and tells the clients.
//!
//! It stops [`STANDS_SHORT_M`] short of a closed gate, of any other structure
//! and of a teammate on foot, and [`VEHICLE_SHORT_M`] short of another vehicle.
//! After [`PATIENCE`] it creeps up to a teammate, and past one its body stays
//! clear of. Enemies on foot are run over.
//!
//! `crews` decides who drives which Escort where, `apcs` the same for a squad's
//! APC with `assault` for Domination and `calls` for a player who sits in it, and
//! `mates` sends the bots that stand in the way aside. `aside` keeps an Escort
//! out of the way of a parked APC that is driven off its road. `blocked` is what
//! becomes of a vehicle that doesn't get on, `way_back` whether one beside its
//! road can get onto it, and `breaches` which obstacles are broken for them.
//! `starts` has the first bots of a match start beside their squad's APC, and in a
//! squad with players one of them, who stands by there (`standby`).
//!
//! `players` is what it does for the players round the vehicle, `clients` what the
//! clients are told of it.
//!
//! A trip names its vehicle and its driver with their generations and ends when
//! either is gone. Every step that something depends on is recorded before it is
//! taken; the poses are not. Nothing moves once the match has ended.
use crate::{
    acquisition_ground_runtime::{self as ground, Key, Pose},
    bot_crews::Crew,
    ground_seats::PassengerSeat,
    ground_turrets::PolicyKind,
    ground_vehicles::OwnerDynamics,
    protocol_v212::live::BotCrews,
    replication::CharacterPosition,
    vehicle_contacts::{RunOver, gap},
    vehicle_driving::{Allowed, Body, CREEP_MPS, CRUISE_MPS, Drive, Moved, Track, WALKING_MPS},
    vehicle_routes::{Goal, Route},
    *,
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
};

#[path = "bot_vehicles_apcs.rs"]
mod apcs;
#[path = "bot_vehicles_aside.rs"]
mod aside;
#[path = "bot_vehicles_assault.rs"]
mod assault;
#[path = "bot_vehicles_back_first.rs"]
mod back_first;
#[path = "bot_vehicles_blocked.rs"]
mod blocked;
#[path = "bot_vehicles_breaches.rs"]
mod breaches;
#[path = "bot_vehicles_calls.rs"]
mod calls;
#[path = "bot_vehicles_clients.rs"]
mod clients;
#[path = "bot_vehicles_crews.rs"]
pub(crate) mod crews;
#[path = "bot_vehicles_mates.rs"]
mod mates;
#[path = "bot_vehicles_nobody_comes.rs"]
mod nobody_comes;
#[path = "bot_vehicles_players.rs"]
mod players;
#[path = "bot_vehicles_rides.rs"]
mod rides;
#[path = "bot_vehicles_road.rs"]
mod road;
#[path = "bot_vehicles_standby.rs"]
mod standby;
#[path = "bot_vehicles_starts.rs"]
mod starts;
#[path = "bot_vehicles_survey.rs"]
mod survey;
#[path = "bot_vehicles_way_back.rs"]
mod way_back;
#[path = "bot_vehicles_way_out.rs"]
mod way_out;
#[path = "bot_vehicles_wheel_pause.rs"]
mod wheel_pause;

pub(crate) use blocked::{is_on_its_side, upright};

/// Where the origin of an Escort or an APC is above the road it stands on.
pub(crate) const CLEARANCE_M: f64 = 1.0;
/// How far short of a gate, a structure or a teammate the front stands.
const STANDS_SHORT_M: f64 = 2.0;
/// The same for another vehicle.
const VEHICLE_SHORT_M: f64 = 3.0;
/// How long it stands for a teammate before it creeps on.
const PATIENCE: Duration = Duration::from_secs(5);
/// It looks this much farther than it needs to stop in.
const LOOKS_BEYOND_M: f64 = 3.0;
/// Half width and half length of a vehicle no road is prepared for.
const UNKNOWN_BODY: [f64; 2] = [1.8, 3.7];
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
/// Nobody drives any more.
const DRIVER_GONE: &str = "driver_gone";
/// What stands in the way has no number to name.
const NAMELESS: u16 = u16::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    /// The placement file of a test world asked for it.
    Requested,
    /// Its crew set off by itself.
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
    company: players::Company,
    /// Since when it has stood for teammates, until none is ahead.
    held_since: Option<Duration>,
    /// It brakes, and is over for this reason once it stands.
    ends: Option<&'static str>,
    /// It only goes back to where another road parts from this one.
    backs_out: bool,
    /// So far straight back from beside the road, instead of along the road.
    straight_back_m: Option<f64>,
    /// What has stopped it and isn't being cleared away.
    blocked: Option<blocked::Blocked>,
    /// The APC that is to leave its road it waited for last, and since when,
    /// until it is past.
    stood_for: Option<(u16, Duration)>,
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
    /// The players who wait for the wheel, by vehicle.
    pauses: wheel_pause::Pauses,
    crews: BTreeMap<u16, crews::VehicleCrew>,
    /// The bots that stay by an APC for its players, by vehicle.
    standbys: BTreeMap<u16, standby::Standby>,
    /// The crew that is served first, by vehicle.
    first_crew: u16,
    apcs: apcs::Apcs,
    calls: calls::Calls,
    /// When the crews next look for bots and roads.
    look_at: Duration,
    /// Until when each vehicle is left to the players near it, and which one it
    /// is by generation. It stays after that: they have had their time.
    offers: BTreeMap<u16, (u32, Duration)>,
    /// The vehicles that were driven off a road, or cannot be.
    moved: Vec<Key>,
    asides: aside::Asides,
    /// The bots no way was found for, and until when they are not asked again.
    /// `tick_crews` drops those whose time is over before anything looks here.
    unfit: BTreeMap<Crew, Duration>,
    /// The vehicles bots have given up for a while.
    left: BTreeMap<u16, blocked::Left>,
    /// When each vehicle last gave its turn at the breach jobs to another.
    turns: BTreeMap<u16, Duration>,
    /// When a road was last laid out for a blocked trip.
    laid_out: Option<Duration>,
    ways: way_back::Ways,
    /// The bots on their way out of a vehicle's way.
    steps: BTreeMap<u16, mates::Step>,
}

impl Vehicles {
    fn idle(&self) -> bool {
        self.trips.is_empty()
            && self.starting.is_empty()
            && self.missed.is_empty()
            && self.crews.is_empty()
            && self.standbys.is_empty()
            && self.steps.is_empty()
    }

    /// Whether a bot drives this vehicle, or is about to.
    pub(crate) fn drives(&self, vehicle: u16) -> bool {
        self.trips.contains_key(&vehicle) || self.starting.iter().any(|s| s.vehicle == vehicle)
    }

    /// Whether a bot has a duty at a vehicle: it is sent somewhere for it, or
    /// stands by an APC.
    pub(crate) fn has(&self, bot: u16) -> bool {
        self.sent(bot) || self.stands_by(bot)
    }

    /// Whether this bot waits beside some APC.
    fn stands_by(&self, bot: u16) -> bool {
        let mut all = self.standbys.values();
        all.any(|standby| standby.bot.bot == bot)
    }

    /// Whether a bot walks to a vehicle, or out of its way.
    pub(crate) fn sent(&self, bot: u16) -> bool {
        self.steps.contains_key(&bot) || self.crews.values().any(|crew| crew.expects(bot))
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
/// Elsewhere it ends `short` of that by so many metres.
fn track(route: &Route, to: Option<[f64; 2]>, short: f64) -> Result<Arc<Track>, &'static str> {
    let mut points = route.points.to_vec();
    if let [.., before, last] = points[..] {
        let way = [last[0] - before[0], last[2] - before[2]];
        let part = (route.half_extents[1] - short) / way[0].hypot(way[1]);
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
    /// to their delivery, and which vehicles have a gun no bot can fire.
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
        let vehicles = || {
            let catalog = self.ground_vehicles.as_ref();
            catalog.into_iter().flat_map(|catalog| {
                let vehicles = catalog.creations();
                vehicles.map(|vehicle| {
                    let escort = catalog.source_spawn_type(vehicle) == Some(9);
                    (vehicle.index, escort)
                })
            })
        };
        let without: Vec<_> = vehicles()
            .filter(|&(index, escort)| escort && !delivers(index))
            .map(|(index, _)| index)
            .collect();
        configured["v212_bot_escorts"] = json!("on");
        configured["vehicles_without_route"] = json!(without);
        // Without a policy an APC has no seat for a gunner.
        let unusable: Vec<_> = vehicles()
            .filter(|&(index, escort)| {
                // Bots leave trucks alone.
                let policy = self.ground_turret_policy(index);
                escort || policy.is_some_and(|policy| policy.kind != PolicyKind::Truck)
            })
            .filter_map(|(index, _)| Some((index, self.unusable_vehicle_gun(index)?)))
            .map(|(index, reason)| json!({"vehicle_index":index,"reason":reason}))
            .collect();
        if !unusable.is_empty() {
            configured["vehicle_guns_unusable"] = json!(unusable);
        }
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
        if trip.backs_out {
            record["backs_out_to"] = json!(route.name);
        }
        if let Some(metres) = trip.straight_back_m {
            record["straight_back_m"] = json!(rounded(metres));
        }
        // A vehicle that is turned round here has a wrong rotation or road.
        let [_, front, rear, _] = trip.drive.outline(start);
        let (track, start) = (trip.drive.track(), start.max(0.));
        let (from, to) = (
            track.at(start),
            track.at(start + 2. * trip.route.half_extents[1]),
        );
        let (nose, line) = (
            [front[0] - rear[0], front[1] - rear[1]],
            [to[0] - from[0], to[2] - from[2]],
        );
        let across = nose[0] * line[1] - nose[1] * line[0];
        let ahead = nose[0] * line[0] + nose[1] * line[1];
        record["off_the_line_deg"] = json!(rounded(across.atan2(ahead).to_degrees().abs()));
        self.record(record, wall)?;
        self.note_leaves_post(vehicle);
        self.bot_vehicles.trips.insert(trip.vehicle.index, trip);
        Ok(())
    }

    fn track(&self, route: &Route) -> Result<Arc<Track>, &'static str> {
        let Goal::Delivery(token) = route.goal else {
            let short = if self.apcs_assault() {
                assault::ENDS_SHORT_M
            } else {
                0.
            };
            return track(route, None, short);
        };
        track(route, self.arrival_middle(token), 0.)
    }

    /// Lay the way of `vehicle` from where it stands onto a road: the one that was
    /// found clear, if it has been looked at.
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
        let run_in = self.clear_run_in(vehicle, route);
        self.plan_along(vehicle, route, self.track(route)?, run_in)
    }

    /// The same along any line, for the body `route` was prepared for, coming over
    /// by a metre in `run_in` if that is given.
    fn plan_along(
        &self,
        vehicle: u16,
        route: &Route,
        track: Arc<Track>,
        run_in: Option<f64>,
    ) -> Result<(Key, Drive), &'static str> {
        let current = self
            .ground_runtime
            .as_ref()
            .and_then(|runtime| runtime.get(vehicle))
            .ok_or("vehicle_not_found")?;
        if !self.ground_vehicle_is_operational(vehicle) {
            return Err("vehicle_not_operational");
        }
        let drive = Drive::start_by(track, body(route), current.pose, run_in)?;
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
        let way_out = self.way_out(vehicle, route);
        let route = way_out.as_ref().map_or(route, |out| &out.by);
        let straight = way_out.as_ref().filter(|out| out.straight.is_some());
        let straight_back_m = straight.map(|out| out.metres);
        let (key, mut drive) = match &way_out {
            Some(out) => self.plan_back(vehicle, out)?,
            None => self.plan_road(vehicle, route)?,
        };
        if let Some(out) = &way_out {
            drive.back_up(out.metres);
        }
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
            company: Default::default(),
            held_since: None,
            ends: None,
            backs_out: way_out.is_some(),
            straight_back_m,
            blocked: None,
            stood_for: None,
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
        if reason == "arrived" {
            self.leave_parked(vehicle, &trip.route);
            self.note_post_reached(trip.vehicle, &trip.route);
        }
        if let Some(crew) = self.bot_vehicles.crews.get_mut(&vehicle) {
            match reason {
                "backed_out" => crew.note_gone_back(),
                "player_took_wheel" => crew.note_wheel_taken(),
                _ => {}
            }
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

    /// No vehicle is driven any more, and no client is told.
    pub(crate) fn forget_vehicles(&mut self) {
        self.drop_wheel_pauses();
        self.bot_vehicles = Vehicles::default();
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
        if self.match_terminal.is_none() {
            self.tick_crews(now, wall)?;
        }
        if self.bot_vehicles.idle() {
            return Ok(());
        }
        if self.match_terminal.is_some() {
            self.end_crews("match_ended", now, wall)?;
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
            match self.why_over(trip) {
                // It doesn't stop dead without its driver.
                Some(reason) if reason == DRIVER_GONE => {
                    if let Some(trip) = self.bot_vehicles.trips.get_mut(&vehicle) {
                        trip.ends = Some(reason);
                    }
                }
                Some(reason) => self.end_trip(vehicle, reason, now, wall)?,
                None => {}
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
                // Without its driver it was not the vehicle that couldn't.
                if self
                    .bot_driver(vehicle)
                    .is_some_and(|crew| crew.bot == driver)
                {
                    self.leave_parked(vehicle, &route);
                    let key = self
                        .ground_runtime
                        .as_ref()
                        .and_then(|all| all.get(vehicle));
                    if let Some(key) = key.map(|vehicle| vehicle.key)
                        && why == Why::Crew
                        && route.goal != Goal::Aside
                    {
                        self.give_up(key, "cannot_start", now, wall)?;
                    }
                }
            }
        }
        let mut work = WORK_PER_TICK;
        for vehicle in self.trips_in_turn() {
            let Some(mut trip) = self.bot_vehicles.trips.remove(&vehicle) else {
                continue;
            };
            let key = trip.vehicle;
            let driven = self.drive_on(&mut trip, &mut work, now, wall);
            self.bot_vehicles.trips.insert(vehicle, trip);
            match driven? {
                Driven::On => {}
                Driven::OutOfWork => {
                    self.bot_vehicles.first = vehicle;
                    break;
                }
                Driven::There(reason) => self.end_trip(vehicle, reason, now, wall)?,
                Driven::GivenUp(reason) => {
                    self.end_trip(vehicle, reason, now, wall)?;
                    self.give_up(key, reason, now, wall)?;
                }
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
            return Some(DRIVER_GONE);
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
        let body = trip.drive.outline(trip.drive.along());
        let slows_for = self.look_for_players(trip.vehicle, &body, &mut trip.company, now);
        if trip.ends.is_none() {
            let company = trip.company.present(now);
            self.show_driver(index, trip.driver.bot, company, now, wall)?;
        }

        let half_length = trip.route.half_extents[1];
        let closed = self.closed_needs(&trip.route);
        let level = self.level();
        trip.gates.look(level, &trip.drive, half_length, closed);
        // The first of a tick has all the work there is. If that isn't enough
        // it stands, rather than hold up the others.
        let all = *work == WORK_PER_TICK;
        let mate = self.teammate_in_reach(trip);
        if mate.is_none() {
            trip.held_since = None;
        } else if trip.drive.speed() == 0. {
            trip.held_since.get_or_insert(now);
        }
        let creeps = trip
            .held_since
            .is_some_and(|since| now.saturating_sub(since) >= PATIENCE);
        let mate = match mate {
            Some((_, who)) if creeps => Some((self.creeps_to(trip), who)),
            mate => mate.map(|(place, who)| (place - STANDS_SHORT_M, who)),
        };
        let shut_in = trip.drive.backs() && self.free_behind(trip, LOOKS_BEYOND_M) <= 0.;
        if shut_in && !trip.backs_out {
            trip.drive.back_up(0.);
        }
        // What is ahead holds nobody up who goes back.
        let backs = trip.drive.backs();
        let (stop, blind) = if backs {
            (None, false)
        } else {
            match self.stops_ahead(trip, mate, work) {
                Ok(stop) => (stop, false),
                Err(_) if all => (None, true),
                Err(_) => return Ok(Driven::OutOfWork),
            }
        };
        let nowhere = trip.gates.nowhere().or(blind.then_some(NAMELESS));
        let boarding = self.bot_vehicles.boarding.get(&index).copied();
        let boarding = boarding.filter(|(_, until)| now < *until);
        let holds = if trip.ends.is_some() {
            Some(Wait::Road(NAMELESS))
        } else if let Some((player, _)) = boarding {
            Some(Wait::Boarding(player))
        } else if backs {
            (shut_in && trip.backs_out).then_some(Wait::Road(NAMELESS))
        } else {
            nowhere
                .map(Wait::Road)
                .or_else(|| trip.makes_room(now).map(Wait::Vehicle))
        };
        let allowed = Allowed {
            stop_at: stop.map(|(place, _)| place),
            top_speed: match (holds, slows_for) {
                (Some(_), _) => 0.,
                (None, _) if creeps => CREEP_MPS,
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
        let no_ground = stepped.is_err() && !short;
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
            self.run_enemies_over(trip, (from, swept_from), moved.speed, now, wall)?;
        }
        if let Some(reason) = trip.ends {
            return Ok(if stands {
                Driven::There(reason)
            } else {
                Driven::On
            });
        }
        self.note_wait(trip, waits_for, now, wall)?;
        if let Some(reason) = self.get_on(trip, no_ground, now, wall)? {
            return Ok(Driven::GivenUp(reason));
        }
        if trip.backs_out && stands && !trip.drive.backs() {
            return Ok(Driven::There("backed_out"));
        }
        let arrived = moved.is_some_and(|moved| moved.arrived);
        self.ask_for_delivery(trip, pose, arrived, now, wall)
    }

    /// Whoever isn't a teammate and was touched on the way of this tick.
    fn run_enemies_over(
        &mut self,
        trip: &Trip,
        (from, outline): (f64, road::Outline),
        speed: f64,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        if self.vehicle_collision_rules.is_none() {
            return Ok(());
        }
        let along = trip.drive.along();
        let to = trip.drive.outline(along);
        let (floor, height) = road::span(trip, [from, along]);
        let index = trip.vehicle.index;
        for person in self.people_in_the_way(index, outline, to, floor, height) {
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
}

/// What became of a trip in a tick.
enum Driven {
    On,
    /// The others go first in the next tick.
    OutOfWork,
    /// It is over, for this reason.
    There(&'static str),
    /// The same, and the crew leaves the vehicle.
    GivenUp(&'static str),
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

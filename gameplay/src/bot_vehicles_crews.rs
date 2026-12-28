//! Bots crew the Escorts their side has captured, and clear parked APCs off
//! their roads.
//!
//! An Escort has a crew from its capture until it is delivered or lost: one
//! bot at the wheel, one at the gun and two passengers, the wheel first. They
//! are the nearest free bots within [`CREW_REACH_M`], those a player's order
//! binds last, and never the last bot of a squad at its objective. They walk
//! right up to the vehicle, so that nobody sees them vanish metres away from it,
//! but no longer than [`WALKS_UP_FOR`] once they could board.
//!
//! Players come first. An Escort they may drive and are near to is left to them
//! for [`LEFT_TO_PLAYERS`], once until one of them has driven it. Whoever drives
//! it keeps it, with the bots aboard as passengers. While it stands with such a
//! player beside it or aboard, its driver and its gunner sit in the back,
//! because a client asks for no seat that is taken.
//!
//! It sets off with a driver, once everybody is aboard or [`SETS_OFF_AFTER`]
//! has passed, and only on a road that is open from where it stands. Until then
//! the first obstacle ahead is a breach job, and after a while (see `blocked`) it
//! takes another road that is open. A vehicle that loses its driver brakes to a
//! stop, and a passenger takes the wheel.
//!
//! An APC that stands across the road counts as closing it. The nearest free
//! bot drives it down its prepared way aside, once, unless players have it or
//! may still want it.
//!
//! In Interdiction and Domination the crews are squads with their own APC (see
//! `apcs`).
use super::{
    apcs::Squad,
    blocked::FREE_AHEAD_M,
    players::{AtWheel, Company},
    way_back::{ON_ITS_ROAD_M, Place},
    *,
};
use crate::{
    bot_seats::living,
    character_seats::Count,
    development_bot_movement::{BotMove, BotMoveMode},
    development_target::{BotPhase, Target},
};

/// Passengers of an Escort beside its driver and its gunner.
const PASSENGERS: usize = 2;
/// How often it looks for bots, roads and what stands on them.
const LOOK_EVERY: Duration = Duration::from_millis(250);
/// Bots farther away than this, or with a longer way, are not sent.
pub(super) const CREW_REACH_M: f64 = 150.;
/// A bot this near its squad's objective is at it.
pub(super) const AT_OBJECTIVE_M: f64 = 30.;
/// It can board this near the body, or this near a place where people get out.
pub(super) const BOARDS_FROM_M: f64 = 2.;
const AT_GOAL_M: f64 = 1.5;
/// It walks on from there to a place this near the body, and is at it from the
/// second on.
const BESIDE_IT_M: f64 = 1.5;
const AT_PLACE_M: f64 = 0.5;
/// But it takes no longer for that than this.
const WALKS_UP_FOR: Duration = Duration::from_secs(2);
/// A driver waits this long for the others.
const SETS_OFF_AFTER: Duration = Duration::from_secs(15);
/// How long a vehicle is left to players who may drive it, and how near they
/// are on foot.
const LEFT_TO_PLAYERS: Duration = Duration::from_secs(20);
const PLAYERS_WITHIN_M: f32 = 30.;
/// A passenger takes a wheel that has been empty for this long.
const WHEEL_EMPTY_FOR: Duration = Duration::from_secs(1);
/// A player's client may say nothing of a vehicle that stands. One it has sent
/// no place of for this long counts as standing, if the client has sent something
/// else since the second.
const SILENT_FOR: Duration = Duration::from_secs(2);
const HEARD_AFTER: Duration = Duration::from_millis(1500);
/// A vehicle slower than this (m/s) stands. Its place is told in 1/32 m, and one
/// of those between two reports is 0.6 m/s.
const STANDS_BELOW_MPS: f64 = 0.7;
/// An APC is left to the living players of its squad for this long after it has
/// appeared, and after the battle has opened.
const LEFT_TO_ITS_SQUAD: Duration = Duration::from_secs(60);
/// The least time between two starts of one vehicle. Going back and then forwards
/// are two, but the second needn't wait. The next one waits for both.
const STARTS_EVERY: Duration = Duration::from_secs(10);
/// A vehicle farther than this from another road doesn't turn onto it.
pub(super) const ON_THE_ROAD_M: f64 = vehicle_driving::FAR_OFF;
/// One farther than this from its road doesn't get back onto it.
pub(super) const NEAR_THE_ROAD_M: f64 = vehicle_driving::REACH;
/// Room beside the body in which a parked vehicle is in the way.
pub(super) const SIDE_ROOM_M: f64 = 0.3;
/// A walk that stops is planned again after this long, one that gets no nearer
/// for the second is given up, and so is one that takes the third.
const PLAN_AGAIN: Duration = Duration::from_secs(1);
const STALL: Duration = Duration::from_secs(6);
const LONGEST_WALK: Duration = Duration::from_secs(90);
/// This much nearer is progress.
const PROGRESS_M: f64 = 0.25;
/// A bot no way was found for is not asked again for the first of these, and
/// one that got stuck for the second.
const NO_WAY_FOR: Duration = Duration::from_secs(5);
const STUCK_FOR: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Duty {
    Open,
    Walking {
        goal: CharacterPosition,
        since: Duration,
    },
    Aboard,
}

/// One seat bots fill. A seat a player has is no place of the crew.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CrewPlace {
    pub seat: u8,
    pub crew: Option<Crew>,
    pub duty: Duty,
}

impl CrewPlace {
    fn open(seat: u8) -> Self {
        Self {
            seat,
            crew: None,
            duty: Duty::Open,
        }
    }

    fn aboard(seat: u8, crew: Crew) -> Self {
        Self {
            seat,
            crew: Some(crew),
            duty: Duty::Aboard,
        }
    }
}

/// How the way of a bot to its vehicle goes.
struct Way {
    /// The least it had left to walk, and since when.
    best_m: f64,
    progress_at: Duration,
    planned_at: Duration,
    /// Since when it could board.
    near_since: Option<Duration>,
    /// It didn't get to the side and goes to a place at an end instead.
    to_the_end: bool,
    /// Since when it stands where the vehicle may roll and has no other place.
    in_line_since: Option<Duration>,
}

/// The bots of one vehicle, and where they are to take it.
pub(crate) struct VehicleCrew {
    pub vehicle: Key,
    pub goal: Goal,
    pub places: Vec<CrewPlace>,
    /// Since when it has been called.
    pub open_since: Duration,
    /// Since when it has had a driver.
    pub ready_since: Option<Duration>,
    /// It is still an Escort to deliver, an APC in the way or a squad's to drive,
    /// and bots have not given it up.
    pub(super) wanted: bool,
    /// The squad whose APC it is, if they drive it to their post.
    pub(super) squad: Option<Squad>,
    pub(super) company: Company,
    ways: BTreeMap<u16, Way>,
    /// What the leader of each bot's squad had ordered when the bot joined.
    joined: BTreeMap<u16, Option<u16>>,
    /// Since when nobody has had the wheel, with bots aboard.
    wheel_empty_since: Option<Duration>,
    /// What closes the main road, and since when one thing or another has.
    pub(super) closed_by: Option<Wait>,
    pub(super) closed_since: Option<Duration>,
    /// Since when its driver has waited for something nobody clears away.
    pub(super) stuck_since: Option<Duration>,
    /// It doesn't set off again before this, and when it has last.
    starts_at: Duration,
    last_start: Duration,
    /// It has just gone back to where its way forwards begins. It may set off that
    /// way before `starts_at`, once.
    gone_back: bool,
    /// Its places were all filled, and that is on record.
    complete: bool,
    /// The last refusal that is on record.
    refused: Option<(u16, &'static str)>,
}

impl VehicleCrew {
    pub(super) fn new(vehicle: Key, goal: Goal, now: Duration) -> Self {
        Self {
            vehicle,
            goal,
            places: Vec::new(),
            open_since: now,
            ready_since: None,
            wanted: true,
            squad: None,
            company: Company::default(),
            ways: BTreeMap::new(),
            joined: BTreeMap::new(),
            wheel_empty_since: None,
            closed_by: None,
            closed_since: None,
            stuck_since: None,
            starts_at: now,
            last_start: now,
            gone_back: false,
            complete: false,
            refused: None,
        }
    }

    /// It is to go somewhere else, and may do so at once. If that road is closed
    /// too, it has waited as long as it has.
    pub(super) fn take_to(&mut self, goal: Goal, now: Duration) {
        self.goal = goal;
        self.starts_at = now;
    }

    /// A player has taken the wheel from its driver. What it has started early
    /// needn't be waited for: a player who does that can't go on for ever.
    pub(super) fn note_wheel_taken(&mut self) {
        self.starts_at = self.starts_at.min(self.last_start + STARTS_EVERY);
    }

    /// It stands where a way back was to end.
    pub(super) fn note_gone_back(&mut self) {
        self.gone_back = true;
    }

    /// How long the way of its bots may be at most.
    fn reach(&self) -> f64 {
        match self.squad {
            Some(_) => rides::LONGEST_WAY_M,
            None => CREW_REACH_M,
        }
    }

    /// How long a bot on its way may get no nearer.
    fn patience(&self) -> Duration {
        match self.squad {
            Some(_) => apcs::HELD_UP_FOR,
            None => STALL,
        }
    }

    pub(super) fn receipt(&self, event: &'static str, now: Duration) -> Value {
        let to = match self.goal {
            Goal::Aside => "aside",
            Goal::Objective(_) => "post",
            Goal::BunkerLine => "bunker_line",
            _ => "delivery",
        };
        let mut row = json!({"op":"bot_vehicle_crew","event":event,
            "timestamp_ms":now.as_millis() as u64,"vehicle_index":self.vehicle.index,
            "generation":self.vehicle.generation,"for":to});
        if let Goal::Objective(post) = self.goal {
            row["objective"] = json!(post);
        }
        row
    }

    pub(super) fn walking(&self) -> Vec<(Crew, CharacterPosition, Duration)> {
        let places = self.places.iter();
        places
            .filter_map(|place| match place.duty {
                Duty::Walking { goal, since } => Some((place.crew?, goal, since)),
                _ => None,
            })
            .collect()
    }

    /// `walker` is on its way of `route_m` to its place in this seat.
    pub(super) fn expect(
        &mut self,
        slot: usize,
        walker: Crew,
        goal: CharacterPosition,
        (route_m, ordered): (f64, Option<u16>),
        now: Duration,
    ) {
        self.places[slot].crew = Some(walker);
        self.places[slot].duty = Duty::Walking { goal, since: now };
        let way = Way {
            best_m: route_m,
            progress_at: now,
            planned_at: now,
            near_since: None,
            to_the_end: false,
            in_line_since: None,
        };
        self.ways.insert(walker.bot, way);
        self.joined.insert(walker.bot, ordered);
    }

    /// `walker` goes to this place now, which is `route_m` away.
    fn send_on(&mut self, walker: Crew, to: CharacterPosition, route_m: f64, now: Duration) {
        let mut places = self.places.iter_mut();
        if let Some(place) = places.find(|place| place.crew == Some(walker))
            && let Duty::Walking { goal, .. } = &mut place.duty
        {
            *goal = to;
        }
        if let Some(way) = self.ways.get_mut(&walker.bot) {
            (way.best_m, way.progress_at, way.planned_at) = (route_m, now, now);
        }
    }

    /// Whether this bot is on its way to the vehicle.
    pub(super) fn expects(&self, bot: u16) -> bool {
        self.ways.contains_key(&bot)
    }

    /// `walker` walks to no place of this crew any more.
    fn forget_walker(&mut self, walker: Crew) {
        self.ways.remove(&walker.bot);
        for place in &mut self.places {
            if place.crew == Some(walker) && place.duty != Duty::Aboard {
                *place = CrewPlace::open(place.seat);
            }
        }
    }
}

pub(super) fn flat(at: CharacterPosition) -> [f64; 2] {
    [at.x.into(), at.z.into()]
}

pub(super) fn apart(a: CharacterPosition, b: CharacterPosition) -> f64 {
    let up = f64::from(a.y) - f64::from(b.y);
    let across = f64::from(a.x - b.x).hypot(f64::from(a.z - b.z));
    across.hypot(up)
}

/// The ground under the origin of a vehicle that stands like this.
pub(super) fn ground_under(pose: Pose) -> [f64; 3] {
    let at = pose.position;
    [at.x.into(), f64::from(at.y) - CLEARANCE_M, at.z.into()]
}

/// The outline of a body with its middle this far along a line.
pub(super) fn outline_on(
    track: &Track,
    s: f64,
    [half_width, half_length]: [f64; 2],
) -> road::Outline {
    let (rear, front) = (track.at(s - half_length), track.at(s + half_length));
    let way = [front[0] - rear[0], front[2] - rear[2]];
    let long = way[0].hypot(way[1]).max(f64::EPSILON);
    let [x, z] = way.map(|part| part / long);
    let middle = [(front[0] + rear[0]) / 2., (front[2] + rear[2]) / 2.];
    [(1., 1.), (-1., 1.), (-1., -1.), (1., -1.)].map(|(left, ahead)| {
        let (left, ahead) = (left * half_width, ahead * half_length);
        [
            middle[0] + ahead * x + left * z,
            middle[1] + ahead * z - left * x,
        ]
    })
}

impl<W: Write> Engine<W> {
    /// Bring every crew up to date with where its bots, the players and the
    /// vehicles are now.
    pub(super) fn tick_crews(&mut self, now: Duration, wall: u64) -> Result<(), &'static str> {
        let apcs = self.bots_drive_apcs();
        let escorts = self.v212_bot_crews().escorts && self.match_profile().game_type == 1;
        if !(escorts || apcs) || !self.match_started {
            return Ok(());
        }
        // Whoever may be asked again counts as such for everybody from here on.
        self.bot_vehicles.unfit.retain(|_, until| now < *until);
        self.bot_vehicles.ways.next_tick(now);
        let looks = now >= self.bot_vehicles.look_at;
        if looks {
            self.bot_vehicles.look_at = now + LOOK_EVERY;
            if apcs {
                self.call_apc_crews(now, wall)?;
            } else {
                self.call_crews(now, wall)?;
            }
        }
        // The routes that may still be planned in this tick.
        let mut routes = 1;
        self.tick_steps(&mut routes, now, wall)?;
        for index in self.crewed_vehicles() {
            let Some(mut crew) = self.bot_vehicles.crews.remove(&index) else {
                continue;
            };
            let stays = self.advance_crew(&mut crew, looks, &mut routes, now, wall);
            if stays != Ok(false) {
                self.bot_vehicles.crews.insert(index, crew);
            }
            stays?;
        }
        if looks {
            self.ask_for_roads(now, wall)?;
        }
        self.look_on();
        Ok(())
    }

    /// The match is over: nobody walks to a vehicle, or out of its way, any more.
    pub(super) fn end_crews(
        &mut self,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        for index in self.crewed_vehicles() {
            let Some(mut crew) = self.bot_vehicles.crews.remove(&index) else {
                continue;
            };
            self.release_walkers(&mut crew, reason, now, wall)?;
        }
        self.release_standbys(reason, now, wall)?;
        self.end_steps(now);
        Ok(())
    }

    /// The vehicles with a crew, the one whose turn it is first.
    fn crewed_vehicles(&self) -> Vec<u16> {
        let Vehicles {
            crews, first_crew, ..
        } = &self.bot_vehicles;
        let later = crews.range(first_crew..).chain(crews.range(..first_crew));
        later.map(|(&vehicle, _)| vehicle).collect()
    }

    /// The Escorts to be delivered, each with its delivery.
    pub(super) fn captured_escorts(&self) -> Vec<(Key, Goal)> {
        let (Some(runtime), Some(ground), Some(routes)) = (
            &self.acquisition_gameplay,
            &self.ground_runtime,
            &self.vehicle_routes,
        ) else {
            return Vec::new();
        };
        let chains = runtime.setup.controller.chains().iter();
        chains
            .filter_map(|chain| {
                let linked = acquisition_delivery::linked_escort(runtime, ground, chain);
                let key = linked.ok().flatten()?;
                let goal = Goal::Delivery(chain.arrival_token);
                routes.to(key.index, goal).next()?;
                Some((key, goal))
            })
            .collect()
    }

    /// Give each Escort to be delivered a crew, and each APC in its way a driver.
    fn call_crews(&mut self, now: Duration, wall: u64) -> Result<(), &'static str> {
        let mut wanted = self.captured_escorts();
        let mut parked = Vec::new();
        for (index, crew) in &self.bot_vehicles.crews {
            let Goal::Delivery(_) = crew.goal else {
                continue;
            };
            let Some(apc) = self.apc_ahead(*index, crew.goal) else {
                continue;
            };
            if self.could_be_moved(*index, apc) && self.may_move_aside(apc, now) {
                parked.push((apc, Goal::Aside));
            }
        }
        wanted.extend(parked);
        self.forget_lost_vehicles();
        wanted.retain(|&(vehicle, goal)| !self.is_left(vehicle, goal, now));
        for (index, crew) in &mut self.bot_vehicles.crews {
            // What has begun is brought to its end.
            let begun = crew.goal == Goal::Aside && self.bot_vehicles.trips.contains_key(index);
            crew.wanted = begun || wanted.contains(&(crew.vehicle, crew.goal));
        }
        for (vehicle, goal) in wanted {
            if self.bot_vehicles.crews.contains_key(&vehicle.index) {
                continue;
            }
            let crew = VehicleCrew::new(vehicle, goal, now);
            self.record(crew.receipt("called", now), wall)?;
            self.bot_vehicles.crews.insert(vehicle.index, crew);
        }
        Ok(())
    }

    /// Bring one crew up to date. Returns whether there still is one.
    fn advance_crew(
        &mut self,
        crew: &mut VehicleCrew,
        looks: bool,
        routes: &mut usize,
        now: Duration,
        wall: u64,
    ) -> Result<bool, &'static str> {
        let index = crew.vehicle.index;
        if self.current(crew.vehicle).is_none() || !crew.wanted {
            return self.dismiss_crew(crew, now, wall);
        }
        let trip = self.bot_vehicles.trips.get(&index);
        if trip.is_some_and(|trip| trip.why == Why::Requested) {
            self.release_walkers(crew, "requested", now, wall)?;
            return Ok(true);
        }
        if self.has_tipped_over(crew.vehicle) && self.stands(crew.vehicle, now) {
            self.give_up(crew.vehicle, "on_its_side", now, wall)?;
            crew.wanted = false;
            return self.dismiss_crew(crew, now, wall);
        }
        let Some(wheel) = self.ground_driver_seat(index).map(|wheel| wheel.seat) else {
            return Ok(true);
        };
        if let Some(stays) = self.advance_apc(crew, looks, now, wall)? {
            return Ok(stays);
        }
        self.let_called_go(crew, now, wall)?;
        if let Some(at_wheel) = self.at_wheel(index, now) {
            self.wait_for_player(crew, at_wheel, routes, now, wall)?;
            return Ok(true);
        }
        self.settle_and_release(crew, now, wall)?;
        let driver = self.bot_driver(index);
        if driver.is_some() || self.bots_aboard(index).next().is_none() {
            crew.wheel_empty_since = None;
        } else {
            crew.wheel_empty_since.get_or_insert(now);
        }
        if self.bot_vehicles.drives(index) {
            let trip = self.bot_vehicles.trips.get(&index);
            if let Some(company) = trip.map(|trip| trip.company.present(now)) {
                self.offer_gun(crew, company, now, wall)?;
            }
            return Ok(true);
        }

        let (Some(pose), Some(extents)) = (
            self.current(crew.vehicle).map(|current| current.pose),
            self.half_extents(index),
        ) else {
            return Ok(true);
        };
        let body = road::outline_of(pose, extents);
        self.look_for_players(crew.vehicle, &body, &mut crew.company, now);
        let company = crew.company.present(now);
        if let Some(driver) = driver {
            self.show_driver(index, driver.bot, company, now, wall)?;
        }
        self.offer_gun(crew, company, now, wall)?;
        self.offer_to_players(crew.vehicle, now);
        let left = self.left_to_players(index, now).is_some();
        let boarding = self.bot_vehicles.boarding.get(&index);
        let boarding = boarding.is_some_and(|(_, until)| now < *until);
        if !left && !boarding {
            self.fill_wheel(crew, wheel, now, wall)?;
        }
        self.advance_walkers(crew, &body, (left, boarding), routes, now, wall)?;
        if looks {
            self.look_at_road(crew, now, wall)?;
        }
        // A side's APCs all want their squads at once.
        let sends = looks || crew.squad.is_some();
        if sends && *routes > 0 && self.send_walker(crew, &body, now, wall)? {
            *routes -= 1;
            if crew.squad.is_some() {
                self.bot_vehicles.first_crew = index + 1;
            }
        }
        if !looks {
            return Ok(true);
        }
        if !left && !boarding {
            self.set_off(crew, now, wall)?;
        }
        if let Some(reason) = self.is_stuck(crew, !left && !boarding, now) {
            if crew.closed_by == Some(OFF_THE_ROAD) {
                self.tell_no_way_back(crew.vehicle, crew.goal, now, wall)?;
            }
            self.give_up(crew.vehicle, reason, now, wall)?;
            crew.wanted = false;
        }
        Ok(true)
    }

    /// A player has the wheel. For one who drives or stays there nobody comes.
    /// Those on their way to one who may only pass through go on, and wait
    /// outside.
    fn wait_for_player(
        &mut self,
        crew: &mut VehicleCrew,
        at_wheel: AtWheel,
        routes: &mut usize,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let index = crew.vehicle.index;
        crew.ready_since = None;
        crew.wheel_empty_since = None;
        if at_wheel == AtWheel::Drives {
            crew.closed_since = None;
        } else {
            self.offer_to_players(crew.vehicle, now);
        }
        if let Some(reason) = at_wheel.keeps_bots_away() {
            self.release_walkers(crew, reason, now, wall)?;
            return self.settle_and_release(crew, now, wall);
        }
        let current = self.current(crew.vehicle);
        let body = current.zip(self.half_extents(index));
        let body = body.map(|(current, extents)| road::outline_of(current.pose, extents));
        match body {
            Some(body) => self.advance_walkers(crew, &body, (true, false), routes, now, wall),
            None => Ok(()),
        }
    }

    /// Take a crew apart whose vehicle is gone, delivered, given up or no longer
    /// needed.
    /// Returns whether bots still sit in it.
    pub(super) fn dismiss_crew(
        &mut self,
        crew: &mut VehicleCrew,
        now: Duration,
        wall: u64,
    ) -> Result<bool, &'static str> {
        let index = crew.vehicle.index;
        let given_up = self.bot_vehicles.left.get(&index).map(|left| left.reason);
        let leaves = crew.squad.as_ref().and_then(|squad| squad.leaves);
        let is_there = self.current(crew.vehicle).is_some();
        let reason = match self.ground_runtime.as_ref().and_then(|r| r.get(index)) {
            Some(vehicle) if vehicle.key != crew.vehicle => "vehicle_gone",
            Some(vehicle) if vehicle.state == 8 => "delivered",
            Some(_) if is_there => leaves.or(given_up).unwrap_or("not_needed"),
            _ => "vehicle_gone",
        };
        self.release_walkers(crew, reason, now, wall)?;
        if is_there {
            self.stop_vehicle(index, now, wall)?;
            if !self.stands(crew.vehicle, now) {
                return Ok(true);
            }
            let aboard: Vec<_> = self.bots_aboard(index).map(|(bot, _)| bot).collect();
            for bot in aboard {
                self.let_out(crew, bot, reason, now, wall)?;
            }
            if self.bots_aboard(index).next().is_some() {
                return Ok(true);
            }
        }
        let mut row = crew.receipt("over", now);
        row["reason"] = json!(reason);
        self.record(row, wall)?;
        self.note_call_over(crew, reason, now);
        Ok(false)
    }

    pub(super) fn half_extents(&self, vehicle: u16) -> Option<[f64; 2]> {
        let routes = self.vehicle_routes.as_ref()?;
        Some(routes.of(vehicle).next()?.half_extents)
    }

    // ---- Players ---------------------------------------------------------

    /// Until when bots leave the vehicle to players, if they do now.
    pub(crate) fn left_to_players(&self, vehicle: u16, now: Duration) -> Option<Duration> {
        let current = self.ground_runtime.as_ref()?.get(vehicle)?.key;
        let (generation, until) = *self.bot_vehicles.offers.get(&vehicle)?;
        (generation == current.generation && now < until).then_some(until)
    }

    /// Leave a standing vehicle to the players who may have its wheel, from
    /// when the first of them is near or aboard.
    pub(super) fn offer_to_players(&mut self, vehicle: Key, now: Duration) {
        let offered = self.bot_vehicles.offers.get(&vehicle.index);
        if offered.is_some_and(|(generation, _)| *generation == vehicle.generation) {
            return;
        }
        let (Some(wheel), Some(current)) = (
            self.ground_driver_seat(vehicle.index),
            self.current(vehicle),
        ) else {
            return;
        };
        let place = current.pose.position;
        let near = |actor: &Active| {
            let sample = actor.tracking.sample;
            sample.is_some_and(|sample| {
                events::on_foot_in_the_world(actor)
                    && apart(sample.position, place) <= f64::from(PLAYERS_WITHIN_M)
            })
        };
        let aboard = |actor: &Active| {
            let seat = actor.ground_seat;
            seat.is_some_and(|seat| seat.vehicle_index == vehicle.index)
        };
        let mut players = self.active.iter().chain(self.peers.values());
        if players.any(|actor| {
            (aboard(actor) || near(actor))
                && self.may_have_ground_seat(actor, vehicle.index, wheel.seat, now)
        }) {
            let offer = (vehicle.generation, now + LEFT_TO_PLAYERS);
            self.bot_vehicles.offers.insert(vehicle.index, offer);
        }
    }

    /// The gun of `vehicle`, if it has one.
    pub(super) fn gun_of(&self, vehicle: u16) -> Option<PassengerSeat> {
        const GUN: u8 = 1;
        let gun = self.ground_roles(vehicle, GUN.into()).gunner;
        gun.then_some(PassengerSeat {
            vehicle_index: vehicle,
            seat: GUN,
        })
    }

    /// The gunner sits in the back while a player might want the gun. A bot in
    /// the back takes a gun nobody has when they have gone.
    pub(super) fn offer_gun(
        &mut self,
        crew: &mut VehicleCrew,
        company: bool,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let index = crew.vehicle.index;
        let Some(gun) = self.gun_of(index).filter(|_| crew.goal != Goal::Aside) else {
            return Ok(());
        };
        let holder = self
            .ground_occupants(index, Count::Everyone)
            .find(|holder| holder.seat.number() == gun.seat);
        let (bot, seat, reason) = match holder {
            Some(holder) if holder.bot && company => {
                let Some(back) = self.free_ground_passenger_seat(index) else {
                    return Ok(());
                };
                (holder.character, back, "player_near")
            }
            None if !company => {
                let Some(bot) = self.bot_in_the_back(index) else {
                    return Ok(());
                };
                (bot, gun.seat, "nobody_near")
            }
            _ => return Ok(()),
        };
        let seat = PassengerSeat { seat, ..gun };
        self.change_seat(crew, bot, seat, reason, now, wall)
    }

    /// The bot in the lowest passenger seat of `vehicle`.
    pub(super) fn bot_in_the_back(&self, vehicle: u16) -> Option<u16> {
        let wheel = self.ground_driver_seat(vehicle)?.seat;
        let gun = self.gun_of(vehicle).map(|gun| gun.seat);
        self.bots_aboard(vehicle)
            .filter(|(bot, seat)| {
                seat.seat != wheel
                    && Some(seat.seat) != gun
                    && living(&self.bot_registry.bots[bot]).is_ok()
            })
            .min_by_key(|(_, seat)| seat.seat)
            .map(|(bot, _)| bot)
    }

    // ---- The bots --------------------------------------------------------

    /// Seat a bot of this vehicle elsewhere in it. A refusal is recorded once,
    /// and tried again.
    fn change_seat(
        &mut self,
        crew: &mut VehicleCrew,
        bot: u16,
        seat: PassengerSeat,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        match self.seat_bot_in_vehicle(bot, seat, None, reason, now, wall) {
            Ok(()) => Ok(()),
            Err(code) => self.note_seat_refusal(crew, bot, reason, code, now, wall),
        }
    }

    pub(super) fn let_out(
        &mut self,
        crew: &mut VehicleCrew,
        bot: u16,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        match self.bot_leaves_vehicle(bot, reason, now, wall) {
            Ok(_) => Ok(()),
            Err(code) => self.note_seat_refusal(crew, bot, reason, code, now, wall),
        }
    }

    /// If it was the record of the move that failed, so does this one.
    fn note_seat_refusal(
        &mut self,
        crew: &mut VehicleCrew,
        bot: u16,
        reason: &'static str,
        code: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        if crew.refused == Some((bot, code)) {
            return Ok(());
        }
        let mut row = crew.receipt("refused", now);
        row["object_index"] = json!(bot);
        row["reason"] = json!(reason);
        row["code"] = json!(code);
        self.record(row, wall)?;
        crew.refused = Some((bot, code));
        Ok(())
    }

    /// The other work the leader of a bot's squad orders now, if it does.
    pub(super) fn ordered_away(&self, bot: u16, goal: Goal) -> Option<u16> {
        let squad = self.bot_registry.bots.get(&bot)?.target.squad.squad_index();
        // Its squad's order is what an APC goes by.
        if !self.follows_order(squad) || apcs::is_a_squads(goal) {
            return None;
        }
        let orders = &self.bot_registry.director.squad_orders;
        let ordered = (*orders.current.get(&squad)?)?;
        let delivery = matches!(goal, Goal::Delivery(token) if token as u16 == ordered);
        (!delivery).then_some(ordered)
    }

    /// Whether the squad's leader has given another order since `bot` joined.
    fn called_away(&self, crew: &mut VehicleCrew, bot: u16) -> bool {
        let ordered = self.ordered_away(bot, crew.goal);
        let then = *crew.joined.entry(bot).or_insert(ordered);
        ordered.is_some() && ordered != then
    }

    /// Bots whose leader wants them elsewhere get out once the vehicle stands,
    /// and it stops for its driver.
    fn let_called_go(
        &mut self,
        crew: &mut VehicleCrew,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let index = crew.vehicle.index;
        let aboard: Vec<_> = self.bots_aboard(index).map(|(bot, _)| bot).collect();
        crew.joined
            .retain(|bot, _| aboard.contains(bot) || crew.ways.contains_key(bot));
        for bot in aboard {
            if !self.called_away(crew, bot) {
                continue;
            }
            let trip = self.bot_vehicles.trips.get_mut(&index);
            if let Some(trip) = trip.filter(|trip| trip.driver.bot == bot) {
                trip.ends = Some("driver_called");
            } else if self.stands(crew.vehicle, now) {
                self.let_out(crew, bot, "squad_order", now, wall)?;
            }
        }
        Ok(())
    }

    /// Whether a vehicle stands, whoever drives it. The client of a player who
    /// has just taken the wheel has said nothing of its motion yet: until it
    /// does, or stays silent for [`SILENT_FOR`], the vehicle counts as moving.
    pub(super) fn stands(&self, vehicle: Key, now: Duration) -> bool {
        if let Some(trip) = self.bot_vehicles.trips.get(&vehicle.index) {
            return trip.drive.speed() == 0.;
        }
        let Some(current) = self.current(vehicle) else {
            return true;
        };
        let (before, Some(last)) = current.driver_motion() else {
            return true;
        };
        let at = |ms: u64| Duration::from_millis(ms);
        let owner = self.ground_shown_owner(vehicle.index);
        let mut players = self.active.iter().chain(self.peers.values());
        let driver = players.find(|actor| actor.reservation.player == owner);
        // The end of the bot's trip is no report of the player's client.
        let slow = before.is_some_and(|before| {
            let seconds = at(last.at_ms.saturating_sub(before.at_ms)).as_secs_f64();
            let far = apart(before.position, last.position);
            far <= STANDS_BELOW_MPS * seconds && (driver.is_none() || seconds > 0.)
        });
        // Of one whose connection fails nothing is known.
        let heard = driver
            .is_none_or(|driver| driver.last_event.saturating_sub(at(last.at_ms)) >= HEARD_AFTER);
        slow || heard && now.saturating_sub(at(last.at_ms)) >= SILENT_FOR
    }

    /// Set the places by who sits where now. Walkers keep the first ones still
    /// open; those left without one are returned.
    pub(super) fn settle(&self, crew: &mut VehicleCrew, now: Duration) -> Vec<Crew> {
        let index = crew.vehicle.index;
        let (Some(vehicle), Some(wheel)) = (
            self.current_ground_vehicle(index),
            self.ground_driver_seat(index),
        ) else {
            return Vec::new();
        };
        let mut players = Vec::new();
        let mut taken = Vec::new();
        for holder in self.ground_occupants(index, Count::Everyone) {
            taken.push(holder.seat.number());
            if !holder.bot {
                players.push(holder.seat.number());
            }
        }
        let mut aboard: BTreeMap<u8, Crew> = self
            .bots_aboard(index)
            .filter_map(|(bot, seat)| {
                let generation = living(&self.bot_registry.bots[&bot]).ok()?;
                Some((seat.seat, Crew { bot, generation }))
            })
            .collect();
        let delivers = crew.goal != Goal::Aside;
        let gun = self.gun_of(index).filter(|_| delivers).map(|gun| gun.seat);
        let mut places = Vec::new();
        for seat in [Some(wheel.seat), gun].into_iter().flatten() {
            match aboard.remove(&seat) {
                Some(bot) => places.push(CrewPlace::aboard(seat, bot)),
                None if players.contains(&seat) => {}
                // Its gunner is in the back.
                None if Some(seat) == gun && crew.company.present(now) => {}
                None => places.push(CrewPlace::open(seat)),
            }
        }
        if delivers {
            let back = |seat: &&u8| **seat != wheel.seat && Some(**seat) != gun;
            let riders = aboard.len() + players.iter().filter(back).count();
            places.extend(
                aboard
                    .into_iter()
                    .map(|(seat, bot)| CrewPlace::aboard(seat, bot)),
            );
            let free = vehicle.passenger_seats.iter();
            let free = free.filter(|seat| !taken.contains(seat));
            let missing = match &crew.squad {
                Some(squad) => squad.bots.saturating_sub(places.len()),
                None => PASSENGERS.saturating_sub(riders),
            };
            places.extend(free.take(missing).map(|&seat| CrewPlace::open(seat)));
        }
        let mut room = usize::from(vehicle.maximum_occupancy.unwrap_or(1));
        if let Some(squad) = &crew.squad {
            room = room.min(squad.bots + players.len());
        }
        while places.len() + players.len() > room
            && let Some(last) = places.iter().rposition(|place| place.crew.is_none())
        {
            places.remove(last);
        }
        let old = std::mem::replace(&mut crew.places, places);
        let mut left_over = Vec::new();
        for walker in old {
            let (Duty::Walking { .. }, Some(bot)) = (walker.duty, walker.crew) else {
                continue;
            };
            let mut open = crew.places.iter_mut();
            match open.find(|place| place.duty == Duty::Open) {
                Some(place) => {
                    *place = CrewPlace {
                        seat: place.seat,
                        ..walker
                    }
                }
                None => left_over.push(bot),
            }
        }
        let full = crew.places.iter().all(|place| place.duty == Duty::Aboard);
        crew.complete &= full;
        left_over
    }

    /// Set the places anew, and let the walkers go that are left without one.
    pub(super) fn settle_and_release(
        &mut self,
        crew: &mut VehicleCrew,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        for walker in self.settle(crew, now) {
            self.release_walker_of(crew, walker, "place_taken", now, wall)?;
        }
        Ok(())
    }

    /// A passenger takes the wheel nobody has, or else the gunner.
    fn fill_wheel(
        &mut self,
        crew: &mut VehicleCrew,
        wheel: u8,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let index = crew.vehicle.index;
        let empty = crew
            .wheel_empty_since
            .map(|since| now.saturating_sub(since));
        let Some(empty) = empty.filter(|empty| *empty >= WHEEL_EMPTY_FOR) else {
            return Ok(());
        };
        let passenger = self.bot_in_the_back(index);
        let Some(bot) = passenger.or_else(|| self.gunner_left_alone(crew, empty)) else {
            return Ok(());
        };
        let seat = PassengerSeat {
            vehicle_index: index,
            seat: wheel,
        };
        self.change_seat(crew, bot, seat, "takes_wheel", now, wall)?;
        self.settle_and_release(crew, now, wall)
    }

    /// Send the best free bot to the first open place. Returns whether a route
    /// was planned.
    fn send_walker(
        &mut self,
        crew: &mut VehicleCrew,
        body: &road::Outline,
        now: Duration,
        wall: u64,
    ) -> Result<bool, &'static str> {
        // Nobody can bring a vehicle back that is off every road.
        if crew.closed_by == Some(OFF_THE_ROAD) {
            return Ok(false);
        }
        let open = crew.places.iter();
        let Some(slot) = open.clone().position(|place| place.duty == Duty::Open) else {
            return Ok(false);
        };
        let Some((walker, mut goal, longest_m)) = self.choose_walker(crew, body, now) else {
            return Ok(false);
        };
        let near = self.is_beside(crew.vehicle, body, walker.bot, goal);
        let there = near && self.stands_by(walker.bot)
            || self.is_at_place(crew.vehicle, body, walker.bot, goal);
        let mut to_the_end = false;
        let walk = if there {
            None
        } else {
            let mut walk = self.plan_bot_walk(walker.bot, goal, longest_m, now);
            if walk.is_err()
                && !near
                && let Some(end) = self.place_at_an_end(crew.vehicle, body, walker.bot)
            {
                walk = self.plan_bot_walk(walker.bot, end, longest_m, now);
                (goal, to_the_end) = (end, true);
            }
            match walk {
                Ok(walk) => Some(walk),
                // It can board from where it is.
                Err(_) if near => None,
                Err(_) => {
                    self.bot_vehicles.unfit.insert(walker, now + NO_WAY_FOR);
                    // The others plan before this one looks for another bot.
                    self.bot_vehicles.first_crew = crew.vehicle.index + 1;
                    return Ok(true);
                }
            }
        };
        let route_m = walk.as_ref().map_or(0., |(_, route_m)| *route_m);
        let mut row = crew.receipt("assigned", now);
        row["object_index"] = json!(walker.bot);
        row["object_generation"] = json!(walker.generation);
        row["seat"] = json!(crew.places[slot].seat);
        row["route_m"] = json!(rounded(route_m));
        self.begin_bot_walk(walker, walk.map(|(target, _)| target), row, now, wall)?;
        self.end_standby(walker.bot);
        let ordered = self.ordered_away(walker.bot, crew.goal);
        crew.expect(slot, walker, goal, (route_m, ordered), now);
        if let Some(way) = crew.ways.get_mut(&walker.bot) {
            way.to_the_end = to_the_end;
        }
        crew.note_sent();
        Ok(!there)
    }

    /// The best free bot for this crew, where it is to board, and how long its
    /// way there may be.
    fn choose_walker(
        &mut self,
        crew: &VehicleCrew,
        body: &road::Outline,
        now: Duration,
    ) -> Option<(Crew, CharacterPosition, f64)> {
        let vehicle = self.current_ground_vehicle(crew.vehicle.index)?;
        let ours = crew.squad.as_ref();
        let ride = ours.and_then(|ours| self.ride(crew.vehicle, ours.index, crew.goal));
        // A player who waits needs one, whether or not the ride is worth it.
        let called = crew.wants_a_driver();
        if ours.is_some() && ride.is_none() && !called {
            return None;
        }
        if called && self.call_is_held(crew.vehicle.index, now) {
            return None;
        }
        let bots = self.bot_registry.bots.iter();
        let mut choices: Vec<_> = bots
            .filter_map(|(&bot, held)| {
                let squad = held.target.squad;
                if squad.team() != vehicle.team || held.target.faction != vehicle.faction {
                    return None;
                }
                let at = held.target.runtime?.position;
                let away = apart(at, vehicle.position);
                let other = |ours: &Squad| ours.index != squad.squad_index();
                if ours.is_some_and(other) {
                    return None;
                }
                let longest_m = match (ours, &ride) {
                    (Some(ours), _) if called => {
                        self.walks_to_player(vehicle.position, ours.index, bot, at)?
                    }
                    (_, Some(ride)) => self.walks_to_ride(ride, bot, at)?,
                    _ => Some(crew.reach()).filter(|reach| away <= *reach)?,
                };
                let generation = self.free_for_ride(vehicle.index, bot, held)?;
                let here = self.stands_by(bot);
                let bot = Crew { bot, generation };
                let ordered = self.follows_order(squad.squad_index());
                let fit = !self.bot_vehicles.unfit.contains_key(&bot);
                fit.then_some(((!here, ordered), away, bot, longest_m))
            })
            .collect();
        choices.sort_by(|a, b| {
            let order = a.0.cmp(&b.0).then(a.1.total_cmp(&b.1));
            order.then(a.2.cmp(&b.2))
        });
        let exits: Vec<_> = vehicle.exit_policy()?.candidate_positions().collect();
        let mesh = self.navmesh_world.as_ref();
        let floor = |at: CharacterPosition| {
            let at = [at.x, at.y, at.z].map(f64::from);
            mesh?.component_id(at).ok()
        };
        // Looked up once for all: a squad may start on another floor than these.
        let floors: Vec<_> = if choices.is_empty() {
            Vec::new()
        } else {
            exits.iter().map(|exit| (*exit, floor(*exit))).collect()
        };
        choices.into_iter().find_map(|(_, _, walker, longest_m)| {
            if self.holds_objective_alone(walker.bot) {
                return None;
            }
            let here = self.bot_registry.bots[&walker.bot].target.runtime?.position;
            let mut exits = floors.clone();
            exits.sort_by(|(a, _), (b, _)| apart(here, *a).total_cmp(&apart(here, *b)));
            let (nearest, _) = *exits.first()?;
            // Some places are a few metres before or behind the vehicle. Those
            // right beside it come first.
            exits.sort_by_key(|(at, _)| gap(body, flat(*at)) > BESIDE_IT_M);
            let own = floor(here);
            let reached = exits.into_iter();
            let mut reached = reached.filter(|(_, its)| own.is_some() && *its == own);
            let goal = reached.next().map(|(goal, _)| goal);
            let near = || self.is_beside(crew.vehicle, body, walker.bot, nearest);
            let goal = goal.or_else(|| near().then_some(nearest))?;
            Some((walker, goal, longest_m))
        })
    }

    /// Whether `bot` is the only one of its squad at the squad's objective.
    fn holds_objective_alone(&self, bot: u16) -> bool {
        let bots = &self.bot_registry.bots;
        let Some(squad) = bots.get(&bot).map(|held| held.target.squad.squad_index()) else {
            return false;
        };
        let objective = self.bot_squad_current_objective(squad);
        let Some((center, _)) = objective.and_then(|at| self.bot_objective_center(at)) else {
            return false;
        };
        let [x, y, z] = center;
        let center = CharacterPosition { x, y, z };
        let mut there = bots.iter().filter(|(_, held)| {
            let position = held.target.runtime.map(|runtime| runtime.position);
            held.target.squad.squad_index() == squad
                && !held.on_crew_duty()
                && living(held).is_ok()
                && position.is_some_and(|at| apart(at, center) <= AT_OBJECTIVE_M)
        });
        there.next().is_some_and(|(&first, _)| first == bot) && there.next().is_none()
    }

    /// Whether `bot` can get in from where it stands.
    fn is_beside(
        &self,
        vehicle: Key,
        body: &road::Outline,
        bot: u16,
        goal: CharacterPosition,
    ) -> bool {
        let known = self.bot_registry.bots.get(&bot);
        let runtime = known.and_then(|held| held.target.runtime);
        let (Some(runtime), Some(current)) = (runtime, self.current(vehicle)) else {
            return false;
        };
        let feet = runtime.position;
        let up = f64::from(feet.y) - ground_under(current.pose)[1];
        apart(feet, goal) <= AT_GOAL_M
            || up.abs() <= road::LEVEL_M && gap(body, flat(feet)) <= BOARDS_FROM_M
            || self
                .places_on_its_floor(vehicle, feet, AT_GOAL_M)
                .next()
                .is_some()
    }

    /// Where people get out of a vehicle, up to `within` from these feet and on
    /// the same floor.
    fn places_on_its_floor(
        &self,
        vehicle: Key,
        feet: CharacterPosition,
        within: f64,
    ) -> impl Iterator<Item = CharacterPosition> {
        let known = self.current_ground_vehicle(vehicle.index);
        let policy = known.and_then(|known| known.exit_policy());
        let places: Vec<_> = policy
            .iter()
            .flat_map(|policy| policy.candidate_positions())
            .filter(|place| apart(feet, *place) <= within)
            .collect();
        let floor = |at: CharacterPosition| {
            let at = [at.x, at.y, at.z].map(f64::from);
            self.navmesh_world.as_ref()?.component_id(at).ok()
        };
        let own = (!places.is_empty()).then(|| floor(feet));
        places
            .into_iter()
            .filter(move |place| Some(floor(*place)) == own)
    }

    /// The nearest of the places a few metres before and behind the vehicle that
    /// is on the bot's floor.
    fn place_at_an_end(
        &self,
        vehicle: Key,
        body: &road::Outline,
        bot: u16,
    ) -> Option<CharacterPosition> {
        let feet = self.bot_registry.bots.get(&bot)?.target.runtime?.position;
        self.places_on_its_floor(vehicle, feet, f64::INFINITY)
            .filter(|place| gap(body, flat(*place)) > BESIDE_IT_M)
            .min_by(|a, b| apart(feet, *a).total_cmp(&apart(feet, *b)))
    }

    /// Whether a vehicle with a player at the wheel would come over this place if
    /// it rolled straight on.
    fn may_roll_over(&self, vehicle: Key, place: CharacterPosition) -> bool {
        let extents = self.half_extents(vehicle.index).zip(self.current(vehicle));
        self.player_has_wheel(vehicle.index)
            && extents.is_some_and(|(extents, current)| {
                gap(&starts::rolls_over(current.pose, extents), flat(place)) < starts::BODY_M
            })
    }

    /// Where `bot` gets in now: the nearest place right beside the vehicle, or one
    /// at its ends if no player is at the wheel.
    pub(super) fn place_beside(
        &self,
        vehicle: Key,
        body: &road::Outline,
        bot: u16,
    ) -> Option<CharacterPosition> {
        let feet = self.bot_registry.bots.get(&bot)?.target.runtime?.position;
        self.places_on_its_floor(vehicle, feet, f64::INFINITY)
            .filter(|place| gap(body, flat(*place)) <= BESIDE_IT_M)
            .filter(|place| !self.may_roll_over(vehicle, *place))
            .min_by(|a, b| apart(feet, *a).total_cmp(&apart(feet, *b)))
            .or_else(|| {
                let end = self.place_at_an_end(vehicle, body, bot)?;
                (!self.player_has_wheel(vehicle.index)).then_some(end)
            })
    }

    fn had_a_player_at_the_wheel(&self, vehicle: Key) -> bool {
        let current = self.current(vehicle);
        current.is_some_and(|current| current.wheel_taken_ms().is_some())
    }

    /// Whether people get out of the vehicle at this place where it is now.
    fn is_exit_now(&self, vehicle: Key, place: CharacterPosition) -> bool {
        let known = self.current_ground_vehicle(vehicle.index);
        let policy = known.and_then(|known| known.exit_policy());
        policy.is_some_and(|policy| {
            let mut exits = policy.candidate_positions();
            exits.any(|exit| apart(exit, place) <= AT_PLACE_M)
        })
    }

    /// Whether `bot` stands right beside the vehicle at the place it was sent to.
    fn is_at_place(
        &self,
        vehicle: Key,
        body: &road::Outline,
        bot: u16,
        goal: CharacterPosition,
    ) -> bool {
        let known = self.bot_registry.bots.get(&bot);
        let feet = known.and_then(|held| held.target.runtime);
        self.is_beside(vehicle, body, bot, goal)
            && feet.is_some_and(|runtime| {
                apart(runtime.position, goal) <= AT_PLACE_M
                    && gap(body, flat(runtime.position)) <= BESIDE_IT_M
            })
    }

    /// Whether a bot that could board walks on: to the place it was sent to, as
    /// long as it is on its way there, nobody threatens it and it has not taken
    /// [`WALKS_UP_FOR`].
    fn walks_up(
        &self,
        crew: &mut VehicleCrew,
        body: &road::Outline,
        (bot, goal): (u16, CharacterPosition),
        now: Duration,
    ) -> bool {
        let Some(way) = crew.ways.get_mut(&bot) else {
            return false;
        };
        let since = *way.near_since.get_or_insert(now);
        now.saturating_sub(since) < WALKS_UP_FOR
            && self.way_left(bot).is_some()
            && !self.bot_perception.holds(bot)
            && !self.is_at_place(crew.vehicle, body, bot, goal)
    }

    /// The way of a bot to a place it can walk to, and how long it is.
    pub(super) fn plan_bot_walk(
        &self,
        bot: u16,
        goal: CharacterPosition,
        longest_m: f64,
        now: Duration,
    ) -> Result<(Target, f64), &'static str> {
        let mesh = self.navmesh_world.clone().ok_or("no_navmesh")?;
        let held = self.bot_registry.bots.get(&bot).ok_or("bot_not_found")?;
        let config = self.bot_registry.config.as_ref();
        let slot = config.and_then(|config| config.slots.get(held.slot));
        let mut target = held.target.clone();
        target.stop_registry_move();
        target.begin_registry_move_within(
            mesh,
            self.map_name(),
            BotMove {
                mode: BotMoveMode::Navmesh,
                destination: goal,
                duration_ms: 120_000,
                update_ms: 250,
                yaw: None,
                sprint: slot.is_some_and(|slot| slot.sprint),
            },
            now,
            held.health,
            self.fall_damage_rules.as_ref(),
            longest_m,
        )?;
        let route = target.registry_route().ok_or("no_route")?;
        let route_m = route.length_m;
        // It would hold no permit for a passage, and wait at it for good.
        if route.waypoint_drop_ids.iter().any(Option::is_some) {
            Err("route_through_passage")
        } else if route_m > longest_m {
            Err("route_too_long")
        } else {
            Ok((target, route_m))
        }
    }

    /// Set a bot on its way, or let it stand, for its vehicle alone. `row`
    /// records it.
    pub(super) fn begin_bot_walk(
        &mut self,
        walker: Crew,
        target: Option<Target>,
        mut row: Value,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        // As for a seat, what the walk ends goes in the same record.
        let ended: Vec<_> = self
            .drop_cover_receipt(walker.bot, now)
            .into_iter()
            .collect();
        row["ended"] = json!(ended);
        self.record(row, wall)?;
        self.drop_cover(walker.bot, now);
        if let Some(bot) = self.bot_registry.bots.get_mut(&walker.bot) {
            match target {
                Some(target) => bot.target = target,
                None => bot.target.stop_registry_move(),
            }
            bot.crew_walk = true;
            bot.move_attempted = true;
        }
        Ok(())
    }

    /// Why a bot on its way to a vehicle, or out of its way, must stop.
    pub(super) fn walk_over(&self, walker: Crew) -> Option<&'static str> {
        let Some(bot) = self.bot_registry.bots.get(&walker.bot) else {
            return Some("removed");
        };
        if living(bot) != Ok(walker.generation) {
            Some("died")
        } else if bot.dev_held {
            Some("dev_hold")
        } else if !bot.crew_walk || dev_placement::bot::busy_with(bot).is_some() {
            Some("other_work")
        } else {
            None
        }
    }

    pub(super) fn release_walkers(
        &mut self,
        crew: &mut VehicleCrew,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        for (walker, ..) in crew.walking() {
            self.release_walker_of(crew, walker, reason, now, wall)?;
        }
        Ok(())
    }

    pub(super) fn release_walker_of(
        &mut self,
        crew: &mut VehicleCrew,
        walker: Crew,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let mut row = crew.receipt("released", now);
        row["object_index"] = json!(walker.bot);
        row["object_generation"] = json!(walker.generation);
        row["reason"] = json!(reason);
        self.record(row, wall)?;
        crew.forget_walker(walker);
        self.release_walker(walker, now);
        Ok(())
    }

    /// Follow the bots on their way: those that are there board, unless the
    /// vehicle is `left` to players or one is `boarding`. Those that could board
    /// walk right up to it first.
    fn advance_walkers(
        &mut self,
        crew: &mut VehicleCrew,
        body: &road::Outline,
        (left, boarding): (bool, bool),
        routes: &mut usize,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let longest_m = crew.reach();
        let patience = crew.patience();
        for (walker, goal, since) in crew.walking() {
            let called = || "squad_order";
            let over = self.walk_over(walker);
            let over = over.or(self.called_away(crew, walker.bot).then(called));
            if let Some(reason) = over {
                self.release_walker_of(crew, walker, reason, now, wall)?;
                continue;
            }
            // It may have rolled on with a player since the bot was sent, or may
            // roll over that place now.
            let at_wheel = self.player_has_wheel(crew.vehicle.index);
            let side = gap(body, flat(goal)) <= BESIDE_IT_M;
            let rolled = self.had_a_player_at_the_wheel(crew.vehicle)
                && !self.bot_vehicles.drives(crew.vehicle.index)
                && (!self.is_exit_now(crew.vehicle, goal)
                    || at_wheel && (!side || self.may_roll_over(crew.vehicle, goal)));
            let goal = if rolled {
                self.place_beside(crew.vehicle, body, walker.bot)
            } else {
                Some(goal)
            };
            let feet = self.bot_registry.bots.get(&walker.bot);
            let feet = feet.and_then(|bot| bot.target.runtime);
            let in_line = feet.is_some_and(|at| self.may_roll_over(crew.vehicle, at.position));
            if at_wheel && goal.is_none() {
                // It waits where it is until the player is off the wheel, but not
                // where the vehicle may roll.
                let Some(way) = crew.ways.get_mut(&walker.bot) else {
                    continue;
                };
                way.progress_at = now;
                way.in_line_since = way.in_line_since.or(Some(now)).filter(|_| in_line);
                let since = way.in_line_since;
                if since.is_some_and(|since| now >= since + standby::LOSES_IT_AFTER) {
                    self.release_walker_of(crew, walker, "no_way", now, wall)?;
                } else if let Some(bot) = self.bot_registry.bots.get_mut(&walker.bot) {
                    bot.target.stop_registry_move();
                }
                continue;
            }
            let planned = crew.ways.get_mut(&walker.bot).map(|way| {
                way.in_line_since = None;
                way.planned_at
            });
            if let Some(goal) = goal.filter(|_| rolled && *routes > 0)
                && planned.is_some_and(|at| now.saturating_sub(at) >= PLAN_AGAIN)
            {
                *routes -= 1;
                if let Some(way) = crew.ways.get_mut(&walker.bot) {
                    way.planned_at = now;
                }
                if let Ok((target, route_m)) = self.plan_bot_walk(walker.bot, goal, longest_m, now)
                {
                    crew.send_on(walker, goal, route_m, now);
                    if let Some(bot) = self.bot_registry.bots.get_mut(&walker.bot) {
                        bot.target = target;
                    }
                    continue;
                }
            }
            if let Some(goal) = goal
                && !in_line
                && self.is_beside(crew.vehicle, body, walker.bot, goal)
            {
                if let Some(way) = crew.ways.get_mut(&walker.bot) {
                    way.progress_at = now;
                }
                if self.walks_up(crew, body, (walker.bot, goal), now) {
                    continue;
                }
                if let Some(bot) = self.bot_registry.bots.get_mut(&walker.bot) {
                    bot.target.stop_registry_move();
                }
                if !left && !boarding {
                    self.board(crew, walker, now, wall)?;
                }
                continue;
            }
            // Stopping to fight is not being stuck.
            let paused = self.bot_perception.holds(walker.bot);
            let remaining = self.way_left(walker.bot);
            let Some(way) = crew.ways.get_mut(&walker.bot) else {
                continue;
            };
            let nearer = remaining.filter(|left_m| left_m + PROGRESS_M < way.best_m);
            if paused || nearer.is_some() {
                way.best_m = nearer.unwrap_or(way.best_m);
                way.progress_at = now;
            }
            // The side may be out of reach though a way leads there: the map of the
            // ways knows of no vehicle that stands in between.
            let stalled = now.saturating_sub(way.progress_at) >= WALKS_UP_FOR;
            if stalled && !way.to_the_end && !at_wheel && *routes > 0 {
                way.to_the_end = true;
                if let Some(end) = self.place_at_an_end(crew.vehicle, body, walker.bot) {
                    *routes -= 1;
                    if let Ok((target, route_m)) =
                        self.plan_bot_walk(walker.bot, end, longest_m, now)
                    {
                        crew.send_on(walker, end, route_m, now);
                        if let Some(bot) = self.bot_registry.bots.get_mut(&walker.bot) {
                            bot.target = target;
                        }
                        continue;
                    }
                }
            }
            let Some(way) = crew.ways.get_mut(&walker.bot) else {
                continue;
            };
            if now.saturating_sub(way.progress_at) >= patience
                || now.saturating_sub(since) >= LONGEST_WALK
            {
                self.bot_vehicles.unfit.insert(walker, now + STUCK_FOR);
                self.release_walker_of(crew, walker, "no_progress", now, wall)?;
                continue;
            }
            let waited = now.saturating_sub(way.planned_at) >= PLAN_AGAIN;
            if let Some(goal) = goal
                && remaining.is_none()
                && !paused
                && waited
                && *routes > 0
            {
                *routes -= 1;
                way.planned_at = now;
                if let Ok((target, route_m)) = self.plan_bot_walk(walker.bot, goal, longest_m, now)
                    && let Some(bot) = self.bot_registry.bots.get_mut(&walker.bot)
                {
                    bot.target = target;
                    way.best_m = route_m;
                }
            }
        }
        Ok(())
    }

    /// How much of its route is ahead of a bot that follows one.
    fn way_left(&self, bot: u16) -> Option<f64> {
        let target = &self.bot_registry.bots.get(&bot)?.target;
        let runtime = target.runtime?;
        let moving = matches!(runtime.phase, BotPhase::Relocating)
            && !runtime.navmesh_state.navigation_aborted;
        moving.then(|| target.registry_route_remaining()).flatten()
    }

    /// Those that could board do so now, wherever they were going.
    fn board_all_near(
        &mut self,
        crew: &mut VehicleCrew,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let index = crew.vehicle.index;
        let pose = self.current(crew.vehicle).map(|current| current.pose);
        let (Some(pose), Some(extents)) = (pose, self.half_extents(index)) else {
            return Ok(());
        };
        let body = road::outline_of(pose, extents);
        for (walker, goal, _) in crew.walking() {
            if self.walk_over(walker).is_none()
                && self.is_beside(crew.vehicle, &body, walker.bot, goal)
            {
                self.board(crew, walker, now, wall)?;
            }
        }
        Ok(())
    }

    /// Whoever comes first has the first place that is not filled.
    fn board(
        &mut self,
        crew: &mut VehicleCrew,
        walker: Crew,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let places = crew.places.iter();
        let first = places.clone().position(|place| place.duty != Duty::Aboard);
        let own = places.clone().position(|place| place.crew == Some(walker));
        let (Some(first), Some(own)) = (first, own) else {
            return Ok(());
        };
        let seat = PassengerSeat {
            vehicle_index: crew.vehicle.index,
            seat: crew.places[first].seat,
        };
        let Some(bot) = self.bot_registry.bots.get_mut(&walker.bot) else {
            return Ok(());
        };
        // Its own walk is no other work.
        bot.crew_walk = false;
        let boarding = self.plan_ground_boarding(walker.bot, seat, None, now);
        if let Some(bot) = self.bot_registry.bots.get_mut(&walker.bot) {
            bot.crew_walk = true;
        }
        let boarding = match boarding {
            Ok(boarding) => boarding,
            Err(code) => return self.note_seat_refusal(crew, walker.bot, "crew", code, now, wall),
        };
        let mut row = crew.receipt("boarded", now);
        row["object_index"] = json!(walker.bot);
        row["object_generation"] = json!(walker.generation);
        row["seat"] = json!(seat.seat);
        self.record(row, wall)?;
        self.take_ground_seat(boarding, "crew", now, wall)?;
        self.release_walker(walker, now);
        crew.ways.remove(&walker.bot);
        let other = crew.places[first];
        crew.places[own].crew = other.crew;
        crew.places[own].duty = other.duty;
        crew.places[first] = CrewPlace::aboard(seat.seat, walker);
        if first != own && other.crew.is_none() {
            crew.places[own] = CrewPlace::open(crew.places[own].seat);
        }
        if !crew.complete && crew.places.iter().all(|place| place.duty == Duty::Aboard) {
            let mut row = crew.receipt("complete", now);
            row["after_ms"] = json!(now.saturating_sub(crew.open_since).as_millis() as u64);
            self.record(row, wall)?;
            crew.complete = true;
        }
        Ok(())
    }

    // ---- The road --------------------------------------------------------

    /// See what closes the main road from where the vehicle stands.
    fn look_at_road(
        &mut self,
        crew: &mut VehicleCrew,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let index = crew.vehicle.index;
        let roads = self.roads_to(index, crew.goal);
        let main = roads.first();
        let closed_by = main.and_then(|main| self.hindrance(index, main));
        if main.is_some_and(|main| self.is_asked_for(index, main)) {
            return Ok(());
        }
        if closed_by.is_none() {
            crew.closed_since = None;
        } else {
            crew.closed_since.get_or_insert(now);
        }
        if closed_by != crew.closed_by {
            let mut row = crew.receipt("road", now);
            row["closed_by"] = json!(closed_by.map(Wait::receipt));
            self.record(row, wall)?;
            crew.closed_by = closed_by;
        }
        Ok(())
    }

    /// What keeps a standing vehicle from driving down a road from there: that it
    /// is not where it can get onto it, or what closes it.
    pub(super) fn hindrance(&self, vehicle: u16, route: &Arc<Route>) -> Option<Wait> {
        let out = self.way_out_now(vehicle, route);
        let Some(place) = self.place_after(vehicle, route, out.as_ref()) else {
            return Some(OFF_THE_ROAD);
        };
        // Bots don't clear away what is behind it. Which vehicles are on the road
        // after that is seen from there.
        if let Some(out) = out {
            let need = || self.first_need(route, &place.track, place.from, |_| true);
            let behind = self.stands_behind(vehicle, &out);
            return behind.or_else(|| need().map(Wait::Road));
        }
        let turned = Drive::faces_away(&place.track, body(route), place.pose, place.from);
        let beside = place.off > ON_ITS_ROAD_M;
        if turned || beside && !self.drives_on_from_beside(vehicle, route) {
            let Some(other) = self.held_beside(vehicle, route) else {
                return Some(OFF_THE_ROAD);
            };
            let need = self.first_need(route, &place.track, place.from, |_| true);
            return Some(need.map_or(Wait::Vehicle(other), Wait::Road));
        }
        self.closed_by(vehicle, route, &place)
    }

    /// What closes a road from a place on it on: the first need ahead that
    /// doesn't hold, an APC across the road, or a vehicle right ahead.
    pub(super) fn closed_by(&self, vehicle: u16, route: &Route, place: &Place) -> Option<Wait> {
        let need = self.first_need(route, &place.track, place.from, |_| true);
        need.map(Wait::Road).or_else(|| {
            self.waits_for_vehicle(vehicle, route, place)
                .map(Wait::Vehicle)
        })
    }

    /// An APC across the road ahead, or a vehicle right ahead.
    pub(super) fn waits_for_vehicle(
        &self,
        vehicle: u16,
        route: &Route,
        place: &Place,
    ) -> Option<u16> {
        let apc = self.apc_on(vehicle, route, &place.track, place.from);
        apc.map(|apc| apc.index)
            .or_else(|| self.vehicle_near(vehicle, route, place))
    }

    /// The first vehicle that stands or drives so near ahead that this one waits
    /// where it is.
    pub(super) fn vehicle_near(&self, vehicle: u16, route: &Route, place: &Place) -> Option<u16> {
        let own = road::outline_of(place.pose, route.half_extents);
        let body = |s: f64| {
            let outline = if s == place.from {
                own
            } else {
                outline_on(&place.track, s, route.half_extents)
            };
            (outline, place.track.at(s)[1])
        };
        let range = [place.from, place.from + FREE_AHEAD_M];
        let ahead = self.vehicle_across(vehicle, body, range);
        ahead.map(|(_, which)| which)
    }

    /// Where on a road an objective is.
    pub(super) fn along(&self, objective: u16, track: &Track) -> Option<f64> {
        let (center, _) = self.bot_objective_center(objective)?;
        Some(track.nearest(center.map(f64::from)).0)
    }

    /// The first objective from this place on that is not as the road needs it.
    /// One nobody can place counts as the next.
    pub(super) fn first_need(
        &self,
        route: &Route,
        track: &Track,
        from: f64,
        counts: impl Fn(&crate::vehicle_routes::Need) -> bool,
    ) -> Option<u16> {
        let closed = self.closed_needs(route).into_iter().filter(counts);
        closed
            .map(|need| {
                let place = self.along(need.objective, track);
                (place.unwrap_or(from), need.objective)
            })
            .filter(|(place, _)| *place >= from)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, objective)| objective)
    }

    fn set_off(
        &mut self,
        crew: &mut VehicleCrew,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let index = crew.vehicle.index;
        let Some(driver) = self.bot_driver(index) else {
            crew.ready_since = None;
            return Ok(());
        };
        let since = *crew.ready_since.get_or_insert(now);
        let ready = now.saturating_sub(since);
        let full = crew.places.iter().all(|place| place.duty == Duty::Aboard)
            && !self.more_may_start(crew);
        let early = now < crew.starts_at;
        let waits = !full && ready < SETS_OFF_AFTER || early && !crew.gone_back;
        if waits || self.waits_for_a_fight(crew, since, now)? {
            return Ok(());
        }
        let closed = crew.closed_since;
        let waited = closed.map_or(Duration::ZERO, |since| now.saturating_sub(since));
        let Some(road) = self.next_road(index, crew.goal, waited) else {
            return Ok(());
        };
        // Only the way forwards belongs to the way back before it.
        if early && self.way_out(index, &road).is_some() {
            return Ok(());
        }
        self.board_all_near(crew, now, wall)?;
        self.release_walkers(crew, "set_off", now, wall)?;
        // An early start is taken off the next one.
        crew.starts_at = crew.starts_at.max(now) + STARTS_EVERY;
        crew.last_start = now;
        crew.gone_back = false;
        crew.closed_since = None;
        self.bot_vehicles.queue(index, driver.bot, road, Why::Crew);
        Ok(())
    }

    // ---- Parked APCs -----------------------------------------------------

    /// The APC across the road ahead of an Escort, whether or not it stands.
    fn apc_ahead(&self, vehicle: u16, goal: Goal) -> Option<Key> {
        if let Some(trip) = self.bot_vehicles.trips.get(&vehicle) {
            let along = trip.drive.along();
            return self.apc_on(vehicle, &trip.route, trip.drive.track(), along);
        }
        let route = self.vehicle_routes.as_ref()?.to(vehicle, goal).next()?;
        let track = self.track(route).ok()?;
        let pose = self.ground_runtime.as_ref()?.get(vehicle)?.pose;
        let (from, off) = track.nearest(ground_under(pose));
        let near = off <= NEAR_THE_ROAD_M;
        near.then(|| self.apc_on(vehicle, route, &track, from))?
    }

    /// The first vehicle across a road from this place on that has a prepared
    /// way aside and has not been driven down it.
    fn apc_on(&self, vehicle: u16, route: &Route, track: &Track, from: f64) -> Option<Key> {
        let routes = self.vehicle_routes.as_ref()?;
        let [half_width, half_length] = route.half_extents;
        let across = |other: &ground::Vehicle| {
            let key = other.key;
            let aside = routes.to(key.index, Goal::Aside).next()?;
            if key.index == vehicle
                || other.body != ground::Body::Operational
                || self.bot_vehicles.moved.contains(&key)
            {
                return None;
            }
            let [wide, long] = aside.half_extents;
            let (place, off) = track.nearest(ground_under(other.pose));
            let reach = wide.hypot(long);
            if place <= from || off > half_width + reach {
                return None;
            }
            let its = road::outline_of(other.pose, aside.half_extents);
            let looks = 2 * (reach + half_length).ceil() as usize;
            let first = place - reach - half_length;
            let body = [half_width + SIDE_ROOM_M, half_length];
            (0..=looks)
                .map(|n| outline_on(track, first + n as f64, body))
                .any(|own| road::overlap(&own, &its))
                .then_some((place, key))
        };
        let vehicles = self.ground_runtime.as_ref()?.vehicles();
        vehicles
            .filter_map(across)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, key)| key)
    }

    /// Whether bots may drive an APC they could move aside now: it isn't new to
    /// the players of its squad, it stands at its way there, and the end of that
    /// is free.
    fn may_move_aside(&self, apc: Key, now: Duration) -> bool {
        let (Some(routes), Some(runtime)) = (&self.vehicle_routes, &self.ground_runtime) else {
            return false;
        };
        let (Some(current), Some(aside)) =
            (self.current(apc), routes.to(apc.index, Goal::Aside).next())
        else {
            return false;
        };
        let Ok(track) = self.track(aside) else {
            return false;
        };
        let (_, off) = track.nearest(ground_under(current.pose));
        let half_length = aside.half_extents[1];
        let end = outline_on(&track, track.length() - half_length, aside.half_extents);
        let stands_there = |other: &ground::Vehicle| {
            let extents = self.half_extents(other.key.index).unwrap_or(UNKNOWN_BODY);
            let its = road::outline_of(other.pose, extents);
            other.key != apc && other.body != ground::Body::Inactive && road::overlap(&end, &its)
        };
        !self.left_to_its_squad(current, now)
            && off <= ON_THE_ROAD_M
            && !runtime.vehicles().any(stands_there)
    }

    /// Whether a vehicle appeared only just now as the spawn point of a squad
    /// that has a living player, or the battle has only just begun for them.
    fn left_to_its_squad(&self, vehicle: &ground::Vehicle, now: Duration) -> bool {
        let Some(known) = self.current_ground_vehicle(vehicle.key.index) else {
            return false;
        };
        let opened = self.battle_opened(known.team);
        if vehicle.state_age_seconds >= LEFT_TO_ITS_SQUAD.as_secs_f32()
            && opened.is_none_or(|at| now.saturating_sub(at) >= LEFT_TO_ITS_SQUAD)
        {
            return false;
        }
        let squads = self.ground_vehicle_squads(&known);
        let mut players = self.active.iter().chain(self.peers.values());
        players.any(|actor| {
            actor.entered_game
                && actor.life.is_alive()
                && squads.contains(&actor.squad_catalog.squad_index())
        })
    }

    /// An APC at the end of its way aside, or one that cannot be driven there,
    /// is not moved again.
    pub(super) fn leave_parked(&mut self, vehicle: u16, route: &Route) {
        let runtime = self.ground_runtime.as_ref();
        let Some(current) = runtime.and_then(|runtime| runtime.get(vehicle)) else {
            return;
        };
        if route.goal == Goal::Aside {
            self.bot_vehicles.moved.push(current.key);
        }
    }
}

/// The vehicle is nowhere near a road it could take.
pub(super) const OFF_THE_ROAD: Wait = Wait::Road(NAMELESS);

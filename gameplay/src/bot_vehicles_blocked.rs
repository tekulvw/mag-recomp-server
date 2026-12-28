//! What bots do when the vehicle they drive doesn't get on.
//!
//! Another vehicle, a closed gate or anything solid ahead is a blockage. After
//! [`GOES_ROUND_AFTER`] the vehicle takes another road that is open from there,
//! else it backs up once and tries again. After [`GIVES_UP_AFTER`] in all the
//! crew gets out, and the vehicle is left for [`LEFT_FOR`]. One on its side, or
//! without ground under it, is left at once. Nobody walks to a vehicle that was
//! left before one of its roads is open or can be opened.
//!
//! One that stands in the way of an APC that is to be driven off its road backs
//! out of that at once.
//!
//! An obstacle that is being broken is no blockage, neither for the vehicle in
//! front of it nor for those behind that one. An APC that bots drive aside is one.
//! But an Escort waits longer for that, for [`WAITS_FOR_ASIDE`] from when it first
//! stood for it, unless something blocks the APC too: teammates may stand in the
//! way of that for good. Of two that wait for each other the one with the higher
//! number makes room.
//!
//! The same counts for what closes the road of a vehicle that has not set off.
//! A trip the placement file asked for does none of this and waits.
use super::{crews::*, *};
use crate::vehicle_driving::angles;

const GOES_ROUND_AFTER: Duration = Duration::from_secs(10);
const GIVES_UP_AFTER: Duration = Duration::from_secs(30);
/// The same while a bot is on its way to drive the vehicle ahead aside.
const GIVES_UP_AT_LAST: Duration = Duration::from_secs(45);
/// The same for an Escort while the APC ahead is driven aside.
const WAITS_FOR_ASIDE: Duration = Duration::from_secs(90);
const LEFT_FOR: Duration = Duration::from_secs(60);
/// One that has moved so far with a player at the wheel is no longer left.
const MOVED_M: f64 = 3.;
/// How long a vehicle that hasn't set off waits for its main road before it
/// takes another, while the obstacle on that is being broken.
const OTHER_ROAD_AFTER: Duration = Duration::from_secs(90);
/// How often a blocked trip looks for a way out.
const LOOKS_ROUND_EVERY: Duration = Duration::from_secs(2);
/// How far it backs up, and the least that is worth it.
const BACKS_UP_M: f64 = 10.;
const LEAST_BACK_M: f64 = 2.;
/// It keeps this far from what is behind it, and looks in such steps.
pub(super) const KEEPS_BEHIND_M: f64 = 1.5;
pub(super) const LOOK_BEHIND_M: f64 = 0.5;
/// One that made room stands for this long, so that the other gets on.
const MAKES_ROOM_FOR: Duration = Duration::from_secs(3);
/// This much farther than where it was blocked it has got past.
const PASSED_M: f64 = 1.;
/// A vehicle doesn't set off while another stands this near ahead, and takes no
/// other road on which something does.
pub(super) const FREE_AHEAD_M: f64 = 20.;
/// Bots leave a vehicle that leans farther than this.
const ON_ITS_SIDE_DEG: f64 = 45.;
/// So many vehicles at most stand behind the one whose obstacle is being broken.
const LONGEST_QUEUE: usize = 8;

/// What a blocked trip does now.
pub(super) enum Unblock {
    Wait,
    /// Look again in the next tick: this other road doesn't do, or this tick
    /// has laid out a road already.
    LookOn(Option<u8>),
    OtherRoad(Arc<Route>, Box<Drive>),
    /// So many metres. The other vehicle gets on then, and so does this one.
    BackUp {
        metres: f64,
        for_the_other: bool,
    },
    GiveUp,
}

/// Something that isn't being cleared away has stopped a trip.
pub(super) struct Blocked {
    since: Duration,
    /// How far along its road it was then.
    along: f64,
    /// Where that is, once it has taken another road.
    left_road_at: Option<[f64; 2]>,
    backed_up: bool,
    looked_at: Option<Duration>,
    /// The other roads that don't do, by alternative, as far as this look got.
    tried: Vec<u8>,
    /// The vehicle it makes room for, and once it stands, until when it does so
    /// for that.
    room_for: Option<(u16, Option<Duration>)>,
}

/// A vehicle bots have given up for now.
pub(crate) struct Left {
    vehicle: Key,
    until: Duration,
    pub(super) reason: &'static str,
    /// Where a player has taken its wheel since.
    pub(super) taken_at: Option<CharacterPosition>,
    /// How far it had been driven by then.
    driven_m: f64,
}

/// Whether a vehicle with this rotation leans farther than [`ON_ITS_SIDE_DEG`].
pub(crate) fn is_on_its_side([x, _, z, _]: [f32; 4]) -> bool {
    let up = 1. - 2. * f64::from(x * x + z * z);
    up < ON_ITS_SIDE_DEG.to_radians().cos()
}

/// The same facing on level ground.
pub(crate) fn upright(rotation: [f32; 4]) -> [f32; 4] {
    let (facing, ..) = angles(rotation.map(f64::from));
    let (sin, cos) = (facing / 2.).sin_cos();
    [0., sin as f32, 0., cos as f32]
}

impl Trip {
    /// As if something had held it since then.
    #[cfg(test)]
    pub(super) fn blocked_since(&mut self, since: Duration) {
        self.blocked = Some(Blocked {
            since,
            along: self.drive.along(),
            left_road_at: None,
            backed_up: true,
            looked_at: None,
            tried: Vec::new(),
            room_for: None,
        });
    }

    fn middle(&self) -> [f64; 2] {
        let outline = self.drive.outline(self.drive.along());
        [0, 1].map(|axis| (outline[0][axis] + outline[2][axis]) / 2.)
    }

    fn stands(&self) -> bool {
        self.drive.speed() == 0. && (self.backs_out || !self.drive.backs())
    }

    /// The vehicle it makes room for: it goes back for it, or stands for it.
    pub(super) fn makes_room(&self, now: Duration) -> Option<u16> {
        let (vehicle, until) = self.blocked.as_ref()?.room_for?;
        until.is_none_or(|until| now < until).then_some(vehicle)
    }
}

impl<W: Write> Engine<W> {
    // ---- Under way -------------------------------------------------------

    /// Get a crew's trip on if something holds it. Returns why the vehicle is
    /// given up, if it is.
    pub(super) fn get_on(
        &mut self,
        trip: &mut Trip,
        no_ground: bool,
        now: Duration,
        wall: u64,
    ) -> Result<Option<&'static str>, &'static str> {
        if trip.why != Why::Crew {
            return Ok(None);
        }
        if no_ground {
            return Ok(Some("no_ground"));
        }
        self.note_blockage(trip, now);
        let next = self.unblock(trip, now);
        let waits = json!(trip.waits_for.map(Wait::receipt));
        match next {
            Unblock::Wait => {
                if let Some(blocked) = &mut trip.blocked
                    && blocked.looks(now)
                {
                    blocked.looked_at = Some(now);
                    blocked.tried.clear();
                }
            }
            Unblock::LookOn(tried) => {
                if tried.is_some() {
                    self.bot_vehicles.laid_out = Some(now);
                }
                if let Some(blocked) = &mut trip.blocked {
                    blocked.tried.extend(tried);
                }
            }
            Unblock::GiveUp => return Ok(Some("blocked")),
            Unblock::BackUp {
                metres,
                for_the_other,
            } => {
                let mut row = trip.receipt("backs_up", now);
                row["metres"] = json!(rounded(metres));
                row["waits"] = waits;
                self.record(row, wall)?;
                let other = self.faces(trip.vehicle.index, trip.waits_for);
                trip.drive.back_up(metres);
                if let Some(blocked) = &mut trip.blocked {
                    blocked.backed_up = true;
                    blocked.looked_at = None;
                    blocked.tried.clear();
                    if for_the_other {
                        blocked.since = now;
                    }
                    if let Some(other) = other {
                        blocked.room_for = Some((other, None));
                    }
                }
            }
            Unblock::OtherRoad(route, drive) => {
                let mut row = trip.receipt("other_road", now);
                row["next_route"] = json!(route.name);
                row["waits"] = waits;
                self.record(row, wall)?;
                self.bot_vehicles.laid_out = Some(now);
                let there = trip.middle();
                trip.route = route;
                trip.drive = *drive;
                trip.gates = Default::default();
                if let Some(blocked) = &mut trip.blocked {
                    blocked.left_road_at.get_or_insert(there);
                    blocked.looked_at = Some(now);
                    blocked.tried.clear();
                }
            }
        }
        Ok(None)
    }

    /// See whether something that isn't being cleared away holds the trip, and
    /// since when.
    fn note_blockage(&self, trip: &mut Trip, now: Duration) {
        let along = trip.drive.along();
        let passed = trip.blocked.as_ref().is_some_and(|blocked| {
            let [x, z] = trip.middle();
            match blocked.left_road_at {
                Some([then_x, then_z]) => (x - then_x).hypot(z - then_z) > ON_THE_ROAD_M,
                None if trip.backs_out => along < blocked.along - PASSED_M,
                None => along > blocked.along + PASSED_M,
            }
        });
        if trip
            .stood_for
            .is_some_and(|(apc, _)| self.is_past(trip, apc))
        {
            trip.stood_for = None;
        }
        let waits = trip.waits_for.filter(|_| trip.stands());
        if let Some(Wait::Vehicle(ahead)) = waits
            && trip.stood_for.is_none_or(|(apc, _)| apc != ahead)
            && self.is_to_leave(trip.vehicle.index, ahead)
        {
            trip.stood_for = Some((ahead, now));
        }
        let opens = self.is_being_opened(trip.vehicle.index, waits);
        if passed || opens {
            trip.blocked = None;
        }
        let held = matches!(
            waits,
            Some(Wait::Road(_) | Wait::Vehicle(_) | Wait::Delivery)
        );
        if held && !opens {
            trip.blocked.get_or_insert(Blocked {
                since: now,
                along,
                left_road_at: None,
                backed_up: false,
                looked_at: None,
                tried: Vec::new(),
                room_for: None,
            });
        }
        if trip.stands()
            && let Some(blocked) = &mut trip.blocked
            && let Some((_, until @ None)) = &mut blocked.room_for
        {
            *until = Some(now + MAKES_ROOM_FOR);
        }
    }

    /// Whether the vehicle of `trip` has the other one behind it, or that is
    /// destroyed. The next one with its number is another one. One it still waits
    /// for, or backs up for, can be behind it beyond a bend of its road.
    fn is_past(&self, trip: &Trip, other: u16) -> bool {
        let held = trip.blocked.is_some() || trip.waits_for == Some(Wait::Vehicle(other));
        let runtime = self.ground_runtime.as_ref();
        let other = runtime.and_then(|all| self.current(all.get(other)?.key));
        let Some((own, other)) = self.current(trip.vehicle).zip(other) else {
            return true;
        };
        let (facing, ..) = angles(own.pose.rotation.map(f64::from));
        let (sin, cos) = facing.sin_cos();
        let [x, z] = [
            other.pose.position.x - own.pose.position.x,
            other.pose.position.z - own.pose.position.z,
        ]
        .map(f64::from);
        !held && x * sin + z * cos < 0.
    }

    pub(super) fn unblock(&self, trip: &Trip, now: Duration) -> Unblock {
        let (index, waits) = (trip.vehicle.index, trip.waits_for);
        let blocked = trip.blocked.as_ref();
        let Some(blocked) = blocked.filter(|_| trip.drive.speed() == 0.) else {
            return Unblock::Wait;
        };
        let waited = now.saturating_sub(blocked.since);
        if trip.drive.backs() {
            // It should be going back, and doesn't get anywhere.
            let boarding = matches!(waits, Some(Wait::Boarding(_)));
            return if waited >= GIVES_UP_AFTER && !boarding {
                Unblock::GiveUp
            } else {
                Unblock::Wait
            };
        }
        // Without a wait it has just backed up.
        let held = matches!(waits, None | Some(Wait::Road(_) | Wait::Vehicle(_)));
        // Creeping after an APC that gives way bit by bit is no getting on.
        let patience = self.patience(trip.route.goal, waits);
        let in_all = match trip.stood_for {
            Some((_, since)) if patience == WAITS_FOR_ASIDE => now.saturating_sub(since),
            _ => waited,
        };
        if in_all >= patience && (held || waits == Some(Wait::Delivery)) {
            return Unblock::GiveUp;
        }
        if !held || trip.makes_room(now).is_some() || !blocked.looks(now) {
            return Unblock::Wait;
        }
        // An APC can't get aside through it. It stands clear of that afterwards.
        if let Some(Wait::Vehicle(apc)) = waits
            && let Some(metres) = self.back_out(trip, apc)
        {
            let metres = self.free_behind(trip, metres);
            if metres >= LEAST_BACK_M {
                return Unblock::BackUp {
                    metres,
                    for_the_other: true,
                };
            }
        }
        let faces = self.faces(index, waits).is_some();
        if waited >= GOES_ROUND_AFTER
            && let Some(road) = self.other_road(trip, &blocked.tried)
        {
            // Laying one out takes milliseconds.
            if self.bot_vehicles.laid_out == Some(now) {
                return Unblock::LookOn(None);
            }
            return match self.way_round(index, road) {
                Some(drive) => Unblock::OtherRoad(road.clone(), Box::new(drive)),
                None => Unblock::LookOn(Some(road.alternative)),
            };
        }
        if faces || waited >= GOES_ROUND_AFTER && !blocked.backed_up {
            let metres = self.free_behind(trip, BACKS_UP_M);
            if metres >= LEAST_BACK_M {
                return Unblock::BackUp {
                    metres,
                    for_the_other: faces,
                };
            }
        }
        Unblock::Wait
    }

    /// How long it is blocked before it is given up.
    fn patience(&self, goal: Goal, waits: Option<Wait>) -> Duration {
        let Some(Wait::Vehicle(ahead)) = waits else {
            return GIVES_UP_AFTER;
        };
        // It may stand for teammates on its way, but isn't blocked.
        let pulls_out = |trip: &Trip| trip.blocked.is_none();
        if matches!(goal, Goal::Delivery(_)) && self.drives_aside(ahead).is_some_and(pulls_out) {
            return WAITS_FOR_ASIDE;
        }
        let crew = self.bot_vehicles.crews.get(&ahead);
        let moves = crew.is_some_and(|crew| {
            let has_driver = crew.places.iter().any(|place| place.crew.is_some());
            crew.goal == Goal::Aside && has_driver
        });
        if moves {
            GIVES_UP_AT_LAST
        } else {
            GIVES_UP_AFTER
        }
    }

    /// The vehicle this one is to make room for: that waits for this one, as
    /// this one does for it, and has the lower number.
    fn faces(&self, vehicle: u16, waits: Option<Wait>) -> Option<u16> {
        let Some(Wait::Vehicle(other)) = waits else {
            return None;
        };
        let waits_too = self.bot_vehicles.trips.get(&other)?;
        let facing = waits_too.stands() && waits_too.waits_for == Some(Wait::Vehicle(vehicle));
        (facing && other < vehicle).then_some(other)
    }

    /// Whether what a vehicle waits for is an obstacle a job breaks, or a
    /// vehicle that waits for one.
    pub(super) fn is_being_opened(&self, vehicle: u16, waits: Option<Wait>) -> bool {
        let (mut vehicle, mut waits) = (vehicle, waits);
        for _ in 0..LONGEST_QUEUE {
            match waits {
                Some(Wait::Road(objective)) => {
                    let jobs = &self.bot_registry.director.breach.jobs;
                    return jobs.breaks(vehicle, objective);
                }
                Some(Wait::Vehicle(ahead)) => {
                    let Vehicles { trips, crews, .. } = &self.bot_vehicles;
                    waits = match trips.get(&ahead) {
                        Some(trip) => trip.waits_for,
                        None => crews.get(&ahead).and_then(|crew| crew.closed_by),
                    };
                    vehicle = ahead;
                }
                _ => return false,
            }
        }
        false
    }

    /// The first other road to the same goal that passes a standing trip and on
    /// which nothing is closed, leaving out those already `tried`.
    fn other_road(&self, trip: &Trip, tried: &[u8]) -> Option<&Arc<Route>> {
        let index = trip.vehicle.index;
        let mut roads = self.vehicle_routes.as_ref()?.to(index, trip.route.goal);
        roads.find(|road| {
            let other = road.alternative != trip.route.alternative;
            other && !tried.contains(&road.alternative) && {
                let place = self.place_on(index, road);
                place.is_some_and(|place| {
                    place.off <= ON_THE_ROAD_M && self.closed_by(index, road, &place).is_none()
                })
            }
        })
    }

    /// The drive down a road from where the vehicle stands, if nothing is in the
    /// way onto it.
    fn way_round(&self, vehicle: u16, road: &Arc<Route>) -> Option<Drive> {
        let place = self.place_on(vehicle, road)?;
        let (_, drive) = self.plan_road(vehicle, road).ok()?;
        let clear = self.is_way_clear(&drive, road, &place);
        (clear.is_ok() && self.is_free(vehicle, &drive)).then_some(drive)
    }

    /// How far a trip can go back on the road it came on, so that it stays
    /// clear of everything behind it; at most `metres`.
    pub(super) fn free_behind(&self, trip: &Trip, metres: f64) -> f64 {
        let (index, drive) = (trip.vehicle.index, &trip.drive);
        let here = drive.along();
        let metres = metres.min(drive.room_behind());
        let half_length = trip.route.half_extents[1];
        let looks = ((metres + KEEPS_BEHIND_M) / LOOK_BEHIND_M).ceil() as usize;
        let free = (0..looks)
            .map(|look| [look, look + 1].map(|n| here - n as f64 * LOOK_BEHIND_M))
            .take_while(|&[from, to]| {
                let (near, far) = (drive.outline(from), drive.outline(to));
                let (floor, height) = road::span(trip, [from, to]);
                let mut met = self
                    .people_in_the_way(index, near, far, floor, height)
                    .into_iter();
                let place = drive.track().at(to - half_length);
                !met.any(|person| person.teammate)
                    && self.vehicle_at(index, &far, place[1]).is_none()
                    && !self.level().structure_behind(&near, &far, place[1])
            })
            .count();
        let free = free as f64 * LOOK_BEHIND_M;
        (free - KEEPS_BEHIND_M).clamp(0., metres.max(0.))
    }

    // ---- Before it sets off ----------------------------------------------

    /// Why the bots of a standing vehicle should get out of it, if they should:
    /// its road has been closed for too long by something nobody clears away.
    pub(super) fn is_stuck(
        &self,
        crew: &mut VehicleCrew,
        may_drive: bool,
        now: Duration,
    ) -> Option<&'static str> {
        let index = crew.vehicle.index;
        let holds = may_drive
            && self.bot_driver(index).is_some()
            && crew.closed_by.is_some()
            && !self.bot_vehicles.drives(index)
            && !self.is_being_opened(index, crew.closed_by);
        if !holds {
            crew.stuck_since = None;
            return None;
        }
        let since = *crew.stuck_since.get_or_insert(now);
        let reason = match crew.closed_by {
            Some(OFF_THE_ROAD) => "off_the_road",
            _ => "blocked",
        };
        let patience = match crew.closed_by {
            // Nothing about that changes while it stands there.
            Some(OFF_THE_ROAD) if self.no_way_back(index, crew.goal).is_some() => Duration::ZERO,
            Some(Wait::Vehicle(ahead)) if crew.squad.is_some() && self.is_driven(ahead) => {
                apcs::QUEUES_FOR
            }
            closed_by => self.patience(crew.goal, closed_by),
        };
        (now.saturating_sub(since) >= patience).then_some(reason)
    }

    /// The road a standing vehicle takes to its goal now, after the main one has
    /// been closed for as long as it has `waited`. That is the main road when it
    /// is open, and after a while another that is. A vehicle farther down the
    /// main road, which nobody drives off it, doesn't hold it here for ever: it
    /// goes as far as it can. It also sets off if it stands in the way of an APC
    /// that is to be driven aside, to back out of that.
    pub(super) fn next_road(
        &self,
        vehicle: u16,
        goal: Goal,
        waited: Duration,
    ) -> Option<Arc<Route>> {
        let mut roads = self.roads_to(vehicle, goal).into_iter();
        let main = roads.next()?;
        let closed_by = self.hindrance(vehicle, main);
        if closed_by.is_none() {
            return Some(main.clone());
        }
        let patience = if self.is_being_opened(vehicle, closed_by) {
            OTHER_ROAD_AFTER
        } else {
            GOES_ROUND_AFTER
        };
        if waited < patience {
            return None;
        }
        if let Some(other) = roads.find(|road| self.hindrance(vehicle, road).is_none()) {
            return Some(other.clone());
        }
        // What holds one that has to go back stands right behind it.
        let far = || {
            if self.way_out(vehicle, main).is_some() {
                return None;
            }
            let place = self.place_on(vehicle, main)?;
            let near = self.vehicle_near(vehicle, main, &place);
            let near = near.or_else(|| self.held_right_ahead(vehicle, main));
            Some(near.is_none_or(|near| self.stands_in_way_aside(vehicle, main, &place, near)))
        };
        let parked = matches!(closed_by, Some(Wait::Vehicle(_)));
        (parked && waited >= GIVES_UP_AFTER && far() == Some(true)).then(|| main.clone())
    }

    // ---- Left ------------------------------------------------------------

    /// Bots leave a vehicle for a while: its crew gets out as soon as it stands.
    pub(super) fn give_up(
        &mut self,
        vehicle: Key,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let row = json!({"op":"bot_vehicle_crew","event":"gives_up",
            "timestamp_ms":now.as_millis() as u64,"vehicle_index":vehicle.index,
            "generation":vehicle.generation,"reason":reason,
            "for_ms":LEFT_FOR.as_millis() as u64});
        self.record(row, wall)?;
        let driven_m = self
            .current(vehicle)
            .map_or(0., |current| current.driven_m());
        let left = Left {
            driven_m,
            vehicle,
            until: now + LEFT_FOR,
            reason,
            taken_at: None,
        };
        self.bot_vehicles.left.insert(vehicle.index, left);
        if let Some(crew) = self.bot_vehicles.crews.get_mut(&vehicle.index) {
            crew.wanted = false;
        }
        Ok(())
    }

    /// Whether bots still leave a vehicle they gave up. Once the time is over
    /// they come back as soon as they could get it on, and at once when it has
    /// moved with a player at the wheel, driven or not, or was driven and is back.
    pub(super) fn is_left(&mut self, vehicle: Key, goal: Goal, now: Duration) -> bool {
        let Some(left) = self.bot_vehicles.left.get(&vehicle.index) else {
            return false;
        };
        let moved = left.taken_at.zip(self.current(vehicle));
        let moved = moved.is_some_and(|(before, current)| {
            apart(before, current.pose.position) >= MOVED_M || current.driven_since(left.driven_m)
        });
        if !moved && (now < left.until || !self.could_get_on(vehicle, goal)) {
            return true;
        }
        self.bot_vehicles.left.remove(&vehicle.index);
        false
    }

    fn could_get_on(&self, vehicle: Key, goal: Goal) -> bool {
        let roads = self.roads_to(vehicle.index, goal).into_iter();
        let open = |(n, road): (usize, &Arc<Route>)| match self.hindrance(vehicle.index, road) {
            None => true,
            // Only the main road's obstacles are broken.
            Some(Wait::Road(objective)) if n == 0 => self.may_be_opened(road, objective),
            // So are only the APCs on it moved.
            Some(Wait::Vehicle(ahead)) if n == 0 => {
                let ahead = self.ground_runtime.as_ref().and_then(|all| all.get(ahead));
                ahead.is_some_and(|apc| self.could_be_moved(vehicle.index, apc.key))
            }
            Some(_) => false,
        };
        !self.has_tipped_over(vehicle) && roads.enumerate().any(open)
    }

    /// Whether a vehicle leans too far to be driven.
    pub(super) fn has_tipped_over(&self, vehicle: Key) -> bool {
        let current = self.current(vehicle);
        current.is_some_and(|current| is_on_its_side(current.pose.rotation))
    }

    /// What was noted of vehicles that are gone doesn't count for the ones that
    /// come in their place: a new one has the same number and generation.
    pub(super) fn forget_lost_vehicles(&mut self) {
        let mut notes = std::mem::take(&mut self.bot_vehicles.left);
        notes.retain(|_, left| self.current(left.vehicle).is_some());
        self.bot_vehicles.left = notes;
        let mut offers = std::mem::take(&mut self.bot_vehicles.offers);
        offers.retain(|&index, &mut (generation, _)| {
            self.current(Key { index, generation }).is_some()
        });
        self.bot_vehicles.offers = offers;
        let mut moved = std::mem::take(&mut self.bot_vehicles.moved);
        moved.retain(|vehicle| self.current(*vehicle).is_some());
        self.bot_vehicles.moved = moved;
        let mut turns = std::mem::take(&mut self.bot_vehicles.turns);
        turns.retain(|vehicle, _| self.ground_vehicle_is_operational(*vehicle));
        self.bot_vehicles.turns = turns;
    }
}

impl Blocked {
    /// Whether it is time to look for a way out again.
    fn looks(&self, now: Duration) -> bool {
        let last = self.looked_at;
        last.is_none_or(|at| now.saturating_sub(at) >= LOOKS_ROUND_EVERY)
    }
}

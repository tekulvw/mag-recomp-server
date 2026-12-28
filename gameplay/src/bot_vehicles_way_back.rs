//! The way of a vehicle that stands beside a road onto it.
//!
//! The prepared line itself has been checked against the map; the ground beside
//! it has not. So where a vehicle has to come over to its road from farther than
//! [`ON_ITS_ROAD_M`], its body is moved along the way it would take, and the
//! ground, the walls and the structures there are looked at.
//!
//! It comes over by a metre in five. Where something is in that way, it stands and
//! no farther off than 12 m, steeper ways are looked at too, one after the other:
//! by a metre in three and in two. The first clear one is taken. If another
//! vehicle stands on the way by a metre in five, it waits for that. It doesn't
//! for one on a steeper way: then the next steeper one is looked at, and after
//! that places farther back. Only if there is none either does it wait for that
//! vehicle.
//!
//! That takes milliseconds. So only one question looks: where a vehicle that
//! stands, with no player at the wheel, can go now. Whoever sorts or measures
//! roads takes what is known. And one road is looked at in a tick, for
//! [`PLACES_A_TICK`] places of the body at most.
use super::{
    back_first::{Back, Search},
    blocked::FREE_AHEAD_M,
    crews::*,
    *,
};
use crate::{bot_structure_collision::objective_of, vehicle_routes::Need};
use std::{
    cell::{Cell, RefCell},
    hash::{DefaultHasher, Hash, Hasher},
};

/// A vehicle this near to its road is on it, as those parked at its start are.
pub(super) const ON_ITS_ROAD_M: f64 = 3.;
/// The most a corner of the body moves between two looks.
const LOOK_EVERY_M: f64 = 1.;
/// The ground may rise or fall by so much for each metre a corner moves, and by
/// so much more from one look to the next.
const STEEPEST: f64 = 0.6;
const LEDGE_M: f64 = 0.3;
/// The work one way may take, as the collision world counts it.
const WAY_WORK: usize = 4_000_000;
/// So many places of the body on one way are looked at in a tick, and fewer in
/// the one in which the drive is worked out: that takes as long as the rest.
const PLACES_A_TICK: usize = 48;
const PLACES_AT_FIRST: usize = 16;
/// A way onto a line this near to it is no other than the line.
pub(super) const ON_THE_LINE_M: f64 = 0.5;

/// Where a vehicle stands on a road.
#[derive(Clone)]
pub(super) struct Place {
    pub track: Arc<Track>,
    /// How far along, and how far off.
    pub from: f64,
    pub off: f64,
    pub pose: Pose,
}

/// A road of a vehicle: that, its goal and its alternative.
type Which = (u16, Goal, u8);

/// What is known of the ways of vehicles onto their roads. They stand for
/// minutes, so it is kept for as long as they do.
#[derive(Default)]
pub(super) struct Ways {
    known: RefCell<BTreeMap<Which, Way>>,
    /// The roads somebody has asked for, and how far the look at each is.
    asked: RefCell<BTreeMap<Which, Option<Look>>>,
    /// How often it was looked in this tick, and when that began.
    looks: Cell<u32>,
    now: Cell<Duration>,
    pub(super) parts: RefCell<Parts>,
    /// Whether each vehicle stands beside all of its roads, and where that is.
    pub(super) beside: RefCell<BTreeMap<u16, (Pose, bool)>>,
    /// The place each vehicle was last recorded to have no way back from.
    pub(super) told: BTreeMap<u16, NoWay>,
}

/// A place without a way back, and when that was recorded for each goal.
pub(super) struct NoWay {
    pub(super) vehicle: Key,
    pub(super) from: Pose,
    pub(super) told: BTreeMap<Goal, Duration>,
}

/// Where two roads of a vehicle part, for `way_out`: how far along each, by
/// vehicle, alternative to the bunker line, and goal and alternative of the other.
type Parts = BTreeMap<(u16, u8, Goal, u8), Option<[f64; 2]>>;

impl Ways {
    pub(super) fn next_tick(&self, now: Duration) {
        self.now.set(now);
        self.looks.set(0);
    }

    #[cfg(test)]
    pub(super) fn looks(&self) -> u32 {
        self.looks.get()
    }

    /// Whether a way has been looked at in this tick.
    pub(super) fn has_looked(&self) -> bool {
        self.looks.get() > 0
    }

    fn count(&self) {
        self.looks.set(self.looks.get() + 1);
    }
}

pub(super) struct Way {
    pub(super) from: Pose,
    /// How far off the road it could have been.
    reach: f64,
    /// The structures and closed gates when it was last seen whether they
    /// matter.
    structures: (u64, u32),
    pub(super) closed: Vec<Need>,
    tried: Tried,
    /// The ground of all ways that were tried.
    seen: Seen,
    pub(super) back: Back,
}

/// The ways forward that have been looked at.
#[derive(Default)]
struct Tried {
    /// The drives on those with nothing in the way but maybe other vehicles, the
    /// least steep one first.
    clear: Vec<Drive>,
    /// Whether that is the first way, so that no other is tried.
    first: bool,
    /// What is in the last one.
    refused: Option<Refusal>,
    /// Whether something that is built or falls can make a difference.
    may_end: bool,
    /// The steeper ones that are left to try.
    run_ins: &'static [f64],
}

/// A look at a way that goes on in the next tick.
struct Look {
    from: Pose,
    structures: (u64, u32),
    closed: Vec<Need>,
    place: Place,
    tried: Tried,
    /// The one that is looked at.
    drive: Option<Drive>,
    so_far: SoFar,
    /// What was known of places farther back.
    back: Back,
}

/// How far along a way the body has been moved.
#[derive(Default)]
pub(super) struct SoFar {
    /// Whether a tick has gone into it already.
    begun: bool,
    late: bool,
    places: usize,
    /// The ground under it at the last one.
    near: Option<[[f64; 3]; 6]>,
    pub(super) seen: Seen,
}

/// The ground plan that was looked at, and what was built there. Nothing that
/// changes elsewhere matters.
#[derive(Clone, Copy)]
pub(super) struct Seen {
    min: [f64; 2],
    max: [f64; 2],
    pub(super) built: u64,
}

impl Default for Seen {
    fn default() -> Self {
        Self {
            min: [f64::INFINITY; 2],
            max: [f64::NEG_INFINITY; 2],
            built: 0,
        }
    }
}

impl SoFar {
    /// How many places it may have in this tick.
    pub(super) fn places_now(&mut self) -> usize {
        if std::mem::replace(&mut self.begun, true) {
            PLACES_A_TICK
        } else {
            PLACES_AT_FIRST
        }
    }
}

impl Seen {
    pub(super) fn corners(&self) -> [[f64; 2]; 2] {
        [self.min, self.max]
    }

    pub(super) fn add(&mut self, points: impl IntoIterator<Item = [f64; 2]>) {
        for point in points {
            for (axis, at) in point.into_iter().enumerate() {
                self.min[axis] = self.min[axis].min(at);
                self.max[axis] = self.max[axis].max(at);
            }
        }
    }
}

/// Why a vehicle has no way onto a road from where it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    TooFar,
    FacesAway,
    /// The road ends before it would be on it.
    EndsTooSoon,
    /// None there, or too steep.
    Ground,
    Map,
    Structure,
    Vehicle,
}

impl Refusal {
    fn of_start(reason: &str) -> Self {
        match reason {
            "vehicle_faces_away_from_route" => Self::FacesAway,
            "vehicle_joins_route_too_late" => Self::EndsTooSoon,
            _ => Self::TooFar,
        }
    }

    /// Whether something that is built or falls can make a difference.
    pub(super) fn may_end(self) -> bool {
        matches!(self, Self::Ground | Self::Structure | Self::Vehicle)
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::TooFar => "too_far",
            Self::FacesAway => "faces_away",
            Self::EndsTooSoon => "road_ends_too_soon",
            Self::Ground => "ground",
            Self::Map => "map",
            Self::Structure => "structure",
            Self::Vehicle => "vehicle",
        }
    }
}

impl<W: Write> Engine<W> {
    /// Whether bots drive on a vehicle that stands beside its road, where a
    /// player has left it: if it is within [`NEAR_THE_ROAD_M`] of the road and
    /// the way back is known to be clear. One under way turns onto another road
    /// from [`ON_THE_ROAD_M`] at most.
    /// The road's own closed gates don't count on it: they are what closes the
    /// road, and the vehicle waits for them where it is.
    /// One without such a way may have one after it has backed up: see `back_first`.
    /// Without this rule only a player can finish such a delivery; this function
    /// then returns `false`.
    pub(super) fn drives_on_from_beside(&self, vehicle: u16, road: &Arc<Route>) -> bool {
        self.known_way(vehicle, road, |way| self.refusal(vehicle, road, way)) == Some(Ok(()))
    }

    /// What is in the way forward now: in the last one that was tried.
    pub(super) fn refusal(&self, vehicle: u16, road: &Route, way: &Way) -> Result<(), Refusal> {
        match self.free_way(vehicle, road, &way.tried) {
            Some(_) => Ok(()),
            None => Err(way.tried.refused.unwrap_or(Refusal::Vehicle)),
        }
    }

    /// The first clear way on which no vehicle stands now. A steeper one is none
    /// if it would have to wait for a vehicle on the road ahead.
    fn free_way<'a>(&self, vehicle: u16, road: &Route, tried: &'a Tried) -> Option<&'a Drive> {
        let mut clear = tried.clear.iter();
        let free = clear.find(|drive| self.is_free(vehicle, drive))?;
        let held = || {
            let place = self.place_on(vehicle, road);
            place.is_some_and(|place| self.waits_for_vehicle(vehicle, road, &place).is_some())
        };
        (tried.first || !held()).then_some(free)
    }

    /// The vehicle that alone holds this one where it stands beside a road: on its
    /// steeper ways, or on the road ahead of them. None as long as a place farther
    /// back may do.
    pub(super) fn held_beside(&self, vehicle: u16, road: &Arc<Route>) -> Option<u16> {
        let held = self.known_way(vehicle, road, |way| {
            let drive = way.tried.clear.first()?;
            if way.back.is_looked_for() || self.goes_forward(vehicle, road, way) {
                return None;
            }
            let ahead = || {
                let place = self.place_on(vehicle, road)?;
                self.waits_for_vehicle(vehicle, road, &place)
            };
            self.vehicle_on(vehicle, drive).or_else(ahead)
        });
        held.flatten()
            .filter(|_| self.straight_back(vehicle, road).is_none())
    }

    /// The same if it stands on the first metres of the way itself.
    pub(super) fn held_right_ahead(&self, vehicle: u16, road: &Arc<Route>) -> Option<u16> {
        let held = self.held_beside(vehicle, road)?;
        let on_it = |way: &Way| self.vehicle_on(vehicle, way.tried.clear.first()?);
        let on_it = self.known_way(vehicle, road, on_it).flatten();
        on_it.filter(|other| *other == held)
    }

    /// Whether a vehicle goes forward from where it is, now or once another one
    /// is out of its way.
    pub(super) fn goes_forward(&self, vehicle: u16, road: &Route, way: &Way) -> bool {
        way.tried.first || self.free_way(vehicle, road, &way.tried).is_some()
    }

    /// How far off a road a vehicle can be to get onto it.
    pub(super) fn reach(&self, vehicle: u16) -> f64 {
        if self.bot_vehicles.trips.contains_key(&vehicle) {
            ON_THE_ROAD_M
        } else {
            NEAR_THE_ROAD_M
        }
    }

    /// What is known of the way of a vehicle onto a road from where it is.
    pub(super) fn known_way<R>(
        &self,
        vehicle: u16,
        road: &Route,
        read: impl FnOnce(&Way) -> R,
    ) -> Option<R> {
        let pose = self.ground_runtime.as_ref()?.get(vehicle)?.pose;
        let ways = self.bot_vehicles.ways.known.borrow();
        let way = ways.get(&(vehicle, road.goal, road.alternative))?;
        ((way.from, way.reach) == (pose, self.reach(vehicle))).then(|| read(way))
    }

    /// Whether somebody has asked for the way onto this road, and nothing is known
    /// of it yet.
    pub(super) fn is_asked_for(&self, vehicle: u16, road: &Arc<Route>) -> bool {
        let which = (vehicle, road.goal, road.alternative);
        self.bot_vehicles.ways.asked.borrow().contains_key(&which)
            && self.known_way(vehicle, road, |_| ()).is_none()
    }

    /// Whether it is still open which of its roads a vehicle can get onto.
    pub(super) fn is_looked_at(&self, vehicle: u16) -> bool {
        let mut roads = self.vehicle_routes.iter().flat_map(|all| all.of(vehicle));
        roads.any(|road| {
            let searches = |way: &Way| matches!(way.back, Back::Looking(_));
            self.is_asked_for(vehicle, road)
                || self.known_way(vehicle, road, searches) == Some(true)
        })
    }

    /// Whether it may be looked where a vehicle can go: it stands, and no player
    /// has the wheel.
    fn may_look(&self, vehicle: u16) -> bool {
        let runtime = self.ground_runtime.as_ref();
        let Some(key) = runtime.and_then(|all| Some(all.get(vehicle)?.key)) else {
            return false;
        };
        !self.bot_vehicles.trips.contains_key(&vehicle)
            && self.stands(key, self.bot_vehicles.ways.now.get())
            && !self.player_has_wheel(vehicle)
    }

    /// See to it that the way of a vehicle onto a road from beside it becomes
    /// known: at once, or in the next ticks if something has been looked at in
    /// this one. One under way that is to turn onto another road can't wait: its
    /// way is looked at anew wherever it gets to.
    pub(super) fn look_at_way(&self, vehicle: u16, road: &Arc<Route>) {
        let Some(place) = self.place_on(vehicle, road) else {
            return;
        };
        let under_way = self.bot_vehicles.trips.contains_key(&vehicle);
        let turned = Drive::faces_away(&place.track, body(road), place.pose, place.from);
        let comes_over = !turned && place.off > ON_ITS_ROAD_M;
        let may_back = self.may_back_first(vehicle, road);
        let which = (vehicle, road.goal, road.alternative);
        let ways = &self.bot_vehicles.ways;
        if place.off > self.reach(vehicle) || !(comes_over || may_back) {
            ways.asked.borrow_mut().remove(&which);
            return;
        }
        let known = self.known_way(vehicle, road, |_| ()).is_some();
        if !under_way && !self.may_look(vehicle) {
            if !known {
                ways.asked.borrow_mut().entry(which).or_default();
            }
            return;
        }
        if known
            && !self.has_changed(which, road)
            && (under_way || !self.tries_on(which, road, &place))
        {
            ways.asked.borrow_mut().remove(&which);
            return;
        }
        if under_way {
            if !(known && ways.has_looked()) {
                self.look_further(which, road, place, true);
            }
            return;
        }
        ways.asked.borrow_mut().entry(which).or_default();
        if !ways.has_looked() {
            self.look_further(which, road, place, false);
        }
    }

    /// Whether there are steeper ways to look at, because vehicles stand on those
    /// that are clear. After the last one a place farther back is looked for.
    fn tries_on(&self, which: Which, road: &Route, place: &Place) -> bool {
        let ways = &self.bot_vehicles.ways;
        let mut known = ways.known.borrow_mut();
        // This is asked again while the look goes on.
        let Some(way) = known.get_mut(&which) else {
            return false;
        };
        if self.goes_forward(which.0, road, way) {
            return false;
        }
        if way.tried.run_ins.is_empty() {
            self.look_farther_back(which.0, road, way);
            return false;
        }
        let way = known.remove(&which).unwrap();
        let look = Look {
            from: way.from,
            structures: way.structures,
            closed: way.closed,
            place: place.clone(),
            tried: way.tried,
            drive: None,
            so_far: SoFar {
                seen: way.seen,
                ..SoFar::default()
            },
            back: way.back,
        };
        ways.asked.borrow_mut().insert(which, Some(look));
        true
    }

    /// Begin to look for a place farther back, if that hasn't been done.
    fn look_farther_back(&self, vehicle: u16, road: &Route, way: &mut Way) {
        if matches!(way.back, Back::NotAsked) && self.may_back_first(vehicle, road) {
            way.back = Back::Looking(Search::from_place(1));
        }
    }

    /// Whether something was built or has fallen, or a gate has opened, that can
    /// make a difference to the known way forward. For the way back it is noted.
    fn has_changed(&self, which: Which, road: &Route) -> bool {
        let structures = self.structures_now();
        let closed = self.closed_needs(road);
        let mut ways = self.bot_vehicles.ways.known.borrow_mut();
        let Some(way) = ways.get_mut(&which) else {
            return true;
        };
        if way.structures == structures && way.closed == closed {
            return false;
        }
        let may_end = way.tried.may_end || !way.tried.clear.is_empty();
        if may_end && !self.is_as_seen(&way.seen, &closed) {
            return true;
        }
        way.back = self.back_after_a_change(std::mem::take(&mut way.back), &closed);
        (way.structures, way.closed) = (structures, closed);
        false
    }

    fn structures_now(&self) -> (u64, u32) {
        self.level().structures.map_or((0, 0), |all| all.key())
    }

    /// What is built on this ground, and whether it counts for the road.
    pub(super) fn built_on(&self, seen: &Seen, closed: &[Need]) -> u64 {
        let counts = its_gates_are_open(closed);
        let mut hasher = DefaultHasher::new();
        for one in self
            .level()
            .structures
            .iter()
            .flat_map(|all| all.obstacles())
        {
            let near = |(n, axis): (usize, usize)| {
                one.min[axis] <= seen.max[n] && seen.min[n] <= one.max[axis]
            };
            if [(0, 0), (1, 2)].into_iter().all(near) {
                (one.identity(), counts(&one.label)).hash(&mut hasher);
            }
        }
        hasher.finish()
    }

    pub(super) fn is_as_seen(&self, seen: &Seen, closed: &[Need]) -> bool {
        self.built_on(seen, closed) == seen.built
    }

    /// Look on at one road from where its vehicle is, for one tick or to the end.
    /// To the end only the first way is looked at.
    fn look_further(&self, which: Which, road: &Arc<Route>, place: Place, to_end: bool) {
        let ways = &self.bot_vehicles.ways;
        let from = place.pose;
        let (structures, closed) = (self.structures_now(), self.closed_needs(road));
        let begun = ways.asked.borrow_mut().remove(&which).flatten();
        let begun =
            begun.filter(|look| look.from == from && self.is_as_seen(&look.so_far.seen, &closed));
        let mut look = match begun {
            Some(look) => Look {
                structures,
                closed,
                ..look
            },
            None => {
                let run_ins = Drive::run_ins(place.off);
                Look {
                    from,
                    structures,
                    closed,
                    place,
                    tried: Tried {
                        run_ins: if to_end { &run_ins[..1] } else { run_ins },
                        ..Tried::default()
                    },
                    drive: None,
                    so_far: SoFar::default(),
                    back: Back::NotAsked,
                }
            }
        };
        let planned = match look.drive.take() {
            Some(drive) => Ok(drive),
            None => self.next_way(which.0, road, &mut look),
        };
        let drive = match planned {
            Ok(drive) => drive,
            // This takes no time, and it is the same for the others.
            Err(why) => {
                (look.tried.refused, look.tried.run_ins) = (Some(why), &[]);
                return self.now_known(which, road, look);
            }
        };
        ways.count();
        let counts = its_gates_are_open(&look.closed);
        let so_far = &mut look.so_far;
        let now = so_far.places_now();
        let most = if to_end { usize::MAX } else { now };
        let over = self.move_along(&drive, road, &look.place, counts, so_far, most);
        so_far.seen.built = self.built_on(&so_far.seen, &look.closed);
        let tried = &mut look.tried;
        match over {
            Ok(false) => {
                look.drive = Some(drive);
                ways.asked.borrow_mut().insert(which, Some(look));
                return;
            }
            Ok(true) => {
                tried.first = drive.run_in() == Drive::run_ins(look.place.off)[0];
                tried.refused = None;
                tried.clear.push(drive);
            }
            Err(why) => {
                tried.may_end |= why.may_end();
                tried.refused = Some(why);
                self.forget(which, &drive, &mut look);
            }
        }
        let tried = &look.tried;
        let goes = tried.first || self.free_way(which.0, road, tried).is_some();
        if goes || tried.run_ins.is_empty() {
            return self.now_known(which, road, look);
        }
        // What is built on this one counts for the next too.
        look.so_far = SoFar {
            seen: look.so_far.seen,
            ..SoFar::default()
        };
        ways.asked.borrow_mut().insert(which, Some(look));
    }

    /// Forget that a way was clear on which something has been found. Without
    /// another clear one nothing is known until the look is over.
    fn forget(&self, which: Which, refused: &Drive, look: &mut Look) {
        let mut known = self.bot_vehicles.ways.known.borrow_mut();
        let Some(way) = known.get_mut(&which) else {
            return;
        };
        let clear = &mut way.tried.clear;
        let before = clear.len();
        clear.retain(|drive| drive.run_in() != refused.run_in());
        if clear.is_empty() && before > 0 {
            let way = known.remove(&which).unwrap();
            if (way.from, way.reach) == (look.from, self.reach(which.0)) {
                look.back = way.back;
            }
        }
    }

    /// The drive on the next way that is to be tried. One that would be on the
    /// road only after its end is none.
    fn next_way(&self, vehicle: u16, road: &Route, look: &mut Look) -> Result<Drive, Refusal> {
        let mut refused = Refusal::EndsTooSoon;
        while refused == Refusal::EndsTooSoon
            && let Some((run_in, steeper)) = look.tried.run_ins.split_first()
        {
            look.tried.run_ins = steeper;
            let track = look.place.track.clone();
            match self.plan_along(vehicle, road, track, Some(*run_in)) {
                Ok((_, drive)) => return Ok(drive),
                Err(why) => refused = Refusal::of_start(why),
            }
        }
        Err(refused)
    }

    /// How steeply a vehicle comes over to a road from where it is, if such a way
    /// is known to be clear: the first without a vehicle on it, if there is one.
    pub(super) fn clear_run_in(&self, vehicle: u16, road: &Route) -> Option<f64> {
        let run_in = |way: &Way| {
            let free = self.free_way(vehicle, road, &way.tried);
            free.or(way.tried.clear.first()).map(Drive::run_in)
        };
        self.known_way(vehicle, road, run_in).flatten()
    }

    fn now_known(&self, which: Which, road: &Route, look: Look) {
        let reach = self.reach(which.0);
        let mut ways = self.bot_vehicles.ways.known.borrow_mut();
        let known = ways.remove(&which);
        let known = known.filter(|way| (way.from, way.reach) == (look.from, reach));
        let back = known.map_or(look.back, |way| way.back);
        let mut way = Way {
            from: look.from,
            reach,
            structures: look.structures,
            back: self.back_after_a_change(back, &look.closed),
            closed: look.closed,
            tried: look.tried,
            seen: look.so_far.seen,
        };
        if !self.goes_forward(which.0, road, &way) {
            self.look_farther_back(which.0, road, &mut way);
        }
        ways.insert(which, way);
    }

    /// Look on for one vehicle, if nothing has been looked at in this tick: at a
    /// road somebody has asked for, or else at a place farther back.
    pub(super) fn look_on(&self) {
        let ways = &self.bot_vehicles.ways;
        let asked: Vec<_> = ways.asked.borrow().keys().copied().collect();
        for which in asked {
            // Whoever asked for one that drives asks again when it stands.
            let road = self.road(which).filter(|_| self.may_look(which.0));
            match road {
                Some(_) if ways.has_looked() => {}
                Some(road) => self.look_at_way(which.0, road),
                None => {
                    ways.asked.borrow_mut().remove(&which);
                }
            }
        }
        if ways.has_looked() {
            return;
        }
        let searched = ways.known.borrow().iter().find_map(|(&which, way)| {
            (way.back.is_looked_for() && self.may_look(which.0)).then_some(which)
        });
        let Some(which) = searched else {
            return;
        };
        let runtime = self.ground_runtime.as_ref();
        let pose = runtime.and_then(|all| Some(all.get(which.0)?.pose));
        if let Some(way) = ways.known.borrow_mut().get_mut(&which) {
            match self.road(which).filter(|_| pose == Some(way.from)) {
                Some(road) => {
                    self.look_behind(road, way);
                    ways.count();
                }
                None => way.back = Back::NotAsked,
            }
        }
    }

    fn road(&self, (vehicle, goal, alternative): Which) -> Option<&Arc<Route>> {
        let mut roads = self.vehicle_routes.as_ref()?.to(vehicle, goal);
        roads.find(|road| road.alternative == alternative)
    }

    pub(super) fn place_on(&self, vehicle: u16, road: &Route) -> Option<Place> {
        self.place_along(vehicle, self.track(road).ok()?)
    }

    pub(super) fn place_along(&self, vehicle: u16, track: Arc<Track>) -> Option<Place> {
        let pose = self.ground_runtime.as_ref()?.get(vehicle)?.pose;
        let (from, off) = track.nearest(ground_under(pose));
        Some(Place {
            track,
            from,
            off,
            pose,
        })
    }

    /// Whether no vehicle stands on the first metres of a drive.
    pub(super) fn is_free(&self, vehicle: u16, drive: &Drive) -> bool {
        self.vehicle_on(vehicle, drive).is_none()
    }

    fn vehicle_on(&self, vehicle: u16, drive: &Drive) -> Option<u16> {
        let from = drive.along();
        let far = from + FREE_AHEAD_M;
        let outline = |s: f64| (drive.outline(s), drive.track().at(s)[1]);
        let across = self.vehicle_across(vehicle, outline, [from, far]);
        across.map(|(_, which)| which)
    }

    /// Whether ground carries the body and nothing solid is in its way until it
    /// has come over to the road, and nothing placed for [`FREE_AHEAD_M`].
    pub(super) fn is_way_clear(
        &self,
        drive: &Drive,
        road: &Route,
        place: &Place,
    ) -> Result<(), Refusal> {
        if place.off <= ON_THE_LINE_M {
            return self.nothing_placed_ahead(drive, road, |_| true, &mut { WAY_WORK });
        }
        let mut so_far = SoFar::default();
        self.move_along(drive, road, place, |_| true, &mut so_far, usize::MAX)?;
        Ok(())
    }

    fn nothing_placed_ahead(
        &self,
        drive: &Drive,
        road: &Route,
        counts: impl Fn(&str) -> bool,
        work: &mut usize,
    ) -> Result<(), Refusal> {
        let from = drive.along();
        let ahead = [from, from + FREE_AHEAD_M];
        let half_length = road.half_extents[1];
        let level = self.level();
        let structure = level.structure_ahead(drive, half_length, ahead, counts, work);
        matches!(structure, Ok(None))
            .then_some(())
            .ok_or(Refusal::Structure)
    }

    /// Look at all that on the way over, from where the last look has ended, for
    /// so many places of the body at most. Returns whether that was the rest of
    /// it. Only structures whose label `counts` are looked at.
    pub(super) fn move_along(
        &self,
        drive: &Drive,
        road: &Route,
        place: &Place,
        counts: impl Fn(&str) -> bool,
        so_far: &mut SoFar,
        most: usize,
    ) -> Result<bool, Refusal> {
        let (level, mut work) = (self.level(), WAY_WORK);
        if so_far.near.is_none() && !so_far.late {
            let ahead = (0..=FREE_AHEAD_M as usize).map(|s| drive.along() + s as f64);
            so_far.seen.add(ahead.flat_map(|s| drive.outline(s)));
            self.nothing_placed_ahead(drive, road, &counts, &mut work)?;
        }
        let floor = ground_under(place.pose)[1];
        let points = |[left, right, rear_right, rear_left]: road::Outline| {
            let middle = |a: [f64; 2], b: [f64; 2]| [(a[0] + b[0]) / 2., (a[1] + b[1]) / 2.];
            let front = middle(left, right);
            let centre = middle(left, rear_right);
            [left, front, right, rear_right, rear_left, centre]
        };
        let mut stand = |at: [f64; 2], y: f64| {
            let ground = level.ground([at[0], y, at[1]], &counts, &mut work);
            Some([at[0], ground.ok()??, at[1]])
        };
        let mut left = most;
        // A nose that is off comes round somewhere between these two.
        loop {
            let begun = so_far.places;
            for look in drive.way_over(so_far.late, LOOK_EVERY_M).skip(begun) {
                if left == 0 {
                    return Ok(false);
                }
                left -= 1;
                let at = look.map(points).ok_or(Refusal::FacesAway)?;
                so_far.seen.add(at);
                so_far.places += 1;
                let Some(near) = so_far.near else {
                    let first = all(at.map(|at| stand(at, floor)));
                    so_far.near = Some(first.ok_or(Refusal::Ground)?);
                    continue;
                };
                let next = std::array::from_fn(|n| stand(at[n], near[n][1]));
                let far = all(next).ok_or(Refusal::Ground)?;
                if near.iter().zip(&far).any(|(a, b)| is_steep(*a, *b)) {
                    return Err(Refusal::Ground);
                }
                // What each point passes, and what is inside the body.
                let [left, front, right, rear_right, rear_left, centre] = far;
                let passed = near.into_iter().zip(far);
                let inside = [
                    (left, right),
                    (rear_left, rear_right),
                    (front, centre),
                    (left, rear_right),
                    (right, rear_left),
                ];
                for (a, b) in passed.chain(inside) {
                    level.is_open(a, b, &counts)?;
                }
                so_far.near = Some(far);
            }
            if so_far.late {
                return Ok(true);
            }
            (so_far.late, so_far.places, so_far.near) = (true, 0, None);
        }
    }
}

/// Whether the ground rises or falls too much between two points.
pub(super) fn is_steep(a: [f64; 3], b: [f64; 3]) -> bool {
    let way = (a[0] - b[0]).hypot(a[2] - b[2]);
    (a[1] - b[1]).abs() > STEEPEST * way + LEDGE_M
}

/// Which structures count for a road on which this is closed: all but those of
/// its own needs.
pub(super) fn its_gates_are_open(closed: &[Need]) -> impl Fn(&str) -> bool + '_ {
    |label| {
        let its = objective_of(label);
        !closed.iter().any(|need| Some(need.objective) == its)
    }
}

impl road::Level<'_> {
    /// Whether nothing solid is between two points on the ground, or what is.
    pub(super) fn is_open(
        &self,
        from: [f64; 3],
        to: [f64; 3],
        counts: impl Fn(&str) -> bool,
    ) -> Result<(), Refusal> {
        match self.met(from, to, counts).as_deref() {
            None => Ok(()),
            Some(road::MAP) => Err(Refusal::Map),
            Some(_) => Err(Refusal::Structure),
        }
    }
}

pub(super) fn all<T: Copy, const N: usize>(of: [Option<T>; N]) -> Option<[T; N]> {
    let first = of[0]?;
    let mut found = [first; N];
    for (to, from) in found.iter_mut().zip(of) {
        *to = from?;
    }
    Some(found)
}

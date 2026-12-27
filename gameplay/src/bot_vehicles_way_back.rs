//! The way of a vehicle that stands beside a road onto it.
//!
//! The prepared line itself has been checked against the map; the ground beside
//! it has not. So where a vehicle has to come over to its road from farther than
//! [`ON_ITS_ROAD_M`], its body is moved along the way it would take, and the
//! ground, the walls and the structures there are looked at.
use super::{back_first::Back, blocked::FREE_AHEAD_M, crews::*, *};
use crate::{bot_structure_collision::objective_of, vehicle_routes::Need};
use std::cell::{Cell, RefCell};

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
/// A way onto a line this near to it is no other than the line.
pub(super) const ON_THE_LINE_M: f64 = 0.5;

/// Where a vehicle stands on a road.
pub(super) struct Place {
    pub track: Arc<Track>,
    /// How far along, and how far off.
    pub from: f64,
    pub off: f64,
    pub pose: Pose,
}

/// The ways looked at, by vehicle, goal and alternative: from where, with which
/// structures standing, and the drive if the way is clear. It takes milliseconds
/// to look at one, and vehicles stand for minutes. When a structure falls, all of
/// them are looked at again, one in each tick.
#[derive(Default)]
pub(super) struct Ways {
    known: RefCell<BTreeMap<(u16, Goal, u8), Way>>,
    looked: Cell<bool>,
    pub(super) parts: RefCell<Parts>,
    /// Whether each vehicle stands beside all of its roads, and where that is.
    pub(super) beside: RefCell<BTreeMap<u16, (Pose, bool)>>,
    /// The place each vehicle was last recorded to have no way back from.
    pub(super) told: BTreeMap<u16, (Key, Pose)>,
}

/// Where two roads of a vehicle part, for `way_out`: how far along each, by
/// vehicle, alternative to the bunker line, and goal and alternative of the other.
type Parts = BTreeMap<(u16, u8, Goal, u8), Option<[f64; 2]>>;

impl Ways {
    pub(super) fn next_tick(&self) {
        self.looked.set(false);
    }

    /// Whether a way has been looked at in this tick.
    pub(super) fn has_looked(&self) -> bool {
        self.looked.get()
    }
}

pub(super) struct Way {
    pub(super) from: Pose,
    /// How far off the road it could have been.
    reach: f64,
    structures: (u64, u32),
    pub(super) closed: Vec<Need>,
    drive: Result<Drive, Refusal>,
    pub(super) back: Back,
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
    /// Whether bots drive on a vehicle that stands beside its road, where only a
    /// player can have left it: if it is within [`NEAR_THE_ROAD_M`] of the road and
    /// the way back is clear. One under way turns onto another road from
    /// [`ON_THE_ROAD_M`] at most: its way is looked at anew wherever it gets to.
    /// The road's own closed gates don't count on it: they are what closes the
    /// road, and the vehicle waits for them where it is.
    /// One without such a way may have one after it has backed up: see `back_first`.
    /// Without this rule only a player can finish such a delivery; this function
    /// then returns `false`.
    pub(super) fn drives_on_from_beside(&self, vehicle: u16, road: &Arc<Route>) -> bool {
        self.way_onto(vehicle, road, |way| self.refusal(vehicle, way)) == Ok(Ok(()))
    }

    /// What is in the way forward now.
    pub(super) fn refusal(&self, vehicle: u16, way: &Way) -> Result<(), Refusal> {
        let drive = way.drive.as_ref().map_err(|refusal| *refusal)?;
        let free = self.is_free(vehicle, drive);
        free.then_some(()).ok_or(Refusal::Vehicle)
    }

    /// What is known of the way of a vehicle onto a road, looked at now if it
    /// isn't.
    pub(super) fn way_onto<R>(
        &self,
        vehicle: u16,
        road: &Arc<Route>,
        read: impl FnOnce(&mut Way) -> R,
    ) -> Result<R, Refusal> {
        let place = self.place_on(vehicle, road).ok_or(Refusal::TooFar)?;
        let reach = if self.bot_vehicles.trips.contains_key(&vehicle) {
            ON_THE_ROAD_M
        } else {
            NEAR_THE_ROAD_M
        };
        if place.off > reach {
            return Err(Refusal::TooFar);
        }
        let structures = self.level().structures.map_or((0, 0), |all| all.key());
        let closed = self.closed_needs(road);
        let Ways { known, looked, .. } = &self.bot_vehicles.ways;
        let mut ways = known.borrow_mut();
        let which = (vehicle, road.goal, road.alternative);
        let known = ways.get(&which);
        let from_here = |way: &Way| (way.from, way.reach) == (place.pose, reach);
        if known.is_none_or(|way| {
            let changed = way.structures != structures || way.closed != closed;
            !from_here(way) || changed && !looked.get()
        }) {
            let plan = self.plan_road(vehicle, road);
            // One that is refused outright takes no time.
            looked.set(looked.get() || plan.is_ok());
            let drive = plan.map_err(Refusal::of_start).and_then(|(_, drive)| {
                let counts = its_gates_are_open(&closed);
                self.is_way_clear(&drive, road, &place, counts)?;
                Ok(drive)
            });
            let known = ways.remove(&which).filter(from_here);
            let way = Way {
                from: place.pose,
                reach,
                structures,
                closed,
                drive,
                back: known.map_or(Back::NotAsked, |way| way.back.after_a_change()),
            };
            ways.insert(which, way);
        }
        let way = ways.get_mut(&which).ok_or(Refusal::TooFar)?;
        Ok(read(way))
    }

    /// Look on for one vehicle that needs a place farther back, if nothing has
    /// been looked at in this tick.
    pub(super) fn look_for_places_behind(&self) {
        let Ways { known, looked, .. } = &self.bot_vehicles.ways;
        if looked.get() {
            return;
        }
        let mut known = known.borrow_mut();
        let mut ways = known.iter_mut();
        let Some((&(vehicle, goal, alternative), way)) =
            ways.find(|(_, way)| way.back.is_looked_for())
        else {
            return;
        };
        let mut roads = self
            .vehicle_routes
            .iter()
            .flat_map(|all| all.to(vehicle, goal));
        let road = roads.find(|road| road.alternative == alternative);
        let runtime = self.ground_runtime.as_ref();
        let pose = runtime.and_then(|all| Some(all.get(vehicle)?.pose));
        let Some(road) = road.filter(|_| pose == Some(way.from)) else {
            way.back = Back::NotAsked;
            return;
        };
        looked.set(self.look_behind(road, way));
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
        let from = drive.along();
        let far = from + FREE_AHEAD_M;
        let outline = |s: f64| (drive.outline(s), drive.track().at(s)[1]);
        self.vehicle_across(vehicle, outline, [from, far]).is_none()
    }

    /// Whether ground carries the body and nothing solid is in its way until it
    /// has come over to the road, and nothing placed for [`FREE_AHEAD_M`]. Only
    /// structures whose label `counts` are looked at.
    pub(super) fn is_way_clear(
        &self,
        drive: &Drive,
        road: &Route,
        place: &Place,
        counts: impl Fn(&str) -> bool,
    ) -> Result<(), Refusal> {
        if place.off <= ON_THE_LINE_M {
            return self.nothing_placed_ahead(drive, road, &counts, &mut { WAY_WORK });
        }
        self.is_way_over_clear(drive, road, place, counts)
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

    /// The same for one on the line too, whose nose may be off it.
    pub(super) fn is_way_over_clear(
        &self,
        drive: &Drive,
        road: &Route,
        place: &Place,
        counts: impl Fn(&str) -> bool,
    ) -> Result<(), Refusal> {
        let (level, mut work) = (self.level(), WAY_WORK);
        self.nothing_placed_ahead(drive, road, &counts, &mut work)?;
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
        // A nose that is off comes round somewhere between these two.
        for late in [false, true] {
            let mut looks = drive.way_over(late, LOOK_EVERY_M);
            let first = looks.next().flatten().ok_or(Refusal::FacesAway)?;
            let near = points(first).map(|at| stand(at, floor));
            let mut near = all(near).ok_or(Refusal::Ground)?;
            for look in looks {
                let at = look.map(points).ok_or(Refusal::FacesAway)?;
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
                near = far;
            }
        }
        Ok(())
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

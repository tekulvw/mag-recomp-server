//! The way of a vehicle that stands beside a road onto it.
//!
//! The prepared line itself has been checked against the map; the ground beside
//! it has not. So where a vehicle has to come over to its road from farther than
//! [`ON_ITS_ROAD_M`], its body is moved along the way it would take, and the
//! ground, the walls and the structures there are looked at.
use super::{blocked::FREE_AHEAD_M, crews::*, *};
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

struct Way {
    from: Pose,
    /// How far off the road it could have been.
    reach: f64,
    structures: (u64, u32),
    closed: Vec<Need>,
    drive: Option<Drive>,
}

impl<W: Write> Engine<W> {
    /// Whether bots drive on a vehicle that stands beside its road, where only a
    /// player can have left it: if it is within [`NEAR_THE_ROAD_M`] of the road and
    /// the way back is clear. One under way turns onto another road from
    /// [`ON_THE_ROAD_M`] at most: its way is looked at anew wherever it gets to.
    /// The road's own closed gates don't count on it: they are what closes the
    /// road, and the vehicle waits for them where it is.
    /// Without this rule only a player can finish such a delivery; this function
    /// then returns `false`.
    pub(super) fn drives_on_from_beside(&self, vehicle: u16, road: &Arc<Route>) -> bool {
        let Some(place) = self.place_on(vehicle, road) else {
            return false;
        };
        let reach = if self.bot_vehicles.trips.contains_key(&vehicle) {
            ON_THE_ROAD_M
        } else {
            NEAR_THE_ROAD_M
        };
        if place.off > reach {
            return false;
        }
        let structures = self.level().structures.map_or((0, 0), |all| all.key());
        let closed = self.closed_needs(road);
        let Ways { known, looked, .. } = &self.bot_vehicles.ways;
        let mut ways = known.borrow_mut();
        let which = (vehicle, road.goal, road.alternative);
        let known = ways.get(&which);
        if known.is_none_or(|way| {
            let changed = way.structures != structures || way.closed != closed;
            (way.from, way.reach) != (place.pose, reach) || changed && !looked.get()
        }) {
            let counts = |label: &str| {
                let its = objective_of(label);
                !closed.iter().any(|need| Some(need.objective) == its)
            };
            let plan = self.plan_road(vehicle, road);
            // One that is refused outright takes no time.
            looked.set(looked.get() || plan.is_ok());
            let drive = plan.ok().map(|(_, drive)| drive);
            let clear = |drive: &Drive| self.is_way_clear(drive, road, &place, counts);
            let drive = drive.filter(clear);
            let way = Way {
                from: place.pose,
                reach,
                structures,
                closed,
                drive,
            };
            ways.insert(which, way);
        }
        let way = &ways[&which];
        way.drive
            .as_ref()
            .is_some_and(|drive| self.is_free(vehicle, drive))
    }

    pub(super) fn place_on(&self, vehicle: u16, road: &Route) -> Option<Place> {
        let track = self.track(road).ok()?;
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
    ) -> bool {
        let (level, mut work) = (self.level(), WAY_WORK);
        let half_length = road.half_extents[1];
        let from = drive.along();
        let ahead = [from, from + FREE_AHEAD_M];
        let structure = level.structure_ahead(drive, half_length, ahead, &counts, &mut work);
        if !matches!(structure, Ok(None)) {
            return false;
        }
        if place.off <= ON_THE_LINE_M {
            return true;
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
        // A nose that is off comes round between as soon and as late as it can.
        [false, true].into_iter().all(|late| {
            let mut looks = drive.way_over(late, LOOK_EVERY_M);
            let Some(first) = looks.next().flatten() else {
                return false;
            };
            let Some(mut near) = all(points(first).map(|at| stand(at, floor))) else {
                return false;
            };
            for look in looks {
                let Some(at) = look.map(points) else {
                    return false;
                };
                let next = std::array::from_fn(|n| stand(at[n], near[n][1]));
                let Some(far) = all(next) else {
                    return false;
                };
                let steep = near.iter().zip(&far).any(|(a, b)| {
                    let way = (a[0] - b[0]).hypot(a[2] - b[2]);
                    (a[1] - b[1]).abs() > STEEPEST * way + LEDGE_M
                });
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
                let hits = |(a, b)| level.hits(a, b, &counts);
                if steep || passed.chain(inside).any(hits) {
                    return false;
                }
                near = far;
            }
            true
        })
    }
}

fn all<T: Copy, const N: usize>(of: [Option<T>; N]) -> Option<[T; N]> {
    let first = of[0]?;
    let mut found = [first; N];
    for (to, from) in found.iter_mut().zip(of) {
        *to = from?;
    }
    Some(found)
}

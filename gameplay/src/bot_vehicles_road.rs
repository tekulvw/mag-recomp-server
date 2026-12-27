//! What a vehicle's rays and outline meet on its road: the ground under its
//! wheels, closed gates, placed structures, teammates and other vehicles.
//!
//! Places on the road are given as [`Drive::along`] counts them: the middle of
//! the body where its front touches. The front itself is half a length farther.
use super::*;
use crate::{
    bot_structure_collision::{StructureObstacles, objective_of},
    collision::CollisionWorld,
    vehicle_contacts::InTheWay,
    vehicle_routes::Need,
};

pub(crate) type Outline = [[f64; 2]; 4];

/// How far apart the outlines are that it looks between, and how far one look
/// for people goes: a road hardly bends in that.
pub(super) const LOOK_EVERY_M: f64 = 1.0;
const PEOPLE_EVERY_M: f64 = 3.0;
/// The rays from the front go this high over the road.
pub(super) const HEIGHTS_M: [f64; 2] = [0.5, 1.5];
/// Where ground is looked for, above and below the height of the line.
const GROUND_ABOVE_M: f64 = 1.5;
const GROUND_BELOW_M: f64 = 2.5;
/// The upper edge of the body over the road, for the people it meets.
pub(super) const BODY_HEIGHT_M: f64 = 2.5;
/// The strip along the front that must be free of teammates, also of those the
/// body touches already. One it touches anywhere else doesn't hold it.
const FRONT_STRIP_M: f64 = 0.5;
/// Vehicles farther up or down than this are on another level.
pub(super) const LEVEL_M: f64 = 3.0;

/// A creeping body stays this far from the middle of a teammate, whose own body
/// ends 0.4 m from there.
const KEEPS_OFF_M: f64 = 0.5;
/// So far ahead, and in such steps, it looks how far it can creep.
const CREEPS_BY_M: f64 = 0.1;
const CREEPS_LOOKS: usize = 20;
/// Small, because each tick measures anew.
const ROUNDING_M: f64 = 0.0005;

/// A vehicle at full speed stands within this.
const BRAKES_WITHIN_M: f64 = 11.;

/// A look that couldn't be finished. What is there is unknown.
pub(super) const NOT_LOOKED: &str = "vehicle_look_out_of_work";

/// What [`Level::crossed`] calls the map.
pub(super) const MAP: &str = "map";

/// The map and the structures that stand on it now.
#[derive(Clone, Copy)]
pub(super) struct Level<'a> {
    pub map: Option<&'a CollisionWorld>,
    pub structures: Option<&'a StructureObstacles>,
}

/// The pairs of places between `from` and `to` one look goes from and to. They
/// lie on a fixed grid, so that a stop stays where it is as the vehicle nears it.
pub(super) fn looks(from: f64, to: f64, every: f64) -> impl Iterator<Item = (f64, f64)> {
    let mut at = from;
    std::iter::from_fn(move || {
        let here = at;
        at = ((here / every + 1e-6).floor() + 1.) * every;
        (here < to).then_some((here, at))
    })
}

fn front_points(drive: &Drive, half_length: f64, s: f64) -> [[f64; 3]; 6] {
    let [left, right, ..] = drive.outline(s);
    let floor = drive.track().at(s + half_length)[1];
    let middle = [(left[0] + right[0]) / 2., (left[1] + right[1]) / 2.];
    let across = [left, middle, right];
    std::array::from_fn(|i| {
        let [x, z] = across[i % 3];
        [x, floor + HEIGHTS_M[i / 3], z]
    })
}

impl Level<'_> {
    /// The highest ground at a point, near its height.
    pub fn ground(
        &self,
        [x, y, z]: [f64; 3],
        counts: impl Fn(&str) -> bool,
        work: &mut usize,
    ) -> Result<Option<f64>, &'static str> {
        let (start, end) = ([x, y + GROUND_ABOVE_M, z], [x, y - GROUND_BELOW_M, z]);
        let map = match self.map {
            Some(map) => map
                .raycast_segment_bounded(start, end, work)
                .map_err(|_| NOT_LOOKED)?
                .nearest
                .map(|hit| hit.position[1]),
            None => None,
        };
        let placed = match self.structures {
            Some(structures) => structures
                .raycast_among(start, end, work, counts)
                .map_err(|_| NOT_LOOKED)?
                .map(|((_, hit, _), _)| hit[1]),
            None => None,
        };
        Ok(map.into_iter().chain(placed).reduce(f64::max))
    }

    /// What a line meets and where: the map, a structure that `counts`, or both.
    pub fn crossed(
        &self,
        start: [f64; 3],
        end: [f64; 3],
        counts: impl Fn(&str) -> bool,
    ) -> Vec<(String, [f64; 3])> {
        let map = self.map.and_then(|map| {
            let mut work = GATE_WORK;
            let hit = map.raycast_segment_bounded(start, end, &mut work).ok()?;
            hit.nearest.map(|hit| (MAP.to_owned(), hit.position))
        });
        let placed = self.structures.and_then(|structures| {
            let mut work = GATE_WORK;
            let hit = structures.raycast_among(start, end, &mut work, counts);
            hit.ok()?.map(|((_, at, _), label)| (label.to_owned(), at))
        });
        map.into_iter().chain(placed).collect()
    }

    /// The first place from `from` to `to` where the front meets a structure
    /// that `counts`, and the structure's label.
    pub fn structure_ahead(
        &self,
        drive: &Drive,
        half_length: f64,
        [from, to]: [f64; 2],
        counts: impl Fn(&str) -> bool,
        work: &mut usize,
    ) -> Result<Option<(f64, &str)>, &'static str> {
        let Some(structures) = self.structures else {
            return Ok(None);
        };
        let end = drive.track().length() - half_length;
        let mut near = front_points(drive, half_length, from);
        for (here, next) in looks(from, to.min(end), LOOK_EVERY_M) {
            let next = next.min(end);
            let far = front_points(drive, half_length, next);
            let both = || near.iter().chain(&far);
            let min = std::array::from_fn(|i| both().map(|p| p[i]).fold(f64::INFINITY, f64::min));
            let max =
                std::array::from_fn(|i| both().map(|p| p[i]).fold(f64::NEG_INFINITY, f64::max));
            if structures.any_near(min, max) {
                let mut first: Option<(f64, &str)> = None;
                for (start, end) in near.iter().zip(far).filter(|(start, end)| *start != end) {
                    let hit = structures
                        .raycast_among(*start, end, work, &counts)
                        .map_err(|_| NOT_LOOKED)?;
                    if let Some(((part, ..), label)) = hit
                        && first.is_none_or(|(least, _)| part < least)
                    {
                        first = Some((part, label));
                    }
                }
                if let Some((part, label)) = first {
                    return Ok(Some((here + (next - here) * part, label)));
                }
            }
            near = far;
        }
        Ok(None)
    }

    /// The map or a structure between two points on the ground, at the heights
    /// where the front meets things. Only structures that `counts`.
    pub fn met(
        &self,
        from: [f64; 3],
        to: [f64; 3],
        counts: impl Fn(&str) -> bool,
    ) -> Option<String> {
        HEIGHTS_M.iter().find_map(|height| {
            let [start, end] = [from, to].map(|[x, y, z]| [x, y + height, z]);
            let met = (start != end).then(|| self.crossed(start, end, &counts));
            met?.into_iter().next().map(|(what, _)| what)
        })
    }

    /// Whether the rear meets a structure on its way back from one outline to the
    /// next, over ground of this height.
    pub fn structure_behind(&self, from: &Outline, to: &Outline, floor: f64) -> bool {
        let Some(structures) = self.structures else {
            return false;
        };
        let rear = |[.., right, left]: &Outline| {
            [*left, middle(left, right), *right].map(|[x, z]| [x, floor, z])
        };
        rear(from).into_iter().zip(rear(to)).any(|(from, to)| {
            HEIGHTS_M.iter().any(|height| {
                let [start, end] = [from, to].map(|[x, y, z]| [x, y + height, z]);
                let hit = structures.raycast_among(start, end, &mut { GATE_WORK }, |_| true);
                start != end && !matches!(hit, Ok(None))
            })
        })
    }

    /// The last place from `from` to `to` before nothing carries the front.
    fn gap_ahead(
        &self,
        drive: &Drive,
        half_length: f64,
        [from, to]: [f64; 2],
        work: &mut usize,
    ) -> Result<Option<f64>, &'static str> {
        for (here, next) in looks(from, to, LOOK_EVERY_M) {
            let front = drive.track().at(next + half_length);
            if self.ground(front, |_| true, work)?.is_none() {
                return Ok(Some(here));
            }
        }
        Ok(None)
    }
}

/// Where the closed gates of a road are. Finding them takes a look along the
/// whole road, so it is done again only when a structure or a need changes.
#[derive(Debug, Default)]
pub(super) struct Gates {
    seen: Option<((u64, u32), Vec<Need>)>,
    /// By place, nearest first.
    ahead: Vec<(f64, u16)>,
    /// A closed one nothing on the road shows the place of.
    nowhere: Option<u16>,
}

impl Gates {
    /// `closed` are the needs that don't hold now.
    pub fn look(&mut self, level: Level, drive: &Drive, half_length: f64, closed: Vec<Need>) {
        let key = level.structures.map_or((0, 0), StructureObstacles::key);
        if self
            .seen
            .as_ref()
            .is_some_and(|(seen, needs)| *needs == closed && (*seen == key || needs.is_empty()))
        {
            return;
        }
        self.ahead.clear();
        self.nowhere = None;
        for need in &closed {
            let find = |part: [f64; 2]| {
                let mut work = GATE_WORK;
                if need.destroyed {
                    let its = |label: &str| objective_of(label) == Some(need.objective);
                    level
                        .structure_ahead(drive, half_length, part, its, &mut work)
                        .map(|found| found.map(|(place, _)| place))
                } else {
                    level.gap_ahead(drive, half_length, part, &mut work)
                }
            };
            let (here, end) = (drive.along(), drive.track().length() - half_length);
            match find([here, end]) {
                Ok(Some(place)) => self.ahead.push((place, need.objective)),
                // Behind the vehicle it holds nobody up any more.
                Ok(None) if matches!(find([0., here]), Ok(Some(_))) => {}
                _ => self.nowhere = Some(need.objective),
            }
        }
        self.ahead.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.seen = Some((key, closed));
    }

    /// The nearest closed one the front hasn't passed.
    pub fn nearest(&self, along: f64) -> Option<(f64, u16)> {
        self.ahead
            .iter()
            .copied()
            .find(|(place, _)| *place >= along)
    }

    pub fn nowhere(&self) -> Option<u16> {
        self.nowhere
    }
}

/// Where the vehicle is and how far it must look.
fn reach(drive: &Drive) -> [f64; 2] {
    let here = drive.along();
    [here, here + drive.stopping_distance() + LOOKS_BEYOND_M]
}

/// The lowest place under a body at any of these places on its road, and the
/// height from there to its upper edge: on a slope the front and the rear are
/// not at one height.
pub(super) fn span(trip: &Trip, places: [f64; 2]) -> (f64, f64) {
    let half_length = trip.route.half_extents[1];
    let ends = places.map(|s| [s - half_length, s + half_length]);
    let heights = ends.as_flattened().iter();
    let heights = heights.map(|s| trip.drive.track().at(*s)[1]);
    let (low, high) = heights.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), at| {
        (low.min(at), high.max(at))
    });
    (low, high - low + BODY_HEIGHT_M)
}

/// The outline with `room` on every side.
pub(super) fn widened(outline: Outline, room: f64) -> Outline {
    let middle = [0, 1].map(|axis| (outline[0][axis] + outline[2][axis]) / 2.);
    let unit = |from: [f64; 2], to: [f64; 2]| {
        let way = [to[0] - from[0], to[1] - from[1]];
        way.map(|part| part / way[0].hypot(way[1]))
    };
    let across = unit(outline[1], outline[0]);
    let along = unit(outline[3], outline[0]);
    outline.map(|corner| {
        let off = [corner[0] - middle[0], corner[1] - middle[1]];
        let side = |way: [f64; 2]| (off[0] * way[0] + off[1] * way[1]).signum();
        let (x, z) = (side(across), side(along));
        [0, 1].map(|axis| corner[axis] + room * (x * across[axis] + z * along[axis]))
    })
}

/// The strip along the front of an outline.
fn front_strip([left, right, rear_right, rear_left]: Outline) -> Outline {
    let back = |front: [f64; 2], rear: [f64; 2]| {
        let (x, z) = (rear[0] - front[0], rear[1] - front[1]);
        let part = FRONT_STRIP_M / x.hypot(z).max(FRONT_STRIP_M);
        [front[0] + x * part, front[1] + z * part]
    };
    [left, right, back(right, rear_right), back(left, rear_left)]
}

fn middle(a: &[f64; 2], b: &[f64; 2]) -> [f64; 2] {
    [(a[0] + b[0]) / 2., (a[1] + b[1]) / 2.]
}

/// Whether two outlines have a point in common.
pub(super) fn overlap(a: &Outline, b: &Outline) -> bool {
    let apart = |of: &Outline| {
        (0..4).any(|i| {
            let (from, to) = (of[i], of[(i + 1) % 4]);
            let across = [from[1] - to[1], to[0] - from[0]];
            let reach = |outline: &Outline| {
                outline
                    .iter()
                    .map(|p| p[0] * across[0] + p[1] * across[1])
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), v| {
                        (low.min(v), high.max(v))
                    })
            };
            let ((a_low, a_high), (b_low, b_high)) = (reach(a), reach(b));
            a_high < b_low || b_high < a_low
        })
    };
    !apart(a) && !apart(b)
}

/// The outline of a body of these half extents in a pose, on the ground plane.
pub(super) fn outline_of(pose: Pose, [half_width, half_length]: [f64; 2]) -> Outline {
    let [x, y, z, w] = pose.rotation.map(f64::from);
    let facing = (2. * (x * z + w * y)).atan2(1. - 2. * (x * x + y * y));
    let (sin, cos) = facing.sin_cos();
    [(1., 1.), (-1., 1.), (-1., -1.), (1., -1.)].map(|(left, front)| {
        let (left, front) = (left * half_width, front * half_length);
        [
            f64::from(pose.position.x) + left * cos + front * sin,
            f64::from(pose.position.z) + front * cos - left * sin,
        ]
    })
}

impl<W: Write> Engine<W> {
    pub(super) fn level(&self) -> Level<'_> {
        let map = self.collision_world.as_ref();
        Level {
            map,
            structures: map.and_then(|map| map.bot_structures()),
        }
    }

    /// The needs of a route that don't hold now. An objective nobody knows
    /// counts as closed.
    pub(crate) fn closed_needs(&self, route: &Route) -> Vec<Need> {
        let open = |need: &Need| {
            let state = self.objective_world.as_ref()?.state(need.objective)?;
            Some(bot_breach::standing(Some(state)) != need.destroyed)
        };
        let needs = route.needs.iter().copied();
        needs.filter(|need| open(need) != Some(true)).collect()
    }

    /// What the vehicle must stop short of within its reach: where its front
    /// must stand (as [`Drive::step`] takes it), and what for. `mate` is
    /// the same for a teammate, as a place of the vehicle's middle.
    pub(super) fn stops_ahead(
        &self,
        trip: &Trip,
        mate: Option<(f64, u16)>,
        work: &mut usize,
    ) -> Result<Option<(f64, Wait)>, &'static str> {
        let (drive, half_length) = (&trip.drive, trip.route.half_extents[1]);
        let [here, reach] = reach(drive);
        let gate = trip.gates.nearest(here);
        let structure = self
            .level()
            .structure_ahead(drive, half_length, [here, reach], |_| true, work)?
            // A bunker or a hulk has no gate to name.
            .map(|(place, label)| (place, objective_of(label).unwrap_or(u16::MAX)));
        let road = gate
            .into_iter()
            .chain(structure)
            .map(|(place, objective)| (place - STANDS_SHORT_M, Wait::Road(objective)));
        let teammate = mate.map(|(place, who)| (place, Wait::Teammate(who)));
        let vehicle = self
            .vehicle_ahead(trip, [here, reach + VEHICLE_SHORT_M - STANDS_SHORT_M])
            .into_iter()
            .chain(self.way_aside_in_reach(trip))
            .map(|(place, which)| (place - VEHICLE_SHORT_M, Wait::Vehicle(which)));
        Ok(road
            .chain(teammate)
            .chain(vehicle)
            .map(|(place, wait)| (place + half_length, wait))
            .min_by(|a, b| a.0.total_cmp(&b.0)))
    }

    /// Where an Escort would get into the way of an APC that leaves its road.
    fn way_aside_in_reach(&self, trip: &Trip) -> Option<(f64, u16)> {
        let Goal::Delivery(_) = trip.route.goal else {
            return None;
        };
        let (drive, track) = (&trip.drive, trip.drive.track());
        let [here, reach] = reach(drive);
        let range = [here, reach + VEHICLE_SHORT_M - STANDS_SHORT_M];
        let body = |s: f64| (drive.outline(s), track.at(s)[1]);
        self.way_aside_ahead(trip.vehicle.index, body, track, range)
    }

    /// The first teammate it would touch within its reach, and the last place
    /// before that.
    pub(super) fn teammate_in_reach(&self, trip: &Trip) -> Option<(f64, u16)> {
        self.teammate_ahead(trip, reach(&trip.drive))
    }

    /// How far it can creep with its body [`KEEPS_OFF_M`] from every teammate,
    /// and no nearer to one who already stands closer than that.
    pub(super) fn creeps_to(&self, trip: &Trip) -> f64 {
        let drive = &trip.drive;
        let here = drive.along();
        let mut looks = vec![(here, drive.outline(here))];
        while looks.len() <= CREEPS_LOOKS {
            let s = here + looks.len() as f64 * CREEPS_BY_M;
            looks.push((s, drive.outline(s)));
        }
        let (floor, height) = span(trip, [here, looks[CREEPS_LOOKS].0]);
        let [near, far] =
            [looks[0].1, looks[CREEPS_LOOKS].1].map(|outline| widened(outline, KEEPS_OFF_M));
        let mut met = self.people_in_the_way(trip.vehicle.index, near, far, floor, height);
        met.retain(|person| person.teammate);
        let clear = |outline: &Outline| {
            met.iter().all(|person| {
                let now = gap(&looks[0].1, person.feet);
                gap(outline, person.feet) >= KEEPS_OFF_M.min(now) - ROUNDING_M
            })
        };
        let last = looks
            .iter()
            .take_while(|(_, outline)| clear(outline))
            .last();
        last.map_or(here, |(s, _)| *s)
    }

    /// The first teammate any part of the body would touch: in a bend its side
    /// comes where the front has not been.
    fn teammate_ahead(&self, trip: &Trip, [from, to]: [f64; 2]) -> Option<(f64, u16)> {
        let drive = &trip.drive;
        let teammates = |near: Outline, far: Outline, (floor, height): (f64, f64)| {
            let met = self.people_in_the_way(trip.vehicle.index, near, far, floor, height);
            met.into_iter().filter(|person| person.teammate)
        };
        let body = drive.outline(from);
        let touched: Vec<_> = teammates(body, body, span(trip, [from, from]))
            .map(|person| person.character)
            .collect();
        looks(from, to, PEOPLE_EVERY_M).find_map(|(here, next)| {
            let next = next.min(to);
            let levels = span(trip, [here, next]);
            let [near, far] = [here, next].map(|s| drive.outline(s));
            let known = |person: &InTheWay| touched.contains(&person.character);
            let new = teammates(near, far, levels).find(|person| !known(person));
            let front = (!touched.is_empty())
                .then(|| teammates(front_strip(near), front_strip(far), levels).find(known));
            new.into_iter()
                .chain(front.flatten())
                .min_by(|a, b| a.ahead_m.total_cmp(&b.ahead_m))
                .map(|person| (here + person.ahead_m.min(next - here), person.character))
        })
    }

    /// The first other vehicle on the road, wrecks included, as far as the body
    /// can go.
    fn vehicle_ahead(&self, trip: &Trip, range: [f64; 2]) -> Option<(f64, u16)> {
        let drive = &trip.drive;
        let outline = |s: f64| (drive.outline(s), drive.track().at(s)[1]);
        self.vehicle_across(trip.vehicle.index, outline, range)
    }

    /// The first vehicle other than `own` that its body would touch between two
    /// places, given by its outline and the height of the ground at each, and the
    /// last place before that. One it touches already is let be: standing helps
    /// neither. One a bot drives counts all the way to where it can stop.
    pub(super) fn vehicle_across(
        &self,
        own: u16,
        body: impl Fn(f64) -> (Outline, f64),
        [from, to]: [f64; 2],
    ) -> Option<(f64, u16)> {
        let (start, height) = body(from);
        let reach = to - from + BRAKES_WITHIN_M;
        let mut others = self.vehicles_around(own, &start, height, reach);
        others.retain(|other| !overlap(&start, &other.outline));
        if others.is_empty() {
            return None;
        }
        looks(from, to, LOOK_EVERY_M).find_map(|(here, next)| {
            let (outline, height) = body(next);
            let mut met = others.iter();
            met.find(|other| other.meets(&outline, height))
                .map(|other| (here, other.vehicle))
        })
    }

    /// A vehicle other than `own` that a body in this place touches.
    pub(super) fn vehicle_at(&self, own: u16, body: &Outline, height: f64) -> Option<u16> {
        let others = self.vehicles_around(own, body, height, 0.);
        let mut met = others.iter();
        met.find(|other| other.meets(body, height))
            .map(|other| other.vehicle)
    }

    /// Where the vehicles are that a body could touch within `reach` metres.
    fn vehicles_around(&self, own: u16, body: &Outline, height: f64, reach: f64) -> Vec<Other> {
        let [x, z] = middle(&body[0], &body[2]);
        let long = (body[0][0] - x).hypot(body[0][1] - z);
        let far = reach + long + UNKNOWN_BODY[0].hypot(UNKNOWN_BODY[1]);
        let vehicles = self.ground_runtime.iter().flat_map(|all| all.vehicles());
        let near = vehicles.filter(|other| {
            let at = other.pose.position;
            let up = f64::from(at.y) - CLEARANCE_M - height;
            other.key.index != own
                && other.body != ground::Body::Inactive
                && (f64::from(at.x) - x).hypot(f64::from(at.z) - z) <= far
                && up.abs() <= LEVEL_M + far / 4.
        });
        near.flat_map(|other| {
            let vehicle = other.key.index;
            let known = self.vehicle_routes.as_ref();
            let extents = known.and_then(|routes| Some(routes.of(vehicle).next()?.half_extents));
            let here = Other {
                vehicle,
                height: f64::from(other.pose.position.y) - CLEARANCE_M,
                outline: outline_of(other.pose, extents.unwrap_or(UNKNOWN_BODY)),
            };
            let trip = self.bot_vehicles.trips.get(&vehicle);
            let trip = trip.filter(|trip| trip.drive.speed() > 0. && !trip.drive.backs());
            let ahead = trip.into_iter().flat_map(move |trip| {
                [0.5, 1.].map(|part| {
                    let s = trip.drive.along() + part * trip.drive.stopping_distance();
                    Other {
                        vehicle,
                        height: trip.drive.track().at(s)[1],
                        outline: trip.drive.outline(s),
                    }
                })
            });
            std::iter::once(here).chain(ahead)
        })
        .collect()
    }
}

/// A vehicle, or where one is about to be.
pub(super) struct Other {
    pub vehicle: u16,
    /// Of the ground under it.
    pub height: f64,
    pub outline: Outline,
}

impl Other {
    pub(super) fn meets(&self, body: &Outline, height: f64) -> bool {
        (self.height - height).abs() <= LEVEL_M && overlap(body, &self.outline)
    }
}

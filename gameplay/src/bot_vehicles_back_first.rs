//! Backing up straight to where there is a way onto the road.
//!
//! A player may leave a vehicle with its nose at something, so that it can't
//! come over to its road from there. Then bots go back first, without turning
//! the wheels, up to [`BACKS_STRAIGHT_M`]: as far as the first place from which
//! the way forward by a metre in five is clear, or which is on the road. Steeper
//! ways are only for where it stands. Each metre more would have to be driven
//! twice, so the nearest such place makes for the shortest way.
//!
//! The ground there has not been checked beforehand. So it is looked at where the
//! rear comes over it, with the walls and the structures, and [`KEEPS_BEHIND_M`]
//! farther. People and other vehicles are looked for when it goes, as for every
//! vehicle that backs up.
//!
//! One place at most is looked at in a tick. Until all have been, the vehicle
//! counts as off its road, but nobody gives it up for that. Only one that stands
//! on none of its own roads goes back like this. Mostly a player has left it
//! there; a bot's vehicle can also stop there when its driver dies on the way
//! from one road to another.
use super::{
    blocked::{KEEPS_BEHIND_M, LOOK_BEHIND_M},
    crews::*,
    way_back::*,
    way_out::WayOut,
    *,
};
use crate::{vehicle_driving::angles, vehicle_routes::Need};

/// It goes back this far at most, looking for a way at each metre.
const BACKS_STRAIGHT_M: usize = 15;

/// The place farther back from which a vehicle can get onto a road.
#[derive(Default)]
pub(super) enum Back {
    /// It can come over from where it stands.
    #[default]
    NotAsked,
    Looking(Box<Search>),
    /// Something may have changed there since: the place counts until the search
    /// that began with it then is over.
    Found(Box<Found>, Option<Box<Search>>),
    Nowhere {
        /// Though it could go back so many metres.
        free: f64,
        /// Whether there may be a place once something else is built there.
        may_end: bool,
        seen: Seen,
    },
}

impl Back {
    pub(super) fn is_looked_for(&self) -> bool {
        matches!(self, Self::Looking(_) | Self::Found(_, Some(_)))
    }
}

pub(super) struct Found {
    out: WayOut,
    /// From there on.
    drive: Drive,
    seen: Seen,
}

/// How far the search for that place is.
pub(super) struct Search {
    /// The ground behind, once it is known.
    strip: Option<Strip>,
    /// The place that is looked at, so many metres back, and how far the look is.
    metres: usize,
    begun: Option<(Place, Drive, SoFar)>,
    may_end: bool,
    seen: Seen,
}

impl Search {
    pub(super) fn from_place(metres: usize) -> Box<Self> {
        Box::new(Self {
            strip: None,
            metres,
            begun: None,
            may_end: false,
            seen: Seen::default(),
        })
    }
}

/// What has come of a look at one place.
enum Looked {
    /// It isn't over.
    On,
    Clear(Box<Found>),
    /// There is no way from this one.
    Not,
    /// There are no more places.
    End(f64),
}

/// The ground straight behind a vehicle.
pub(super) struct Strip {
    /// How far back it can go.
    free: f64,
    /// Where its middle and its rear come, every [`LOOK_BEHIND_M`] from where it
    /// stands.
    middle: Vec<[f64; 3]>,
    rear: Vec<[f64; 3]>,
    /// The ground under its front.
    front: [f64; 3],
    /// Whether it could be longer once something else is built there.
    may_end: bool,
}

impl Strip {
    /// The line it goes back along, to `metres` from where it stands. It is long
    /// enough for the whole body with what it keeps clear.
    fn line(&self, metres: f64) -> Option<Arc<Track>> {
        let far = ((metres + KEEPS_BEHIND_M) / LOOK_BEHIND_M).round() as usize;
        let behind = self.middle.iter().take(far + 1).rev();
        let last = self.rear.get(far.min(self.middle.len() - 1));
        let points = last.into_iter().chain(behind).copied().chain([self.front]);
        let points: Vec<_> = points.collect();
        Some(Arc::new(Track::new(points.into()).ok()?))
    }
}

/// So far to the left and to the back of a pose.
fn behind(pose: Pose, left: f64, back: f64) -> [f64; 2] {
    let (facing, ..) = angles(pose.rotation.map(f64::from));
    let (sin, cos) = facing.sin_cos();
    [
        f64::from(pose.position.x) + left * cos - back * sin,
        f64::from(pose.position.z) - left * sin - back * cos,
    ]
}

impl<W: Write> Engine<W> {
    /// How a vehicle that was left beside its roads gets onto this one by backing
    /// up first, as far as that is known.
    pub(super) fn straight_back(&self, vehicle: u16, road: &Arc<Route>) -> Option<WayOut> {
        if !self.may_back_first(vehicle, road) {
            return None;
        }
        let out = self.known_way(vehicle, road, |way| match &way.back {
            _ if self.goes_forward(vehicle, road, way) => None,
            Back::Found(at, _) => self.is_free(vehicle, &at.drive).then(|| at.out.clone()),
            _ => None,
        });
        out.flatten()
    }

    /// Whether a vehicle would back up first to get onto a road.
    pub(super) fn may_back_first(&self, vehicle: u16, road: &Route) -> bool {
        road.goal != Goal::Aside
            && !self.bot_vehicles.trips.contains_key(&vehicle)
            && self.is_beside_its_roads(vehicle)
    }

    /// Whether a vehicle stands on none of its own roads.
    pub(super) fn is_beside_its_roads(&self, vehicle: u16) -> bool {
        let runtime = self.ground_runtime.as_ref();
        let Some(pose) = runtime.and_then(|all| Some(all.get(vehicle)?.pose)) else {
            return false;
        };
        let mut known = self.bot_vehicles.ways.beside.borrow_mut();
        match known.get(&vehicle) {
            Some((at, beside)) if *at == pose => *beside,
            _ => {
                let mut roads = self.vehicle_routes.iter().flat_map(|all| all.of(vehicle));
                let beside = !roads.any(|road| self.is_on(vehicle, road));
                known.insert(vehicle, (pose, beside));
                beside
            }
        }
    }

    /// What is still known from the same place when something has changed.
    pub(super) fn back_after_a_change(&self, back: Back, closed: &[Need]) -> Back {
        let same = |seen: &Seen| self.is_as_seen(seen, closed);
        match back {
            Back::Found(at, _) if !same(&at.seen) => {
                let again = Search::from_place(at.out.metres as usize);
                Back::Found(at, Some(again))
            }
            Back::Nowhere { may_end, seen, .. } if may_end && !same(&seen) => {
                Back::Looking(Search::from_place(1))
            }
            // The search sees for itself.
            back => back,
        }
    }

    /// Look on at a place behind a vehicle from which it might get onto the road.
    pub(super) fn look_behind(&self, road: &Arc<Route>, way: &mut Way) {
        let (mut search, found) = match std::mem::take(&mut way.back) {
            Back::Looking(search) => (search, None),
            Back::Found(at, Some(search)) => (search, Some(at)),
            other => {
                way.back = other;
                return;
            }
        };
        if search.strip.is_some() && !self.is_as_seen(&search.seen, &way.closed) {
            let first = found.as_ref().map_or(1, |at| at.out.metres as usize);
            search = Search::from_place(first);
        }
        let looked = self.look_at_place_behind(road, way, &mut search);
        search.seen.built = self.built_on(&search.seen, &way.closed);
        way.back = match (looked, found) {
            (Looked::On, Some(at)) => Back::Found(at, Some(search)),
            (Looked::On, None) => Back::Looking(search),
            (Looked::Clear(mut at), _) => {
                at.seen = search.seen;
                Back::Found(at, None)
            }
            (Looked::Not, None) => {
                search.metres += 1;
                Back::Looking(search)
            }
            // Another place may do.
            (_, Some(_)) => {
                search.metres = 1;
                Back::Looking(search)
            }
            (Looked::End(free), None) => Back::Nowhere {
                free,
                may_end: search.may_end,
                seen: search.seen,
            },
        };
    }

    fn look_at_place_behind(&self, road: &Arc<Route>, way: &Way, search: &mut Search) -> Looked {
        let Some(strip) = &search.strip else {
            let strip = self.strip_behind(road, way.from, &mut search.seen);
            search.may_end |= strip.may_end;
            search.strip = Some(strip);
            return Looked::On;
        };
        while search.metres as f64 <= strip.free && search.metres <= BACKS_STRAIGHT_M {
            let metres = search.metres as f64;
            let begun = search.begun.take().or_else(|| {
                let (place, drive) = self.plan_from(road, way.from, strip, metres)?;
                Some((place, drive, SoFar::default()))
            });
            // One that is refused outright takes no time.
            let Some((place, drive, mut so_far)) = begun else {
                search.metres += 1;
                continue;
            };
            let counts = its_gates_are_open(&way.closed);
            let most = so_far.places_now();
            let clear = self.move_along(&drive, road, &place, counts, &mut so_far, most);
            search.seen.add(so_far.seen.corners());
            return match (clear, strip.line(metres)) {
                (Ok(true), Some(line)) => {
                    let out = WayOut {
                        by: road.clone(),
                        straight: Some(line),
                        metres,
                        onto: place.from,
                    };
                    let seen = search.seen;
                    Looked::Clear(Box::new(Found { out, drive, seen }))
                }
                (Ok(false), _) => {
                    search.begun = Some((place, drive, so_far));
                    Looked::On
                }
                (Ok(true), None) => Looked::Not,
                (Err(why), _) => {
                    search.may_end |= why.may_end();
                    Looked::Not
                }
            };
        }
        Looked::End(strip.free)
    }

    fn plan_from(
        &self,
        road: &Arc<Route>,
        from: Pose,
        strip: &Strip,
        metres: f64,
    ) -> Option<(Place, Drive)> {
        let [x, y, z] = *strip.middle.get((metres / LOOK_BEHIND_M) as usize)?;
        let pose = Pose {
            position: CharacterPosition {
                x: x as f32,
                y: (y + CLEARANCE_M) as f32,
                z: z as f32,
            },
            ..from
        };
        let track = self.track(road).ok()?;
        let drive = Drive::start(track.clone(), body(road), pose).ok()?;
        let (from, off) = track.nearest([x, y, z]);
        let place = Place {
            track,
            from,
            off,
            pose,
        };
        Some((place, drive))
    }

    /// See how far a vehicle can go straight back.
    fn strip_behind(&self, road: &Route, pose: Pose, seen: &mut Seen) -> Strip {
        let [half_width, half_length] = road.half_extents;
        let level = self.level();
        let ground = |[x, z]: [f64; 2], y: f64| {
            let ground = level.ground([x, y, z], |_| true, &mut { GATE_WORK });
            Some([x, ground.ok()??, z])
        };
        let here = ground_under(pose);
        let floor = here[1];
        let front = behind(pose, 0., -half_length);
        let level_front = [front[0], floor, front[1]];
        let front = ground(front, floor).filter(|front| !is_steep(here, *front));
        let mut strip = Strip {
            free: 0.,
            middle: vec![here],
            rear: Vec::new(),
            front: front.unwrap_or(level_front),
            may_end: true,
        };
        seen.add([half_width, -half_width].map(|left| behind(pose, left, -half_length)));
        let mut rear = |back: f64, from: [f64; 3]| {
            let points = [half_width, 0., -half_width];
            let points = points.map(|left| behind(pose, left, half_length + back));
            seen.add(points);
            all([0, 1, 2].map(|n| ground(points[n], from[n])))
        };
        let Some(mut near) = rear(0., [floor; 3]) else {
            return strip;
        };
        strip.rear.push(near[1]);
        let mut before = near;
        let looks = (BACKS_STRAIGHT_M as f64 + KEEPS_BEHIND_M) / LOOK_BEHIND_M;
        for look in 1..=looks as usize {
            let back = look as f64 * LOOK_BEHIND_M;
            let last = strip.middle[look - 1][1];
            let middle = ground(behind(pose, 0., back), last);
            let (Some(far), Some(middle)) = (rear(back, near.map(|at| at[1])), middle) else {
                break;
            };
            // No steeper over a metre than on the way over to the road.
            let steep = |from: &[[f64; 3]; 3]| from.iter().zip(&far).any(|(a, b)| is_steep(*a, *b));
            if steep(&near) || steep(&before) {
                break;
            }
            let mut passed = near.into_iter().zip(far).chain([(far[0], far[2])]);
            if let Err(why) = passed.try_for_each(|(a, b)| level.is_open(a, b, |_| true)) {
                strip.may_end = why.may_end();
                break;
            }
            strip.middle.push(middle);
            strip.rear.push(far[1]);
            strip.free = (back - KEEPS_BEHIND_M).max(0.);
            before = std::mem::replace(&mut near, far);
        }
        // Nothing keeps it from going as far as it may.
        strip.may_end &= strip.free < BACKS_STRAIGHT_M as f64;
        strip
    }

    // ---- Without a way ---------------------------------------------------

    /// Why none of the roads a vehicle has to `goal` can be got onto from where it
    /// was left, not even by backing up. None as long as one may be: the others
    /// are looked at as soon as it is known of the main one.
    pub(super) fn no_way_back(&self, vehicle: u16, goal: Goal) -> Option<Vec<Value>> {
        let roads = self.roads_to(vehicle, goal);
        let main = *roads.first()?;
        if !self.may_back_first(vehicle, main) {
            return None;
        }
        self.no_way_onto(vehicle, main)?;
        for road in &roads {
            self.look_at_way(vehicle, road);
        }
        let without = roads
            .into_iter()
            .map(|road| self.no_way_onto(vehicle, road));
        without.collect()
    }

    fn no_way_onto(&self, vehicle: u16, road: &Arc<Route>) -> Option<Value> {
        self.look_at_way(vehicle, road);
        let place = self.place_on(vehicle, road);
        if place.is_none_or(|place| place.off > self.reach(vehicle)) {
            // Nothing was looked at.
            return Some(json!({"route":road.name,"why":Refusal::TooFar.name()}));
        }
        if self.held_beside(vehicle, road).is_some() {
            return None;
        }
        let (why, room) = self.known_way(vehicle, road, |way| match way.back {
            Back::Nowhere { free, .. } => Some((self.refusal(vehicle, road, way).err()?, free)),
            _ => None,
        })??;
        Some(json!({"route":road.name,"why":why.name(),"room_behind_m":room}))
    }

    /// When it was recorded that a vehicle has no way to `goal` from where it is.
    pub(super) fn told_no_way_back(&self, vehicle: Key, goal: Goal) -> Option<Duration> {
        let place = self.bot_vehicles.ways.told.get(&vehicle.index)?;
        let pose = self.current(vehicle)?.pose;
        let same = (place.vehicle, place.from) == (vehicle, pose);
        place.told.get(&goal).copied().filter(|_| same)
    }

    /// Record once for each place and goal why nobody drives a vehicle on from
    /// there.
    pub(super) fn tell_no_way_back(
        &mut self,
        vehicle: Key,
        goal: Goal,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let Some(pose) = self.current(vehicle).map(|current| current.pose) else {
            return Ok(());
        };
        if self.told_no_way_back(vehicle, goal).is_some() {
            return Ok(());
        }
        let Some(roads) = self.no_way_back(vehicle.index, goal) else {
            return Ok(());
        };
        let mut row = VehicleCrew::new(vehicle, goal, now).receipt("no_way_back", now);
        row["roads"] = json!(roads);
        self.record(row, wall)?;
        let place = NoWay {
            vehicle,
            from: pose,
            told: BTreeMap::new(),
        };
        let known = self.bot_vehicles.ways.told.entry(vehicle.index);
        let known = known.or_insert(place);
        if (known.vehicle, known.from) != (vehicle, pose) {
            (known.vehicle, known.from) = (vehicle, pose);
            known.told.clear();
        }
        known.told.insert(goal, now);
        Ok(())
    }
}

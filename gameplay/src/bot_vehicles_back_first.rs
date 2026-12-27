//! Backing up straight to where there is a way onto the road.
//!
//! A player may leave a vehicle with its nose at something, so that it can't
//! come over to its road from there. Then bots go back first, without turning
//! the wheels, up to [`BACKS_STRAIGHT_M`]: as far as the first place from which
//! the way forward is clear, or which is on the road. Each metre more would have
//! to be driven twice, so the nearest such place makes for the shortest way.
//!
//! The ground there has not been checked beforehand. So it is looked at where the
//! rear comes over it, with the walls and the structures, and [`KEEPS_BEHIND_M`]
//! farther. People and other vehicles are looked for when it goes, as for every
//! vehicle that backs up.
//!
//! One place is looked at in a tick. Until all have been, the vehicle counts as
//! off its road, but nobody gives it up for that. Only one that stands on none of
//! its own roads goes back like this: only a player can have left it there.
use super::{
    blocked::{KEEPS_BEHIND_M, LOOK_BEHIND_M},
    crews::*,
    way_back::*,
    way_out::WayOut,
    *,
};
use crate::vehicle_driving::angles;

/// It goes back this far at most, looking for a way at each metre.
const BACKS_STRAIGHT_M: usize = 15;

/// The place farther back from which a vehicle can get onto a road.
#[derive(Default)]
pub(super) enum Back {
    #[default]
    NotAsked,
    /// The ground behind, once it is known, and how many metres back all places
    /// have been looked at.
    Looking(Option<Strip>, usize),
    Found {
        out: WayOut,
        /// From there on.
        drive: Drive,
        /// A structure has changed since: the place counts until it has been
        /// looked at again.
        looked: bool,
    },
    /// There is none, though it could go back so many metres.
    Nowhere(f64),
}

impl Back {
    pub(super) fn is_looked_for(&self) -> bool {
        matches!(self, Self::Looking(..) | Self::Found { looked: false, .. })
    }

    /// What is still known from the same place when a structure has changed.
    pub(super) fn after_a_change(self) -> Self {
        match self {
            Self::Found { out, drive, .. } => Self::Found {
                out,
                drive,
                looked: false,
            },
            _ => Self::NotAsked,
        }
    }
}

/// The ground straight behind a vehicle.
pub(super) struct Strip {
    /// How far back it can go.
    free: f64,
    /// Where its middle comes, every [`LOOK_BEHIND_M`] from where it stands.
    middle: Vec<[f64; 3]>,
    /// The ground under its front.
    front: [f64; 3],
}

impl Strip {
    /// The line it goes back along, to `metres` from where it stands.
    fn line(&self, metres: f64) -> Option<Arc<Track>> {
        let far = ((metres + KEEPS_BEHIND_M) / LOOK_BEHIND_M).round() as usize;
        let behind = self.middle.iter().take(far + 1).rev();
        let points: Vec<_> = behind.copied().chain([self.front]).collect();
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
    /// How a vehicle a player left beside its roads gets onto this one by backing
    /// up first, as far as that is known yet.
    pub(super) fn straight_back(&self, vehicle: u16, road: &Arc<Route>) -> Option<WayOut> {
        if road.goal == Goal::Aside
            || self.bot_vehicles.trips.contains_key(&vehicle)
            || !self.is_beside_its_roads(vehicle)
        {
            return None;
        }
        let out = self.way_onto(vehicle, road, |way| {
            // It may go on without that once a vehicle ahead is gone.
            if !matches!(self.refusal(vehicle, way), Err(why) if why != Refusal::Vehicle) {
                return None;
            }
            match &way.back {
                Back::NotAsked => way.back = Back::Looking(None, 0),
                Back::Found { out, drive, .. } if self.is_free(vehicle, drive) => {
                    return Some(out.clone());
                }
                _ => {}
            }
            None
        });
        out.ok().flatten()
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

    /// Look at the next place behind a vehicle from which it might get onto the
    /// road. Returns whether that took any time.
    pub(super) fn look_behind(&self, road: &Arc<Route>, way: &mut Way) -> bool {
        let (known, mut looked) = match &mut way.back {
            Back::Looking(strip, looked) => (strip.take(), *looked),
            // The place itself first.
            Back::Found { out, looked, .. } if !*looked => (None, out.metres as usize - 1),
            _ => return false,
        };
        let again = matches!(way.back, Back::Found { .. });
        let strip = known.unwrap_or_else(|| self.strip_behind(road, way.from));
        while (looked + 1) as f64 <= strip.free && looked < BACKS_STRAIGHT_M {
            looked += 1;
            let metres = looked as f64;
            // One that is refused outright takes no time.
            let Some((place, drive)) = self.plan_from(road, way.from, &strip, metres) else {
                continue;
            };
            let counts = its_gates_are_open(&way.closed);
            let clear = self.is_way_over_clear(&drive, road, &place, counts);
            way.back = match strip.line(metres).filter(|_| clear.is_ok()) {
                Some(line) => Back::Found {
                    out: WayOut {
                        by: road.clone(),
                        straight: Some(line),
                        metres,
                        onto: place.from,
                    },
                    drive,
                    looked: true,
                },
                None => Back::Looking(Some(strip), if again { 0 } else { looked }),
            };
            return true;
        }
        way.back = if again {
            Back::Looking(Some(strip), 0)
        } else {
            Back::Nowhere(strip.free)
        };
        true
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
    fn strip_behind(&self, road: &Route, pose: Pose) -> Strip {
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
            front: front.unwrap_or(level_front),
        };
        let rear = |back: f64, from: [f64; 3]| {
            let points = [(half_width, 0), (0., 1), (-half_width, 2)];
            all(points.map(|(left, n)| ground(behind(pose, left, half_length + back), from[n])))
        };
        let Some(mut near) = rear(0., [floor; 3]) else {
            return strip;
        };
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
            let mut passed = near.into_iter().zip(far).chain([(far[0], far[2])]);
            if steep(&near)
                || steep(&before)
                || passed.any(|(a, b)| level.is_open(a, b, |_| true).is_err())
            {
                break;
            }
            strip.middle.push(middle);
            strip.free = (back - KEEPS_BEHIND_M).max(0.);
            before = std::mem::replace(&mut near, far);
        }
        strip
    }

    // ---- Without a way ---------------------------------------------------

    /// Why none of the roads a vehicle has to `goal` can be got onto from where a
    /// player left it, not even by backing up. None as long as one may be.
    pub(super) fn no_way_back(&self, vehicle: u16, goal: Goal) -> Option<Vec<Value>> {
        let roads = self.roads_to(vehicle, goal);
        if roads.is_empty() || goal == Goal::Aside || !self.is_beside_its_roads(vehicle) {
            return None;
        }
        let without = |road: &Arc<Route>| {
            let state = self.way_onto(vehicle, road, |way| {
                let refused = self.refusal(vehicle, way).err();
                match way.back {
                    Back::Nowhere(free) => refused.map(|why| (why, Some(free))),
                    _ => None,
                }
            });
            let (why, free) = match state {
                Ok(state) => state?,
                // So far off that nothing was looked at.
                Err(why) => (why, None),
            };
            let mut row = json!({"route":road.name,"why":why.name()});
            if let Some(free) = free {
                row["room_behind_m"] = json!(free);
            }
            Some(row)
        };
        roads.into_iter().map(without).collect()
    }

    /// Record once for each place why nobody drives a vehicle on from there.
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
        let place = (vehicle, pose);
        if self.bot_vehicles.ways.told.get(&vehicle.index) == Some(&place) {
            return Ok(());
        }
        let Some(roads) = self.no_way_back(vehicle.index, goal) else {
            return Ok(());
        };
        let mut row = VehicleCrew::new(vehicle, goal, now).receipt("no_way_back", now);
        row["roads"] = json!(roads);
        self.record(row, wall)?;
        self.bot_vehicles.ways.told.insert(vehicle.index, place);
        Ok(())
    }
}

//! The way aside of a parked APC, and the Escort that waits for it.
//!
//! Bots drive an APC off an Escort's road down its prepared way (see `crews`).
//! That way may lead along the road before it leaves it. So an Escort that comes
//! to an APC bots could move stops [`VEHICLE_SHORT_M`] short of every place the
//! APC has on its way, whether or not a bot is coming for it yet, and backs out
//! if it stands in one already. An APC nobody moves is waited for right behind
//! it, as every other vehicle.
use super::{
    blocked::LOOK_BEHIND_M,
    crews::*,
    road::{LOOK_EVERY_M, Other, Outline, looks, outline_of, widened},
    way_back::Place,
    *,
};
use crate::character_seats::Count;
use std::cell::RefCell;

/// The places of an APC on its way are this far apart.
const PLACES_EVERY_M: f64 = 0.5;
/// Room for the last tick's braking when it backs out, metres.
const SPARE_M: f64 = 0.5;

type Places = Arc<[Other]>;

/// Where each parked APC gets to on its way aside, by vehicle: from where it
/// stands, or nothing if it can't get onto the way from there. Laying one out
/// takes milliseconds.
#[derive(Default)]
pub(super) struct Asides(RefCell<BTreeMap<u16, (Pose, Option<Places>)>>);

#[cfg(test)]
impl Asides {
    pub(super) fn knows(&self, apc: u16) -> bool {
        self.0.borrow().contains_key(&apc)
    }
}

fn middle(body: &Outline) -> [f64; 2] {
    [0, 1].map(|axis| (body[0][axis] + body[2][axis]) / 2.)
}

fn meets(places: &[Other], (body, height): (Outline, f64)) -> bool {
    let body = widened(body, SIDE_ROOM_M);
    places.iter().any(|place| place.meets(&body, height))
}

impl<W: Write> Engine<W> {
    /// Whether this is an APC bots move off the road of `escort`, now or later:
    /// one of its side that has a way aside, has not been driven down it, and has
    /// no player in it.
    pub(super) fn could_be_moved(&self, escort: u16, apc: Key) -> bool {
        let team = |index| Some(self.ground_vehicles.as_ref()?.vehicle(index)?.team);
        self.way_aside(apc.index).is_some()
            && self.current(apc).is_some()
            && !self.bot_vehicles.moved.contains(&apc)
            && team(apc.index) == team(escort)
            && self
                .ground_occupants(apc.index, Count::PlayersOnly)
                .next()
                .is_none()
    }

    fn way_aside(&self, apc: u16) -> Option<&Arc<Route>> {
        self.vehicle_routes.as_ref()?.to(apc, Goal::Aside).next()
    }

    pub(super) fn drives_aside(&self, apc: u16) -> Option<&Trip> {
        let trip = self.bot_vehicles.trips.get(&apc);
        trip.filter(|trip| trip.route.goal == Goal::Aside)
    }

    /// Whether an APC is to leave the road of `escort`: it drives aside already,
    /// or bots could move it.
    pub(super) fn is_to_leave(&self, escort: u16, apc: u16) -> bool {
        let current = self.ground_runtime.as_ref().and_then(|all| all.get(apc));
        let could = |apc: &ground::Vehicle| self.could_be_moved(escort, apc.key);
        self.drives_aside(apc).is_some() || current.is_some_and(could)
    }

    /// Every place an APC has from where it is to the end of its way aside, the
    /// one it has now first.
    fn places_aside(&self, apc: &ground::Vehicle) -> Option<Places> {
        let index = apc.key.index;
        if let Some(trip) = self.drives_aside(index) {
            return Some(places(index, &trip.drive, &trip.route));
        }
        // Whether it can get onto the way depends on nothing but its place then.
        self.current(apc.key)?;
        let mut known = self.bot_vehicles.asides.0.borrow_mut();
        if let Some((from, places)) = known.get(&index)
            && *from == apc.pose
        {
            return places.clone();
        }
        let route = self.way_aside(index)?;
        let place = self.place_on(index, route)?;
        let near = place.off <= ON_THE_ROAD_M;
        let plan = near.then(|| self.plan_road(index, route).ok()).flatten();
        let places = plan.map(|(_, drive)| places(index, &drive, route));
        known.insert(index, (apc.pose, places.clone()));
        places
    }

    /// The places of an APC on its way aside, if it is ahead of `from` on the road
    /// of `escort` and is to leave that: it drives aside already, or stands across
    /// the road and bots could move it. `body` is that of the Escort along its
    /// road.
    fn leaves_road(
        &self,
        escort: u16,
        apc: &ground::Vehicle,
        body: &impl Fn(f64) -> (Outline, f64),
        track: &Track,
        from: f64,
    ) -> Option<Places> {
        if !self.is_to_leave(escort, apc.key.index) {
            return None;
        }
        let places = self.places_aside(apc)?;
        let (its, _) = track.nearest(ground_under(apc.pose));
        if its <= from {
            return None;
        }
        let across = || {
            let (own, _) = body(its);
            let [own, other] = [&own, &places[0].outline].map(|outline| {
                let [x, z] = middle(outline);
                (outline[0][0] - x).hypot(outline[0][1] - z)
            });
            let looks = (2. * (own + other) / PLACES_EVERY_M).ceil() as usize;
            (0..=looks).any(|n| {
                let s = its - own - other + n as f64 * PLACES_EVERY_M;
                let (own, height) = body(s.max(from));
                places[0].meets(&own, height)
            })
        };
        let drives = self.drives_aside(apc.key.index).is_some();
        (drives || across()).then_some(places)
    }

    /// The first place between two on the road of `escort` where it would be in
    /// the way of an APC that is to leave that road, and the last place before
    /// that. The first of them, if it stands in the way there already.
    pub(super) fn way_aside_ahead(
        &self,
        escort: u16,
        body: impl Fn(f64) -> (Outline, f64),
        track: &Track,
        [from, to]: [f64; 2],
    ) -> Option<(f64, u16)> {
        let (start, _) = body(from);
        let [x, z] = middle(&start);
        let long = (start[0][0] - x).hypot(start[0][1] - z);
        let far = to - from + LOOK_EVERY_M + 2. * long + SIDE_ROOM_M;
        let near = |place: &Other| {
            let [its_x, its_z] = middle(&place.outline);
            (its_x - x).hypot(its_z - z) <= far
        };
        let runtime = self.ground_runtime.as_ref()?;
        let ahead = runtime.vehicles().filter_map(|apc| {
            let index = apc.key.index;
            // Laying the way of one that players drive out anew in every tick would
            // cost much.
            if index == escort || !self.is_to_leave(escort, index) {
                return None;
            }
            self.places_aside(apc)?.iter().find(|place| near(place))?;
            let places = self.leaves_road(escort, apc, &body, track, from)?;
            let (last, _) = looks(from, to, LOOK_EVERY_M).find(|&(here, next)| {
                here == from && meets(&places, body(from)) || meets(&places, body(next))
            })?;
            Some((last, index))
        });
        ahead.min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// How far a trip must go back so that the APC it waits for gets aside, if
    /// it stands in the way of that.
    pub(super) fn back_out(&self, trip: &Trip, apc: u16) -> Option<f64> {
        let (drive, track) = (&trip.drive, trip.drive.track());
        let body = |s: f64| (drive.outline(s), track.at(s)[1]);
        self.back_out_from(
            trip.vehicle.index,
            &trip.route,
            body,
            track,
            drive.along(),
            apc,
        )
    }

    /// Whether a vehicle that stands on its road is in the way of an APC that is
    /// to leave it.
    pub(super) fn stands_in_way_aside(
        &self,
        escort: u16,
        route: &Route,
        place: &Place,
        apc: u16,
    ) -> bool {
        let own = outline_of(place.pose, route.half_extents);
        let body = |s: f64| {
            let there = s == place.from;
            let on = || outline_on(&place.track, s, route.half_extents);
            (if there { own } else { on() }, place.track.at(s)[1])
        };
        self.back_out_from(escort, route, body, &place.track, place.from, apc)
            .is_some()
    }

    fn back_out_from(
        &self,
        escort: u16,
        route: &Route,
        body: impl Fn(f64) -> (Outline, f64),
        track: &Track,
        here: f64,
        apc: u16,
    ) -> Option<f64> {
        let Goal::Delivery(_) = route.goal else {
            return None;
        };
        let apc = self.ground_runtime.as_ref()?.get(apc)?;
        let places = self.leaves_road(escort, apc, &body, track, here)?;
        if !meets(&places, body(here)) {
            return None;
        }
        let steps = (here.max(0.) / LOOK_BEHIND_M) as usize;
        let mut back = (1..=steps).map(|n| n as f64 * LOOK_BEHIND_M);
        let clear = back.find(|back| !meets(&places, body(here - back)));
        Some(clear.unwrap_or(here) + VEHICLE_SHORT_M + SPARE_M)
    }
}

/// The places on `drive` from where it is to its end.
fn places(vehicle: u16, drive: &Drive, route: &Route) -> Places {
    let (track, from) = (drive.track(), drive.along());
    let far = (track.length() - route.half_extents[1] - from).max(0.);
    let steps = (far / PLACES_EVERY_M).ceil() as usize;
    let on_the_way = (0..=steps).map(|n| {
        let s = from + far.min(n as f64 * PLACES_EVERY_M);
        (drive.outline(s), track.at(s)[1])
    });
    // One that stands a little off comes round somewhere between these two.
    let height = track.at(from)[1];
    let comes_over = [false, true].into_iter();
    let comes_over = comes_over.flat_map(|late| drive.way_over(late, PLACES_EVERY_M).flatten());
    let all = on_the_way.chain(comes_over.map(|outline| (outline, height)));
    all.map(|(outline, height)| Other {
        vehicle,
        height,
        outline,
    })
    .collect()
}

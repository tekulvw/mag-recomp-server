//! The way of an APC out of the end of a road to the bunker line.
//!
//! These roads end at a bunker, tens of metres from every other road of the APC.
//! When the bunker is gone it goes back along the road it came on, which has
//! been checked against the map, to where the road it wants parts from that. It
//! goes at walking pace, stops for what is behind it, and is given up like any
//! other blocked vehicle if that stays. Then it sets off anew.
//!
//! A vehicle that was left beside its roads may go back in the same way, but
//! straight: see `back_first`.
use super::{
    blocked::{FREE_AHEAD_M, KEEPS_BEHIND_M, LOOK_BEHIND_M},
    crews::outline_on,
    way_back::{ON_ITS_ROAD_M, ON_THE_LINE_M, Place},
    *,
};

/// It goes back this far at most.
const BACKS_OUT_M: f64 = 120.;
/// It looks for the place where two roads part in such steps.
const STEP_M: f64 = 0.5;

/// Which road to go back on, how far, and where on the other road that is.
#[derive(Clone)]
pub(super) struct WayOut {
    pub by: Arc<Route>,
    /// The line to go back along instead, for one that is beside the road it
    /// wants and goes straight back: that road is `by` then.
    pub straight: Option<Arc<Track>>,
    pub metres: f64,
    pub onto: f64,
}

impl<W: Write> Engine<W> {
    /// How a vehicle gets to a road by going back first: an APC on its road to the
    /// bunker line along that, and one that was left beside its roads straight
    /// back (see `back_first`), as far as that is known.
    pub(super) fn way_out(&self, vehicle: u16, road: &Arc<Route>) -> Option<WayOut> {
        self.way_out_of_line(vehicle, road)
            .or_else(|| self.straight_back(vehicle, road))
    }

    /// The same for a vehicle that is to go now: its way from beside the road is
    /// looked at if it isn't known.
    pub(super) fn way_out_now(&self, vehicle: u16, road: &Arc<Route>) -> Option<WayOut> {
        self.way_out_of_line(vehicle, road).or_else(|| {
            self.look_at_way(vehicle, road);
            self.straight_back(vehicle, road)
        })
    }

    /// How an APC that isn't on `road` gets to it by going back along its road to
    /// the bunker line, if it stands on that or goes back there already.
    fn way_out_of_line(&self, vehicle: u16, road: &Arc<Route>) -> Option<WayOut> {
        let goes_on = |trip: &Trip| !trip.backs_out;
        let trip = self.bot_vehicles.trips.get(&vehicle);
        if !self.apcs_assault() || trip.is_some_and(goes_on) || self.is_on(vehicle, road) {
            return None;
        }
        let lines = self.vehicle_routes.as_ref()?.to(vehicle, Goal::BunkerLine);
        let ways = lines.filter_map(|line| {
            let place = self.place_on(vehicle, line)?;
            let turned = Drive::faces_away(&place.track, body(line), place.pose, place.from);
            if turned || place.off > ON_THE_LINE_M {
                return None;
            }
            let [leaves, onto] = self.parts(line, road)?;
            let metres = place.from - leaves;
            (metres > 0. && metres <= BACKS_OUT_M).then(|| WayOut {
                by: line.clone(),
                straight: None,
                metres,
                onto,
            })
        });
        ways.min_by(|a, b| a.metres.total_cmp(&b.metres))
    }

    /// The drive on the line it goes back along, from where it stands.
    pub(super) fn plan_back(
        &self,
        vehicle: u16,
        out: &WayOut,
    ) -> Result<(Key, Drive), &'static str> {
        match &out.straight {
            Some(line) => self.plan_along(vehicle, &out.by, line.clone(), None),
            None => self.plan_road(vehicle, &out.by),
        }
    }

    /// Whether a vehicle stands on a road, with its nose the way that goes.
    pub(super) fn is_on(&self, vehicle: u16, road: &Route) -> bool {
        self.place_on(vehicle, road).is_some_and(|place| {
            place.off <= ON_ITS_ROAD_M
                && !Drive::faces_away(&place.track, body(road), place.pose, place.from)
        })
    }

    /// The place on a road nearest to a vehicle, or the one where it gets onto it
    /// if it has to go back for it.
    pub(super) fn joins_at(&self, vehicle: u16, road: &Arc<Route>) -> Option<Place> {
        self.place_after(vehicle, road, self.way_out(vehicle, road).as_ref())
    }

    /// The same for one that has this way out, or none.
    pub(super) fn place_after(
        &self,
        vehicle: u16,
        road: &Route,
        out: Option<&WayOut>,
    ) -> Option<Place> {
        let mut place = self.place_on(vehicle, road)?;
        if let Some(out) = out {
            place.from = out.onto;
        }
        Some(place)
    }

    /// What stands so near behind an APC that it waits where it is, before it
    /// goes back: within [`FREE_AHEAD_M`], or on the whole way if that is less.
    /// Behind a structure it counts as off the road it wants: nobody is called.
    pub(super) fn stands_behind(&self, vehicle: u16, out: &WayOut) -> Option<Wait> {
        let place = match &out.straight {
            Some(line) => self.place_along(vehicle, line.clone())?,
            None => self.place_on(vehicle, &out.by)?,
        };
        let half_extents = out.by.half_extents;
        let far = out.metres.min(FREE_AHEAD_M) + KEEPS_BEHIND_M;
        let looks = (far / LOOK_BEHIND_M).ceil() as usize;
        let mut near = road::outline_of(place.pose, half_extents);
        (1..=looks).find_map(|look| {
            let s = place.from - look as f64 * LOOK_BEHIND_M;
            let body = outline_on(&place.track, s, half_extents);
            let floor = place.track.at(s - half_extents[1])[1];
            let passed = std::mem::replace(&mut near, body);
            let vehicle = self.vehicle_at(vehicle, &body, floor);
            vehicle.map(Wait::Vehicle).or_else(|| {
                let solid = self.level().structure_behind(&passed, &body, floor);
                solid.then_some(Wait::Road(NAMELESS))
            })
        })
    }

    /// How far along each of two roads of a vehicle they part for good.
    fn parts(&self, line: &Route, road: &Route) -> Option<[f64; 2]> {
        let which = (line.vehicle, line.alternative, road.goal, road.alternative);
        let mut known = self.bot_vehicles.ways.parts.borrow_mut();
        *known.entry(which).or_insert_with(|| {
            let (line, road) = (self.track(line).ok()?, self.track(road).ok()?);
            let looks = (line.length() / STEP_M) as usize;
            (0..=looks).rev().find_map(|look| {
                let leaves = look as f64 * STEP_M;
                let (onto, off) = road.nearest(line.at(leaves));
                let way = |track: &Track, s: f64| {
                    let (from, to) = (track.at(s - 1.), track.at(s + 1.));
                    [to[0] - from[0], to[2] - from[2]]
                };
                let ([a, b], [c, d]) = (way(&line, leaves), way(&road, onto));
                (off <= ON_THE_LINE_M && a * c + b * d > 0.).then_some([leaves, onto])
            })
        })
    }
}

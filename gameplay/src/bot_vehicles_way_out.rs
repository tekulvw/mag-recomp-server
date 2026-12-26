//! The way of an APC out of the end of a road to the bunker line.
//!
//! These roads end at a bunker, tens of metres from every other road of the APC.
//! When the bunker is gone it goes back along the road it came on, which has
//! been checked against the map, to where the road it wants parts from that. It
//! goes at walking pace, stops for what is behind it, and is given up like any
//! other blocked vehicle if that stays. Then it sets off anew.
use super::{
    way_back::{ON_ITS_ROAD_M, ON_THE_LINE_M, Place},
    *,
};

/// It goes back this far at most.
const BACKS_OUT_M: f64 = 120.;
/// It looks for the place where two roads part in such steps.
const STEP_M: f64 = 0.5;

/// Which road to go back on, how far, and where on the other road that is.
pub(super) struct WayOut {
    pub by: Arc<Route>,
    pub metres: f64,
    onto: f64,
}

impl<W: Write> Engine<W> {
    /// How an APC that isn't on `road` gets to it by going back along its road to
    /// the bunker line, if it stands on that or goes back there already.
    pub(super) fn way_out(&self, vehicle: u16, road: &Arc<Route>) -> Option<WayOut> {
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
                metres,
                onto,
            })
        });
        ways.min_by(|a, b| a.metres.total_cmp(&b.metres))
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
        let mut place = self.place_on(vehicle, road)?;
        if let Some(out) = self.way_out(vehicle, road) {
            place.from = out.onto;
        }
        Some(place)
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

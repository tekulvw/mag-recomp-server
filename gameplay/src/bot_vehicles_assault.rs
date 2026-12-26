//! In Domination the bots of the attackers drive their squad's APC to the fight.
//!
//! They stop at the bunker line while the first bunker of the squad's lane
//! stands, or while the squad breaks one of the lane's defences. Then they go to
//! an objective their side has something to do at: the squad's own if an open
//! road leads there, else the one with the shortest. Without any they go to the
//! bunker line as well. A player leader's order comes before all that, and an
//! APC with no road for it stays where it is.
//!
//! Nobody opens a gate or mends a bridge for an APC, and none waits for it. A
//! road with one closed ahead counts as no road, also when that happens on the
//! way: the APC turns onto another one if it can, or the crew walks.
//!
//! Bots that stand nearer to what their squad fights for than the end of the road
//! is don't come back for the APC. Everything else is as in `apcs`.
use super::{crews::*, *};

pub(super) const DOMINATION_GAME_TYPE: i8 = 2;
/// The body stops this much before the end of its prepared road: there the front
/// of some touches a bunker or a wall.
pub(super) const ENDS_SHORT_M: f64 = 1.0;

/// Where a squad fights, and how far from there its road ends.
pub(super) struct Fight {
    at: CharacterPosition,
    road_ends_m: f64,
}

impl Fight {
    pub(super) fn is_nearer(&self, bot: CharacterPosition) -> bool {
        apart(bot, self.at) < self.road_ends_m
    }
}

impl<W: Write> Engine<W> {
    /// Whether this is Domination, and bots drive the attackers' APCs. Only they
    /// have any: the defenders' trucks have no seats and no roads.
    pub(super) fn apcs_assault(&self) -> bool {
        self.v212_bot_crews().apcs && self.match_profile().game_type == DOMINATION_GAME_TYPE
    }

    /// Whether everything on a road from where the vehicle stands on is as it
    /// must be.
    pub(super) fn leads_on(&self, vehicle: u16, road: &Route) -> bool {
        self.closed_needs(road).is_empty()
            || self.place_on(vehicle, road).is_some_and(|place| {
                let next = self.first_need(road, &place.track, place.from, |_| true);
                next.is_none()
            })
    }

    /// Whether the APC on this trip comes to something closed, unless it stops
    /// anyway.
    pub(super) fn road_has_closed(&self, vehicle: u16) -> bool {
        let trip = self.bot_vehicles.trips.get(&vehicle);
        let trip = trip.filter(|trip| self.apcs_assault() && trip.ends.is_none());
        trip.is_some_and(|trip| !self.leads_on(vehicle, &trip.route))
    }

    /// Where the bots of `squad` take its APC now.
    pub(super) fn assault_goal(&self, vehicle: u16, squad: u16) -> Option<Goal> {
        let routes = self.vehicle_routes.as_ref()?;
        let leads_to = |goal: Goal| {
            let mut roads = routes.to(vehicle, goal);
            roads.any(|road| self.leads_on(vehicle, road))
        };
        let line = || Some(Goal::BunkerLine).filter(|line| leads_to(*line));
        let breach = &self.bot_registry.director.breach;
        let own = self.bot_squad_current_objective(squad);
        if self.follows_order(squad) {
            let ordered = Goal::Objective(own?);
            if leads_to(ordered) {
                return Some(ordered);
            }
            let on_the_way =
                routes.to(vehicle, ordered).next().is_some() || breach.is_defence(own?);
            return line().filter(|_| on_the_way);
        }
        let holds = self.bot_mode_lane(squad).is_some_and(|lane| {
            let state = |objective| self.objective_world.as_ref()?.state(objective);
            let bunker = breach.first_bunker(lane);
            breach.instead_of(squad, lane).is_some()
                || bunker.is_some_and(|bunker| bot_breach::standing(state(bunker)))
        });
        if holds {
            return line();
        }
        let team = self.ground_vehicles.as_ref()?.vehicle(vehicle)?.team;
        let open = routes.of(vehicle).filter_map(|road| {
            let Goal::Objective(objective) = road.goal else {
                return None;
            };
            if !self.objective_open_for(objective, team) || !self.leads_on(vehicle, road) {
                return None;
            }
            let place = self.place_on(vehicle, road)?;
            let left = place.track.length() - place.from;
            Some((own != Some(objective), left, road.goal))
        });
        open.min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
            .map(|(.., goal)| goal)
            .or_else(line)
    }

    /// Where the squad fights whose APC goes to `goal`. Nobody knows outside
    /// Domination, and nobody is kept from an APC then.
    pub(super) fn fight(&self, vehicle: u16, squad: u16, goal: Goal) -> Option<Fight> {
        if !self.apcs_assault() {
            return None;
        }
        let objective = match goal {
            Goal::Objective(objective) => objective,
            _ => self.bot_squad_current_objective(squad)?,
        };
        let ([x, y, z], _) = self.bot_objective_center(objective)?;
        let at = CharacterPosition { x, y, z };
        let [x, y, z] = *self.roads_to(vehicle, goal).first()?.points.last()?;
        let end = CharacterPosition {
            x: x as f32,
            y: y as f32,
            z: z as f32,
        };
        Some(Fight {
            at,
            road_ends_m: apart(end, at),
        })
    }
}

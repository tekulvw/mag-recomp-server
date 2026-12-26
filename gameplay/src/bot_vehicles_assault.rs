//! In Domination the bots of the attackers drive their squad's APC to the fight.
//!
//! They stop at the bunker line while the first bunker before the squad's point
//! stands, or while the squad breaks one of its lane's defences. Then they go to
//! an objective their side has something to do at and whose own first bunker is
//! gone: the squad's if an open road leads there, else the one with the shortest.
//! Without any they go to the bunker line as well. A player leader's order comes
//! before all that, and an APC with no road for it stays where it is. For one
//! that stands only roads count that it can get onto.
//!
//! Nobody opens a gate or mends a bridge for an APC, and none waits for it. A
//! road with one closed ahead counts as no road, also when that happens on the
//! way: the APC turns onto another one if it can, or the crew walks. So does the
//! road to a point whose first bunker stands again ahead. One that has passed
//! the bunker finishes its ride.
//!
//! Bots that stand nearer to what their squad fights for than the end of the road
//! is don't come back for the APC. Everything else is as in `apcs`.
use super::{crews::*, *};
use crate::teams::DOMINATION_GAME_TYPE;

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

    /// The first bunker before this point, if it stands.
    fn standing_bunker(&self, point: u16) -> Option<u16> {
        let bunker = self.bot_registry.director.breach.first_bunker(point)?;
        let state = self.objective_world.as_ref()?.state(bunker);
        bot_breach::standing(state).then_some(bunker)
    }

    /// The bunker that stands before the point this road leads to.
    fn bunker_on(&self, road: &Route) -> Option<u16> {
        match road.goal {
            Goal::Objective(point) => self.standing_bunker(point),
            _ => None,
        }
    }

    /// Whether everything on a road from where the vehicle stands on is as it
    /// must be. The first bunker before a point closes the road there while it
    /// stands, unless a player leader has ordered the squad past it.
    pub(super) fn leads_on(&self, vehicle: u16, road: &Route) -> bool {
        let ordered = || {
            let squad = self.apc_squad(vehicle);
            squad.is_some_and(|squad| self.follows_order(squad))
        };
        let bunker = self.bunker_on(road).filter(|_| !ordered());
        if bunker.is_none() && self.closed_needs(road).is_empty() {
            return true;
        }
        self.place_on(vehicle, road).is_some_and(|place| {
            let (track, from) = (&place.track, place.from);
            let ahead = |bunker| self.along(bunker, track).is_none_or(|at| at >= from);
            !bunker.is_some_and(ahead) && self.first_need(road, track, from, |_| true).is_none()
        })
    }

    /// Whether the bunker before the point this crew goes to stands and they
    /// have passed it on their ride there.
    pub(super) fn is_past_the_bunker(&self, vehicle: u16, goal: Goal) -> bool {
        let mut roads = self.roads_to(vehicle, goal).into_iter();
        self.apcs_assault() && roads.any(|road| self.bunker_on(road).is_some())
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
        let leads = |road: &&Arc<Route>| self.leads_on(vehicle, road);
        // Under way a road out of reach still counts: `follow_post` rides on then.
        let drives = self.bot_vehicles.trips.contains_key(&vehicle);
        let reaches = |road: &&Arc<Route>| drives || self.gets_onto(vehicle, road);
        let line = || {
            let mut roads = routes.to(vehicle, Goal::BunkerLine);
            roads.find(leads).map(|road| road.goal)
        };
        let breach = &self.bot_registry.director.breach;
        let own = self.bot_squad_current_objective(squad);
        if self.follows_order(squad) {
            let ordered = Goal::Objective(own?);
            let mut roads = routes.to(vehicle, ordered).filter(leads);
            if roads.any(|road| reaches(&road)) {
                return Some(ordered);
            }
            let on_the_way =
                routes.to(vehicle, ordered).next().is_some() || breach.is_defence(own?);
            return line().filter(|_| on_the_way);
        }
        let behind_a_bunker = |point: u16| self.standing_bunker(point).is_some();
        // A squad may be sent on to another point than the mode has it at.
        let lane = self.bot_mode_lane(squad);
        let breaks = lane.is_some_and(|lane| breach.instead_of(squad, lane).is_some());
        if breaks || lane.into_iter().chain(own).any(behind_a_bunker) {
            return line();
        }
        let team = self.ground_vehicles.as_ref()?.vehicle(vehicle)?.team;
        let open = routes.of(vehicle).filter_map(|road| {
            let Goal::Objective(objective) = road.goal else {
                return None;
            };
            let open = self.objective_open_for(objective, team);
            if !open || behind_a_bunker(objective) || !leads(&road) {
                return None;
            }
            let place = self.place_on(vehicle, road)?;
            let left = place.track.length() - place.from;
            Some((own != Some(objective), left, road))
        });
        let mut open: Vec<_> = open.collect();
        open.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let mut best = open.into_iter().map(|(.., road)| road);
        best.find(reaches).map(|road| road.goal).or_else(line)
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

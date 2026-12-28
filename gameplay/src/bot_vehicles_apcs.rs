//! In Interdiction the bots of a squad drive the APC they spawn at to the post
//! their squad works on.
//!
//! All of the squad's free bots for whom that is worth the walk get in (see
//! `rides`), as many as leave a place for each of its players on foot nearby.
//! Where they go is the squad's own business: the post its lane or its player
//! leader's order names. Without a road there the APC stays where it is and the
//! squad walks.
//!
//! A squad with players has [`HEAD_START`] for itself, from when the first of
//! them appears while its APC stands at its start, and again with each new APC.
//! None of that counts before the battle is open for their side. Nobody who
//! joins later stops one that is under way.
//!
//! At the end of the road, or behind others parked there, everybody but the
//! gunner gets out. The gunner stays while there is somebody to shoot at, and
//! [`GUNNER_WAITS`] more. When the squad's post changes on the way, the APC turns
//! onto the road to the new one if that is near. Otherwise it goes on to the old
//! one while that is still to be won or defended, or nearly reached. If it is
//! neither, or their player leader has ordered the new one, they walk from where
//! it stops. One that players of the squad ride in always goes on to where it was
//! going.
//!
//! In Domination the attackers' APCs do the same. What is said of posts here
//! goes for where `assault` sends them.
//!
//! The crew itself, its walk, its seats and its start are those of `crews`.
use super::{
    calls::{Call, Fight},
    crews::*,
    *,
};
use crate::{
    bot_seats::living, character_seats::Count, ground_vehicles::Creation,
    teams::INTERDICTION_GAME_TYPE, vehicle_routes::VehicleKind,
};

/// A whole side starts in one crowd, and its squads walk to eight APCs. A bot
/// held up in it for longer than this walks on to the post.
pub(super) const HELD_UP_FOR: Duration = Duration::from_secs(20);
/// A side's APCs leave one after the other. A crew waits this long for the one
/// ahead of it if that has a crew too.
pub(super) const QUEUES_FOR: Duration = Duration::from_secs(40);
pub(super) const HEAD_START: Duration = Duration::from_secs(60);
/// A place is left for each player of the squad on foot this near.
const PLAYERS_WITHIN_M: f64 = 30.;
const GUNNER_WAITS: Duration = Duration::from_secs(60);
/// The gunner takes a wheel that has been empty for this long if nobody else can.
const GUNNER_DRIVES_AFTER: Duration = Duration::from_secs(5);
/// Nobody gets in for less than this much of a road.
pub(super) const WORTH_M: f64 = 60.;
/// With this much of its road left an APC is at the post: three stand there one
/// behind the other. It takes a vehicle ahead for parked after the second.
const NEAR_THE_END_M: f64 = 45.;
const PARKED_FOR: Duration = Duration::from_secs(2);
/// A vehicle this near its place in the catalog stands at its start.
const AT_ITS_START_M: f64 = 5.;

/// Whether only the APC of a squad goes there.
pub(super) fn is_a_squads(goal: Goal) -> bool {
    matches!(goal, Goal::Objective(_) | Goal::BunkerLine)
}

/// The time players have with the APC of their squad.
struct HeadStart {
    /// The APC, by generation.
    generation: u32,
    /// When players of the squad and the APC were first both there, and when
    /// the first of them appeared.
    since: Duration,
    appeared: Option<Duration>,
}

impl HeadStart {
    fn until(&self) -> Duration {
        self.appeared.unwrap_or(self.since) + HEAD_START
    }
}

#[derive(Default)]
pub(super) struct Apcs {
    head_starts: BTreeMap<u16, HeadStart>,
    /// The posts bots have driven to last, and where that has ended.
    reached: BTreeMap<u16, (Key, Goal, CharacterPosition)>,
    /// The APC the next round of calls begins with.
    first: u16,
}

/// What only the crew of an APC has.
pub(super) struct Squad {
    pub(super) index: u16,
    /// How many bots it is to have, those on foot nearby included.
    pub(super) bots: usize,
    /// It has set off at least once.
    pub(super) off: bool,
    /// A player who waits aboard has called it.
    pub(super) call: Option<Call>,
    /// What its first start waits for.
    pub(super) fight: Fight,
    /// Where it was going when it turned for its present goal.
    before: Option<Goal>,
    /// Everybody gets out for this reason as soon as it stands.
    pub(super) leaves: Option<&'static str>,
    /// The bot that stays at the gun at the end of the road, and since when it
    /// has had no target.
    gunner: Option<(u16, Duration)>,
}

impl VehicleCrew {
    /// The crew a squad is to give its APC.
    pub(super) fn of_squad(vehicle: Key, goal: Goal, squad: u16, now: Duration) -> Self {
        let mut crew = Self::new(vehicle, goal, now);
        crew.squad = Some(Squad {
            index: squad,
            bots: 0,
            off: false,
            call: None,
            fight: Fight::default(),
            before: None,
            leaves: None,
            gunner: None,
        });
        crew
    }
}

impl<W: Write> Engine<W> {
    /// Whether bots drive APCs in this mode.
    pub(crate) fn bots_drive_apcs(&self) -> bool {
        let interdiction = self.match_profile().game_type == INTERDICTION_GAME_TYPE;
        self.v212_bot_crews().apcs && interdiction || self.apcs_assault()
    }

    /// Whether the wheel of a vehicle is kept from `actor` because it is the
    /// spawn point of other squads. The 2.12 client offers it to those only.
    pub(crate) fn wheel_is_another_squads(&self, vehicle: &Creation, actor: &Active) -> bool {
        self.bots_drive_apcs() && {
            let squads = self.ground_vehicle_squads(vehicle);
            !squads.is_empty() && !squads.contains(&actor.squad_catalog.squad_index())
        }
    }

    /// `match_configured` says whether bots drive APCs, and which posts each has
    /// no road to. In Domination it names those without any road, and those
    /// without one to the bunker line.
    pub(crate) fn describe_bot_apcs(&self, crews: BotCrews, configured: &mut Value) {
        if !crews.apcs {
            return;
        }
        let game_type = self.match_profile().game_type;
        let assault = game_type == teams::DOMINATION_GAME_TYPE;
        if game_type != INTERDICTION_GAME_TYPE && !assault {
            configured["v212_bot_apcs"] = json!("not_in_this_mode");
            return;
        }
        let routes = self.vehicle_routes.as_ref();
        let Some(routes) = routes.filter(|routes| routes.all().next().is_some()) else {
            configured["v212_bot_apcs"] = json!("no_routes");
            return;
        };
        let catalog = self.ground_vehicles.as_ref();
        let apcs: Vec<_> = catalog
            .into_iter()
            .flat_map(|catalog| {
                let of_squads = |vehicle: &&Creation| {
                    catalog.source_spawn_type(vehicle) == Some(3)
                        && !self.ground_vehicle_squads(vehicle).is_empty()
                };
                catalog.creations().filter(of_squads)
            })
            .map(|vehicle| vehicle.index)
            .collect();
        let posts = self.interdiction_config.iter();
        let posts: Vec<_> = posts
            .flat_map(|config| config.captures().map(|post| post.object_index))
            .collect();
        configured["v212_bot_apcs"] = json!("on");
        if assault {
            let without = |has: &dyn Fn(u16) -> bool| {
                let apcs = apcs.iter().copied();
                json!(apcs.filter(|index| !has(*index)).collect::<Vec<_>>())
            };
            let some = |index| routes.of(index).next().is_some();
            let line = |index| routes.to(index, Goal::BunkerLine).next().is_some();
            configured["apcs_without_route"] = without(&some);
            configured["apcs_without_bunker_route"] = without(&line);
        } else {
            let without: Vec<_> = apcs
                .iter()
                .filter_map(|&index| {
                    let mut posts = posts.clone();
                    posts.retain(|&post| routes.to(index, Goal::Objective(post)).next().is_none());
                    (!posts.is_empty()).then(|| json!({"vehicle_index":index,"objectives":posts}))
                })
                .collect();
            configured["apcs_without_route"] = json!(without);
        }
        let unusable: Vec<_> = apcs
            .iter()
            .filter_map(|&index| Some((index, self.unusable_vehicle_gun(index)?)))
            .map(|(index, reason)| json!({"vehicle_index":index,"reason":reason}))
            .collect();
        if !unusable.is_empty() {
            configured["vehicle_guns_unusable"] = json!(unusable);
        }
    }

    // ---- Whose it is, and where it goes ----------------------------------

    /// The APCs of the map with roads to posts, each with the squad that spawns
    /// at it, whether or not they stand now.
    pub(super) fn apcs_with_roads(&self) -> Vec<(&Creation, u16)> {
        let (Some(routes), Some(vehicles)) = (&self.vehicle_routes, &self.ground_vehicles) else {
            return Vec::new();
        };
        let with_a_road = vehicles.creations().filter(|vehicle| {
            let mut roads = routes.of(vehicle.index);
            roads.any(|road| road.kind == VehicleKind::Apc && is_a_squads(road.goal))
        });
        with_a_road
            .filter_map(|vehicle| Some((vehicle, self.apc_squad(vehicle.index)?)))
            .collect()
    }

    /// Those that can be driven now. Before the battle is open for its side none
    /// can, so no time of its players begins earlier.
    fn squads_apcs(&self) -> Vec<(Key, u16)> {
        let apcs = self.apcs_with_roads().into_iter();
        let apcs = apcs.filter(|(vehicle, _)| self.battle_is_open(vehicle.team));
        apcs.filter_map(|(vehicle, squad)| Some((self.drivable(vehicle.index)?, squad)))
            .collect()
    }

    /// The vehicle that has this number now, if it can be driven.
    pub(super) fn drivable(&self, vehicle: u16) -> Option<Key> {
        let key = self.ground_runtime.as_ref()?.get(vehicle)?.key;
        self.current(key).map(|current| current.key)
    }

    pub(super) fn apc_squad(&self, vehicle: u16) -> Option<u16> {
        let vehicle = self.ground_vehicles.as_ref()?.vehicle(vehicle)?;
        self.ground_vehicle_squads(vehicle).into_iter().next()
    }

    /// The post the squad of an APC works on, if one of the APC's roads goes
    /// there. In Domination where `assault` sends it.
    pub(super) fn apc_goal(&self, vehicle: u16) -> Option<Goal> {
        let squad = self.apc_squad(vehicle)?;
        if self.apcs_assault() {
            return self.assault_goal(vehicle, squad);
        }
        let goal = Goal::Objective(self.bot_squad_current_objective(squad)?);
        self.vehicle_routes.as_ref()?.to(vehicle, goal).next()?;
        Some(goal)
    }

    /// The post one without a goal would have if it could get onto its road.
    pub(super) fn goal_out_of_reach(&self, vehicle: u16, squad: u16) -> Option<Goal> {
        let assaults = self.apcs_assault();
        assaults.then(|| self.assault_goal_wherever_it_is(vehicle, squad))?
    }

    /// The roads of a vehicle in the order it tries them: the main one first. An
    /// APC goes round those parked on its main road while they still are, and
    /// takes one with a vehicle across it last. In Domination it has only those
    /// with nothing closed ahead.
    pub(super) fn roads_to(&self, vehicle: u16, goal: Goal) -> Vec<&Arc<Route>> {
        let Some(routes) = &self.vehicle_routes else {
            return Vec::new();
        };
        let mut roads: Vec<_> = routes.to(vehicle, goal).collect();
        if self.apcs_assault() {
            roads.retain(|road| self.leads_on(vehicle, road));
        }
        if is_a_squads(goal) {
            let goes_round = |road: &Route| {
                let mut parked = road.parked.iter();
                parked.any(|&other| self.stands_at_its_start(other))
            };
            roads.sort_by_cached_key(|road| (self.is_parked_on(vehicle, road), !goes_round(road)));
        }
        roads
    }

    pub(super) fn stands_at_its_start(&self, vehicle: u16) -> bool {
        let start = self
            .ground_vehicles
            .as_ref()
            .and_then(|v| v.vehicle(vehicle));
        let current = self.ground_runtime.as_ref().and_then(|r| r.get(vehicle));
        start.zip(current).is_some_and(|(start, current)| {
            current.body != ground::Body::Inactive
                && apart(start.position, current.pose.position) <= AT_ITS_START_M
        })
    }

    /// Whether the crew of an APC would have nothing to do with it now: it is
    /// where this goal is, or bots have given it up.
    pub(super) fn is_done_with(&mut self, vehicle: Key, goal: Goal, now: Duration) -> bool {
        self.is_there(vehicle, goal) || self.is_left(vehicle, goal, now)
    }

    /// Whether bots have driven an APC to this goal and it still stands about
    /// there. They don't get in again for that. A player may have driven it away
    /// since. Bots drive it there again once that is worth it at all: each ride
    /// takes it [`WORTH_M`] on or more, wherever on the road the last one ended.
    pub(super) fn is_there(&self, vehicle: Key, goal: Goal) -> bool {
        let reached = self.bot_vehicles.apcs.reached.get(&vehicle.index);
        reached.is_some_and(|&(its, last, end)| {
            let current = self.current(vehicle);
            (its, last) == (vehicle, goal)
                && current.is_none_or(|current| apart(current.pose.position, end) < WORTH_M)
        })
    }

    /// Whether some road to `goal` can be got onto from where the vehicle
    /// stands, is `worth` so many metres and leads there.
    pub(super) fn gets_on(&self, vehicle: u16, goal: Goal, worth: f64) -> bool {
        self.roads_to(vehicle, goal).into_iter().any(|road| {
            let far = self.joins_at(vehicle, road);
            far.is_some_and(|place| place.track.length() - place.from >= worth)
                && self.gets_onto(vehicle, road)
        })
    }

    /// Whether a vehicle that stands can get onto this road and nobody has
    /// parked on it or on its way there, or behind it if it has to go back.
    pub(super) fn gets_onto(&self, vehicle: u16, road: &Arc<Route>) -> bool {
        let hindrance = self.hindrance(vehicle, road);
        let held = self.held_beside(vehicle, road);
        !self.is_parked_on(vehicle, road)
            && held.is_none_or(|other| self.is_driven(other))
            && match hindrance {
                Some(OFF_THE_ROAD) => false,
                // One ahead is for `is_parked_on`.
                Some(Wait::Vehicle(other)) => {
                    self.is_driven(other) || self.way_out(vehicle, road).is_none()
                }
                _ => true,
            }
    }

    fn is_parked_on(&self, vehicle: u16, road: &Arc<Route>) -> bool {
        self.parked_on(vehicle, road).is_some()
    }

    /// A vehicle that nobody drives or is about to drive and that stands across
    /// the road between here and the post. Bots have no way to move it.
    pub(super) fn parked_on(&self, vehicle: u16, road: &Arc<Route>) -> Option<u16> {
        let place = self.joins_at(vehicle, road)?;
        let runtime = self.ground_runtime.as_ref()?;
        let until = place.track.length() - NEAR_THE_END_M;
        let [half_width, half_length] = road.half_extents;
        let across = |other: &&ground::Vehicle| {
            let index = other.key.index;
            if index == vehicle || other.body == ground::Body::Inactive {
                return false;
            }
            // One without a road of its own is as large as this one.
            let extents = self.half_extents(index).unwrap_or(road.half_extents);
            let (at, off) = place.track.nearest(ground_under(other.pose));
            let reach = extents[0].hypot(extents[1]);
            if at <= place.from || at >= until || off > half_width + reach {
                return false;
            }
            let its = road::outline_of(other.pose, extents);
            let first = at - reach - half_length;
            let looks = 2 * (reach + half_length).ceil() as usize;
            (0..=looks)
                .map(|n| outline_on(&place.track, first + n as f64, road.half_extents))
                .any(|own| road::overlap(&own, &its))
                && !self.is_driven(index)
        };
        runtime.vehicles().find(across).map(|other| other.key.index)
    }

    /// Whether somebody drives a vehicle or is about to. Those left in an APC that
    /// is where it was to go aren't.
    pub(super) fn is_driven(&self, vehicle: u16) -> bool {
        let crew = self.bot_vehicles.crews.get(&vehicle);
        let leaves = |crew: &VehicleCrew| crew.wanted && !self.is_there(crew.vehicle, crew.goal);
        self.bot_vehicles.drives(vehicle)
            || crew.is_some_and(leaves)
            || self
                .ground_occupants(vehicle, Count::PlayersOnly)
                .next()
                .is_some()
    }

    // ---- Players ---------------------------------------------------------

    /// Until when an APC is its squad's players' alone, if it is now.
    pub(super) fn head_start(&self, vehicle: u16, now: Duration) -> Option<Duration> {
        self.players_time(vehicle).filter(|until| now < *until)
    }

    /// Until when the squad's players have or had this APC to themselves, if they
    /// have been there with it at its start.
    pub(super) fn players_time(&self, vehicle: u16) -> Option<Duration> {
        let current = self.ground_runtime.as_ref()?.get(vehicle)?.key;
        let start = self.bot_vehicles.apcs.head_starts.get(&vehicle)?;
        (start.generation == current.generation).then(|| start.until())
    }

    /// See which squads have players, and since when with their APC in place.
    fn note_head_starts(&mut self, apcs: &[(Key, u16)], now: Duration) {
        // The next APC may have the number and the generation of a lost one.
        let is_there = |vehicle: u16| apcs.iter().find(|(key, _)| key.index == vehicle);
        let mut noted = std::mem::take(&mut self.bot_vehicles.apcs);
        noted.reached.retain(|&vehicle, (key, ..)| {
            is_there(vehicle).is_some_and(|(current, _)| current == key)
        });
        noted.head_starts.retain(|&vehicle, start| {
            is_there(vehicle).is_some_and(|(key, _)| key.generation == start.generation)
        });
        for &(key, squad) in apcs {
            let mut players = self.active.iter().chain(self.peers.values());
            let ours = |actor: &&Active| actor.squad_catalog.squad_index() == squad;
            let Some(first) = players.find(ours) else {
                noted.head_starts.remove(&key.index);
                continue;
            };
            // One that has only rolled off its start is still theirs.
            let current = self.current(key);
            let driven = current.is_some_and(|current| current.driven_since(0.));
            if self.bot_vehicles.drives(key.index) || driven && !self.stands_at_its_start(key.index)
            {
                continue;
            }
            let appeared = |actor: &Active| actor.entered_game && actor.life.is_alive();
            let start = noted.head_starts.entry(key.index).or_insert(HeadStart {
                generation: key.generation,
                since: now,
                appeared: None,
            });
            if start.appeared.is_none() && (appeared(first) || players.filter(ours).any(appeared)) {
                start.appeared = Some(now);
            }
        }
        self.bot_vehicles.apcs = noted;
        for &(key, _) in apcs {
            // When one who has driven it leaves it, it is offered anew, crew or not.
            if !self.player_drives(key.index) && self.head_start(key.index, now).is_some() {
                // The 20 s for who is near it are part of that time.
                self.offer_to_players(key, now);
            }
        }
    }

    pub(super) fn player_has_wheel(&self, vehicle: u16) -> bool {
        let wheel = self.ground_driver_seat(vehicle).map(|wheel| wheel.seat);
        let mut players = self.ground_occupants(vehicle, Count::PlayersOnly);
        players.any(|holder| Some(holder.seat.number()) == wheel)
    }

    /// Whether a player of the squad is aboard.
    pub(super) fn squad_rides(&self, vehicle: u16, squad: u16) -> bool {
        let mut players = self.ground_occupants(vehicle, Count::PlayersOnly);
        players.any(|holder| holder.squad == squad)
    }

    // ---- The crew --------------------------------------------------------

    /// Give each APC a crew that has a road to its squad's post and bots nearby.
    pub(super) fn call_apc_crews(&mut self, now: Duration, wall: u64) -> Result<(), &'static str> {
        self.forget_lost_vehicles();
        let mut apcs = self.squads_apcs();
        self.note_head_starts(&apcs, now);
        self.note_waiting(&apcs, now);
        self.check_standbys(now, wall)?;
        let first = self.bot_vehicles.apcs.first;
        apcs.sort_by_key(|(vehicle, _)| (vehicle.index < first, vehicle.index));
        for (n, &(vehicle, squad)) in apcs.iter().enumerate() {
            let index = vehicle.index;
            // Looking at the ways of one onto its roads is enough for a tick. The
            // others have their turn before it is looked at again.
            if self.bot_vehicles.ways.has_looked() {
                self.bot_vehicles.apcs.first = index;
                for &(vehicle, squad) in &apcs[n..] {
                    if self.player_calls(vehicle, squad, now) {
                        self.call_waits_a_look(vehicle.index);
                    }
                }
                break;
            }
            if self.bot_vehicles.crews.contains_key(&index)
                || self.player_has_wheel(index)
                || self.head_start(index, now).is_some()
            {
                continue;
            }
            let goal = self.apc_goal(index);
            let calls = self.player_calls(vehicle, squad, now);
            let called = goal.is_some() && calls;
            // Whoever stands by for a player aboard gives them their time first.
            let waits = !called && self.waits_for_a_rider(index, squad);
            let rides = goal.is_some_and(|goal| {
                !self.is_done_with(vehicle, goal, now)
                    && (called || !waits && self.apc_bots(vehicle, squad, goal) > 0)
                    && self.gets_on(index, goal, WORTH_M)
            });
            // Its turn comes again when it is known where it can go.
            if self.is_looked_at(index) {
                continue;
            }
            let Some(to) = goal.filter(|_| rides) else {
                if calls && let Some(goal) = goal.or_else(|| self.goal_out_of_reach(index, squad)) {
                    self.tell_no_way_back(vehicle, goal, now, wall)?;
                }
                // That may have asked for another road.
                if !self.is_looked_at(index) {
                    self.tell_nobody_comes(vehicle, squad, goal, now, wall)?;
                }
                self.standby_not_needed(index, squad, now, wall)?;
                continue;
            };
            if let Some(told) = self.bot_vehicles.calls.told.get_mut(&index) {
                told.note_called();
            }
            let mut crew = VehicleCrew::of_squad(vehicle, to, squad, now);
            if let Some(squad) = &mut crew.squad {
                squad.call = called.then(Call::default);
            }
            let mut row = crew.receipt("called", now);
            if called {
                row["for_player"] = json!(true);
            }
            self.record(row, wall)?;
            self.bot_vehicles.crews.insert(index, crew);
        }
        Ok(())
    }

    /// How many bots an APC is to have: those it has, those on their way and the
    /// free ones nearby, less a place for each player of the squad who may come.
    fn apc_places(&self, crew: &VehicleCrew, squad: u16) -> usize {
        let index = crew.vehicle.index;
        let Some(vehicle) = self.current_ground_vehicle(index) else {
            return 0;
        };
        let aboard = self.bots_aboard(index).count();
        let bots = aboard + crew.walking().len() + self.apc_bots(crew.vehicle, squad, crew.goal);
        let called = crew.wants_a_driver() && self.somebody_comes(crew.vehicle, squad);
        let bots = bots.max(usize::from(called));
        let players = self.active.iter().chain(self.peers.values());
        let near = players.filter(|actor| {
            actor.squad_catalog.squad_index() == squad
                && events::on_foot_in_the_world(actor)
                && actor.tracking.sample.is_some_and(|sample| {
                    apart(sample.position, vehicle.position) <= PLAYERS_WITHIN_M
                })
        });
        let kept = near.count() + self.ground_occupants(index, Count::PlayersOnly).count();
        let room = usize::from(vehicle.maximum_occupancy.unwrap_or(1));
        bots.min(room.saturating_sub(kept)).max(aboard)
    }

    /// What the crew of an APC does that others don't. Returns whether there
    /// still is one if that was all there is to do now.
    pub(super) fn advance_apc(
        &mut self,
        crew: &mut VehicleCrew,
        looks: bool,
        now: Duration,
        wall: u64,
    ) -> Result<Option<bool>, &'static str> {
        let index = crew.vehicle.index;
        let drives = self.bot_vehicles.trips.contains_key(&index);
        let Some(squad) = &mut crew.squad else {
            return Ok(None);
        };
        let number = squad.index;
        squad.off |= drives;
        self.stop_behind_arrived(index, now);
        if !drives && squad.leaves.is_none() && self.is_there(crew.vehicle, crew.goal) {
            return self.stay_at_post(crew, looks, now, wall).map(Some);
        }
        if let Some(squad) = &mut crew.squad
            && !drives
            && squad.leaves.is_none()
            && squad.gunner.is_some()
        {
            // It was there, and a player has driven it away with the gunner aboard.
            // Its crew has nothing more to do with it. The gunner stays with whoever
            // has the wheel and gets out once it stands without a player there. Then
            // the next driver is called anew.
            if !self.stands(crew.vehicle, now) || self.player_has_wheel(index) {
                return Ok(Some(true));
            }
            squad.leaves = Some("arrived");
            crew.wanted = false;
            return self.dismiss_crew(crew, now, wall).map(Some);
        }
        if !drives
            && let Some(reason) = self.advance_call(crew, now, wall)?
            && let Some(squad) = &mut crew.squad
        {
            squad.leaves.get_or_insert(reason);
        }
        if looks
            && crew
                .squad
                .as_ref()
                .is_some_and(|squad| squad.leaves.is_none())
        {
            let leaves = self.follow_post(crew, drives, now, wall)?;
            let places = self.apc_places(crew, number);
            // A call that waits for the bot that stands by needs no other yet.
            let held = crew.wants_a_driver() && self.call_is_held(index, now);
            if let Some(squad) = &mut crew.squad {
                squad.bots = places;
                squad.leaves =
                    leaves.or((places == 0 && !drives && !held).then_some("nobody_near"));
            }
        }
        let Some(reason) = crew.squad.as_ref().and_then(|squad| squad.leaves) else {
            return Ok(None);
        };
        if let Some(trip) = self.bot_vehicles.trips.get_mut(&index) {
            trip.ends.get_or_insert(reason);
            return Ok(None);
        }
        crew.wanted = false;
        self.dismiss_crew(crew, now, wall).map(Some)
    }

    /// Whether a vehicle under way to a post is as good as there.
    fn near_the_end(&self, vehicle: u16) -> bool {
        let trip = self.bot_vehicles.trips.get(&vehicle);
        trip.is_some_and(|trip| {
            is_a_squads(trip.route.goal)
                && !trip.backs_out
                && trip.drive.track().length() - trip.drive.along() <= NEAR_THE_END_M
        })
    }

    /// The roads to a post end at one place. An APC that comes to one already
    /// parked there has arrived.
    fn stop_behind_arrived(&mut self, vehicle: u16, now: Duration) {
        let trips = &self.bot_vehicles.trips;
        let behind = trips.get(&vehicle).is_some_and(|trip| {
            matches!(trip.waits_for, Some(Wait::Vehicle(ahead)) if !trips.contains_key(&ahead))
                && trip.drive.speed() <= 0.
                && trip
                    .waiting_since
                    .is_some_and(|since| now.saturating_sub(since) >= PARKED_FOR)
        });
        if behind
            && self.near_the_end(vehicle)
            && let Some(trip) = self.bot_vehicles.trips.get_mut(&vehicle)
        {
            trip.ends.get_or_insert("arrived");
        }
    }

    /// See whether the squad still works on the post the APC goes to, and take it
    /// to the new one if it can get there. Returns why they get out otherwise.
    fn follow_post(
        &mut self,
        crew: &mut VehicleCrew,
        drives: bool,
        now: Duration,
        wall: u64,
    ) -> Result<Option<&'static str>, &'static str> {
        const NO_ROAD: &str = "no_road_to_post";
        let index = crew.vehicle.index;
        let Some(squad) = &crew.squad else {
            return Ok(None);
        };
        if !drives && self.head_start(index, now).is_some() {
            return Ok(Some("left_to_players"));
        }
        let ordered = self.follows_order(squad.index);
        let side = self.current_ground_vehicle(index).map(|apc| apc.team);
        // In Domination something on the way may close, or a bunker stand again,
        // and nobody opens it.
        let closed = self.road_has_closed(index);
        let open = |goal: Goal| {
            let theirs = match (goal, side) {
                (Goal::Objective(post), Some(side)) => self.objective_open_for(post, side),
                (goal, _) => goal == Goal::BunkerLine,
            };
            let leads = drives || !self.roads_to(index, goal).is_empty();
            theirs && leads && !closed
        };
        // It has rolled past the road it wanted to turn onto.
        if let Some(before) = squad
            .before
            .filter(|&before| !drives && !ordered && open(before))
            && !self.gets_on(index, crew.goal, 0.)
            && !self.is_looked_at(index)
            && self.gets_on(index, before, 0.)
        {
            return self.turn_to(crew, before, None, now, wall);
        }
        let goal = self.apc_goal(index);
        // Nothing is decided before it is known where it can go.
        if !drives && self.is_looked_at(index) {
            return Ok(None);
        }
        let stays = squad.off && self.squad_rides(index, squad.index);
        // While something blocks it, turning would only begin the wait again.
        let trip = self.bot_vehicles.trips.get(&index);
        let held = trip.is_some_and(|trip| trip.blocked.is_some());
        let past = || squad.off && self.is_past_the_bunker(index, crew.goal);
        let there = !ordered && (held || self.near_the_end(index) || past());
        if !closed && (goal == Some(crew.goal) || stays || there) {
            return Ok(None);
        }
        // One squad's turn changes whenever any post does. What they ride to is
        // still worth it while their side has something to do there.
        let rides_on = squad.off && open(crew.goal) && !ordered;
        let otherwise = (!rides_on).then_some(NO_ROAD);
        let Some(goal) = goal else {
            return Ok(otherwise);
        };
        if !self.gets_on(index, goal, 0.) {
            let unknown = !drives && self.is_looked_at(index);
            return Ok(otherwise.filter(|_| !unknown));
        }
        let before = drives.then_some(crew.goal);
        self.turn_to(crew, goal, before, now, wall)
    }

    /// Take the crew to another goal, from where the vehicle stops if it drives.
    fn turn_to(
        &mut self,
        crew: &mut VehicleCrew,
        goal: Goal,
        before: Option<Goal>,
        now: Duration,
        wall: u64,
    ) -> Result<Option<&'static str>, &'static str> {
        crew.take_to(goal, now);
        // A start still queued would go to the old one.
        let index = crew.vehicle.index;
        self.bot_vehicles
            .starting
            .retain(|start| start.vehicle != index || start.why != Why::Crew);
        if let Some(squad) = &mut crew.squad {
            squad.before = before;
        }
        self.record(crew.receipt("new_post", now), wall)?;
        if let Some(trip) = self.bot_vehicles.trips.get_mut(&index) {
            trip.ends.get_or_insert("new_post");
        }
        Ok(None)
    }

    /// The APC is where it was to go. Everybody gets out but the gunner, who
    /// stays while there is somebody to shoot at.
    fn stay_at_post(
        &mut self,
        crew: &mut VehicleCrew,
        looks: bool,
        now: Duration,
        wall: u64,
    ) -> Result<bool, &'static str> {
        let index = crew.vehicle.index;
        self.release_walkers(crew, "arrived", now, wall)?;
        let known = crew.squad.as_ref().and_then(|squad| squad.gunner);
        let gunner = match known {
            Some((bot, _)) => Some(bot),
            None => self.gunner_of(index),
        };
        let aboard: Vec<_> = self.bots_aboard(index).map(|(bot, _)| bot).collect();
        let gunner = gunner.filter(|bot| aboard.contains(bot));
        if self.stands(crew.vehicle, now) {
            for &bot in aboard.iter().filter(|bot| Some(**bot) != gunner) {
                self.let_out(crew, bot, "arrived", now, wall)?;
            }
        }
        let body = self
            .current(crew.vehicle)
            .zip(self.half_extents(index))
            .map(|(current, extents)| road::outline_of(current.pose, extents));
        if let Some(body) = body {
            self.look_for_players(crew.vehicle, &body, &mut crew.company, now);
            let company = crew.company.present(now);
            self.offer_gun(crew, company, now, wall)?;
        }
        let quiet = match known {
            Some((_, quiet)) if !self.bot_gunners.has_target(index) => quiet,
            _ => now,
        };
        let moved_on = looks && self.apc_goal(index) != Some(crew.goal);
        let done = gunner.is_none() || moved_on || now.saturating_sub(quiet) >= GUNNER_WAITS;
        if let Some(squad) = &mut crew.squad {
            squad.gunner = gunner.map(|bot| (bot, quiet));
            squad.leaves = done.then_some("arrived");
        }
        if !done {
            return Ok(true);
        }
        crew.wanted = false;
        self.dismiss_crew(crew, now, wall)
    }

    /// The bot at the gun, or in the back for a player who might want it.
    fn gunner_of(&self, vehicle: u16) -> Option<u16> {
        let gun = self.gun_of(vehicle)?.seat;
        let mut holders = self.ground_occupants(vehicle, Count::Everyone);
        match holders.find(|holder| holder.seat.number() == gun) {
            Some(holder) => holder.bot.then_some(holder.character),
            None => self.bot_in_the_back(vehicle),
        }
    }

    /// The bot at the gun of a vehicle that nobody has driven for a while and
    /// nobody is on the way to. It would sit there for good.
    pub(super) fn gunner_left_alone(&self, crew: &VehicleCrew, empty: Duration) -> Option<u16> {
        let alone = empty >= GUNNER_DRIVES_AFTER && crew.walking().is_empty();
        let gun = self.gun_of(crew.vehicle.index).filter(|_| alone)?;
        self.bots_aboard(crew.vehicle.index)
            .find(|(bot, seat)| *seat == gun && living(&self.bot_registry.bots[bot]).is_ok())
            .map(|(bot, _)| bot)
    }

    /// An APC sets off: it is no longer where it was to go.
    pub(super) fn note_leaves_post(&mut self, vehicle: u16) {
        self.bot_vehicles.apcs.reached.remove(&vehicle);
    }

    /// A trip has come to the end of its road.
    pub(super) fn note_post_reached(&mut self, vehicle: Key, route: &Route) {
        let end = self.current(vehicle).map(|current| current.pose.position);
        if let Some(end) = end.filter(|_| is_a_squads(route.goal)) {
            let reached = &mut self.bot_vehicles.apcs.reached;
            reached.insert(vehicle.index, (vehicle, route.goal, end));
        }
    }
}

//! The first bots of a match start beside their squad's APC.
//!
//! They do if no player is in the squad, the APC stands with nobody aboard, and
//! its crew could set off with it now: as many as it has seats for, at the places
//! where people get out of it. From there on they are its crew like bots that
//! have just walked there: they get in by the same rules (`crews`), the wheel
//! first, and leave once all are aboard. Only the walk is not theirs, so nobody
//! asks whether it is worth it (`rides`). Everybody else starts as ever, and so
//! do these in their next life.
//!
//! If players are in the squad, only one starts there, and stays by the APC for
//! them (`standby`). That is also so if one of them is at the wheel already but
//! hasn't driven: the game puts whoever gets in there if it is free. Then nobody
//! starts before or behind the APC, because it may roll.
//!
//! When and how they are moved from their normal start points is the gunners'
//! way, in `bot_crews`.
use super::{
    apcs::{WORTH_M, is_a_squads},
    crews::*,
    mates::ROOM_M,
    *,
};
use crate::{
    actor_collision::ActorGrid,
    bot_crews::{FirstStarts, without_work},
    bunker_seats::occupied_by_body,
    character_seats::Count,
    ground_exits,
};

/// Nobody starts where another APC of the side comes on this much of any way it
/// may take: all of them may leave at once.
const LEAVES_CLEAR_M: f64 = 40.;
const LOOKS_EVERY_M: f64 = 1.;
/// A person's body is this wide to each side.
pub(super) const BODY_M: f64 = 0.4;

/// Why nobody starts at an APC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoStart {
    /// A player at the wheel has driven it already.
    PlayerDrives,
    NotOperational,
    SomebodyAboard,
    /// It is under way already, or its crew gets out.
    CrewLeaves,
    /// No bot of the squad came in that is free.
    NoBot,
    /// None that its crew would take now.
    NoOpenRoad,
    /// Nobody can stand where people get out.
    NoRoom,
    /// The places could not be examined, for this reason.
    Failed(&'static str),
}

impl NoStart {
    fn name(self) -> &'static str {
        match self {
            Self::PlayerDrives => "player_drives",
            Self::NotOperational => "not_operational",
            Self::SomebodyAboard => "somebody_aboard",
            Self::CrewLeaves => "crew_leaves",
            Self::NoBot => "no_bot",
            Self::NoOpenRoad => "no_open_road",
            Self::NoRoom => "no_room",
            Self::Failed(code) => code,
        }
    }
}

/// What the places beside all APCs of a side must keep clear of.
struct Around {
    /// Everybody where they are before anyone is moved, and all vehicles.
    bodies: dynamic_collision::Snapshot,
    /// Where each APC comes when it leaves.
    lines: Vec<(u16, Vec<road::Outline>)>,
    /// The places given away already.
    taken: Vec<CharacterPosition>,
}

/// Which places beside an APC will do.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Suits {
    /// Those where nobody is in the way of another APC that leaves now. Their
    /// own waits for them.
    NextToIt,
    /// Those out of its own way too, for one who stays there.
    OutOfTheWay,
    /// Those that no road of the side touches at all, for the same.
    OffEveryRoad,
}

/// Where a vehicle that rolls straight on comes next.
pub(super) fn rolls_over(pose: ground::Pose, [half_width, half_length]: [f64; 2]) -> road::Outline {
    road::outline_of(pose, [half_width, half_length + BOARDS_FROM_M + ROOM_M])
}

fn middle_of(body: &road::Outline) -> [f64; 2] {
    [0, 1].map(|axis| (body[0][axis] + body[2][axis]) / 2.)
}

fn apart_flat(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

impl<W: Write> Engine<W> {
    /// Whether squads of bots start this match at their APCs.
    pub(crate) fn squads_start_at_apcs(&self) -> bool {
        self.bots_drive_apcs()
            && self
                .v212
                .is_some_and(|dialect| dialect.config().bot_apc_starts)
    }

    /// Move those of `placed`, the bots that came in this tick, to the APCs of
    /// `team` that are to start at one. This is the `last` try or not.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_squads(
        &mut self,
        team: u8,
        placed: &BTreeSet<u16>,
        started: &mut BTreeMap<u16, Result<usize, &'static str>>,
        last: bool,
        actors: &mut ActorGrid,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        if placed.is_empty() && !last {
            return Ok(());
        }
        let apcs = self.apcs_with_roads().into_iter();
        let apcs: Vec<_> = apcs
            .filter(|(vehicle, _)| vehicle.team == team)
            .map(|(vehicle, squad)| (vehicle.index, squad))
            .collect();
        if apcs.is_empty() {
            return Ok(());
        }
        let config = self.bot_registry.config.as_ref();
        if config.is_some_and(|config| config.autonomous) {
            // The plan the goals go by was made without these bots.
            self.refresh_breach(now, wall)?;
        }
        self.publish_first_bot_interdiction_board()?;
        let mut around = None;
        let mut left = apcs.clone();
        // One that stands behind another has an open road once that has a crew.
        loop {
            let mut waiting = Vec::new();
            for &(vehicle, squad) in &left {
                let all = &mut around;
                let begun = matches!(started.get(&vehicle), Some(Ok(_)));
                let crew = self.bot_vehicles.crews.contains_key(&vehicle);
                let start = if self.squad_reservation_count(squad) == 0 {
                    self.start_squad(vehicle, squad, placed, all, actors, now, wall)?
                } else if begun || crew {
                    // Somebody stays there, or it was a squad of bots until now.
                    continue;
                } else {
                    self.start_one_who_stays(vehicle, squad, placed, all, actors, now, wall)?
                };
                if start == Err(NoStart::NoOpenRoad) {
                    waiting.push((vehicle, squad));
                }
                let start = match (start, started.get(&vehicle).copied()) {
                    (Ok(more), Some(Ok(bots))) => Ok(bots + more),
                    (Ok(bots), _) => Ok(bots),
                    (Err(_), Some(Ok(bots))) => Ok(bots),
                    // That nobody more came in says less than what was before.
                    (Err(NoStart::NoBot), Some(why)) => why,
                    (Err(why), _) => Err(why.name()),
                };
                started.insert(vehicle, start);
            }
            if waiting.is_empty() || waiting.len() == left.len() {
                break;
            }
            left = waiting;
        }
        if !last {
            return Ok(());
        }
        let timestamp_ms = now.as_millis() as u64;
        let mut not_placed = BTreeMap::<_, usize>::new();
        for &(vehicle, squad) in &apcs {
            if let Some(Err(reason)) = started.get(&vehicle) {
                self.record(
                    json!({"op":"bot_apc_no_start","timestamp_ms":timestamp_ms,
                        "vehicle_index":vehicle,"squad_index":squad,"reason":reason}),
                    wall,
                )?;
                *not_placed.entry(*reason).or_default() += 1;
            }
        }
        let bots: Vec<_> = started.values().flatten().copied().collect();
        self.record(
            json!({"op":"bot_apc_starts","timestamp_ms":timestamp_ms,"team":team,
                "apcs":apcs.len(),"placed":bots.len(),"bots":bots.iter().sum::<usize>(),
                "not_placed":not_placed}),
            wall,
        )
    }

    /// Whether more of this crew's squad may still start beside its APC, because
    /// the first bots of the side are coming in and a bot has a seat left in it.
    pub(super) fn more_may_start(&self, crew: &VehicleCrew) -> bool {
        let index = crew.vehicle.index;
        let (Some(squad), Some(vehicle)) = (&crew.squad, self.current_ground_vehicle(index)) else {
            return false;
        };
        let side = &self.bot_registry.first_starts[usize::from(vehicle.team)];
        let begun = matches!(side, FirstStarts::Since(_, started)
            if matches!(started.apcs.get(&index), Some(Ok(_))));
        let members = || {
            let bots = self.bot_registry.members(squad.index).count();
            bots + self.squad_reservation_count(squad.index)
        };
        let aboard = self.ground_occupants(index, Count::Everyone).count();
        // The wheel and the gun are the crew's own places, not among these.
        let room = aboard < usize::from(vehicle.maximum_occupancy.unwrap_or(1))
            && self.free_ground_passenger_seat(index).is_some();
        begun && room && members() < self.match_profile().squad_capacity
    }

    /// Start the bots of one squad at its APC. Returns how many do.
    #[allow(clippy::too_many_arguments)]
    fn start_squad(
        &mut self,
        index: u16,
        squad: u16,
        placed: &BTreeSet<u16>,
        around: &mut Option<Around>,
        actors: &mut ActorGrid,
        now: Duration,
        wall: u64,
    ) -> Result<Result<usize, NoStart>, &'static str> {
        let (goal, bots) = match self.may_start_at(index, squad, placed, now) {
            Ok(start) => start,
            Err(why) => return Ok(Err(why)),
        };
        if around.is_none() {
            *around = match self.look_around(index) {
                Ok(found) => Some(found),
                Err(code) => return Ok(Err(NoStart::Failed(code))),
            };
        }
        let (Some(around), Some(vehicle)) = (around, self.drivable(index)) else {
            return Ok(Err(NoStart::NotOperational));
        };
        let known = self.bot_vehicles.crews.remove(&index);
        let is_new = known.is_none();
        let mut crew = known.unwrap_or_else(|| VehicleCrew::of_squad(vehicle, goal, squad, now));
        let started = self.start_crew(&mut crew, is_new, &bots, around, actors, now, wall);
        if !is_new || !crew.walking().is_empty() {
            self.bot_vehicles.crews.insert(index, crew);
        }
        started
    }

    /// Where the APC goes and the bots that may start at it, the first to get in
    /// first. Its crew must be able to have the ride now, but for the walk there.
    /// Those of the squad who come in later may join a crew that still waits.
    fn may_start_at(
        &mut self,
        index: u16,
        squad: u16,
        placed: &BTreeSet<u16>,
        now: Duration,
    ) -> Result<(Goal, Vec<Crew>), NoStart> {
        let vehicle = self.drivable(index).ok_or(NoStart::NotOperational)?;
        let crew = self.bot_vehicles.crews.get(&index);
        let waits = crew.map(|crew| {
            let stays = crew
                .squad
                .as_ref()
                .is_some_and(|squad| squad.leaves.is_none());
            let waits = crew.wanted && stays && !self.bot_vehicles.drives(index);
            waits.then_some(crew.goal).ok_or(NoStart::CrewLeaves)
        });
        let aboard = || self.ground_occupants(index, Count::Everyone).next();
        if waits.is_none() && aboard().is_some() {
            return Err(NoStart::SomebodyAboard);
        }
        let bots = self.first_bots_of(squad, placed, index);
        if bots.is_empty() {
            return Err(NoStart::NoBot);
        }
        if let Some(goal) = waits.transpose()? {
            return Ok((goal, bots));
        }
        Ok((self.would_go_to(vehicle, squad, now)?, bots))
    }

    /// Where a crew of `squad` would go with its APC now.
    fn would_go_to(&mut self, vehicle: Key, squad: u16, now: Duration) -> Result<Goal, NoStart> {
        let index = vehicle.index;
        let goal = self.apc_goal(index).ok_or(NoStart::NoOpenRoad)?;
        let rides = !self.is_done_with(vehicle, goal, now)
            && self.gets_on(index, goal, WORTH_M)
            && self.ride(vehicle, squad, goal).is_some();
        if !rides {
            return Err(NoStart::NoOpenRoad);
        }
        let roads = self.roads_to(index, goal).into_iter();
        self.first_metres(index, roads).map_err(NoStart::Failed)?;
        Ok(goal)
    }

    /// Where it might go, as long as it isn't known where it can. That is so while
    /// a player has the wheel, and for some ticks after.
    fn may_go_to(&self, vehicle: Key, squad: u16) -> Option<Goal> {
        let index = vehicle.index;
        if !self.is_looked_at(index) {
            return None;
        }
        let goal = self.apc_goal(index);
        let goal = goal.or_else(|| self.goal_out_of_reach(index, squad))?;
        self.ride(vehicle, squad, goal).map(|_| goal)
    }

    /// Start one bot of a squad with players at its APC, whoever is aboard, to
    /// stay there. Returns how many do.
    #[allow(clippy::too_many_arguments)]
    fn start_one_who_stays(
        &mut self,
        index: u16,
        squad: u16,
        placed: &BTreeSet<u16>,
        around: &mut Option<Around>,
        actors: &mut ActorGrid,
        now: Duration,
        wall: u64,
    ) -> Result<Result<usize, NoStart>, &'static str> {
        let Some(vehicle) = self.drivable(index) else {
            return Ok(Err(NoStart::NotOperational));
        };
        if self.player_drives(index) {
            return Ok(Err(NoStart::PlayerDrives));
        }
        let Some(&bot) = self.first_bots_of(squad, placed, index).first() else {
            return Ok(Err(NoStart::NoBot));
        };
        let goal = match self.would_go_to(vehicle, squad, now) {
            Ok(goal) => goal,
            Err(why) => match self.may_go_to(vehicle, squad) {
                Some(goal) => goal,
                None => return Ok(Err(why)),
            },
        };
        if around.is_none() {
            *around = match self.look_around(index) {
                Ok(found) => Some(found),
                Err(code) => return Ok(Err(NoStart::Failed(code))),
            };
        }
        let Some(around) = around else {
            return Ok(Err(NoStart::NoRoom));
        };
        let mut clear_of = "every_road";
        let mut found = self.places_beside(vehicle, 1, around, Suits::OffEveryRoad);
        if !matches!(&found, Ok((places, _)) if !places.is_empty()) {
            clear_of = "first_metres";
            found = self.places_beside(vehicle, 1, around, Suits::OutOfTheWay);
        }
        let (place, yaw) = match found {
            Ok((places, yaw)) => match places.first() {
                Some(place) => (*place, yaw),
                None => return Ok(Err(NoStart::NoRoom)),
            },
            Err(code) => return Ok(Err(NoStart::Failed(code))),
        };
        around.taken.push(place);
        self.stand_by((vehicle, goal), bot, (place, clear_of), now, wall)?;
        self.start_on_duty(bot, Some((place, yaw)), actors, now)?;
        Ok(Ok(1))
    }

    /// The bots of `squad` that came in this tick and have no work yet, the
    /// nearest to the vehicle first, as `crews` chooses them.
    fn first_bots_of(&self, squad: u16, placed: &BTreeSet<u16>, vehicle: u16) -> Vec<Crew> {
        let Some(vehicle) = self.current_ground_vehicle(vehicle) else {
            return Vec::new();
        };
        let mut bots: Vec<_> = placed
            .iter()
            .filter_map(|&id| {
                let bot = self.bot_registry.bots.get(&id)?;
                let ours = bot.target.squad.squad_index() == squad
                    && bot.target.faction == vehicle.faction;
                let generation = without_work(bot).filter(|_| ours)?;
                let away = apart(bot.target.runtime?.position, vehicle.position);
                let bot = Crew {
                    bot: id,
                    generation,
                };
                Some((away, bot))
            })
            .collect();
        bots.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        bots.into_iter().map(|(_, bot)| bot).collect()
    }

    /// Put `bots` beside the APC of `crew`, one for each place that is open.
    #[allow(clippy::too_many_arguments)]
    fn start_crew(
        &mut self,
        crew: &mut VehicleCrew,
        is_new: bool,
        bots: &[Crew],
        around: &mut Around,
        actors: &mut ActorGrid,
        now: Duration,
        wall: u64,
    ) -> Result<Result<usize, NoStart>, &'static str> {
        // Somebody else may have taken a seat since the last ones started.
        let filled = |crew: &VehicleCrew| {
            let places = crew.places.iter();
            places.filter(|place| place.crew.is_some()).count()
        };
        self.make_places(crew, filled(crew) + bots.len(), now, wall)?;
        let open = crew.places.iter();
        let open = open.filter(|place| place.duty == Duty::Open).count();
        let places = open.min(bots.len());
        let found = self.places_beside(crew.vehicle, places, around, Suits::NextToIt);
        let (places, yaw) = match found {
            Ok(places) => places,
            Err(code) => return Ok(Err(NoStart::Failed(code))),
        };
        self.make_places(crew, filled(crew) + places.len(), now, wall)?;
        if places.is_empty() {
            return Ok(Err(NoStart::NoRoom));
        }
        if is_new {
            let mut row = crew.receipt("called", now);
            row["at_start"] = json!(true);
            self.record(row, wall)?;
        }
        around.taken.extend(&places);
        for (&bot, &place) in bots.iter().zip(&places) {
            let mut open = crew.places.iter();
            let Some(slot) = open.position(|place| place.duty == Duty::Open) else {
                break;
            };
            let mut row = crew.receipt("starts", now);
            row["object_index"] = json!(bot.bot);
            row["object_generation"] = json!(bot.generation);
            row["seat"] = json!(crew.places[slot].seat);
            row["position"] = json!(place);
            self.record(row, wall)?;
            self.start_on_duty(bot, Some((place, yaw)), actors, now)?;
            let ordered = self.ordered_away(bot.bot, crew.goal);
            crew.expect(slot, bot, place, (0., ordered), now);
        }
        Ok(Ok(places.len()))
    }

    /// Set the places of a crew that is to have so many bots.
    fn make_places(
        &mut self,
        crew: &mut VehicleCrew,
        bots: usize,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        if let Some(squad) = &mut crew.squad {
            squad.bots = bots;
        }
        self.settle_and_release(crew, now, wall)
    }

    /// Up to `count` places on the ground beside an APC from which it can be
    /// boarded, and which way one looks there.
    fn places_beside(
        &self,
        vehicle: Key,
        count: usize,
        around: &Around,
        suits: Suits,
    ) -> Result<(Vec<CharacterPosition>, u16), &'static str> {
        let index = vehicle.index;
        let known = self.current_ground_vehicle(index);
        let policy = known.as_ref().and_then(|vehicle| vehicle.exit_policy());
        let policy = policy.ok_or("ground_exit_policy_required")?;
        let pose = self.current(vehicle).ok_or("vehicle_not_found")?.pose;
        let extents = self.half_extents(index).ok_or("vehicle_without_road")?;
        let (hull, floor) = (road::outline_of(pose, extents), ground_under(pose)[1]);
        // Only what others drive over near this one matters here.
        let [middle, corner] = [middle_of(&hull), hull[0]];
        let reach = apart_flat(middle, corner) + BOARDS_FROM_M + ROOM_M;
        let near = |body: &&road::Outline| {
            let its = middle_of(body);
            apart_flat(its, middle) <= reach + apart_flat(its, body[0])
        };
        let its_own = suits != Suits::NextToIt;
        let lines = around.lines.iter();
        let lines = lines.filter(|(other, _)| its_own || *other != index);
        let lines = lines.flat_map(|(_, line)| line.iter().filter(near));
        let passing = if suits == Suits::OffEveryRoad {
            self.roads_past(index, reach)
        } else {
            Vec::new()
        };
        // Without its driver's doing it rolls along its own line.
        let rolls = self.player_has_wheel(index);
        let rolls = rolls.then(|| rolls_over(pose, extents));
        let ways: Vec<_> = lines.chain(&passing).chain(&rolls).collect();
        let suits = |at: [f64; 2]| {
            (BODY_M..=BOARDS_FROM_M).contains(&gap(&hull, at))
                && !ways.iter().any(|body| gap(body, at) < ROOM_M)
        };
        let occupied = |at: CharacterPosition, characters| {
            let taken = |other: &CharacterPosition| ground_exits::overlaps(*other, at);
            let level = (f64::from(at.y) - floor).abs() <= road::LEVEL_M;
            // It is not exactly where it was looked for.
            if !level || !suits(flat(at)) || around.taken.iter().any(taken) {
                return Ok(true);
            }
            match occupied_by_body(&around.bodies, u16::MAX, at, characters) {
                // They touch.
                Err("dynamic_collision_boundary_uncertain") => Ok(true),
                other => other,
            }
        };
        let world = self.exit_world(self.bunker_exit_scene()?);
        let origin = [pose.position.x, pose.position.y, pose.position.z].map(f64::from);
        let offsets = policy.offsets();
        let places = ground_exits::all_beside(&world, origin, &offsets, &suits, &occupied, count)?;
        let places = places.into_iter().map(|(_, place)| place).collect();
        Ok((places, policy.exit(u32::MAX)?.packed_yaw))
    }

    /// See who and what is where, and where the APCs of the side of this one
    /// leave.
    fn look_around(&self, index: u16) -> Result<Around, &'static str> {
        let apcs = self.apcs_with_roads();
        let side = apcs.iter().find(|(vehicle, _)| vehicle.index == index);
        let side = side.map(|(vehicle, _)| vehicle.team);
        let ours = apcs
            .iter()
            .filter(|(vehicle, _)| Some(vehicle.team) == side);
        let routes = self.vehicle_routes.as_ref();
        let lines = ours.filter_map(|(vehicle, _)| {
            let index = vehicle.index;
            // Which of its roads it takes changes as soon as one ahead has a crew,
            // and in Domination also where it goes. Only a gate keeps it off one.
            let goal = self.apc_goal(index);
            let roads = routes?.of(index).filter(|road| {
                if self.apcs_assault() {
                    is_a_squads(road.goal) && self.leads_on(index, road)
                } else {
                    Some(road.goal) == goal
                }
            });
            // One that can be laid on none of them goes nowhere.
            Some((index, self.first_metres(index, roads).ok()?))
        });
        Ok(Around {
            bodies: self.owned_dynamic_collision_snapshot(u32::MAX, None)?,
            lines: lines.collect(),
            taken: Vec::new(),
        })
    }

    /// Where an APC of the same side comes within `reach` of this one on any of
    /// its roads, open or not.
    fn roads_past(&self, index: u16, reach: f64) -> Vec<road::Outline> {
        let apcs = self.apcs_with_roads();
        let side = apcs.iter().find(|(vehicle, _)| vehicle.index == index);
        let side = side.map(|(vehicle, _)| vehicle.team);
        let (Some(routes), Some(own)) = (&self.vehicle_routes, self.drivable(index)) else {
            return Vec::new();
        };
        let Some(middle) = self.current(own).map(|own| flat(own.pose.position)) else {
            return Vec::new();
        };
        let ours = apcs
            .iter()
            .filter(|(vehicle, _)| Some(vehicle.team) == side);
        let roads = ours.flat_map(|(vehicle, _)| routes.of(vehicle.index));
        let mut past = Vec::new();
        for road in roads.filter(|road| is_a_squads(road.goal)) {
            let Ok(track) = self.track(road) else {
                continue;
            };
            let [half_width, half_length] = road.half_extents;
            let reach = reach + half_width.hypot(half_length);
            let looks = (track.length() / LOOKS_EVERY_M).ceil() as usize;
            let near = (0..=looks)
                .map(|look| look as f64 * LOOKS_EVERY_M)
                .filter(|s| {
                    let [x, _, z] = track.at(*s);
                    apart_flat([x, z], middle) <= reach
                });
            past.extend(near.map(|s| outline_on(&track, s, road.half_extents)));
        }
        past
    }

    /// Where a vehicle comes on the first metres of any of these roads. If it
    /// can be laid on none, this is why.
    fn first_metres<'a>(
        &self,
        vehicle: u16,
        roads: impl Iterator<Item = &'a Arc<Route>>,
    ) -> Result<Vec<road::Outline>, &'static str> {
        let looks = |metres: f64| {
            let looks = (metres.max(0.) / LOOKS_EVERY_M).ceil() as usize;
            (0..=looks).map(|look| look as f64 * LOOKS_EVERY_M)
        };
        let mut line = Vec::new();
        let mut failed = "no_road";
        for road in roads {
            // It may have to go back along another road first.
            let out = self.way_out(vehicle, road);
            let plan = match &out {
                Some(out) => self.plan_back(vehicle, out),
                None => self.plan_road(vehicle, road),
            };
            let drive = match plan {
                Ok((_, drive)) => drive,
                Err(code) => {
                    failed = code;
                    continue;
                }
            };
            let from = drive.along();
            let Some(out) = out else {
                line.extend(looks(LEAVES_CLEAR_M).map(|s| drive.outline(from + s)));
                continue;
            };
            let back = out.metres.min(LEAVES_CLEAR_M);
            line.extend(looks(back).map(|s| drive.outline(from - s)));
            if let Some(place) = self.place_after(vehicle, road, Some(&out)) {
                let on = |s| outline_on(&place.track, place.from + s, road.half_extents);
                line.extend(looks(LEAVES_CLEAR_M - back).map(on));
            }
        }
        if line.is_empty() {
            Err(failed)
        } else {
            Ok(line)
        }
    }
}

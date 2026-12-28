//! Defending gunners start the match at their bunker.
//!
//! The first time a match places the bots of a side, one of them for each of
//! its working guns goes to an exit of that bunker instead of its normal start
//! point: on foot, where the gun can be boarded from. It has the post from then
//! on like a bot that has just walked there, and boards by the same rules
//! (`bot_crews`). Nothing else about it differs: it keeps its slot, squad and
//! role, and its next life starts at its normal start point.
//!
//! All bots are placed as usual first and those few are then moved, in the same
//! tick and before any client is told of them. So everybody else starts exactly
//! where they would have, and the start points of the gunners stay empty.
//!
//! A place beside a gun can be told only once the bunkers stand. So the first
//! bots of a match come in after that, which is a tick after it has started.
//!
//! The bots of a squad with an APC start beside that in the same way: see
//! `bot_vehicles::starts`.
use super::*;
use crate::{actor_collision::ActorGrid, bunker_seats::occupied_by_body};

/// Why nobody starts at a gun. The last ones are of its exits: of two exits,
/// the later reason tells more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum NoStart {
    /// The gun is wrecked or has its bot already.
    GunUnavailable,
    PlayerAboard,
    ExitsClosed,
    /// Nobody can stand there: no ground, or something solid in the way.
    NoGround,
    /// The gun cannot be boarded from the ground there.
    OutOfReach,
    /// Someone or a vehicle stands there.
    Occupied,
    /// No bot is left that may be a gunner.
    NoBot,
    /// The place could not be examined, for this reason.
    Failed(&'static str),
}

/// How long after a side's first bots were due its guns and APCs may still get
/// starters.
const STARTS_FOR: Duration = Duration::from_secs(5);

/// Where a side is with the start of its first bots at its guns and APCs. It
/// begins when they are due, even if players hold all the side's places, and
/// happens once in a match.
#[derive(Clone, Debug, Default)]
pub(crate) enum FirstStarts {
    #[default]
    Ahead,
    /// Its first bots are due, but wait since then for the bunkers.
    Waiting(Duration),
    /// Its first bots are coming in, since then.
    Since(Duration, Started),
    /// They came in then.
    Over(Duration),
}

/// Where the first bots of a side have started so far.
#[derive(Clone, Debug, Default)]
pub(crate) struct Started {
    /// The guns that have had their starter.
    guns: BTreeSet<u16>,
    /// How many have started at each APC, or why nobody has.
    pub(crate) apcs: BTreeMap<u16, Result<usize, &'static str>>,
}

impl NoStart {
    fn name(self) -> &'static str {
        match self {
            Self::GunUnavailable => "gun_unavailable",
            Self::PlayerAboard => "player_aboard",
            Self::ExitsClosed => "exits_closed",
            Self::NoGround => "no_ground",
            Self::OutOfReach => "out_of_reach",
            Self::Occupied => "occupied",
            Self::NoBot => "no_bot",
            Self::Failed(code) => code,
        }
    }
}

/// A place beside a gun to start at.
#[derive(Clone, Copy)]
struct Place {
    /// The authored exit it is at.
    exit: replication::CharacterPosition,
    position: replication::CharacterPosition,
    /// None for a bot that is there already.
    packed_yaw: Option<u16>,
    gun_m: f32,
}

/// Of those that may be a gunner, a squad's leader is the last choice, then a
/// second one of a squad, then one from a squad with a player, then one with a
/// medkit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Rank {
    leads: bool,
    squad_gave_one: bool,
    with_player: bool,
    medic: bool,
}

/// A bot that may be a gunner, and where it normally starts.
struct Choice {
    rank: Rank,
    crew: Crew,
    position: replication::CharacterPosition,
}

/// Bunkers are start points too: the first choice of the bots that can board
/// from where they start anyway, by an open exit of `hospital`.
fn already_there<'a>(
    hospital: &IndexedHospital<'_>,
    closed: &[replication::CharacterPosition],
    choices: &'a [Choice],
) -> Option<(&'a Choice, Place)> {
    let exits: Vec<_> = hospital
        .exit_policy
        .candidate_positions()
        .filter(|exit| !closed.contains(exit))
        .collect();
    let there = choices
        .iter()
        .flat_map(|choice| exits.iter().map(move |&exit| (choice, exit)))
        .filter(|(choice, exit)| can_board_from(hospital, choice.position, *exit));
    let away_m = |(choice, exit): &(&Choice, _)| distance(point(choice.position), point(*exit));
    let (choice, exit) = there.min_by(|a, b| {
        let by_way = away_m(a).total_cmp(&away_m(b));
        a.0.rank.cmp(&b.0.rank).then(by_way)
    })?;
    let place = Place {
        exit,
        position: choice.position,
        packed_yaw: None,
        gun_m: hospital.mount_distance(choice.position),
    };
    Some((choice, place))
}

impl<W: Write> Engine<W> {
    /// Whether bots start this match at its guns.
    fn gunners_start_at_guns(&self) -> bool {
        self.crews_have_posts()
            && self.v212.is_some_and(|dialect| {
                let config = dialect.config();
                config.bot_crews.turrets && config.bot_crew_starts
            })
    }

    /// What the first bots of a match are to wait for: some start at its bunkers,
    /// which its mode puts up in its own first tick, once the match has started.
    /// Where the APCs are to go is known only then too.
    pub(crate) fn first_bots_wait_for(&self) -> Option<&'static str> {
        if !self.gunners_start_at_guns() && !self.squads_start_at_apcs() {
            return None;
        }
        if !self.match_started {
            return Some("match_not_started");
        }
        let stand = || match (&self.acquisition_gameplay, &self.domination_gameplay) {
            (Some(mode), _) => mode.started(),
            (None, Some(mode)) => mode.runtime.is_started(),
            (None, None) => true,
        };
        (!stand()).then_some("bunkers_not_up")
    }

    /// Since when the battle has been open for `team`: its first wave, with which
    /// its first bots come in. Before that nobody of the side is in the world.
    pub(crate) fn battle_opened(&self, team: u8) -> Option<Duration> {
        match self.bot_registry.first_starts[usize::from(team)] {
            FirstStarts::Since(at, _) | FirstStarts::Over(at) => Some(at),
            FirstStarts::Ahead | FirstStarts::Waiting(_) => None,
        }
    }

    /// Whether it is open. Where bots of the side are in the world without a first
    /// wave (tests) it always was.
    pub(crate) fn battle_is_open(&self, team: u8) -> bool {
        let mut bots = self.bot_registry.bots.values();
        self.battle_opened(team).is_some() || bots.any(|bot| bot.target.squad.team() == team)
    }

    /// Record that the first bots of `team`, which are due, wait for `reason`, and
    /// when that is over: each once in a match.
    pub(crate) fn note_first_bots_wait(
        &mut self,
        team: u8,
        reason: Option<&'static str>,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let side = usize::from(team);
        let timestamp_ms = now.as_millis() as u64;
        let (row, next) = match (&self.bot_registry.first_starts[side], reason) {
            (FirstStarts::Ahead, Some(reason)) => (
                json!({"op":"bot_crew_starts_waiting","timestamp_ms":timestamp_ms,"team":team,
                    "reason":reason}),
                FirstStarts::Waiting(now),
            ),
            (FirstStarts::Waiting(since), None) => (
                json!({"op":"bot_crew_starts_ready","timestamp_ms":timestamp_ms,"team":team,
                    "waited_ms":now.saturating_sub(*since).as_millis() as u64}),
                FirstStarts::Since(now, Started::default()),
            ),
            _ => return Ok(()),
        };
        self.record(row, wall)?;
        self.bot_registry.first_starts[side] = next;
        Ok(())
    }

    /// The first bots of `team` in this match are due, and `placed` are the bots
    /// of all sides that came in this tick. Move one to each gun of the side, and
    /// those of its squads with an APC to that. Unless the side is `complete`,
    /// more may come in the next ticks.
    pub(crate) fn start_first_bots(
        &mut self,
        team: u8,
        placed: &BTreeSet<u16>,
        complete: bool,
        actors: &mut ActorGrid,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let (guns, apcs) = (self.gunners_start_at_guns(), self.squads_start_at_apcs());
        let side = usize::from(team);
        let (since, mut started) = match &self.bot_registry.first_starts[side] {
            FirstStarts::Ahead | FirstStarts::Waiting(_) => (now, Started::default()),
            FirstStarts::Since(since, started) => (*since, started.clone()),
            FirstStarts::Over(_) => return Ok(()),
        };
        let last = complete || !guns && !apcs || now.saturating_sub(since) >= STARTS_FOR;
        if guns {
            self.start_gunners(team, placed, &mut started.guns, last, actors, now, wall)?;
        }
        if apcs {
            self.start_squads(team, placed, &mut started.apcs, last, actors, now, wall)?;
        }
        self.bot_registry.first_starts[side] = if last {
            FirstStarts::Over(since)
        } else {
            FirstStarts::Since(since, started)
        };
        Ok(())
    }

    /// Move one of `placed` to each gun of `team` that has had no starter yet.
    /// This is the `last` try or not.
    #[allow(clippy::too_many_arguments)]
    fn start_gunners(
        &mut self,
        team: u8,
        placed: &BTreeSet<u16>,
        started: &mut BTreeSet<u16>,
        last: bool,
        actors: &mut ActorGrid,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        self.build_posts();
        let mut guns = 0;
        let mut not_placed = BTreeMap::<_, usize>::new();
        for slot in 0..self.bot_crews.posts.len() {
            let Some(index) = self.bot_crews.posts[slot].hospital().filter(|&index| {
                let world = self.bunker_world.as_ref();
                let hospital = world.and_then(|world| world.hospital(index));
                hospital.is_some_and(|hospital| hospital.team == team)
            }) else {
                continue;
            };
            guns += 1;
            if started.contains(&index) || (placed.is_empty() && !last) {
                continue;
            }
            let start = self.start_for(slot, index, placed);
            match start {
                Ok((crew, place)) => {
                    self.start_at_gun(slot, crew, &place, actors, now, wall)?;
                    started.insert(index);
                }
                // Another tick may do better.
                Err(_) if !last => {}
                Err(why) => {
                    let reason = why.name();
                    self.record(
                        json!({"op":"bot_crew_no_start","timestamp_ms":now.as_millis() as u64,
                            "bunker_index":index,"reason":reason}),
                        wall,
                    )?;
                    *not_placed.entry(reason).or_default() += 1;
                }
            }
        }
        if last && guns > 0 {
            self.record(
                json!({"op":"bot_crew_starts","timestamp_ms":now.as_millis() as u64,"team":team,
                    "guns":guns,"placed":started.len(),"not_placed":not_placed}),
                wall,
            )?;
        }
        Ok(())
    }

    /// Which of `placed` starts at the gun of a post, and where.
    fn start_for(
        &self,
        slot: usize,
        index: u16,
        placed: &BTreeSet<u16>,
    ) -> Result<(Crew, Place), NoStart> {
        let post = &self.bot_crews.posts[slot];
        let world = self.bunker_world.as_ref();
        let hospital = world
            .and_then(|world| world.hospital(index))
            .filter(|hospital| hospital.turret_operational)
            .ok_or(NoStart::GunUnavailable)?;
        if self
            .bunker_occupants(index, Count::PlayersOnly)
            .next()
            .is_some()
        {
            return Err(NoStart::PlayerAboard);
        }
        if !matches!(post.duty, Duty::Open { .. }) {
            return Err(NoStart::GunUnavailable);
        }
        let choices = self.choices(&hospital, placed);
        let there = already_there(&hospital, &post.closed, &choices);
        if let Some((choice, place)) = there
            && !(choice.rank.leads || choice.rank.squad_gave_one || choice.rank.with_player)
        {
            return Ok((choice.crew, place));
        }
        let place = match (self.place_beside_gun(&hospital, &post.closed), there) {
            // Nobody else has room there.
            (Err(NoStart::Occupied), Some((choice, place))) => return Ok((choice.crew, place)),
            (place, _) => place?,
        };
        let away_m = |choice: &Choice| distance(point(choice.position), point(place.position));
        let crew = choices
            .iter()
            .min_by(|a, b| {
                let by_way = away_m(a).total_cmp(&away_m(b));
                a.rank.cmp(&b.rank).then(by_way).then(a.crew.cmp(&b.crew))
            })
            .ok_or(NoStart::NoBot)?
            .crew;
        Ok((crew, place))
    }

    /// Where a bot can start at the gun of `hospital`: at the exit nearest to it
    /// that is open, clear and near enough to board from.
    fn place_beside_gun(
        &self,
        hospital: &IndexedHospital<'_>,
        closed: &[replication::CharacterPosition],
    ) -> Result<Place, NoStart> {
        let scene = self.bunker_exit_scene().map_err(NoStart::Failed)?;
        let bodies = self
            .owned_dynamic_collision_snapshot(u32::MAX, None)
            .map_err(NoStart::Failed)?;
        let ground = self.exit_world(scene);
        let facing = hospital.exit_policy.exit(u32::MAX);
        let packed_yaw = facing.map_err(NoStart::Failed)?.packed_yaw;
        let mut exits: Vec<_> = hospital.exit_policy.candidate_positions().collect();
        exits.sort_by(|&a, &b| {
            let gun_m = |exit| hospital.mount_distance(exit);
            gun_m(a).total_cmp(&gun_m(b))
        });
        let mut why = NoStart::ExitsClosed;
        for exit in exits {
            if closed.contains(&exit) {
                continue;
            }
            let [x, y, z] = point(exit);
            let Some(position) = ground.stand_at(x, z, y).map_err(NoStart::Failed)? else {
                why = why.max(NoStart::NoGround);
                continue;
            };
            if !can_board_from(hospital, position, exit) {
                why = why.max(NoStart::OutOfReach);
            } else if occupied_by_body(&bodies, u16::MAX, position, true)
                .map_err(NoStart::Failed)?
            {
                why = why.max(NoStart::Occupied);
            } else {
                return Ok(Place {
                    exit,
                    position,
                    packed_yaw: Some(packed_yaw),
                    gun_m: hospital.mount_distance(position),
                });
            }
        }
        Err(why)
    }

    /// Those of `placed`, which no client has seen anywhere yet, that may be the
    /// gunner of `hospital`.
    fn choices(&self, hospital: &IndexedHospital<'_>, placed: &BTreeSet<u16>) -> Vec<Choice> {
        let posts = self.bot_crews.posts.iter();
        let gone: BTreeSet<_> = posts
            .filter_map(|post| self.bot_registry.bots.get(&post.duty.crew()?.bot))
            .map(|bot| bot.target.squad.squad_index())
            .collect();
        let team_item = bot_healing::team_item(&self.item_catalog);
        let mut leaders = BTreeMap::new();
        let choice = |&id: &u16| {
            let bot = self.bot_registry.bots.get(&id)?;
            let squad = bot.target.squad;
            if hospital.team != squad.team() || hospital.faction != bot.target.faction {
                return None;
            }
            let squad = squad.squad_index();
            let generation = without_work(bot).filter(|_| !self.follows_order(squad))?;
            let leader = *leaders.entry(squad).or_insert_with(|| {
                self.squad_leader_index(squad, &self.squad_members(squad, None))
            });
            let medic = team_item.is_some_and(|item| {
                bot_healing::medkit_slot(&self.item_catalog, item, &bot.target.loadout).is_some()
            });
            let crew = Crew {
                bot: id,
                generation,
            };
            Some(Choice {
                rank: Rank {
                    leads: leader == id,
                    squad_gave_one: gone.contains(&squad),
                    with_player: self.squad_reservation_count(squad) > 0,
                    medic,
                },
                crew,
                position: bot.target.position,
            })
        };
        placed.iter().filter_map(choice).collect()
    }

    /// Put `crew` at `place` and give it the post, as if it had walked there.
    fn start_at_gun(
        &mut self,
        slot: usize,
        crew: Crew,
        place: &Place,
        actors: &mut ActorGrid,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let index = self.bot_crews.posts[slot].hospital();
        let squad = self.bot_registry.squad_of(crew.bot);
        let mut row = crew_row("bot_crew_start", crew, index, now);
        row["squad_index"] = json!(squad);
        row["exit"] = json!(place.exit);
        row["position"] = json!(place.position);
        row["gun_m"] = json!(place.gun_m);
        self.record(row, wall)?;
        let moves = place.packed_yaw.map(|yaw| (place.position, yaw));
        self.start_on_duty(crew, moves, actors, now)?;
        let post = &mut self.bot_crews.posts[slot];
        post.way = Way {
            set_out: now,
            planned_from: Some(place.position),
            ..Way::default()
        };
        post.duty = Duty::Walking {
            crew,
            goal: place.exit,
            best_distance_m: 0.,
            progress_at: now,
        };
        Ok(())
    }

    /// A bot that came in this tick starts with a crew's duty, at another place
    /// than its normal one if it `moves`.
    pub(crate) fn start_on_duty(
        &mut self,
        crew: Crew,
        moves: Option<(replication::CharacterPosition, u16)>,
        actors: &mut ActorGrid,
        now: Duration,
    ) -> Result<(), &'static str> {
        let body = self.bot_movement_body();
        let registry = &mut self.bot_registry;
        if let Some((position, yaw)) = moves {
            registry.correct_character_position(crew.bot, crew.generation, position, now)?;
            bot_registry::reserve_pose(actors, crew.bot, point(position), body)?;
            if let Some(bot) = registry.bots.get_mut(&crew.bot) {
                bot.yaw = yaw;
            }
        }
        if let Some(bot) = registry.bots.get_mut(&crew.bot) {
            bot.crew_walk = true;
            bot.move_attempted = true;
        }
        Ok(())
    }
}

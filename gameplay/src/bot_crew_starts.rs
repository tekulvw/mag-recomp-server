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
struct Place {
    /// The authored exit it is at.
    exit: replication::CharacterPosition,
    position: replication::CharacterPosition,
    packed_yaw: u16,
    gun_m: f32,
}

impl<W: Write> Engine<W> {
    /// Move one of the bots of `team`, which have just had their first lives of
    /// the match, to each gun of their side.
    pub(crate) fn start_gunners(
        &mut self,
        team: u8,
        actors: &mut ActorGrid,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let on = self.v212.is_some_and(|dialect| {
            let config = dialect.config();
            config.bot_crews.turrets && config.bot_crew_starts
        });
        if !on || !self.crews_have_posts() {
            return Ok(());
        }
        self.create_posts();
        let (mut guns, mut placed) = (0, 0);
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
            let start = self
                .place_beside_gun(slot, index)
                .and_then(|place| Ok((self.starter(index, &place).ok_or(NoStart::NoBot)?, place)));
            match start {
                Ok((crew, place)) => {
                    self.start_at_gun(slot, crew, &place, actors, now, wall)?;
                    placed += 1;
                }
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
        if guns == 0 {
            return Ok(());
        }
        self.record(
            json!({"op":"bot_crew_starts","timestamp_ms":now.as_millis() as u64,"team":team,
                "guns":guns,"placed":placed,"not_placed":not_placed}),
            wall,
        )
    }

    /// Where a bot can start at the gun of a post: at the exit nearest to it
    /// that is open, clear and near enough to board from.
    fn place_beside_gun(&self, slot: usize, index: u16) -> Result<Place, NoStart> {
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
            if post.closed.contains(&exit) {
                continue;
            }
            let [x, y, z] = point(exit);
            let Some(position) = ground.stand_at(x, z, y).map_err(NoStart::Failed)? else {
                why = why.max(NoStart::NoGround);
                continue;
            };
            if !can_board_from(&hospital, position, exit) {
                why = why.max(NoStart::OutOfReach);
            } else if occupied_by_body(&bodies, u16::MAX, position, true)
                .map_err(NoStart::Failed)?
            {
                why = why.max(NoStart::Occupied);
            } else {
                return Ok(Place {
                    exit,
                    position,
                    packed_yaw,
                    gun_m: hospital.mount_distance(position),
                });
            }
        }
        Err(why)
    }

    /// The bot to start at the gun of hospital `index`. Of those that may be
    /// its gunner, a squad's leader is the last choice, then a second one of a
    /// squad, then one from a squad with a player, then one with a medkit. Then
    /// the nearest goes.
    fn starter(&self, index: u16, place: &Place) -> Option<Crew> {
        let hospital = self.bunker_world.as_ref()?.hospital(index)?;
        let gone: BTreeSet<_> = self
            .bot_crews
            .posts
            .iter()
            .filter_map(|post| self.bot_registry.bots.get(&post.duty.crew()?.bot))
            .map(|bot| bot.target.squad.squad_index())
            .collect();
        let team_item = bot_healing::team_item(&self.item_catalog);
        let mut leaders = BTreeMap::new();
        let choices = self.bot_registry.bots.iter().filter_map(|(&id, bot)| {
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
            let rank = (
                leader == id,
                gone.contains(&squad),
                self.squad_reservation_count(squad) > 0,
                medic,
            );
            let away_m = distance(point(bot.target.position), point(place.position));
            let crew = Crew {
                bot: id,
                generation,
            };
            Some((rank, away_m, crew))
        });
        choices
            .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)))
            .map(|(_, _, crew)| crew)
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
        let body = self.bot_movement_body();
        let registry = &mut self.bot_registry;
        registry.correct_character_position(crew.bot, crew.generation, place.position, now)?;
        actors.remove(crew.bot);
        bot_registry::reserve_pose(actors, crew.bot, point(place.position), body)?;
        if let Some(bot) = registry.bots.get_mut(&crew.bot) {
            bot.yaw = place.packed_yaw;
            bot.crew_walk = true;
            bot.move_attempted = true;
        }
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
}

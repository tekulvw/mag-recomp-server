//! Which bot mans a gun, and when it gives the gun up to a player.
//!
//! A post is one gun with the bot that has it. The bot gives the gun up as soon
//! as a player who could really be given it boards the bunker or comes within
//! [`YIELD_RADIUS_M`] on foot: it moves to a passenger seat, or out on foot
//! when there is none, for [`YIELD`]. If nobody takes the gun by then it goes
//! back, and the players still there have declined: the bot stays for them
//! until they change seat, go farther than [`MOVED_AWAY_M`] or start another
//! life. Once a player holds the gun, the bot leaves the bunker and the post is
//! open.
//!
//! A player who asks for the gun, or for any seat a bot is in the way of, is
//! given it whatever the post says (`make_room_for_player`).
//!
//! The bot can die, be replaced by a player or be reset between two ticks, so a
//! post names it by index and life, and looks it up each time.
use crate::{character_seats::Count, seated_death::SeatIdentity, structures::IndexedHospital, *};
use std::collections::BTreeMap;

/// A player on foot this near to a mount point of the bunker wants the gun.
pub(crate) const YIELD_RADIUS_M: f32 = 5.0;
/// A player on foot farther than this has gone away.
pub(crate) const MOVED_AWAY_M: f32 = 8.0;
/// How long the gun is left to a player who wants it, and to one who had it.
pub(crate) const YIELD: Duration = Duration::from_secs(10);
/// `retry_at` of a post no bot can have: a player is at the gun, or the turret
/// has no grants left for bots before its next reset.
const NEVER: Duration = Duration::MAX;

/// A bot in one of its lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Crew {
    pub bot: u16,
    pub generation: u32,
}

/// Where a player is at a bunker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    OnFoot,
    Aboard(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Duty {
    /// No bot has the post. None is to be sent before `retry_at`.
    Open { retry_at: Duration },
    /// The bot is at the gun, or on its way back there from a passenger seat.
    Manned(Crew),
    /// The bot has left the gun to a player: it is in a passenger seat, or on
    /// foot if there was none.
    Yielding { crew: Crew, until: Duration },
}

/// A player in one of its lives.
type Life = (u16, u32);

/// One gun, and who mans it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Post {
    /// The seat this post's role fills.
    pub seat: SeatIdentity,
    pub duty: Duty,
    /// The players this crew no longer yields to, and where they were.
    declined: BTreeMap<Life, Place>,
    /// The last player at the gun, until the post may be manned again.
    last_player: Option<Life>,
}

/// Every post of the world.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Crews {
    posts: Vec<Post>,
}

impl Crews {
    /// `crew` has just taken `seat`: the post is its own, and whoever declined
    /// the gun under the last crew is asked anew.
    #[cfg_attr(not(test), expect(dead_code, reason = "nothing sends a gunner yet"))]
    pub(crate) fn man(&mut self, seat: SeatIdentity, crew: Crew) {
        self.posts.retain(|post| post.seat != seat);
        self.posts.push(Post {
            seat,
            duty: Duty::Manned(crew),
            declined: BTreeMap::new(),
            last_player: None,
        });
    }

    /// `bot` was moved from its gun for a player.
    pub(crate) fn gave_way(&mut self, bot: u16, now: Duration) {
        for post in &mut self.posts {
            if let Duty::Manned(crew) = post.duty
                && crew.bot == bot
            {
                post.duty = Duty::Yielding {
                    crew,
                    until: now.saturating_add(YIELD),
                };
            }
        }
    }
}

/// The life a player is in, downed or not.
fn life(actor: &Active) -> Option<Life> {
    let (generation, _) = actor.life.damage_health()?;
    Some((actor.reservation.player, generation))
}

/// How far a player on foot is from the bunker's nearest mount point.
fn distance_on_foot(hospital: &IndexedHospital<'_>, actor: &Active) -> Option<f32> {
    let sample = actor.tracking.sample.filter(|_| !actor.is_mounted())?;
    Some(hospital.mount_distance(sample.position))
}

/// Where a player is at the bunker: in it, or on foot within `radius`.
fn place(hospital: &IndexedHospital<'_>, actor: &Active, radius: f32) -> Option<Place> {
    match actor.seat_identity() {
        Some(SeatIdentity::Bunker {
            index: Some(index),
            seat,
        }) => (index == hospital.index).then_some(Place::Aboard(seat)),
        Some(_) => None,
        None => distance_on_foot(hospital, actor)
            .is_some_and(|distance| distance <= radius)
            .then_some(Place::OnFoot),
    }
}

impl<W: Write> Engine<W> {
    /// Bring every post up to date with where the players and its bot are now.
    /// A post changes only once its bot's move is recorded and made.
    pub(crate) fn tick_bot_crews(&mut self, now: Duration, wall: u64) -> Result<(), &'static str> {
        if self.bot_crews.posts.is_empty()
            || !self.v212_bot_crews().turrets
            || !self
                .peers
                .values()
                .chain(self.active.iter())
                .any(|actor| actor.ready_for_updates && actor.initial_objects.is_some())
        {
            return Ok(());
        }
        for slot in 0..self.bot_crews.posts.len() {
            let mut post = self.bot_crews.posts[slot].clone();
            self.advance_post(&mut post, now, wall)?;
            self.bot_crews.posts[slot] = post;
        }
        Ok(())
    }

    fn advance_post(
        &mut self,
        post: &mut Post,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let SeatIdentity::Bunker {
            index: Some(index),
            seat: gun,
        } = post.seat
        else {
            return Ok(());
        };
        self.forget_declined(post, index);
        let mut seated = None;
        match post.duty {
            Duty::Manned(crew) | Duty::Yielding { crew, .. } if self.crew_lives(crew) => {
                seated = self.crew_seat(crew, index).map(|seat| (crew.bot, seat));
            }
            // The place it had given up stays the player's until then.
            Duty::Yielding { until, .. } => post.duty = Duty::Open { retry_at: until },
            Duty::Manned(_) => post.duty = Duty::Open { retry_at: now },
            Duty::Open { .. } => {}
        }
        if let Some(player) = self.player_at(index, gun) {
            post.last_player = Some(player);
            if let Some((bot, _)) = seated
                && !self.bot_gives_way(bot, index, false, "player_took_gun", now, wall)?
            {
                return Ok(());
            }
            post.duty = Duty::Open { retry_at: NEVER };
            return Ok(());
        }
        match (post.duty, seated) {
            (Duty::Manned(_), None) => post.duty = Duty::Open { retry_at: now },
            (Duty::Manned(crew), Some((bot, seat))) => {
                let wanted = self
                    .players_wanting(index, gun, now)
                    .any(|(player, place)| post.declined.get(&player) != Some(&place));
                if !wanted {
                    if seat != gun {
                        self.return_to_gun(post, bot, (index, gun), now, wall)?;
                    }
                } else if seat != gun
                    || self.bot_gives_way(bot, index, true, "player_wants_gun", now, wall)?
                {
                    let until = now.saturating_add(YIELD);
                    post.duty = Duty::Yielding { crew, until };
                }
            }
            (Duty::Yielding { crew, until }, _) if until <= now => {
                post.declined.extend(self.players_wanting(index, gun, now));
                match seated {
                    None => post.duty = Duty::Open { retry_at: now },
                    Some((bot, _)) => {
                        post.duty = Duty::Manned(crew);
                        self.return_to_gun(post, bot, (index, gun), now, wall)?;
                    }
                }
            }
            (Duty::Yielding { .. } | Duty::Open { .. }, _) => {}
        }
        self.rest_open_post(post, index, now);
        Ok(())
    }

    /// Back from a passenger seat to the gun nobody took. If the gun cannot be
    /// had again the bot leaves; if it only cannot be had yet, the post stays
    /// manned and the next tick tries again.
    fn return_to_gun(
        &mut self,
        post: &mut Post,
        bot: u16,
        (index, gun): (u16, u8),
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        match self.seat_bot(bot, index, gun, "gun_not_taken", now, wall) {
            Ok(()) | Err("bot_seat_bot_busy" | "hospital_turret_publication_budget_exceeded") => {}
            Err(code) if self.failed => return Err(code),
            Err(_) => {
                if self.bot_gives_way(bot, index, false, "gun_unavailable", now, wall)? {
                    post.duty = Duty::Open { retry_at: now };
                }
            }
        }
        Ok(())
    }

    /// When a post nobody has, at a gun no player holds, may be manned again:
    /// [`YIELD`] after its last player left the gun, or once that player is
    /// away on foot.
    fn rest_open_post(&self, post: &mut Post, index: u16, now: Duration) {
        let Duty::Open { retry_at } = &mut post.duty else {
            return;
        };
        let Some(world) = &self.bunker_world else {
            return;
        };
        let spent = world
            .hospital_turrets
            .get(&index)
            .is_none_or(hospital_turrets::Runtime::bot_grants_exhausted);
        if spent {
            *retry_at = NEVER;
            return;
        }
        if *retry_at == NEVER {
            *retry_at = now.saturating_add(YIELD);
        }
        let away = post
            .last_player
            .and_then(|player| self.player_in_life(player))
            .zip(world.hospital(index))
            .and_then(|(actor, hospital)| distance_on_foot(&hospital, actor))
            .is_some_and(|distance| distance > MOVED_AWAY_M);
        if away {
            *retry_at = now.min(*retry_at);
        }
        if *retry_at <= now {
            post.last_player = None;
        }
    }

    /// Forget whoever declined the gun and has since changed place, gone away
    /// or lost that life.
    fn forget_declined(&self, post: &mut Post, index: u16) {
        let hospital = self
            .bunker_world
            .as_ref()
            .and_then(|world| world.hospital(index));
        post.declined.retain(|&player, declined_at| {
            self.player_in_life(player)
                .zip(hospital.as_ref())
                .and_then(|(actor, hospital)| place(hospital, actor, MOVED_AWAY_M))
                == Some(*declined_at)
        });
    }

    /// The players near or in the bunker who would be given its gun if they
    /// asked and it were free, whether or not they declined it.
    fn players_wanting(
        &self,
        index: u16,
        gun: u8,
        now: Duration,
    ) -> impl Iterator<Item = (Life, Place)> + '_ {
        let hospital = self
            .bunker_world
            .as_ref()
            .and_then(|world| world.hospital(index));
        self.peers
            .values()
            .chain(self.active.iter())
            .filter_map(move |actor| {
                let place = place(hospital.as_ref()?, actor, YIELD_RADIUS_M)?;
                self.bunker_seat_standing(actor, index, gun, now).ok()?;
                Some((life(actor)?, place))
            })
    }

    fn player_in_life(&self, player: Life) -> Option<&Active> {
        self.peers
            .values()
            .chain(self.active.iter())
            .find(|actor| life(actor) == Some(player))
    }

    /// The player in seat `seat` of hospital `index`.
    fn player_at(&self, index: u16, seat: u8) -> Option<Life> {
        let (_, player) = self
            .bunker_occupants(index, Count::PlayersOnly)
            .find(|(taken, _)| *taken == seat)?;
        self.peers
            .values()
            .chain(self.active.iter())
            .find(|actor| actor.reservation.player == player)
            .and_then(life)
    }

    fn crew_lives(&self, crew: Crew) -> bool {
        self.bot_registry
            .bots
            .get(&crew.bot)
            .is_some_and(|bot| bot_seats::living(bot) == Ok(crew.generation))
    }

    /// The seat of hospital `index` the crew's bot is in.
    fn crew_seat(&self, crew: Crew, index: u16) -> Option<u8> {
        match self.bot_registry.bots.get(&crew.bot)?.seat?.seat {
            SeatIdentity::Bunker {
                index: Some(own),
                seat,
            } if own == index => Some(seat),
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "bot_crews_tests.rs"]
mod tests;

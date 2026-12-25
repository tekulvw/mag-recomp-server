//! Which bot mans a gun, and when it gives the gun up to a player.
//!
//! A post is one gun with the bot that has it. The bot gives the gun up as soon
//! as a player who could really be given it boards the bunker or comes within
//! [`YIELD_RADIUS_M`] on foot: it moves to a passenger seat, or out on foot
//! when there is none, for [`YIELD`].
//!
//! It never goes back while such a player is aboard: a client asks for no seat
//! that is taken, so they could not get the gun from it. Players on foot can
//! board, so they have the gun left to them for [`YIELD`] and have then
//! declined it: the bot stays for them until they board, go farther than
//! [`MOVED_AWAY_M`] or start another life. Whoever gets out of the bunker has
//! that time from then on.
//!
//! Once a player holds the gun, the bot leaves the bunker and the post is open.
//!
//! A player who asks for the gun, or for any seat a bot is in the way of, is
//! given it whatever the post says (`make_room_for_player`).
//!
//! A bot that cannot give way or go back is left where it is and tried again
//! every tick. `bot_seat_refused` records why, once per post and code until the
//! post asks something else of its bot. Nothing moves once the match has ended.
//!
//! The bot can die, be replaced by a player or be reset between two ticks, so a
//! post names it by index and life, and looks it up each time.
use crate::{character_seats::Count, seated_death::SeatIdentity, structures::IndexedHospital, *};
use std::collections::BTreeSet;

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
    Aboard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Duty {
    /// No bot has the post. None is to be sent before `retry_at`, which says
    /// nothing about players aboard: no bot may board while one wants the gun.
    Open { retry_at: Duration },
    /// The bot is at the gun, or in a passenger seat from which it goes back as
    /// soon as nobody aboard wants the gun.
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
    /// The players on foot this crew no longer yields to.
    declined: BTreeSet<Life>,
    /// The players aboard who wanted the gun when the post last looked.
    aboard: BTreeSet<Life>,
    /// The last player at the gun, until the post may be manned again.
    last_player: Option<Life>,
    /// Why the post last wanted its bot to move, if it did.
    asked: Option<&'static str>,
    /// The refusals recorded since that last changed.
    refused: BTreeSet<&'static str>,
}

impl Post {
    /// The post now wants its bot to move for `reason`, or to stay.
    fn ask(&mut self, reason: Option<&'static str>) {
        if self.asked != reason {
            self.asked = reason;
            self.refused.clear();
        }
    }
}

/// Who wants a post's gun now.
struct Wanted {
    /// The players on foot near it, whether or not they declined it.
    near: Vec<Life>,
    /// One of them was aboard when the post last looked.
    got_out: bool,
    /// A player aboard keeps the bot off the gun.
    kept_off: bool,
}

/// A move a bot was refused.
struct Refusal {
    to_seat: Option<u8>,
    reason: &'static str,
    code: &'static str,
}

/// Every post of the world.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Crews {
    posts: Vec<Post>,
}

impl Crews {
    /// `crew` has just taken `seat`: the post is its own, and whoever declined
    /// the gun under the last crew is asked anew.
    pub(crate) fn man(&mut self, seat: SeatIdentity, crew: Crew) {
        self.posts.retain(|post| post.seat != seat);
        self.posts.push(Post {
            seat,
            duty: Duty::Manned(crew),
            declined: BTreeSet::new(),
            aboard: BTreeSet::new(),
            last_player: None,
            asked: None,
            refused: BTreeSet::new(),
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
                post.refused.clear();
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
            index: Some(index), ..
        }) => (index == hospital.index).then_some(Place::Aboard),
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
            || self.match_terminal.is_some()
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
                seated = self.crew_seat(crew, index).map(|seat| (crew, seat));
            }
            // The place it had given up stays the player's until then.
            Duty::Yielding { until, .. } => post.duty = Duty::Open { retry_at: until },
            Duty::Manned(_) => post.duty = Duty::Open { retry_at: now },
            Duty::Open { .. } => {}
        }
        if let Some(player) = self.player_at(index, gun) {
            post.last_player = Some(player);
            post.ask(seated.map(|_| "player_took_gun"));
            if let Some((crew, _)) = seated
                && !self.crew_gives_way(post, crew, false, "player_took_gun", now, wall)?
            {
                return Ok(());
            }
            post.duty = Duty::Open { retry_at: NEVER };
            return Ok(());
        }
        if matches!(post.duty, Duty::Open { .. }) {
            post.ask(None);
            self.rest_open_post(post, index, now);
            return Ok(());
        }
        let Wanted {
            near,
            got_out,
            kept_off,
        } = self.wanted(post, index, gun, now);
        let yielding_anew = now.saturating_add(YIELD);
        if let Duty::Yielding { crew, until } = &mut post.duty {
            if got_out {
                *until = yielding_anew;
            } else if *until <= now {
                post.declined.extend(near.iter().copied());
                post.duty = match seated {
                    Some(_) => Duty::Manned(*crew),
                    None => Duty::Open { retry_at: now },
                };
            }
        }
        match (post.duty, seated) {
            (Duty::Manned(_), None) => {
                post.ask(None);
                post.duty = Duty::Open { retry_at: now };
            }
            (Duty::Manned(crew), Some((_, seat))) => {
                let near_wants = near.iter().any(|player| !post.declined.contains(player));
                let wanted = near_wants || kept_off;
                let reason = match (wanted, seat == gun) {
                    (true, true) => Some("player_wants_gun"),
                    (false, false) => Some("gun_not_taken"),
                    _ => None,
                };
                post.ask(reason);
                let yields = if seat != gun {
                    near_wants
                } else {
                    wanted
                        && self.crew_gives_way(post, crew, true, "player_wants_gun", now, wall)?
                };
                if yields {
                    let until = yielding_anew;
                    post.duty = Duty::Yielding { crew, until };
                } else if seat != gun && !wanted {
                    self.return_to_gun(post, crew, (index, gun), now, wall)?;
                }
            }
            (Duty::Yielding { .. } | Duty::Open { .. }, _) => post.ask(None),
        }
        self.rest_open_post(post, index, now);
        Ok(())
    }

    /// Look for the players who want the post's gun, and remember who is aboard.
    fn wanted(&self, post: &mut Post, index: u16, gun: u8, now: Duration) -> Wanted {
        let (aboard, near): (Vec<_>, Vec<_>) = self
            .players_wanting(index, gun, now)
            .partition(|(_, place)| *place == Place::Aboard);
        let near: Vec<Life> = near.into_iter().map(|(player, _)| player).collect();
        // Whoever has just got out has the gun left to them from now on.
        let got_out = near.iter().any(|player| post.aboard.contains(player));
        post.aboard = aboard.into_iter().map(|(player, _)| player).collect();
        Wanted {
            near,
            got_out,
            kept_off: !post.aboard.is_empty(),
        }
    }

    /// Back from a passenger seat to the gun nobody took. If the gun cannot be
    /// had again the bot leaves; if it only cannot be had yet, the post stays
    /// manned and the next tick tries again.
    fn return_to_gun(
        &mut self,
        post: &mut Post,
        crew: Crew,
        (index, gun): (u16, u8),
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let reason = "gun_not_taken";
        let code = match self.seat_bot(crew.bot, index, gun, reason, now, wall) {
            Ok(()) => return Ok(()),
            Err(code) if self.failed => return Err(code),
            Err(code) => code,
        };
        let refusal = Refusal {
            to_seat: Some(gun),
            reason,
            code,
        };
        self.note_refusal(post, crew, &refusal, now, wall)?;
        let must_wait = matches!(
            code,
            "bot_seat_bot_busy" | "hospital_turret_publication_budget_exceeded"
        );
        if !must_wait && self.crew_gives_way(post, crew, false, "gun_unavailable", now, wall)? {
            post.duty = Duty::Open { retry_at: now };
        }
        Ok(())
    }

    /// [`Self::bot_gives_way`] for a post's bot. Returns whether it moved.
    fn crew_gives_way(
        &mut self,
        post: &mut Post,
        crew: Crew,
        may_stay: bool,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<bool, &'static str> {
        let SeatIdentity::Bunker {
            index: Some(index), ..
        } = post.seat
        else {
            return Ok(false);
        };
        let refused = self.bot_gives_way(crew.bot, index, may_stay, reason, now, wall)?;
        if let Some(code) = refused {
            let refusal = Refusal {
                to_seat: None,
                reason,
                code,
            };
            self.note_refusal(post, crew, &refusal, now, wall)?;
        }
        Ok(refused.is_none())
    }

    /// Record why `bot` cannot make room for the player who asked, if it is a
    /// post's.
    pub(crate) fn note_refused_request(
        &mut self,
        bot: u16,
        code: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let found = self
            .bot_crews
            .posts
            .iter()
            .enumerate()
            .find_map(|(slot, post)| {
                let crew = self.crew_aboard(post).filter(|crew| crew.bot == bot)?;
                Some((slot, crew, post.clone()))
            });
        if let Some((slot, crew, mut post)) = found {
            let refusal = Refusal {
                to_seat: None,
                reason: "player_took_seat",
                code,
            };
            self.note_refusal(&mut post, crew, &refusal, now, wall)?;
            self.bot_crews.posts[slot] = post;
        }
        Ok(())
    }

    /// Record a refused move, unless it is known since the post last asked
    /// something else of its bot.
    fn note_refusal(
        &mut self,
        post: &mut Post,
        crew: Crew,
        refusal: &Refusal,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let SeatIdentity::Bunker {
            index: Some(index), ..
        } = post.seat
        else {
            return Ok(());
        };
        if post.refused.contains(refusal.code) {
            return Ok(());
        }
        self.record(
            json!({"op":"bot_seat_refused","timestamp_ms":now.as_millis() as u64,
                "object_index":crew.bot,"generation":crew.generation,"bunker_index":index,
                "from_seat":self.crew_seat(crew, index),"to_seat":refusal.to_seat,
                "reason":refusal.reason,"code":refusal.code}),
            wall,
        )?;
        post.refused.insert(refusal.code);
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

    /// Forget whoever declined the gun and has since boarded, gone away or lost
    /// that life.
    fn forget_declined(&self, post: &mut Post, index: u16) {
        let hospital = self
            .bunker_world
            .as_ref()
            .and_then(|world| world.hospital(index));
        post.declined.retain(|&player| {
            self.player_in_life(player)
                .zip(hospital.as_ref())
                .and_then(|(actor, hospital)| place(hospital, actor, MOVED_AWAY_M))
                == Some(Place::OnFoot)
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

    /// The bot of the post at `seat` of hospital `index`, if it is aboard: at
    /// the gun, or making way for a player.
    pub(crate) fn post_bot_aboard(&self, index: u16, seat: u8) -> Option<u16> {
        let seat = SeatIdentity::Bunker {
            index: Some(index),
            seat,
        };
        let post = self.bot_crews.posts.iter().find(|post| post.seat == seat)?;
        self.crew_aboard(post).map(|crew| crew.bot)
    }

    /// The post's bot, while it is in the post's hospital.
    fn crew_aboard(&self, post: &Post) -> Option<Crew> {
        let (Duty::Manned(crew) | Duty::Yielding { crew, .. }) = post.duty else {
            return None;
        };
        let SeatIdentity::Bunker {
            index: Some(index), ..
        } = post.seat
        else {
            return None;
        };
        (self.crew_lives(crew) && self.crew_seat(crew, index).is_some()).then_some(crew)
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
pub(crate) mod tests;

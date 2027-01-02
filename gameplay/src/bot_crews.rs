//! Which bot mans a gun, how it gets there, and when it gives the gun up to a
//! player.
//!
//! A post is one gun with the bot that has it, or is on its way to it. Every
//! turret of a Domination or Acquisition match has one. [`Crews`] picks a bot
//! for each open post, which walks to the nearest place people get out of that
//! bunker at and boards there.
//!
//! The bot gives the gun up as soon as a player who could really be given it
//! boards the bunker or comes within [`YIELD_RADIUS_M`] on foot: it moves to a
//! passenger seat, or out on foot when there is none, for [`YIELD`].
//!
//! It never goes back while such a player is aboard: a client asks for no seat
//! that is taken, so they could not get the gun from it. For the same reason no
//! bot is sent, and none boards, while one is aboard. Players on foot can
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
//! post names it by index and life, and looks it up each time. Every step is
//! recorded before it is taken.
use crate::{
    bot_registry::WorldBot,
    bot_seats::WayOut,
    character_seats::Count,
    development_bot_movement::{BotMove, BotMoveMode},
    development_target::BotPhase,
    seated_death::SeatIdentity,
    structures::{BunkerWorld, IndexedHospital},
    *,
};
use std::collections::{BTreeMap, BTreeSet};

#[path = "bot_crew_starts.rs"]
mod starts;
pub(crate) use starts::FirstStarts;

/// A player on foot this near to a mount point of the bunker wants the gun.
pub(crate) const YIELD_RADIUS_M: f32 = 5.0;
/// A player on foot farther than this has gone away.
pub(crate) const MOVED_AWAY_M: f32 = 8.0;
/// How long the gun is left to a player who wants it, and to one who had it.
pub(crate) const YIELD: Duration = Duration::from_secs(10);
/// `retry_at` of a post no bot can have: a player is at the gun, or the turret
/// has no grants left for bots before its next reset.
const NEVER: Duration = Duration::MAX;
/// How often posts without a bot look for one.
const PICK_EVERY: Duration = Duration::from_millis(250);
/// The most routes planned in one tick, for new walks and stopped ones.
const ROUTES_PER_TICK: usize = 2;
/// A bot no route to a gun was found for has it planned again only after this
/// long; one whose way was too long only once it can have become short enough.
const PLAN_AGAIN: Duration = Duration::from_secs(5);
/// A walk whose route stopped early waits this long before each new one, the
/// last of these from then on, so that what is in its way can go. All are short
/// enough for the new route to come before `STALL`.
const REPLAN: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
];
/// A walk that got this much nearer on its last route waits as at first.
const NEARER_M: f64 = 5.;
/// Two stops of a walk no farther apart than this are at the same obstacle.
const SAME_STOP_M: f64 = 1.;
/// An obstacle still there this long after the first stop is there to stay.
const SAME_STOP_AFTER: Duration = Duration::from_secs(2);
/// Someone this near to a stopped bot may be what stopped it.
const IN_THE_WAY_M: f64 = 1.5;
/// The longest walk to a gun.
const MAX_ROUTE_M: f64 = 120.;
/// A bot this near to its goal boards, wherever the mount point is: a turret's
/// can be too high to reach from the ground, while people also get out here.
const BOARD_AT_GOAL_M: f64 = 1.5;
/// A walk that gets no nearer for this long is given up.
const STALL: Duration = Duration::from_secs(6);
/// So is one that has taken this long, however often it was planned again.
const LONGEST_WALK: Duration = Duration::from_secs(90);
/// This much nearer is progress.
const PROGRESS_M: f64 = 0.25;
/// After this many different bots failed to get to a gun, its post rests.
const FAILURES_TO_REST: usize = 3;
/// For this long.
const UNREACHABLE_REST: Duration = Duration::from_secs(60);
/// A gun nobody can be sent to for this long is recorded, no more often.
const EMPTY: Duration = Duration::from_secs(10);
/// The gun's seat.
const GUN_SEAT: u8 = 0;

/// A bot in one of its lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Duty {
    /// No bot has the post. None is to be sent before `retry_at`, which says
    /// nothing about players aboard: no bot may board while one wants the gun.
    Open { retry_at: Duration },
    /// The bot is on its way to the bunker, or beside it until the players on
    /// foot there have had their time to take the gun.
    Walking {
        crew: Crew,
        /// Where people get out of the bunker.
        goal: replication::CharacterPosition,
        /// The least it had left to walk, and since when.
        best_distance_m: f64,
        progress_at: Duration,
    },
    /// The bot is at the gun, or in a passenger seat from which it goes back as
    /// soon as nobody aboard wants the gun.
    Manned(Crew),
    /// The bot has left the gun to a player: it is in a passenger seat, or on
    /// foot if there was none.
    Yielding { crew: Crew, until: Duration },
}

/// A player in one of its lives.
type Life = (u16, u32);

impl Duty {
    /// The bot that has the post, or is on its way to it.
    fn crew(&self) -> Option<Crew> {
        match self {
            Self::Open { .. } => None,
            Self::Walking { crew, .. } | Self::Manned(crew) | Self::Yielding { crew, .. } => {
                Some(*crew)
            }
        }
    }
}

/// Why a bot did not get to a gun.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Failure {
    crew: Crew,
    reason: &'static str,
}

/// How the way of a bot to a gun goes.
#[derive(Clone, Debug, Default, PartialEq)]
struct Way {
    set_out: Duration,
    /// Since when the bot has stood where its route stopped, or no new one was
    /// found.
    stopped_since: Option<Duration>,
    /// How often a new one was planned to this exit since the bot last got
    /// `NEARER_M` nearer.
    replans: usize,
    /// How long the last new one was.
    replanned_m: f64,
    /// Where and when the bot first stopped with nobody in its way.
    stopped_at: Option<(replication::CharacterPosition, Duration)>,
    /// Where the bot was when its way was last planned. There was floor.
    planned_from: Option<replication::CharacterPosition>,
    /// The exits it found no route to after another was closed.
    no_route: Vec<replication::CharacterPosition>,
}

/// One gun, and who mans it.
#[derive(Clone, Debug, PartialEq)]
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
    /// Until when the bot beside the bunker leaves the gun to players on foot.
    waits_until: Option<Duration>,
    /// The bots that could not get here in the life they are in, and why.
    unfit: BTreeMap<Crew, &'static str>,
    /// Those of them since a bot last boarded or the post last rested.
    failures: Vec<Failure>,
    /// How the bot walking here gets on.
    way: Way,
    /// Exits bots stop short of: no goals until the bunker is rebuilt, none was
    /// left, or no bot could be sent for [`EMPTY`].
    closed: Vec<replication::CharacterPosition>,
    /// Since when a bot is wanted here and none can be sent.
    empty_since: Option<Duration>,
    /// Why the last record said so, and when, until a bot has the gun.
    empty_told: Option<(&'static str, Duration)>,
}

impl Post {
    fn new(seat: SeatIdentity, duty: Duty) -> Self {
        Self {
            seat,
            duty,
            declined: BTreeSet::new(),
            aboard: BTreeSet::new(),
            last_player: None,
            asked: None,
            refused: BTreeSet::new(),
            waits_until: None,
            unfit: BTreeMap::new(),
            failures: Vec::new(),
            way: Way::default(),
            closed: Vec::new(),
            empty_since: None,
            empty_told: None,
        }
    }

    /// The hospital the gun is on.
    fn hospital(&self) -> Option<u16> {
        match self.seat {
            SeatIdentity::Bunker { index, .. } => index,
            _ => None,
        }
    }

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
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Crews {
    posts: Vec<Post>,
    /// The match's turrets have their posts.
    built: bool,
    /// When open posts next look for a bot.
    pick_at: Duration,
    /// The bots that found no route to some gun, or did not get to its end.
    unroutable: BTreeMap<u16, Unroutable>,
    /// The turrets no bot is sent to because the loaded rules cannot fire them,
    /// and why: still to be recorded.
    unusable: Vec<(u16, &'static str)>,
}

/// One life of a bot, and the hospitals it did not get to.
#[derive(Clone, Debug, PartialEq)]
struct Unroutable {
    generation: u32,
    hospitals: BTreeMap<u16, NoRoute>,
}

/// Why a bot had no route to a gun from where it stood, or its walk there ended.
/// It may get there later.
#[derive(Clone, Copy, Debug, PartialEq)]
struct NoRoute {
    reason: &'static str,
    /// When the route was planned, or the walk ended.
    planned_at: Duration,
    /// When it may be planned again.
    again_at: Duration,
}

impl Crews {
    /// One open post for every turret of `world`.
    pub(crate) fn for_world(world: &BunkerWorld) -> Self {
        let guns = world
            .hospitals()
            .filter(|hospital| hospital.turret_qualified)
            .map(|hospital| SeatIdentity::Bunker {
                index: Some(hospital.index),
                seat: GUN_SEAT,
            });
        let duty = Duty::Open {
            retry_at: Duration::ZERO,
        };
        Self {
            posts: guns.map(|seat| Post::new(seat, duty)).collect(),
            built: true,
            pick_at: Duration::ZERO,
            unroutable: BTreeMap::new(),
            unusable: Vec::new(),
        }
    }

    /// `crew` has just taken `seat`: the post is its own, and whoever declined
    /// the gun under the last crew is asked anew.
    pub(crate) fn man(&mut self, seat: SeatIdentity, crew: Crew) {
        let mut post = Post::new(seat, Duty::Manned(crew));
        match self.posts.iter_mut().find(|post| post.seat == seat) {
            Some(own) => {
                post.closed = std::mem::take(&mut own.closed);
                *own = post;
            }
            None => self.posts.push(post),
        }
    }

    /// `crew` had no route to the gun of hospital `index`, or did not get there.
    fn note_no_route(&mut self, crew: Crew, index: u16, why: NoRoute) {
        let known = self.unroutable.entry(crew.bot).or_insert(Unroutable {
            generation: crew.generation,
            hospitals: BTreeMap::new(),
        });
        if known.generation != crew.generation {
            known.generation = crew.generation;
            known.hospitals.clear();
        }
        known.hospitals.insert(index, why);
    }

    /// The post `bot` is at the gun or in a passenger seat of.
    fn manned_by(&self, bot: u16) -> Option<(u16, Crew)> {
        self.posts.iter().find_map(|post| match post.duty {
            Duty::Manned(crew) if crew.bot == bot => Some((post.hospital()?, crew)),
            _ => None,
        })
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

/// A bot a post may have.
struct Choice {
    /// The post.
    slot: usize,
    crew: Crew,
    /// When and why no route was found for it before.
    no_route: Option<NoRoute>,
    squad: u16,
    /// Its life did not start at the post's bunker.
    from_elsewhere: bool,
    /// It carries what heals others.
    medic: bool,
    /// The nearest exit on the floor it stands on.
    goal: replication::CharacterPosition,
    /// As the crow flies, to there.
    distance_m: f64,
}

/// Why a bot of the bunker's side is not to be sent to its gun now, in the
/// order it is looked at. Of two reasons as common the later one tells more:
/// those bots came nearer to going.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Dropped {
    Dead,
    TooFar,
    Busy,
    SquadOrder,
    /// It has failed to get there in its present life.
    Barred,
    NoNavmesh,
    OffNavmesh,
    NoExitOnFoot,
    /// Bots stop short of all of those.
    ExitsClosed,
    /// Its way has not been planned yet: other bots had their turn first.
    NotYetTried,
    /// It found no route it may walk, or its last walk ended, for this reason.
    NoRoute(&'static str),
}

impl Dropped {
    fn name(self) -> &'static str {
        match self {
            Self::Dead => "dead",
            Self::Busy => "busy",
            Self::SquadOrder => "squad_order",
            Self::Barred => "barred",
            Self::TooFar => "too_far",
            Self::NoNavmesh => "no_navmesh",
            Self::OffNavmesh => "off_navmesh",
            Self::NoExitOnFoot => "no_exit_on_foot",
            Self::ExitsClosed => "exits_closed",
            Self::NotYetTried => "not_yet_tried",
            Self::NoRoute(code) => code,
        }
    }
}

/// What a look for a bot needs to know of an open post.
struct OpenPost<'a> {
    hospital: IndexedHospital<'a>,
    /// The places people get out at.
    exits: Vec<(replication::CharacterPosition, [f64; 3])>,
    /// The walking floors of those, once a bot needs them.
    floors: Option<Vec<Option<i32>>>,
    look: Look,
}

/// One look for a bot for an open post.
struct Look {
    /// The post, and the hospital its gun is on.
    slot: usize,
    index: u16,
    /// The bots of the bunker's side.
    candidates: usize,
    dropped: BTreeMap<Dropped, usize>,
    /// Of the barred ones, how many failed for what.
    barred_for: BTreeMap<&'static str, usize>,
}

impl Look {
    /// The main reason why.
    fn reason(&self, has_navmesh: bool) -> &'static str {
        if !has_navmesh {
            return Dropped::NoNavmesh.name();
        }
        let main = self
            .dropped
            .iter()
            .max_by_key(|&(why, count)| (*count, *why));
        main.map_or("no_bots", |(why, _)| why.name())
    }
}

/// Why there is no way for a bot to a gun, and for how long at least.
struct NoWalk {
    reason: &'static str,
    pause: Duration,
}

impl From<&'static str> for NoWalk {
    fn from(reason: &'static str) -> Self {
        Self {
            reason,
            pause: PLAN_AGAIN,
        }
    }
}

/// A bot's way to a gun, planned but not begun.
struct Walk {
    /// The bot, with its route.
    target: development_target::Target,
    route_m: f64,
}

/// The life of a bot on the ground that has nothing to do that a walk to a gun,
/// or the seat, must not cut into.
pub(crate) fn free_for_crew(bot: &WorldBot) -> Option<u32> {
    let runtime = bot.target.runtime?;
    let free = !matches!(runtime.phase, BotPhase::Dead)
        && runtime.physics_motion.is_some_and(|motion| motion.grounded)
        && !runtime.navmesh_state.on_player
        && !bot.target.registry_ground_recovery();
    without_work(bot).filter(|_| free)
}

/// The life of a bot without other work.
pub(crate) fn without_work(bot: &WorldBot) -> Option<u32> {
    let free = !bot.on_crew_duty()
        && bot.descent.is_none()
        && bot.climb.is_none()
        && dev_placement::bot::busy_with(bot).is_none()
        && bot.medic_approach.is_none()
        && bot.task.armed.is_none()
        && bot.task.repair.is_none();
    bot_seats::living(bot).ok().filter(|_| free)
}

/// Whether a bot with its feet at `position` may take the gun from there.
fn can_board_from(
    hospital: &IndexedHospital<'_>,
    position: replication::CharacterPosition,
    goal: replication::CharacterPosition,
) -> bool {
    hospital.body_at_mount_point(position)
        || distance(point(position), point(goal)) <= BOARD_AT_GOAL_M
}

fn point(at: replication::CharacterPosition) -> [f64; 3] {
    [at.x.into(), at.y.into(), at.z.into()]
}

fn position_of([x, y, z]: [f64; 3]) -> replication::CharacterPosition {
    replication::CharacterPosition {
        x: x as f32,
        y: y as f32,
        z: z as f32,
    }
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f64>()
        .sqrt()
}

/// Whether a gun refused with `code` can only not be had yet.
fn must_wait(code: &str) -> bool {
    matches!(
        code,
        "bot_seat_bot_busy" | "hospital_turret_publication_budget_exceeded"
    )
}

/// The start of a record of what `crew` does at the gun of hospital `index`.
fn crew_row(op: &str, crew: Crew, index: impl Into<Option<u16>>, now: Duration) -> Value {
    let index: Option<u16> = index.into();
    json!({"op":op,"timestamp_ms":now.as_millis() as u64,"object_index":crew.bot,
        "generation":crew.generation,"bunker_index":index})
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
    /// Bring every post up to date with where the players and its bot are now,
    /// then send bots to the open ones. A post changes only once its bot's move
    /// is recorded and made.
    pub(crate) fn tick_bot_crews(&mut self, now: Duration, wall: u64) -> Result<(), &'static str> {
        if !self.v212_bot_crews().turrets
            || !self
                .peers
                .values()
                .chain(self.active.iter())
                .any(|actor| actor.ready_for_updates && actor.initial_objects.is_some())
        {
            return Ok(());
        }
        if self.match_terminal.is_some() {
            return self.stop_walkers(|_, _| true, "match_ended", now, wall);
        }
        self.build_posts();
        while let Some(&(index, reason)) = self.bot_crews.unusable.last() {
            self.record(
                json!({"op":"bot_crew_unavailable","timestamp_ms":now.as_millis() as u64,
                    "bunker_index":index,"reason":reason}),
                wall,
            )?;
            self.bot_crews.unusable.pop();
        }
        let mut routes = ROUTES_PER_TICK;
        for slot in 0..self.bot_crews.posts.len() {
            let mut post = self.bot_crews.posts[slot].clone();
            self.advance_post(&mut post, &mut routes, now, wall)?;
            self.bot_crews.posts[slot] = post;
        }
        self.send_gunners(routes, now, wall)
    }

    /// Whether bots go to guns by themselves now.
    fn crews_wanted(&self) -> bool {
        self.match_started && self.crews_have_posts()
    }

    /// Whether the guns of this mode have posts.
    fn crews_have_posts(&self) -> bool {
        matches!(self.match_profile().game_type, 1 | 2)
    }

    /// Give every turret of the match that clients know a post. One a request
    /// has already put a bot at keeps its own.
    fn build_posts(&mut self) {
        if self.bot_crews.built || !self.crews_wanted() {
            return;
        }
        let Some(world) = &self.bunker_world else {
            return;
        };
        let mut crews = Crews::for_world(world);
        // MAG_GAMEPLAY_V212_EMPLACEMENT_ONLY: clients are sent one bunker.
        let only = self
            .v212
            .and_then(|dialect| dialect.config().indices.vehicles().emplacement_only());
        crews
            .posts
            .retain(|post| only.is_none_or(|(sent, _)| post.hospital() == Some(sent)));
        // Nor is a bot to sit at a gun it could not fire.
        crews.posts.retain(|post| {
            let unusable = post
                .hospital()
                .and_then(|index| Some((index, self.unusable_bunker_gun(index)?)));
            crews.unusable.extend(unusable);
            unusable.is_none()
        });
        for held in std::mem::take(&mut self.bot_crews.posts) {
            crews.posts.retain(|post| post.seat != held.seat);
            crews.posts.push(held);
        }
        crews.posts.sort_by_key(Post::hospital);
        self.bot_crews = crews;
    }

    /// Forget every post, with the walks to them: the world is starting anew.
    pub(crate) fn forget_crews(&mut self) {
        self.bot_crews = Crews::default();
        for bot in self.bot_registry.bots.values_mut() {
            if std::mem::take(&mut bot.crew_walk) {
                bot.target.stop_registry_move();
            }
        }
    }

    fn advance_post(
        &mut self,
        post: &mut Post,
        routes: &mut usize,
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
        let world = self.bunker_world.as_ref();
        let hospital = world.and_then(|world| world.hospital(index));
        if hospital.is_none_or(|hospital| !hospital.operational) {
            // It will be rebuilt.
            post.closed.clear();
        }
        if matches!(post.duty, Duty::Walking { .. }) {
            self.advance_walk(post, (index, gun), routes, now, wall)?;
            if self.player_at(index, gun).is_none() {
                self.rest_open_post(post, index, now);
            }
            return Ok(());
        }
        let mut seated = None;
        if let Duty::Manned(crew) | Duty::Yielding { crew, .. } = post.duty {
            let lives = self.crew_lives(crew);
            seated = self
                .crew_seat(crew, index)
                .filter(|_| lives)
                .map(|seat| (crew, seat));
            let open_from = match post.duty {
                // It got out as it yielded. That time is still running.
                Duty::Yielding { .. } if lives => None,
                // The place it had given up stays the player's until then.
                Duty::Yielding { until, .. } => Some(until),
                _ => Some(now.saturating_add(YIELD)),
            };
            if let Some(retry_at) = open_from.filter(|_| seated.is_none()) {
                self.record_release(post, crew, self.crew_loss(crew), now, wall)?;
                post.duty = Duty::Open { retry_at };
            }
        }
        if let Some((crew, _)) = seated
            && let Some(reason) = self.dismissal(crew, index)
        {
            post.ask(Some(reason));
            if !self.crew_gives_way(post, crew, false, reason, now, wall)? {
                return Ok(());
            }
            let retry_at = now.saturating_add(YIELD);
            post.duty = Duty::Open { retry_at };
            seated = None;
        }
        if let Some(player) = self.player_at(index, gun) {
            post.last_player = Some(player);
            post.ask(seated.map(|_| "player_took_gun"));
            if let Some((crew, _)) = seated
                && !self.crew_gives_way(post, crew, false, "player_took_gun", now, wall)?
            {
                return Ok(());
            }
            if seated.is_none()
                && let Some(crew) = post.duty.crew()
            {
                self.record_release(post, crew, "player_took_gun", now, wall)?;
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
        if let Duty::Yielding { crew, until } = post.duty {
            if got_out {
                let until = yielding_anew;
                post.duty = Duty::Yielding { crew, until };
            } else if until <= now {
                post.declined.extend(near.iter().copied());
                if seated.is_some() {
                    post.duty = Duty::Manned(crew);
                } else {
                    self.record_release(post, crew, self.crew_loss(crew), now, wall)?;
                    post.duty = Duty::Open { retry_at: now };
                }
            }
        }
        match (post.duty, seated) {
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
            _ => post.ask(None),
        }
        self.rest_open_post(post, index, now);
        Ok(())
    }

    /// Why a bot seated in hospital `index` must go back to its other work.
    fn dismissal(&self, crew: Crew, index: u16) -> Option<&'static str> {
        let bot = self.bot_registry.bots.get(&crew.bot)?;
        let hospital = self.bunker_world.as_ref()?.hospital(index)?;
        let squad = bot.target.squad;
        if hospital.team != squad.team() || hospital.faction != bot.target.faction {
            Some("side_changed")
        } else if self.follows_order(squad.squad_index()) {
            Some("squad_order")
        } else if !hospital.turret_operational {
            Some("gun_unavailable")
        } else {
            None
        }
    }

    /// Whether `squad` is following its player leader's order.
    pub(crate) fn follows_order(&self, squad: u16) -> bool {
        let orders = &self.bot_registry.director.squad_orders;
        orders.ordered.contains(&squad)
    }

    /// How a post lost a bot that is no longer in its seat or on its way.
    fn crew_loss(&self, crew: Crew) -> &'static str {
        match self.bot_registry.bots.get(&crew.bot) {
            None => "removed",
            Some(bot) if bot_seats::living(bot) != Ok(crew.generation) => "died",
            Some(_) => "left_bunker",
        }
    }

    /// Follow a post's bot to the bunker, until it boards or its walk ends.
    /// `routes` may still be planned in this tick.
    fn advance_walk(
        &mut self,
        post: &mut Post,
        (index, gun): (u16, u8),
        routes: &mut usize,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let Duty::Walking {
            crew,
            mut goal,
            mut best_distance_m,
            mut progress_at,
        } = post.duty
        else {
            return Ok(());
        };
        let Wanted { near, kept_off, .. } = self.wanted(post, index, gun, now);
        let player = self.player_at(index, gun);
        let players = match player {
            Some(_) => Some("player_took_gun"),
            None => kept_off.then_some("player_aboard"),
        };
        if let Some(reason) = self.walk_end(crew, index, now).or(players) {
            self.end_walk(post, crew, reason, now, wall)?;
            post.last_player = player.or(post.last_player);
            let retry_at = if player.is_some() { NEVER } else { now };
            post.duty = Duty::Open { retry_at };
            return Ok(());
        }
        match self.walk_left(crew.bot, index, goal) {
            Some(left_m) => {
                // Stopping to fight is not being stuck.
                let paused = self.bot_perception.holds(crew.bot);
                let stopped = left_m.is_none() && !paused;
                if stopped && post.way.stopped_since.is_none() {
                    post.way.stopped_since = Some(now);
                    if post.way.replanned_m - best_distance_m >= NEARER_M {
                        post.way.replans = 0;
                    }
                    if self.stop_short(post, crew, index, goal, now, wall)? {
                        let Some(next) = self.next_exit(post, crew.bot, index) else {
                            return self.leave_without_exit(post, crew, now, wall);
                        };
                        // To another exit it has another way to go.
                        goal = next;
                        post.way.replans = 0;
                        best_distance_m = f64::INFINITY;
                        progress_at = now;
                    }
                }
                let nearer = left_m.filter(|left_m| left_m + PROGRESS_M < best_distance_m);
                if paused || nearer.is_some() {
                    best_distance_m = nearer.unwrap_or(best_distance_m);
                    progress_at = now;
                }
                if now.saturating_sub(progress_at) >= STALL
                    || now.saturating_sub(post.way.set_out) >= LONGEST_WALK
                {
                    let reason = "no_progress";
                    self.record_release(post, crew, reason, now, wall)?;
                    self.fail_to_reach(post, crew, reason, now, wall)?;
                    self.walk_ended(post, crew, reason, now);
                    return Ok(());
                }
                let wait = REPLAN[post.way.replans.min(REPLAN.len() - 1)];
                let since = post.way.stopped_since.unwrap_or(now);
                if stopped && *routes > 0 && now.saturating_sub(since) >= wait {
                    *routes -= 1;
                    post.way.stopped_since = Some(now);
                    post.way.replans += 1;
                    if let Some(route_m) = self.plan_again(post, crew, index, goal, now) {
                        // A longer way round is no step back.
                        post.way.stopped_since = None;
                        post.way.replanned_m = route_m;
                        best_distance_m = route_m;
                        progress_at = now;
                    } else if best_distance_m.is_infinite() && !self.on_navmesh(crew.bot) {
                        // It cannot go on to the next exit, but others can. Its
                        // own work takes it back to where it can walk.
                        let reason = Dropped::OffNavmesh.name();
                        self.end_walk(post, crew, reason, now, wall)?;
                        post.duty = Duty::Open { retry_at: now };
                        return Ok(());
                    } else if best_distance_m.is_infinite() {
                        // No way to the exit it was to try next.
                        post.way.no_route.push(goal);
                        let Some(next) = self.next_exit(post, crew.bot, index) else {
                            return self.leave_without_exit(post, crew, now, wall);
                        };
                        goal = next;
                        post.way.replans = 0;
                        progress_at = now;
                    }
                }
            }
            None => {
                progress_at = now;
                if let Some(bot) = self.bot_registry.bots.get_mut(&crew.bot) {
                    bot.target.stop_registry_move();
                }
                let asked = |post: &Post| near.iter().any(|player| !post.declined.contains(player));
                if asked(post) {
                    let until = *post.waits_until.get_or_insert(now.saturating_add(YIELD));
                    if until <= now {
                        post.declined.extend(near.iter().copied());
                    }
                }
                if !asked(post) {
                    return self.board_gun(post, crew, (index, gun), now, wall);
                }
            }
        }
        post.duty = Duty::Walking {
            crew,
            goal,
            best_distance_m,
            progress_at,
        };
        Ok(())
    }

    /// Why a bot on its way to the gun of hospital `index` must give it up,
    /// whatever the players there do.
    fn walk_end(&self, crew: Crew, index: u16, now: Duration) -> Option<&'static str> {
        if !self.crew_lives(crew) {
            return Some(self.crew_loss(crew));
        }
        let bot = self.bot_registry.bots.get(&crew.bot)?;
        let spent = self
            .bunker_world
            .as_ref()
            .and_then(|world| world.hospital_turrets.get(&index))
            .is_none_or(|gun| gun.bot_grants_exhausted(self.v212.is_some()));
        if bot.dev_held {
            Some("dev_hold")
        } else if !self.round_combat_allowed(now) {
            Some("match_ended")
        } else if dev_placement::bot::busy_with(bot).is_some() {
            Some("other_work")
        } else if spent {
            Some("gun_unavailable")
        } else {
            self.dismissal(crew, index)
        }
    }

    /// The bot walking to exit `goal` has stopped before it could board. If it
    /// first stopped here a while ago, and nobody is in its way, no bot gets
    /// nearer: the exit is closed. Returns whether it is.
    fn stop_short(
        &mut self,
        post: &mut Post,
        crew: Crew,
        index: u16,
        goal: replication::CharacterPosition,
        now: Duration,
        wall: u64,
    ) -> Result<bool, &'static str> {
        let bot = self.bot_registry.bots.get(&crew.bot);
        let Some(runtime) = bot.and_then(|bot| bot.target.runtime) else {
            return Ok(false);
        };
        let here = runtime.position;
        if self.someone_beside(crew.bot, here) {
            return Ok(false);
        }
        let first = post.way.stopped_at;
        let Some((_, first_at)) =
            first.filter(|(first, _)| distance(point(*first), point(here)) <= SAME_STOP_M)
        else {
            post.way.stopped_at = Some((here, now));
            return Ok(false);
        };
        if now.saturating_sub(first_at) < SAME_STOP_AFTER {
            return Ok(false);
        }
        post.closed.push(goal);
        post.way.stopped_at = None;
        let next = self.next_exit(post, crew.bot, index);
        let mut row = crew_row("bot_crew_exit_closed", crew, index, now);
        row["exit"] = json!(goal);
        row["position"] = json!(here);
        row["next"] = json!(next);
        self.record(row, wall)?;
        Ok(true)
    }

    /// `crew` has no exit of the bunker left to walk to, but has not failed. If
    /// another exit is open, on another floor, the next bot goes there at once.
    /// Without one the post rests, and then all its exits are open again.
    fn leave_without_exit(
        &mut self,
        post: &mut Post,
        crew: Crew,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let reason = Dropped::ExitsClosed.name();
        self.record_release(post, crew, reason, now, wall)?;
        let world = self.bunker_world.as_ref();
        let hospital = post.hospital().and_then(|index| world?.hospital(index));
        let open = |exit| !post.closed.contains(&exit);
        if hospital.is_some_and(|own| own.exit_policy.candidate_positions().any(open)) {
            post.duty = Duty::Open { retry_at: now };
            self.walk_ended(post, crew, reason, now);
            return Ok(());
        }
        self.record(
            json!({"op":"bot_crew_unreachable","timestamp_ms":now.as_millis() as u64,
                "bunker_index":post.hospital(),"reason":reason,
                "rest_ms":UNREACHABLE_REST.as_millis() as u64}),
            wall,
        )?;
        post.closed.clear();
        let retry_at = now.saturating_add(UNREACHABLE_REST);
        post.duty = Duty::Open { retry_at };
        self.walk_ended(post, crew, reason, now);
        Ok(())
    }

    /// Whether a living player or another living bot on foot is close enough to
    /// `bot`, which is at `here`, to stop it.
    fn someone_beside(&self, bot: u16, here: replication::CharacterPosition) -> bool {
        let near = |at| distance(point(at), point(here)) <= IN_THE_WAY_M;
        let bots = self.bot_registry.bots.iter().any(|(&id, other)| {
            let runtime = other.target.runtime;
            id != bot
                && other.health > 0
                && !other.seated()
                && runtime.is_some_and(|runtime| near(runtime.position))
        });
        let mut players = self.peers.values().chain(self.active.iter());
        bots || players.any(|actor| {
            let sample = actor.tracking.sample.filter(|_| !actor.is_mounted());
            life(actor).is_some() && sample.is_some_and(|sample| near(sample.position))
        })
    }

    /// Whether `bot` is where the navmesh has a floor, from which it can walk.
    fn on_navmesh(&self, bot: u16) -> bool {
        let runtime = self.bot_registry.bots.get(&bot);
        let runtime = runtime.and_then(|bot| bot.target.runtime);
        let floor = |here| self.navmesh_world.as_ref()?.component_id(point(here)).ok();
        runtime.is_some_and(|runtime| floor(runtime.position).is_some())
    }

    /// The nearest exit of hospital `index` on the floor `bot` stands on,
    /// or was on when its way was last planned, that is neither closed nor
    /// without a route from there.
    fn next_exit(
        &self,
        post: &Post,
        bot: u16,
        index: u16,
    ) -> Option<replication::CharacterPosition> {
        let mesh = self.navmesh_world.as_ref()?;
        let hospital = self.bunker_world.as_ref()?.hospital(index)?;
        let here = self.bot_registry.bots.get(&bot)?.target.runtime?.position;
        let last = post.way.planned_from.filter(|_| !self.on_navmesh(bot));
        let here = last.unwrap_or(here);
        let floor = mesh.component_id(point(here)).ok()?;
        let away = |exit| distance(point(here), point(exit));
        hospital
            .exit_policy
            .candidate_positions()
            .filter(|exit| !post.closed.contains(exit) && !post.way.no_route.contains(exit))
            .filter(|&exit| mesh.component_id(point(exit)) == Ok(floor))
            .min_by(|&a, &b| away(a).total_cmp(&away(b)))
    }

    /// Give a walker whose route has stopped a new one from where it stands.
    /// Returns its length, if there is one. If not it keeps standing: it is not
    /// getting nearer.
    fn plan_again(
        &mut self,
        post: &mut Post,
        crew: Crew,
        index: u16,
        goal: replication::CharacterPosition,
        now: Duration,
    ) -> Option<f64> {
        let mesh = self.navmesh_world.clone()?;
        let walk = self.plan_walk(crew.bot, index, goal, &mesh, now).ok()?;
        post.way.planned_from = walk.target.runtime.map(|runtime| runtime.position);
        self.bot_registry.bots.get_mut(&crew.bot)?.target = walk.target;
        Some(walk.route_m)
    }

    /// How much of the route of `bot` to `goal` is ahead, if it is following
    /// one, or None where it can board. A route that something stopped is kept,
    /// but leads nowhere. As the crow flies the goal may be much nearer.
    fn walk_left(
        &self,
        bot: u16,
        index: u16,
        goal: replication::CharacterPosition,
    ) -> Option<Option<f64>> {
        let hospital = self.bunker_world.as_ref()?.hospital(index)?;
        let target = &self.bot_registry.bots.get(&bot)?.target;
        let runtime = target.runtime?;
        // A pause for a fight leaves it moving along its route.
        let moving = matches!(runtime.phase, BotPhase::Relocating)
            && !runtime.navmesh_state.navigation_aborted;
        (!can_board_from(&hospital, runtime.position, goal))
            .then(|| moving.then(|| target.registry_route_remaining()).flatten())
    }

    /// Seat a bot that has reached the bunker at its gun.
    fn board_gun(
        &mut self,
        post: &mut Post,
        crew: Crew,
        (index, gun): (u16, u8),
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let reason = "sent_to_gun";
        post.ask(Some(reason));
        let boarding = match self.plan_boarding(crew.bot, index, gun, now) {
            Ok(boarding) => boarding,
            Err(code) if must_wait(code) => {
                let refusal = Refusal {
                    to_seat: Some(gun),
                    reason,
                    code,
                };
                return self.note_refusal(post, crew, &refusal, now, wall);
            }
            Err(code) => {
                let mut row = Self::release_row(post, crew, "gun_refused", now);
                row["code"] = json!(code);
                self.record(row, wall)?;
                self.fail_to_reach(post, crew, code, now, wall)?;
                self.release_walker(crew, now);
                // The next bot would be refused as well, unless this passes.
                let after = now.saturating_add(YIELD);
                if let Duty::Open { retry_at } = &mut post.duty {
                    *retry_at = after.max(*retry_at);
                }
                return Ok(());
            }
        };
        let row = crew_row("bot_crew_boarded", crew, index, now);
        self.record(row, wall)?;
        self.board_bot(boarding, reason, now, wall)?;
        self.release_walker(crew, now);
        // Whoever declined the gun while the bot waited still does.
        post.duty = Duty::Manned(crew);
        post.failures.clear();
        post.empty_told = None;
        Ok(())
    }

    /// Record that `crew` stops walking to `post`, and send it back to its
    /// other work. Unless a player came, the others go before it is sent
    /// there again in this life.
    fn end_walk(
        &mut self,
        post: &Post,
        crew: Crew,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        self.record_release(post, crew, reason, now, wall)?;
        self.walk_ended(post, crew, reason, now);
        Ok(())
    }

    /// The part of [`Self::end_walk`] after its record. Where a second record
    /// belongs to the same end, this waits for it: failing, it must not leave
    /// a bot that has stopped with a post it walks to.
    fn walk_ended(&mut self, post: &Post, crew: Crew, reason: &'static str, now: Duration) {
        self.release_walker(crew, now);
        let for_player = matches!(reason, "player_took_gun" | "player_aboard");
        if let Some(index) = post.hospital().filter(|_| !for_player) {
            let ended = NoRoute {
                reason,
                planned_at: now,
                again_at: now,
            };
            self.bot_crews.note_no_route(crew, index, ended);
        }
    }

    pub(crate) fn release_walker(&mut self, crew: Crew, now: Duration) {
        let registry = &mut self.bot_registry;
        let autonomous = registry.config.as_ref().is_some_and(|c| c.autonomous);
        let Some(bot) = registry.bots.get_mut(&crew.bot).filter(|bot| {
            let runtime = bot.target.runtime;
            runtime.is_some_and(|runtime| runtime.generation == crew.generation)
        }) else {
            return;
        };
        bot.crew_walk = false;
        if bot.health > 0 {
            bot.target.stop_registry_move();
            bot.task.resume_after_supply(now);
            // A bot of a fixed-goal population walks to its own goal again.
            bot.move_attempted = autonomous;
        }
    }

    /// End every walk `ends` picks.
    pub(crate) fn stop_walkers(
        &mut self,
        ends: impl Fn(SeatIdentity, Crew) -> bool,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        for slot in 0..self.bot_crews.posts.len() {
            let Duty::Walking { crew, .. } = self.bot_crews.posts[slot].duty else {
                continue;
            };
            if ends(self.bot_crews.posts[slot].seat, crew) {
                let mut post = self.bot_crews.posts[slot].clone();
                self.end_walk(&post, crew, reason, now, wall)?;
                post.duty = Duty::Open { retry_at: now };
                self.bot_crews.posts[slot] = post;
            }
        }
        Ok(())
    }

    /// `crew` cannot get to `post`: it is not sent there again in this life.
    /// After [`FAILURES_TO_REST`] bots the post rests, which is recorded: call
    /// it before the bot is told.
    fn fail_to_reach(
        &mut self,
        post: &mut Post,
        crew: Crew,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        post.unfit.insert(crew, reason);
        post.failures.retain(|failure| failure.crew.bot != crew.bot);
        post.failures.push(Failure { crew, reason });
        post.duty = Duty::Open { retry_at: now };
        if post.failures.len() < FAILURES_TO_REST {
            return Ok(());
        }
        let failures: Vec<_> = post
            .failures
            .drain(..)
            .map(|Failure { crew, reason }| {
                json!({"object_index":crew.bot,"generation":crew.generation,"reason":reason})
            })
            .collect();
        self.record(
            json!({"op":"bot_crew_unreachable","timestamp_ms":now.as_millis() as u64,
                "bunker_index":post.hospital(),"reason":"tries_failed","failures":failures,
                "rest_ms":UNREACHABLE_REST.as_millis() as u64}),
            wall,
        )?;
        let retry_at = now.saturating_add(UNREACHABLE_REST);
        post.duty = Duty::Open { retry_at };
        Ok(())
    }

    /// Send a bot to each open post, planning no more than `routes`. Bots not
    /// yet tried go first; of them a squad gives a second gunner only once no
    /// other squad has one left. Then the others have their next turn.
    fn send_gunners(
        &mut self,
        mut routes: usize,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        if now < self.bot_crews.pick_at {
            return Ok(());
        }
        if !self.crews_wanted() || !self.round_combat_allowed(now) {
            for post in &mut self.bot_crews.posts {
                post.empty_since = None;
            }
            return Ok(());
        }
        let mesh = self.navmesh_world.clone();
        let (choices, mut looks) = self.gunner_choices(mesh.as_deref(), now);
        let mut squads: BTreeSet<_> = self
            .bot_crews
            .posts
            .iter()
            .filter_map(|post| self.bot_registry.bots.get(&post.duty.crew()?.bot))
            .map(|bot| bot.target.squad.squad_index())
            .collect();
        let mut sent = BTreeSet::new();
        let mut tried = vec![false; choices.len()];
        // Those left over have their turn in the next tick.
        let mut all_tried = true;
        for (again, second_gunner) in [(false, false), (false, true), (true, true)] {
            for (choice, tried) in choices.iter().zip(&mut tried) {
                let post = &self.bot_crews.posts[choice.slot];
                if *tried
                    || choice.no_route.is_some() != again
                    || !matches!(post.duty, Duty::Open { retry_at } if retry_at <= now)
                    || sent.contains(&choice.crew.bot)
                    || (!second_gunner && squads.contains(&choice.squad))
                {
                    continue;
                }
                let Some(mesh) = mesh.as_ref().filter(|_| routes > 0) else {
                    all_tried = false;
                    break;
                };
                routes -= 1;
                *tried = true;
                let mut post = post.clone();
                if self.send_gunner(&mut post, choice, mesh, now, wall)? {
                    squads.insert(choice.squad);
                    sent.insert(choice.crew.bot);
                }
                self.bot_crews.posts[choice.slot] = post;
            }
        }
        self.count_not_sent(&choices, &sent, &mut looks);
        self.note_empty_posts(&looks, mesh.is_some(), now, wall)?;
        if all_tried {
            self.bot_crews.pick_at = now.saturating_add(PICK_EVERY);
        }
        Ok(())
    }

    /// Count the choices of each post among the bots that dropped out, now that
    /// the bots in `sent` have gone.
    fn count_not_sent(&self, choices: &[Choice], sent: &BTreeSet<u16>, looks: &mut [Look]) {
        for choice in choices {
            // They are in the order of their posts.
            let Ok(look) = looks.binary_search_by_key(&choice.slot, |look| look.slot) else {
                continue;
            };
            let look = &mut looks[look];
            let known = self.bot_crews.unroutable.get(&choice.crew.bot);
            let why = match known.and_then(|known| known.hospitals.get(&look.index)) {
                _ if sent.contains(&choice.crew.bot) => Dropped::Busy,
                Some(no_route) => Dropped::NoRoute(no_route.reason),
                None => Dropped::NotYetTried,
            };
            *look.dropped.entry(why).or_default() += 1;
        }
    }

    /// The bots each open post may have now, best first, and why it may not
    /// have the others. No route is planned for this.
    fn gunner_choices(
        &mut self,
        mesh: Option<&navmesh::NavMesh>,
        now: Duration,
    ) -> (Vec<Choice>, Vec<Look>) {
        let slots: Vec<_> = (0..self.bot_crews.posts.len())
            .filter(|&slot| self.awaits_gunner(&self.bot_crews.posts[slot], now))
            .collect();
        for &slot in &slots {
            let mut unfit = std::mem::take(&mut self.bot_crews.posts[slot].unfit);
            unfit.retain(|&crew, _| self.crew_lives(crew));
            self.bot_crews.posts[slot].unfit = unfit;
        }
        let mut unroutable = std::mem::take(&mut self.bot_crews.unroutable);
        unroutable.retain(|&bot, known| {
            let generation = known.generation;
            self.crew_lives(Crew { bot, generation })
        });
        self.bot_crews.unroutable = unroutable;
        let Some(world) = self.bunker_world.as_ref().filter(|_| !slots.is_empty()) else {
            return Default::default();
        };
        // What does not depend on the bot is worked out once for each post.
        let mut posts: Vec<_> = slots
            .iter()
            .filter_map(|&slot| {
                let index = self.bot_crews.posts[slot].hospital()?;
                let hospital = world.hospital(index)?;
                let exits = hospital.exit_policy.candidate_positions();
                Some(OpenPost {
                    exits: exits.map(|exit| (exit, point(exit))).collect(),
                    floors: None,
                    look: Look {
                        slot,
                        index,
                        candidates: 0,
                        dropped: BTreeMap::new(),
                        barred_for: BTreeMap::new(),
                    },
                    hospital,
                })
            })
            .collect();
        let busy: BTreeSet<_> = self
            .bot_crews
            .posts
            .iter()
            .filter_map(|post| Some(post.duty.crew()?.bot))
            .collect();
        let team_item = bot_healing::team_item(&self.item_catalog);
        let mut choices = Vec::new();
        for (&id, bot) in &self.bot_registry.bots {
            let squad = bot.target.squad;
            let place = bot
                .target
                .runtime
                .filter(|_| bot_seats::living(bot).is_ok());
            let here = place.map(|runtime| point(runtime.position));
            let free = match free_for_crew(bot).filter(|_| !busy.contains(&id)) {
                None => Err(Dropped::Busy),
                Some(_) if self.follows_order(squad.squad_index()) => Err(Dropped::SquadOrder),
                Some(generation) => Ok(Crew {
                    bot: id,
                    generation,
                }),
            };
            let known = self.bot_crews.unroutable.get(&id);
            // The bot's floor and its kit are looked at only where they matter.
            let mut floor = None;
            let mut medic = None;
            for OpenPost {
                hospital,
                exits,
                floors,
                look,
            } in &mut posts
            {
                if hospital.team != squad.team() || hospital.faction != bot.target.faction {
                    continue;
                }
                look.candidates += 1;
                let post = &self.bot_crews.posts[look.slot];
                let no_route = known.and_then(|known| known.hospitals.get(&look.index));
                let mut way = || {
                    let here = here.ok_or(Dropped::Dead)?;
                    if !exits
                        .iter()
                        .any(|&(_, exit)| distance(here, exit) <= MAX_ROUTE_M)
                    {
                        return Err(Dropped::TooFar);
                    }
                    let crew = free?;
                    if let Some(reason) = post.unfit.get(&crew) {
                        *look.barred_for.entry(reason).or_default() += 1;
                        return Err(Dropped::Barred);
                    }
                    if let Some(no_route) = no_route.filter(|no_route| no_route.again_at > now) {
                        return Err(Dropped::NoRoute(no_route.reason));
                    }
                    let mesh = mesh.ok_or(Dropped::NoNavmesh)?;
                    let own = floor
                        .get_or_insert_with(|| mesh.component_id(here).ok())
                        .ok_or(Dropped::OffNavmesh)?;
                    let floors = floors.get_or_insert_with(|| {
                        let floor = |&(_, exit): &_| mesh.component_id(exit).ok();
                        exits.iter().map(floor).collect()
                    });
                    let mut exits = exits
                        .iter()
                        .zip(floors)
                        .filter(|(_, floor)| **floor == Some(own))
                        .map(|(&(exit, at), _)| (exit, distance(here, at)))
                        .peekable();
                    exits.peek().ok_or(Dropped::NoExitOnFoot)?;
                    let (goal, distance_m) = exits
                        .filter(|(exit, _)| !post.closed.contains(exit))
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                        .ok_or(Dropped::ExitsClosed)?;
                    if distance_m > MAX_ROUTE_M {
                        return Err(Dropped::TooFar);
                    }
                    Ok((crew, goal, distance_m))
                };
                let (crew, goal, distance_m) = match way() {
                    Ok(way) => way,
                    Err(why) => {
                        *look.dropped.entry(why).or_default() += 1;
                        continue;
                    }
                };
                let medic = *medic.get_or_insert_with(|| {
                    team_item.is_some_and(|item| {
                        bot_healing::medkit_slot(&self.item_catalog, item, &bot.target.loadout)
                            .is_some()
                    })
                });
                choices.push(Choice {
                    slot: look.slot,
                    crew,
                    no_route: no_route.copied(),
                    squad: squad.squad_index(),
                    from_elsewhere: bot.life_spawn != Some(hospital.spawn_index),
                    medic,
                    goal,
                    distance_m,
                });
            }
        }
        choices.sort_by(|a, b| {
            // Every bot has its turn before any has another, and the one that
            // has waited longest is the next to have one.
            let last = |choice: &Choice| choice.no_route.map(|no_route| no_route.planned_at);
            (last(a), a.from_elsewhere, a.medic)
                .cmp(&(last(b), b.from_elsewhere, b.medic))
                .then(a.distance_m.total_cmp(&b.distance_m))
                .then((a.crew.bot, a.slot).cmp(&(b.crew.bot, b.slot)))
        });
        (choices, posts.into_iter().map(|post| post.look).collect())
    }

    /// Record why an open post has had no bot to send for [`EMPTY`]: once,
    /// until the gun was manned or the main reason is another.
    fn note_empty_posts(
        &mut self,
        looks: &[Look],
        has_navmesh: bool,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        for slot in 0..self.bot_crews.posts.len() {
            let look = looks.iter().find(|look| look.slot == slot);
            let post = &mut self.bot_crews.posts[slot];
            let open = matches!(post.duty, Duty::Open { .. });
            let Some(look) = look.filter(|_| open) else {
                post.empty_since = None;
                continue;
            };
            let since = *post.empty_since.get_or_insert(now);
            let reason = look.reason(has_navmesh);
            let told = post
                .empty_told
                .is_some_and(|(before, when)| before == reason || now.saturating_sub(when) < EMPTY);
            let open = now.saturating_sub(since);
            if open >= EMPTY {
                // The exits still open are of no use to the bots there are.
                post.closed.clear();
            }
            if told || open < EMPTY {
                continue;
            }
            // Bots can be dropped for the reason another's walk ended.
            let mut dropped = BTreeMap::<_, usize>::new();
            for (why, count) in &look.dropped {
                *dropped.entry(why.name()).or_default() += count;
            }
            let row = json!({"op":"bot_crew_unreachable","timestamp_ms":now.as_millis() as u64,
                "bunker_index":post.hospital(),"reason":reason,
                "open_ms":open.as_millis() as u64,"candidates":look.candidates,
                "dropped":dropped,"barred_for":look.barred_for});
            self.record(row, wall)?;
            self.bot_crews.posts[slot].empty_told = Some((reason, now));
        }
        Ok(())
    }

    /// Whether a bot may be sent to `post` now.
    fn awaits_gunner(&self, post: &Post, now: Duration) -> bool {
        let SeatIdentity::Bunker {
            index: Some(index),
            seat: gun,
        } = post.seat
        else {
            return false;
        };
        let Some(world) = &self.bunker_world else {
            return false;
        };
        let Some(hospital) = world.hospital(index) else {
            return false;
        };
        // A turret without grants left for bots keeps its post at `NEVER`.
        matches!(post.duty, Duty::Open { retry_at } if retry_at <= now)
            && hospital.turret_operational
            && self.bunker_occupants(index, Count::Everyone).count()
                < usize::from(hospital.max_occupancy)
            && !self
                .players_wanting(index, gun, now)
                .any(|(_, place)| place == Place::Aboard)
    }

    /// Set the chosen bot on its way to `post`. Returns whether it went.
    fn send_gunner(
        &mut self,
        post: &mut Post,
        choice: &Choice,
        mesh: &std::sync::Arc<navmesh::NavMesh>,
        now: Duration,
        wall: u64,
    ) -> Result<bool, &'static str> {
        let Some(index) = post.hospital() else {
            return Ok(false);
        };
        let (crew, goal) = (choice.crew, choice.goal);
        let Walk { target, route_m } = match self.plan_walk(crew.bot, index, goal, mesh, now) {
            Ok(walk) => walk,
            Err(NoWalk { reason, pause }) => {
                let no_route = NoRoute {
                    reason,
                    planned_at: now,
                    again_at: now.saturating_add(pause),
                };
                self.bot_crews.note_no_route(crew, index, no_route);
                return Ok(false);
            }
        };
        let planned_from = target.runtime.map(|runtime| runtime.position);
        let mut row = crew_row("bot_crew_assigned", crew, index, now);
        row["squad_index"] = json!(choice.squad);
        row["spawned_there"] = json!(!choice.from_elsewhere);
        row["goal"] = json!(goal);
        row["route_m"] = json!(route_m);
        // As for a seat, what the walk ends goes in the same record.
        let ended: Vec<_> = self.drop_cover_receipt(crew.bot, now).into_iter().collect();
        row["ended"] = json!(ended);
        self.record(row, wall)?;
        self.drop_cover(crew.bot, now);
        if let Some(bot) = self.bot_registry.bots.get_mut(&crew.bot) {
            bot.target = target;
            bot.crew_walk = true;
            bot.move_attempted = true;
        }
        if let Some(known) = self.bot_crews.unroutable.get_mut(&crew.bot) {
            known.hospitals.remove(&index);
        }
        post.way = Way {
            set_out: now,
            planned_from,
            ..Way::default()
        };
        post.duty = Duty::Walking {
            crew,
            goal,
            best_distance_m: route_m,
            progress_at: now,
        };
        post.declined.clear();
        post.waits_until = None;
        post.ask(None);
        Ok(true)
    }

    /// The way of `bot` to `goal`, where people get out of hospital `index`, or
    /// why there is none.
    fn plan_walk(
        &self,
        bot: u16,
        index: u16,
        goal: replication::CharacterPosition,
        mesh: &std::sync::Arc<navmesh::NavMesh>,
        now: Duration,
    ) -> Result<Walk, NoWalk> {
        let world = self.bunker_world.as_ref().ok_or("bunker_missing")?;
        let hospital = world.hospital(index).ok_or("bunker_missing")?;
        let held = self.bot_registry.bots.get(&bot).ok_or("removed")?;
        let position = held.target.runtime.ok_or("died")?.position;
        let mut target = held.target.clone();
        target.stop_registry_move();
        if can_board_from(&hospital, position, goal) {
            let route_m = 0.;
            return Ok(Walk { target, route_m });
        }
        let config = self.bot_registry.config.as_ref();
        let slot = config.and_then(|config| config.slots.get(held.slot));
        target.begin_registry_move(
            mesh.clone(),
            self.map_name(),
            BotMove {
                mode: BotMoveMode::Navmesh,
                destination: goal,
                duration_ms: 120_000,
                update_ms: 250,
                yaw: None,
                sprint: slot.is_some_and(|slot| slot.sprint),
            },
            now,
            held.health,
            self.fall_damage_rules.as_ref(),
        )?;
        let route = target.registry_route().ok_or("no_route")?;
        let route_m = route.length_m;
        // It would hold no permit for a passage, and wait at it for good.
        if route.waypoint_drop_ids.iter().any(Option::is_some) {
            Err("route_through_passage".into())
        } else if route_m > MAX_ROUTE_M {
            // Sooner it cannot have come near enough on foot.
            let whole_way_m = target.registry_whole_way().unwrap_or(route_m);
            let walk_s = (whole_way_m - MAX_ROUTE_M) / retail_movement::WALK_FORWARD_MPS;
            Err(NoWalk {
                reason: "route_too_long",
                pause: PLAN_AGAIN.max(Duration::from_secs_f64(walk_s)),
            })
        } else if !can_board_from(&hospital, position_of(route.projected_goal), goal) {
            Err("exit_off_navmesh".into())
        } else {
            Ok(Walk { target, route_m })
        }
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
        let code = match self.plan_boarding(crew.bot, index, gun, now) {
            Ok(boarding) => {
                let row = crew_row("bot_crew_returned", crew, index, now);
                self.record(row, wall)?;
                return self.board_bot(boarding, reason, now, wall);
            }
            Err(code) => code,
        };
        let refusal = Refusal {
            to_seat: Some(gun),
            reason,
            code,
        };
        self.note_refusal(post, crew, &refusal, now, wall)?;
        if !must_wait(code)
            && self.crew_gives_way(post, crew, false, "gun_unavailable", now, wall)?
        {
            let retry_at = now.saturating_add(YIELD);
            post.duty = Duty::Open { retry_at };
        }
        Ok(())
    }

    /// Move a post's bot off its seat for `reason`: to a free passenger seat if
    /// it `may_stay`, else out on foot, where its duty is over. Returns whether
    /// it moved.
    fn crew_gives_way(
        &mut self,
        post: &mut Post,
        crew: Crew,
        may_stay: bool,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<bool, &'static str> {
        let Some(index) = post.hospital() else {
            return Ok(false);
        };
        // Nobody has asked for the seat yet: it can wait for a client whose
        // queue is full, which would else be disconnected.
        let room = if may_stay {
            self.room_for_seat_change()
        } else {
            Ok(())
        };
        let way = room.and_then(|()| self.plan_giving_way(crew.bot, index, may_stay, now));
        match way {
            Ok(way) => {
                if may_stay {
                    self.record_yield((index, crew), &way, reason, now, wall)?;
                } else {
                    self.record_release(post, crew, reason, now, wall)?;
                }
                self.give_way(way, reason, now, wall)?;
                Ok(true)
            }
            Err(code) => {
                let refusal = Refusal {
                    to_seat: None,
                    reason,
                    code,
                };
                self.note_refusal(post, crew, &refusal, now, wall)?;
                Ok(false)
            }
        }
    }

    /// Record that a post's bot, if `bot` is one, leaves the gun by `way` for
    /// the player who asked.
    pub(crate) fn record_requested_yield(
        &mut self,
        bot: u16,
        way: &WayOut,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        match self.bot_crews.manned_by(bot) {
            Some(post) => self.record_yield(post, way, reason, now, wall),
            None => Ok(()),
        }
    }

    fn record_yield(
        &mut self,
        (index, crew): (u16, Crew),
        way: &WayOut,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let mut row = crew_row("bot_crew_yielded", crew, index, now);
        row["to_seat"] = json!(way.seat());
        row["reason"] = json!(reason);
        self.record(row, wall)
    }

    /// Record that `crew` no longer has `post`.
    fn record_release(
        &mut self,
        post: &Post,
        crew: Crew,
        reason: &'static str,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        self.record(Self::release_row(post, crew, reason, now), wall)
    }

    fn release_row(post: &Post, crew: Crew, reason: &'static str, now: Duration) -> Value {
        let mut row = crew_row("bot_crew_released", crew, post.hospital(), now);
        row["reason"] = json!(reason);
        row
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
        let Some(index) = post.hospital() else {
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
            .is_none_or(|gun| gun.bot_grants_exhausted(self.v212.is_some()));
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
        let index = post.hospital()?;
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

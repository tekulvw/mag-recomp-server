//! Bot gunners aim and fire a bunker's gun at people on foot.
//!
//! Who sits at a gun is decided elsewhere (`bot_crews`, `bot_seats`): whichever
//! bot holds the grant of a turret fires it. What it does with it follows the
//! rifle bots (`bot_firearms`): the same people can be shot, the same policy
//! sets how fast it reacts, turns and how often it hits, and a sight line is
//! checked before every shot. The gun's own numbers come from the loaded rules
//! only. Clients see the gun through ordinary turret updates, as if its gunner
//! were a player.
//!
//! [`Gun`], [`GunnerState`] and the free functions know nothing of bunkers;
//! [`BunkerGun`] and the engine half do.
use crate::{
    bot_firearms::{self, Actor, HIT_LOCATION, Life, Policy, Structures, intersects, length},
    bot_shots::BotShot,
    hospital_rocket_runtime::{multiply, muzzle_pose, rotate, unit},
    hospital_rockets::Muzzle,
    hospital_turret_wire::{self as wire, Fields, Pitch, ServerUpdate, Yaw},
    replication::InventoryItem,
    retail_combat::{RetailBulletProfile, RetailCombatCatalog, RetailFirearmSchedule},
    vehicle_exit::BunkerTransform,
    *,
};
use std::collections::{BTreeMap, BTreeSet};

/// How often a gunner looks for people, or checks that it still sees its target.
const LOOK_INTERVAL: Duration = Duration::from_millis(250);
/// Guns look in turn: neighbours in the list this far apart.
const LOOK_STAGGER: Duration = Duration::from_millis(50);
/// How long a gunner keeps a target it does not see because somebody is in the
/// line, or because the line cannot be checked. Then it looks for another one.
const KEEP_UNSEEN: Duration = Duration::from_secs(1);
/// The people one look can check, nearest first. The next look goes on from
/// there if it saw none of them.
const CANDIDATES_PER_LOOK: usize = 4;
/// Sight rays and geometry work of all gunners together in one tick. A gunner
/// that finds none left waits for the next tick.
const RAYS_PER_TICK: usize = 8;
const GEOMETRY_WORK_PER_TICK: usize = 16_384;
/// The bunkers' collision shapes hold the gun as it stands at rest, so a gun
/// turned aside has the shape of its own barrel right before the muzzle. That
/// bunker's shape counts from this far on; all else counts from the muzzle.
const OWN_GUN_M: f64 = 0.5;
/// Nothing fits between two points this close.
const TOUCHING_M: f64 = 1e-3;
/// Turret indices are below this.
const TURRETS: u16 = 16;

/// How far a gunner shoots, if its weapon reaches that far.
const RANGE_M: f64 = 120.;
/// How far the gun turns to either side of straight ahead, down and up.
const ARC_SIDE_DEGREES: f64 = 60.;
const ARC_DOWN_DEGREES: f64 = 10.;
const ARC_UP_DEGREES: f64 = 30.;
/// Shots leave anywhere within this angle of the barrel, evenly spread.
const SPREAD_DEGREES: f64 = 1.;

const BURST: Duration = Duration::from_millis(1000);
const PAUSE: Duration = Duration::from_millis(800);
/// Clients are shown a turning gun this often at most.
const AIM_INTERVAL: Duration = Duration::from_millis(100);
const BLOCKED_RECORD_INTERVAL: Duration = Duration::from_secs(1);
/// The most rounds an update can show with room below the count's limit.
const MAX_MAGAZINE: u32 = 250;

/// A mounted gun as the loaded weapon rules describe it.
#[derive(Clone, Copy, Debug)]
struct Gun {
    profile: RetailBulletProfile,
    schedule: RetailFirearmSchedule,
    max_range: f64,
    /// Rounds after a reload. A gunner never runs out of these: the turrets'
    /// reserve is endless, and one that says otherwise is treated the same.
    magazine: u8,
}

impl Gun {
    fn hospital_primary(combat: &RetailCombatCatalog, item: u16) -> Result<Self, &'static str> {
        let profile = RetailBulletProfile::from_hospital_item(combat, item)?;
        let row = combat
            .hospital_primary_for_damage(item)
            .map_err(|_| "unsupported_hospital_primary_bullet")?;
        // The last round stays in the gun: one round alone could not be fired.
        if row.magazine_capacity < 2 {
            return Err("unsupported_turret_magazine");
        }
        Ok(Self {
            profile,
            schedule: row.firearm.ok_or("unsupported_firearm_schedule")?,
            max_range: row.max_range,
            magazine: row.magazine_capacity.min(MAX_MAGAZINE) as u8,
        })
    }
}

/// The gun of one bunker: its weapon, and where that stands and turns.
#[derive(Clone, Copy, Debug)]
struct BunkerGun {
    gun: Gun,
    body: BunkerTransform,
    /// The loaded rules name one muzzle per turret, that of its rockets.
    muzzle: Muzzle,
}

impl BunkerGun {
    /// The turret angles that point the barrel at `target`, if they are within
    /// the gun's arc.
    fn aim(&self, target: [f64; 3]) -> Option<(f64, f64)> {
        turret_aim(self.body, self.muzzle, target)
            .ok()
            .filter(|&(yaw, pitch)| within_arc(yaw, pitch))
    }

    /// Where the muzzle is once the gun points at `person`, who is within the
    /// gun's arc and range then.
    fn muzzle_toward(&self, policy: &Policy, person: &Actor) -> Option<[f64; 3]> {
        let target = person.torso();
        let body = self.body.position;
        // Most people are out of range by more than the gun is long.
        if length([body.x, body.y, body.z].map(f64::from), target) > RANGE_M + 10. {
            return None;
        }
        let (yaw, pitch) = self.aim(target)?;
        let (from, barrel) = muzzle_pose(self.body, self.muzzle, yaw as f32, pitch as f32).ok()?;
        let distance = length(from, target);
        // Beside the barrel there are places it turns past without pointing at.
        let straight = ahead(from, barrel, [0., 0., 1.], distance);
        (policy.within_range(distance, self.gun.max_range)
            && intersects(from, straight, person.bounds()))
        .then_some(from)
    }
}

/// Positive pitch points the barrel down.
fn within_arc(yaw: f64, pitch: f64) -> bool {
    yaw.abs() <= ARC_SIDE_DEGREES.to_radians()
        && (-ARC_UP_DEGREES.to_radians()..=ARC_DOWN_DEGREES.to_radians()).contains(&pitch)
}

/// Turret yaw and pitch that point the muzzle at `target`: the direction from
/// the muzzle in the frame the yaw turns in, repeated with the muzzle where
/// each answer puts it. Two passes come close; two more settle a target beside
/// a muzzle that is far off the axis.
pub(crate) fn turret_aim(
    body: BunkerTransform,
    muzzle: Muzzle,
    target: [f64; 3],
) -> Result<(f64, f64), &'static str> {
    // The barrel must point straight ahead at yaw and pitch zero, or the
    // angles below would not be the turret's.
    for node in [muzzle.pitch, muzzle.firepoint] {
        let turn = unit(node.rotation_xyzw)?;
        if turn[..3].iter().any(|part| part.abs() > 1e-6) {
            return Err("unsupported_turret_muzzle_rotation");
        }
    }
    let mut frame = unit(body.rotation_xyzw.map(f64::from))?;
    for node in [muzzle.root, muzzle.yaw] {
        frame = unit(multiply(frame, node.rotation_xyzw))?;
    }
    let to_frame = [-frame[0], -frame[1], -frame[2], frame[3]];
    let (mut yaw, mut pitch) = (0., 0.);
    for _ in 0..4 {
        let (from, _) = muzzle_pose(body, muzzle, yaw as f32, pitch as f32)?;
        let [x, y, z] = rotate(to_frame, [0, 1, 2].map(|axis| target[axis] - from[axis]));
        yaw = x.atan2(z);
        pitch = -y.atan2(x.hypot(z));
    }
    if yaw.is_finite() && pitch.is_finite() {
        Ok((yaw, pitch))
    } else {
        Err("invalid_turret_target")
    }
}

/// Where a shot along the barrel `rotation` is at `distance`, `seed` choosing
/// how it strays from it.
fn scattered(from: [f64; 3], rotation: [f64; 4], distance: f64, seed: u64) -> [f64; 3] {
    let mut mixed = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    mixed ^= mixed >> 31;
    let share = |bits: u32| f64::from(bits) / f64::from(u32::MAX);
    // The root spreads the shots evenly over the disc, not over its radius.
    let off = SPREAD_DEGREES.to_radians() * share(mixed as u32).sqrt();
    let around = std::f64::consts::TAU * share((mixed >> 32) as u32);
    ahead(
        from,
        rotation,
        [
            off.sin() * around.cos(),
            off.sin() * around.sin(),
            off.cos(),
        ],
        distance,
    )
}

/// The point `distance` along `direction` of the barrel's own frame.
fn ahead(from: [f64; 3], rotation: [f64; 4], direction: [f64; 3], distance: f64) -> [f64; 3] {
    let direction = rotate(rotation, direction);
    [0, 1, 2].map(|axis| from[axis] + direction[axis] * distance)
}

/// One bot's time at one gun. It ends when the bot leaves the gun: whoever
/// sits down next, the same bot too, starts anew.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GunnerState {
    bot: u16,
    generation: u32,
    /// The grant's version, which each update of the gun names.
    version: u8,
    target: Option<Life>,
    /// Where the target was seen last.
    seen_at: [f64; 3],
    /// When the target was first seen.
    acquired: Duration,
    /// When a look saw the target last.
    last_seen: Duration,
    next_look: Duration,
    /// The candidates the last looks have been through without seeing one.
    looked_past: usize,
    yaw: f64,
    pitch: f64,
    last_tick: Duration,
    burst_until: Duration,
    pause_until: Duration,
    next_shot: Duration,
    ammo: u8,
    reload_until: Option<Duration>,
    shot_number: u64,
    /// None: clients have not been shown this gunner's gun yet.
    last_aim_sent: Option<Duration>,
    last_blocked: Option<Duration>,
}

impl GunnerState {
    fn new(
        (bot, generation, version): (u16, u32, u8),
        aim: Fields,
        ammo: u8,
        next_look: Duration,
        now: Duration,
    ) -> Self {
        Self {
            bot,
            generation,
            version,
            target: None,
            seen_at: [0.; 3],
            acquired: now,
            last_seen: now,
            next_look,
            looked_past: 0,
            // The gun starts from where clients last saw it.
            yaw: aim.yaw.map_or(0., |yaw| yaw.radians().into()),
            pitch: aim.pitch.map_or(0., |pitch| pitch.radians().into()),
            last_tick: now,
            burst_until: Duration::ZERO,
            pause_until: Duration::ZERO,
            next_shot: Duration::ZERO,
            ammo,
            reload_until: None,
            shot_number: 0,
            last_aim_sent: None,
            last_blocked: None,
        }
    }

    /// Fill the gun if its reload is over. Returns whether it is just now.
    fn finish_reload(&mut self, now: Duration, magazine: u8) -> bool {
        let over = self.reload_until.is_some_and(|until| now >= until);
        if over {
            self.reload_until = None;
            self.ammo = magazine;
        }
        over
    }

    /// Whether a shot may leave the gun now, wherever it points.
    fn may_fire(&self, now: Duration, policy: &Policy) -> bool {
        self.target.is_some()
            && now.saturating_sub(self.acquired) >= Duration::from_millis(policy.reaction_ms)
            && (now < self.burst_until || now >= self.pause_until)
            && now >= self.next_shot
            && self.reload_until.is_none()
            && self.ammo > 1
    }

    /// Count a shot. The count clients see never reaches zero: the last round
    /// stays in the gun until the reload it starts.
    fn fire(&mut self, now: Duration, schedule: RetailFirearmSchedule) {
        if now >= self.pause_until {
            self.burst_until = now + BURST;
            self.pause_until = self.burst_until + PAUSE;
        }
        self.shot_number = self.shot_number.wrapping_add(1);
        self.next_shot = now + Duration::from_secs_f64(schedule.refire_seconds);
        self.ammo -= 1;
        if self.ammo <= 1 {
            self.reload_until = Some(now + Duration::from_secs_f64(schedule.reload_seconds));
        }
    }

    /// Turn toward `aim` at the policy's rate. Returns whether the gun points
    /// near enough to it to fire.
    fn turn(&mut self, (yaw, pitch): (f64, f64), policy: &Policy, elapsed: Duration) -> bool {
        // As the rifle bots, a gunner makes up for a late tick only in part.
        let seconds = elapsed.as_secs_f64().min(0.25);
        let most = policy.turn_degrees_per_second.to_radians() * seconds;
        self.yaw += (yaw - self.yaw).clamp(-most, most);
        self.pitch += (pitch - self.pitch).clamp(-most, most);
        let tolerance = policy.aim_tolerance_degrees.to_radians();
        (yaw - self.yaw).abs() <= tolerance && (pitch - self.pitch).abs() <= tolerance
    }

    fn drop_target(&mut self) {
        self.target = None;
    }

    /// The gun as clients are to see it.
    fn fields(&self) -> Result<Fields, &'static str> {
        Ok(Fields {
            yaw: Some(Yaw::from_radians(self.yaw)?),
            pitch: Some(Pitch::from_radians(self.pitch)?),
            primary: Some(primary(
                self.version,
                self.ammo,
                self.reload_until.is_some(),
            )),
            ..Default::default()
        })
    }
}

fn primary(version: u8, ammo_count: u8, reloading: bool) -> InventoryItem {
    InventoryItem {
        inventory_update_id: version,
        gear_slot: 0,
        ammo_pool: 0,
        ammo_count,
        reloading,
    }
}

pub(crate) type Guns = BTreeMap<u16, GunnerState>;

/// The gunners at work, by turret.
#[derive(Debug, Default)]
pub(crate) struct Gunners {
    pub(crate) guns: Guns,
    /// The turret whose turn is next when there are not enough rays for all.
    cursor: u16,
    /// The reservations that missed an update of the guns. Each gets the whole
    /// state of all of them once its queue has room.
    behind: BTreeSet<String>,
    /// How many sight rays the last tick took.
    #[cfg(test)]
    rays_spent: usize,
}

/// A gun with its bot, in one tick.
struct Post {
    index: u16,
    bot: u16,
    generation: u32,
    gun: BunkerGun,
}

/// What the gunners share in one tick.
struct Tick {
    now: Duration,
    wall: u64,
    world: u32,
    map: String,
    policy: Policy,
    rays: usize,
    work: usize,
    /// The people who can be shot, once a gunner needs them.
    actors: Option<Vec<Actor>>,
    /// The turrets clients are to be shown.
    changed: Vec<u16>,
    damage: Vec<weapon_scavenge::CharacterPackets>,
    messages: Vec<OutboundMessage>,
}

/// What a gunner may do with a sight line.
struct Sight<'a, W: Write> {
    engine: &'a Engine<W>,
    world: Option<&'a collision::CollisionWorld>,
    structures: Option<Structures<'a>>,
    map: &'a str,
    actors: &'a [Actor],
    /// The bunker of the gun, and the bot at it.
    bunker: u16,
    shooter: u16,
    rays: &'a mut usize,
    work: &'a mut usize,
}

impl<W: Write> Sight<'_, W> {
    /// Whether nothing is between the muzzle at `from` and `to`. It counts as one
    /// ray, though the piece along the gun itself is checked on its own.
    fn clear(&mut self, from: [f64; 3], to: [f64; 3], target: &Life) -> Result<(), &'static str> {
        if *self.rays == 0 {
            return Err("perception_budget");
        }
        *self.rays -= 1;
        let distance = length(from, to);
        let past_gun = if distance > OWN_GUN_M + TOUCHING_M {
            let part = OWN_GUN_M / distance;
            [0, 1, 2].map(|axis| from[axis] + (to[axis] - from[axis]) * part)
        } else {
            to
        };
        for (from, to, except) in [(past_gun, to, None), (from, past_gun, Some(self.bunker))] {
            if length(from, to) <= TOUCHING_M {
                continue;
            }
            let structures = self.structures.map(|all| Structures { except, ..all });
            bot_firearms::visible(
                self.world,
                structures,
                self.map,
                from,
                to,
                self.shooter,
                target.id,
                self.actors,
                &mut 1,
                self.work,
            )?;
        }
        if self.engine.vehicle_between(from, to, self.work)? {
            return Err("vehicle_blocked");
        }
        Ok(())
    }

    /// Whether nothing is left of the tick's budget.
    fn spent(&self) -> bool {
        *self.rays == 0 || *self.work == 0
    }
}

/// A shot on its way out of the gun.
struct Shot {
    target: Actor,
    from: [f64; 3],
    end: [f64; 3],
    distance: f64,
    accuracy: u16,
    hit: bool,
}

impl<W: Write> Engine<W> {
    /// Let every bot at a bunker's gun look, aim and fire.
    pub(crate) fn tick_bot_gunners(
        &mut self,
        now: Duration,
        wall: u64,
    ) -> Result<Vec<OutboundMessage>, &'static str> {
        let guns = self.bot_held_guns();
        if guns.is_empty() && self.bot_gunners.guns.is_empty() && self.bot_gunners.behind.is_empty()
        {
            return Ok(Vec::new());
        }
        self.forget_left_guns(&guns);
        let Some((policy, world)) = self.gunners_may_fire(now) else {
            for state in self.bot_gunners.guns.values_mut() {
                state.drop_target();
            }
            return Ok(Vec::new());
        };
        let posts: Vec<_> = guns
            .into_iter()
            // One without the rules to fire it was named when its post was made.
            .filter_map(|(index, bot, generation)| {
                let gun = self.bunker_gun(index).ok()?;
                Some(Post {
                    index,
                    bot,
                    generation,
                    gun,
                })
            })
            .collect();
        self.admit_gunners(&posts, now);

        let mut tick = Tick {
            now,
            wall,
            world,
            map: self.map_name().to_owned(),
            policy,
            rays: RAYS_PER_TICK,
            work: GEOMETRY_WORK_PER_TICK,
            actors: None,
            changed: Vec::new(),
            damage: Vec::new(),
            messages: Vec::new(),
        };
        let mut order = bot_firearms::order_engaged_first(
            posts.iter().map(|post| post.index),
            self.bot_gunners.cursor,
            |index| self.bot_gunners.guns[&index].target.is_some(),
        );
        // The gun whose turn it is comes before all, or the engaged ones could
        // leave nothing for one that is still looking.
        if let Some(post) = posts.get(usize::from(self.bot_gunners.cursor) % posts.len().max(1)) {
            let place = order.iter().position(|&index| index == post.index);
            order[..=place.unwrap()].rotate_right(1);
        }
        self.bot_gunners.cursor = (self.bot_gunners.cursor + 1) % TURRETS;
        let mut outcome = Ok(());
        for index in order {
            // Nothing is credited after the end, and planning a kill would fail.
            if self.match_terminal.is_some() {
                break;
            }
            let post = posts.iter().find(|post| post.index == index).unwrap();
            outcome = self.advance_gunner(post, &mut tick);
            if outcome.is_err() {
                break;
            }
        }
        #[cfg(test)]
        {
            self.bot_gunners.rays_spent = RAYS_PER_TICK - tick.rays;
        }
        // Clients hear of what was done even if a later gunner failed.
        self.show_guns(&tick.changed, now)?;
        for packets in tick.damage {
            self.broadcast_character_packets(packets);
        }
        outcome?;
        Ok(tick.messages)
    }

    /// The policy and world of a tick in which gunners fight, on the terms of
    /// the rifle bots ([`Self::tick_bot_firearms`]).
    fn gunners_may_fire(&self, now: Duration) -> Option<(Policy, u32)> {
        let policy = &self.bot_registry.config.as_ref()?.firearms;
        let mut people = self.active.iter().chain(self.peers.values());
        let world = people.clone().next()?.reservation.world;
        (policy.enabled
            && self.match_started
            && self.match_terminal.is_none()
            && self.round_combat_allowed(now)
            && self.wire_profile.application_id() == 20231
            && people.any(|actor| actor.ready_for_updates && actor.initial_objects.is_some()))
        .then(|| {
            let policy = Policy {
                max_engagement_distance_m: RANGE_M,
                ..policy.clone()
            };
            (policy, world)
        })
    }

    /// The gun of turret `index` as the loaded rules describe it, or what they
    /// lack to fire it.
    fn bunker_gun(&self, index: u16) -> Result<BunkerGun, &'static str> {
        let hospital = self
            .bunker_world
            .as_ref()
            .and_then(|world| world.hospital(index))
            .ok_or("hospital_turret_unknown_index")?;
        let turret = self
            .hospital_turret(index)
            .ok_or("hospital_turret_unqualified")?;
        let item = turret
            .primary_item()
            .ok_or("hospital_turret_primary_missing")?;
        let gun = Gun::hospital_primary(self.item_catalog.retail_combat()?, item)?;
        let muzzle = turret
            .secondary_item()
            .zip(self.hospital_rockets.as_ref())
            .and_then(|(item, catalog)| catalog.secondary_for(hospital.faction, item))
            .ok_or("turret_muzzle_missing")?
            .muzzle;
        let gun = BunkerGun {
            gun,
            body: hospital.exit_policy.transform,
            muzzle,
        };
        let (from, rotation) = muzzle_pose(gun.body, muzzle, 0., 0.)?;
        turret_aim(
            gun.body,
            muzzle,
            ahead(from, rotation, [0., 0., 1.], RANGE_M),
        )?;
        Ok(gun)
    }

    /// Why no bot is to be sent to turret `index`, if there is a reason.
    pub(crate) fn unusable_bunker_gun(&self, index: u16) -> Option<&'static str> {
        self.bunker_gun(index).err()
    }

    /// Forget the state of whoever is no longer among the bots at `guns`, or
    /// has been away since.
    fn forget_left_guns(&mut self, guns: &[(u16, u16, u32)]) {
        let mut before = std::mem::take(&mut self.bot_gunners.guns);
        for &(index, bot, generation) in guns {
            let version = self.hospital_turret(index).map(|turret| turret.version());
            if let Some(state) = before.remove(&index)
                && (state.bot, state.generation, Some(state.version)) == (bot, generation, version)
            {
                self.bot_gunners.guns.insert(index, state);
            }
        }
    }

    /// Start a state for whoever is new at its gun.
    fn admit_gunners(&mut self, posts: &[Post], now: Duration) {
        for (slot, post) in posts.iter().enumerate() {
            if self.bot_gunners.guns.contains_key(&post.index) {
                continue;
            }
            let turret = self.hospital_turret(post.index).unwrap();
            let key = (post.bot, post.generation, turret.version());
            let next_look = now + LOOK_STAGGER * (slot % 5) as u32;
            let magazine = post.gun.gun.magazine;
            let state = GunnerState::new(key, turret.shown(), magazine, next_look, now);
            self.bot_gunners.guns.insert(post.index, state);
        }
    }

    fn advance_gunner(&mut self, post: &Post, tick: &mut Tick) -> Result<(), &'static str> {
        let now = tick.now;
        let mut state = self.bot_gunners.guns[&post.index].clone();
        let elapsed = now.saturating_sub(state.last_tick);
        state.last_tick = now;
        // Clients see the gun full before the next shot.
        let refilled = state.finish_reload(now, post.gun.gun.magazine);

        let looks = now >= state.next_look;
        let mut blocked = None;
        let mut shot = None;
        if (looks || (!refilled && state.may_fire(now, &tick.policy))) && tick.actors.is_none() {
            tick.actors = Some(self.bot_shot_actors(tick.world, now)?);
        }
        if looks {
            blocked = self.look(post, tick, &mut state)?;
        }
        let fires = !refilled && state.may_fire(now, &tick.policy);
        // Where the target was seen may be a quarter second old. A shot goes by
        // where it is now, and so does the turning in a tick that knows.
        if let (Some(target), Some(actors)) = (&state.target, &tick.actors) {
            let target = actors
                .iter()
                .find(|actor| actor.life == *target && actor.health > 0);
            match target {
                Some(target) => state.seen_at = target.torso(),
                None => state.drop_target(),
            }
        }
        if state.target.is_some() {
            match post.gun.aim(state.seen_at) {
                Some(aim) => {
                    let on_target = state.turn(aim, &tick.policy, elapsed);
                    if fires && on_target {
                        match self.shoot(post, tick, &mut state)? {
                            Ok(fired) => shot = fired,
                            Err(reason) => blocked = Some(reason),
                        }
                    }
                }
                None => state.drop_target(),
            }
        }
        self.commit_gunner(post, tick, state, shot, blocked)
    }

    /// Check that the target is still in sight, or find the nearest one that
    /// is. Returns what was in the way.
    fn look(
        &self,
        post: &Post,
        tick: &mut Tick,
        state: &mut GunnerState,
    ) -> Result<Option<&'static str>, &'static str> {
        let actors = tick.actors.as_deref().unwrap_or_default();
        let team = self.bot_registry.bots[&post.bot].target.squad.team();
        let mut sight = Sight {
            engine: self,
            world: self.collision_world.as_ref(),
            structures: self.bot_sight_structures(),
            map: &tick.map,
            actors,
            bunker: post.index,
            shooter: post.bot,
            rays: &mut tick.rays,
            work: &mut tick.work,
        };
        let mut candidates: Vec<_> = actors
            .iter()
            .filter(|actor| actor.team != team && actor.health > 0 && actor.armor.is_some())
            .filter_map(|actor| {
                let from = post.gun.muzzle_toward(&tick.policy, actor)?;
                Some((from, actor))
            })
            .collect();
        state.next_look = tick.now + LOOK_INTERVAL;
        let mut blocked = None;
        if let Some(target) = state.target.take()
            && let Some((from, actor)) = candidates.iter().find(|(_, actor)| actor.life == target)
        {
            let sighted = sight.clear(*from, actor.torso(), &target);
            if let Err(reason) = sighted {
                blocked = Some(reason);
            }
            let kept = match sighted {
                Ok(()) => {
                    state.seen_at = actor.torso();
                    state.last_seen = tick.now;
                    true
                }
                Err(reason) => {
                    let later = bot_firearms::deferred(reason);
                    if later {
                        state.next_look = tick.now;
                    }
                    // Someone passing through the line does not hide the target.
                    (later || reason == "body_blocked")
                        && tick.now.saturating_sub(state.last_seen) < KEEP_UNSEEN
                }
            };
            if kept {
                state.target = Some(target);
                return Ok(blocked);
            }
        }
        let distance = |(from, actor): &([f64; 3], &Actor)| length(*from, actor.torso());
        candidates.sort_by(|a, b| {
            let nearest = distance(a).total_cmp(&distance(b));
            nearest.then_with(|| a.1.life.id.cmp(&b.1.life.id))
        });
        let past = state.looked_past;
        let first = if past < candidates.len() { past } else { 0 };
        state.looked_past = 0;
        for (place, (from, actor)) in candidates
            .iter()
            .enumerate()
            .skip(first)
            .take(CANDIDATES_PER_LOOK)
        {
            let tried = !sight.spent();
            match sight.clear(*from, actor.torso(), &actor.life) {
                Ok(()) => {
                    state.target = Some(actor.life.clone());
                    state.seen_at = actor.torso();
                    state.acquired = tick.now;
                    state.last_seen = tick.now;
                    state.looked_past = 0;
                    return Ok(None);
                }
                Err(reason) => {
                    blocked = Some(reason);
                    // The next tick goes on with whoever there was too little left
                    // for. One who had the first try has had its turn: it may cost
                    // more than there ever is.
                    let had_its_turn = tried && place == first;
                    if bot_firearms::deferred(reason) && sight.spent() && !had_its_turn {
                        state.looked_past = place;
                        state.next_look = tick.now;
                        break;
                    }
                    state.looked_past = place + 1;
                }
            }
        }
        Ok(blocked)
    }

    /// The shot the gun fires now. None: it would not leave toward the target
    /// yet. The inner error is what is in the way.
    fn shoot(
        &self,
        post: &Post,
        tick: &mut Tick,
        state: &mut GunnerState,
    ) -> Result<Result<Option<Shot>, &'static str>, &'static str> {
        let actors = tick.actors.as_deref().unwrap_or_default();
        let Some(target) = state
            .target
            .as_ref()
            .and_then(|life| actors.iter().find(|actor| actor.life == *life))
        else {
            return Ok(Ok(None));
        };
        let gun = &post.gun;
        let (from, barrel) =
            muzzle_pose(gun.body, gun.muzzle, state.yaw as f32, state.pitch as f32)?;
        let distance = length(from, target.torso());
        if !tick.policy.within_range(distance, gun.gun.max_range) {
            state.drop_target();
            return Ok(Ok(None));
        }
        let straight = ahead(from, barrel, [0., 0., 1.], distance);
        if !intersects(from, straight, target.bounds()) {
            return Ok(Ok(None));
        }
        let mut sight = Sight {
            engine: self,
            world: self.collision_world.as_ref(),
            structures: self.bot_sight_structures(),
            map: &tick.map,
            actors,
            bunker: post.index,
            shooter: post.bot,
            rays: &mut tick.rays,
            work: &mut tick.work,
        };
        if let Err(reason) = sight.clear(from, target.torso(), &target.life) {
            // Someone passing through the line does not hide the target.
            if !bot_firearms::deferred(reason) && reason != "body_blocked" {
                state.drop_target();
            }
            return Ok(Err(reason));
        }
        let number = state.shot_number.wrapping_add(1);
        let seed = (u64::from(post.bot) << 32)
            ^ u64::from(post.generation)
            ^ number.wrapping_mul(0xd6e8_feb8_6659_fd93);
        let end = scattered(from, barrel, distance, seed);
        let accuracy = tick.policy.accuracy_at(distance, gun.gun.max_range);
        let mut hit = intersects(from, end, target.bounds())
            && bot_firearms::accurate(post.bot, post.generation, number, accuracy);
        if hit && let Err(reason) = sight.clear(from, end, &target.life) {
            if bot_firearms::deferred(reason) {
                return Ok(Err(reason));
            }
            hit = false;
        }
        Ok(Ok(Some(Shot {
            target: target.clone(),
            from,
            end,
            distance,
            accuracy,
            hit,
        })))
    }

    /// Record what the gunner does, and then do it.
    fn commit_gunner(
        &mut self,
        post: &Post,
        tick: &mut Tick,
        mut state: GunnerState,
        shot: Option<Shot>,
        blocked: Option<&'static str>,
    ) -> Result<(), &'static str> {
        let now = tick.now;
        let mut receipts = Vec::new();
        if let Some(reason) = blocked
            && state
                .last_blocked
                .is_none_or(|last| now.saturating_sub(last) >= BLOCKED_RECORD_INTERVAL)
        {
            state.last_blocked = Some(now);
            receipts.push(
                json!({"op":"bot_gunner_blocked","timestamp_ms":now.as_millis() as u64,
                "object_index":post.bot,"generation":post.generation,"bunker_index":post.index,
                "reason":reason}),
            );
        }
        let mut planned = None;
        let mut sound = None;
        if let Some(shot) = shot {
            state.fire(now, post.gun.gun.schedule);
            sound = Some((shot.from, shot.end));
            planned = self.plan_gunner_shot(post, tick, &state, shot, &mut receipts)?;
        }

        let shown = self
            .hospital_turret(post.index)
            .ok_or("hospital_turret_unqualified")?;
        let fields = state.fields()?;
        let before = shown.shown();
        let turned = (fields.yaw, fields.pitch) != (before.yaw, before.pitch);
        let next = (state.last_aim_sent.is_none()
            || fields.primary != before.primary
            || turned
                && state
                    .last_aim_sent
                    .is_some_and(|last| now.saturating_sub(last) >= AIM_INTERVAL))
        .then(|| shown.report(fields))
        .transpose()?;

        if let Some(planned) = &planned {
            planned.check_before_record(self)?;
        }
        for receipt in receipts {
            self.record(receipt, tick.wall)?;
        }
        if let Some((next, _)) = next {
            state.last_aim_sent = Some(now);
            if let Some(world) = &mut self.bunker_world {
                world.hospital_turrets.insert(post.index, next);
            }
            tick.changed.push(post.index);
        }
        self.bot_gunners.guns.insert(post.index, state);
        if let Some(planned) = planned {
            let actors = tick.actors.as_deref_mut().unwrap_or_default();
            let packets = self.commit_bot_shot(planned, actors, &mut tick.messages, now)?;
            tick.damage.extend(packets);
        }
        if let Some((from, end)) = sound {
            // The other side hears the gun, as it hears a rifle.
            self.bot_perception.push(crate::bot_perception::Sound {
                kind: crate::bot_perception::SoundKind::Firearm,
                team: self.bot_registry.bots[&post.bot].target.squad.team(),
                source: post.bot,
                origin: from,
                path_end: Some([0, 1, 2].map(|i| from[i] + (end[i] - from[i]) * 1.25)),
            });
        }
        Ok(())
    }

    /// The record of a shot, and what its hit changes.
    fn plan_gunner_shot(
        &self,
        post: &Post,
        tick: &Tick,
        state: &GunnerState,
        shot: Shot,
        receipts: &mut Vec<Value>,
    ) -> Result<Option<bot_shots::PlannedBotShot>, &'static str> {
        let Shot {
            target,
            from,
            end,
            distance,
            accuracy,
            hit,
        } = shot;
        let profile = post.gun.gun.profile;
        let shooter_id = 0x0380_0000 | u32::from(post.bot);
        let incoming = self.character_incoming_base(
            shooter_id,
            0x0380_0000 | u32::from(target.life.id),
            tick.world,
        );
        let armor = target.armor.ok_or("bot_gunner_target_without_armor")?;
        let (calculation, amount, resolved) = damage::resolve_character_hit(
            profile.raw_character_damage(distance as f32, 1., HIT_LOCATION)?,
            armor.with_incoming_base(incoming)?,
            damage::DamageKind::Bullet,
            shooter_id,
            0,
            target.health,
        )?;
        let after = resolved.map_or(target.health, |damage| damage.health_quarter_points);
        let mut receipt = json!({"op":"bot_gunner_shot","timestamp_ms":tick.now.as_millis() as u64,
            "object_index":post.bot,"generation":post.generation,"bunker_index":post.index,
            "target":target.life.id,"target_generation":target.life.generation,
            "weapon_item":profile.item_id(),"magazine":state.ammo,
            "origin":from,"destination":target.torso(),"aim_endpoint":end,
            "yaw_radians":state.yaw,"pitch_radians":state.pitch,"hit":hit,
            "amount_hp":if hit {amount} else {0.},"damage_calculation":calculation,
            "distance_m":distance,"accuracy_per_mille":accuracy,
            "health_before":target.health,"health_after":if hit {after} else {target.health}});
        let mut more = Vec::new();
        let mut planned = None;
        if hit {
            let bot = &self.bot_registry.bots[&post.bot];
            // Nobody in a seat is among the people who can be shot.
            let shooter = Actor {
                life: Life {
                    id: post.bot,
                    generation: post.generation,
                    reservation: None,
                },
                team: bot.target.squad.team(),
                feet: from,
                height: 0.,
                health: bot.health,
                armor: None,
            };
            let shot = BotShot {
                shooter,
                weapon: death_notifications::Weapon::MountedPrimary(profile),
                target,
                location: HIT_LOCATION,
                amount,
                resolved,
            };
            planned =
                Some(self.plan_bot_shot(tick.world, shot, &mut receipt, &mut more, tick.now)?);
        }
        receipts.push(receipt);
        receipts.extend(more);
        Ok(planned)
    }

    /// Show the `changed` guns to every client whose queue is at most half
    /// full. One left out gets the whole state of all guns once it has room, so
    /// a slow client misses the turning of a gun but never loses its place.
    fn show_guns(&mut self, changed: &[u16], now: Duration) -> Result<(), &'static str> {
        if changed.is_empty() && self.bot_gunners.behind.is_empty() {
            return Ok(());
        }
        let encode = |rows: Vec<ServerUpdate>| {
            wire::encode_updates(1, now.as_millis() as u32, &rows, self.wire_profile)
        };
        let news = encode(changed.iter().filter_map(|&at| self.gun_row(at)).collect())?;
        let whole = if self.bot_gunners.behind.is_empty() {
            Vec::new()
        } else {
            let all = self.bot_gunners.guns.keys();
            encode(all.filter_map(|&at| self.gun_row(at)).collect())?
        };
        let gate = self.shared_drain_gate();
        let has_room: Vec<_> = self
            .peers
            .values()
            .chain(self.active.iter())
            .map(|actor| {
                gate.admits(actor)
                    && actor.initial_objects.is_some()
                    && self
                        .check_hospital_turret_queue(std::iter::once(actor), 1, |actor| {
                            actor.shared_queue_limit / 2
                        })
                        .is_ok()
            })
            .collect();
        let missed = std::mem::take(&mut self.bot_gunners.behind);
        let behind = &mut self.bot_gunners.behind;
        for (actor, has_room) in self
            .peers
            .values_mut()
            .chain(self.active.iter_mut())
            .zip(has_room)
        {
            let missed = missed.contains(&actor.reservation.id);
            if has_room {
                for packet in if missed { &whole } else { &news } {
                    actor.queue_shared(packet.clone());
                }
            } else if missed || (!news.is_empty() && actor.emplacement_creation.is_some()) {
                behind.insert(actor.reservation.id.clone());
            }
        }
        Ok(())
    }

    /// The state clients are to have of a gun a bot holds.
    fn gun_row(&self, index: u16) -> Option<ServerUpdate> {
        Some(ServerUpdate {
            index,
            definition: None,
            fields: self.hospital_turret(index)?.shown(),
        })
    }

    /// `bot` leaves its gun, if it is at one: show clients the gun full and not
    /// reloading. They keep the count they saw last for whoever sits down next,
    /// who would otherwise find the bot's half-empty gun. The aim stays. Call it
    /// while the bot still has the grant.
    pub(crate) fn rest_bot_gun(&mut self, bot: u16, now: Duration) -> Result<(), &'static str> {
        let guns = &mut self.bot_gunners.guns;
        let Some(index) = guns
            .iter()
            .find_map(|(&index, state)| (state.bot == bot).then_some(index))
        else {
            return Ok(());
        };
        let state = guns.remove(&index).unwrap();
        if state.last_aim_sent.is_none() {
            return Ok(());
        }
        let packets = self.gun_at_rest(index, now)?;
        let gate = self.shared_drain_gate();
        for actor in self.peers.values_mut().chain(self.active.iter_mut()) {
            if actor.initial_objects.is_none() || actor.emplacement_creation.is_none() {
                continue;
            }
            if gate.admits(actor) {
                for packet in &packets {
                    actor.queue_state_shared(packet.clone());
                }
            } else {
                // Any number of these may wait for one on its deploy screen.
                actor.queue_absent(bot_absent_clients::Gun::Hospital(index), &packets);
            }
        }
        Ok(())
    }

    /// The update that shows gun `index` full and where it points, or nothing
    /// if it does not stand: a wrecked turret comes back with a new state of its
    /// own.
    pub(crate) fn gun_at_rest(
        &self,
        index: u16,
        now: Duration,
    ) -> Result<Vec<Vec<u8>>, &'static str> {
        let stands = self
            .bunker_world
            .as_ref()
            .and_then(|world| world.hospital(index))
            .is_some_and(|hospital| hospital.turret_operational);
        let (true, Ok(gun), Some(mut row), Some(turret)) = (
            stands,
            self.bunker_gun(index),
            self.gun_row(index),
            self.hospital_turret(index),
        ) else {
            return Ok(Vec::new());
        };
        row.fields.primary = Some(primary(turret.version(), gun.gun.magazine, false));
        wire::encode_updates(1, now.as_millis() as u32, &[row], self.wire_profile)
    }
}

#[cfg(test)]
#[path = "bot_gunners_tests.rs"]
pub(crate) mod tests;

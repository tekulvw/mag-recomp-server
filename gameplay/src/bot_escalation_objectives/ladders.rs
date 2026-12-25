//! Off-mesh ladder links: how bots reach ground the walking navmesh does not
//! connect. (This is the link format's reference until the three-team design
//! document records it.)
//!
//! Some capture points stand on platforms whose floor is its own navmesh
//! island, reached only by a ladder (on Silverback Ridge, B and C). The map
//! data names each ladder as a link between two navmesh points:
//!
//! - `foot`: where a bot standing on the lower floor mounts it;
//! - `bottom` and `top`: the climbing line; a body on the ladder is on it;
//! - `head`: where a bot steps off onto the upper floor;
//! - `user_data`: the three Character state user-data bytes a character on
//!   this ladder publishes (the ladder's identity for the client).
//!
//! Links belong to the bot population of their map (`ladder_links` in the
//! population file). A link is used in both directions.
//!
//! When a bot's destination lies on another navmesh island than the bot, the
//! director plans over the islands the links join (fewest ladders first, then
//! link order) and walks the bot to the first ladder's entry: its foot to go
//! up, its head to go down. There the bot climbs: it steps onto the line,
//! moves along it at [`CLIMB_MPS`] and steps off at the other end, publishing
//! the ladder character state ([`LADDER_STATE`], with the link's user data)
//! and its position every [`PUBLISH_INTERVAL`]. At the far end it stands
//! (state 1) on the other island and its task plans on from there.
//!
//! While climbing a bot does not walk, fire, operate objectives or take
//! cover; it can still be seen, shot and killed on the ladder.
use crate::*;

/// The Character state of a character on a ladder (2.12
/// `kPlayerStateLadder`; the client climbs ladders in it).
pub(crate) const LADDER_STATE: u8 = 12;
/// Speed along the climbing line (inferred: the retail climb speed is not
/// in the data read so far).
pub(crate) const CLIMB_MPS: f64 = 1.5;
/// Speed stepping on and off the ladder.
pub(crate) const STEP_MPS: f64 = 2.0;
/// How often a climbing bot publishes its position.
pub(crate) const PUBLISH_INTERVAL: Duration = Duration::from_millis(250);
/// A bot this close to a ladder's entry mounts it.
pub(crate) const MOUNT_M: f64 = 1.5;
/// Links one population may carry.
const MAX_LINKS: usize = 64;
/// Longest step between a floor point and its end of the climbing line.
const MAX_STEP_M: f64 = 2.5;
/// Shortest and longest climbing line.
const RAIL_M: std::ops::RangeInclusive<f64> = 0.25..=32.;
/// How far a link end or a destination may be from the navmesh floor it is
/// on (horizontally and vertically) when the director finds its island.
const FLOOR_SEARCH_M: f64 = 1.0;

/// One ladder of the map, as the population file names it.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LadderLink {
    pub id: u32,
    pub foot: replication::CharacterPosition,
    pub bottom: replication::CharacterPosition,
    pub top: replication::CharacterPosition,
    pub head: replication::CharacterPosition,
    #[serde(default)]
    pub user_data: [u8; 3],
}
impl LadderLink {
    fn validate(&self) -> Result<(), &'static str> {
        for p in [self.foot, self.bottom, self.top, self.head] {
            p.validate().map_err(|_| "invalid_ladder_link")?;
        }
        let rail = length(point(self.bottom), point(self.top));
        if self.id == 0
            || self.top.y < self.bottom.y
            || !RAIL_M.contains(&rail)
            || length(point(self.foot), point(self.bottom)) > MAX_STEP_M
            || length(point(self.top), point(self.head)) > MAX_STEP_M
        {
            return Err("invalid_ladder_link");
        }
        Ok(())
    }
    /// Where a bot going `direction` mounts this ladder.
    pub(crate) fn entry(&self, direction: Direction) -> replication::CharacterPosition {
        match direction {
            Direction::Up => self.foot,
            Direction::Down => self.head,
        }
    }
    /// The line a bot going `direction` follows from `from`.
    fn path(&self, direction: Direction, from: [f64; 3]) -> [[f64; 3]; 4] {
        match direction {
            Direction::Up => [from, point(self.bottom), point(self.top), point(self.head)],
            Direction::Down => [from, point(self.top), point(self.bottom), point(self.foot)],
        }
    }
}
/// Every link valid, at most [`MAX_LINKS`], each id once.
pub(crate) fn validate_links(links: &[LadderLink]) -> Result<(), &'static str> {
    if links.len() > MAX_LINKS {
        return Err("invalid_ladder_link");
    }
    for (i, link) in links.iter().enumerate() {
        link.validate()?;
        if links[..i].iter().any(|other| other.id == link.id) {
            return Err("duplicate_ladder_link");
        }
    }
    Ok(())
}
/// Every link's ends stand on the navmesh (the mesh the population walks).
pub(crate) fn validate_on_mesh(
    mesh: &navmesh::NavMesh,
    links: &[LadderLink],
) -> Result<(), &'static str> {
    for link in links {
        if component_near(mesh, point(link.foot)).is_none()
            || component_near(mesh, point(link.head)).is_none()
        {
            return Err("ladder_link_off_navmesh");
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    /// Foot to head.
    Up,
    /// Head to foot.
    Down,
}
impl Direction {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
        }
    }
}

/// The next ladder a bot takes towards its destination.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Hop {
    pub(crate) link: u32,
    pub(crate) direction: Direction,
    pub(crate) entry: replication::CharacterPosition,
}

/// The first link of the shortest chain of links from island `from` to
/// island `to`, and the direction to take it. `ends[i]` are link `i`'s foot
/// and head islands (`None` when an end is on no island). Ties go to the
/// lower link index.
pub(crate) fn first_hop(
    ends: &[(Option<i32>, Option<i32>)],
    from: i32,
    to: i32,
) -> Option<(usize, Direction)> {
    use std::collections::{BTreeMap, VecDeque};
    if from == to {
        return None;
    }
    // Island -> (first link, its direction) of the chain that reached it.
    let mut first: BTreeMap<i32, (usize, Direction)> = BTreeMap::new();
    let mut queue = VecDeque::from([from]);
    while let Some(island) = queue.pop_front() {
        for (i, ends) in ends.iter().enumerate() {
            let (Some(foot), Some(head)) = *ends else {
                continue;
            };
            let (next, direction) = if foot == island {
                (head, Direction::Up)
            } else if head == island {
                (foot, Direction::Down)
            } else {
                continue;
            };
            if next == from || first.contains_key(&next) {
                continue;
            }
            let hop = first.get(&island).copied().unwrap_or((i, direction));
            if next == to {
                return Some(hop);
            }
            first.insert(next, hop);
            queue.push_back(next);
        }
    }
    None
}

/// The walking island of the navmesh floor at or just around `p`.
pub(crate) fn component_near(mesh: &navmesh::NavMesh, p: [f64; 3]) -> Option<i32> {
    if let Ok(island) = mesh.component_id(p) {
        return Some(island);
    }
    mesh.column_candidates(p, FLOOR_SEARCH_M, FLOOR_SEARCH_M)
        .ok()?
        .into_iter()
        .min_by(|a, b| {
            let d = |q: &[f64; 3]| (q[0] - p[0]).hypot(q[2] - p[2]);
            d(&a.1).total_cmp(&d(&b.1))
        })
        .map(|(island, _)| island)
}

/// The ladder a bot at `here` takes first to reach `goal` on another island,
/// if the links join the two.
pub(crate) fn plan(
    mesh: &navmesh::NavMesh,
    links: &[LadderLink],
    here: [f64; 3],
    goal: [f64; 3],
) -> Option<Hop> {
    if links.is_empty() {
        return None;
    }
    let from = component_near(mesh, here)?;
    let to = component_near(mesh, goal)?;
    let ends: Vec<_> = links
        .iter()
        .map(|l| {
            (
                component_near(mesh, point(l.foot)),
                component_near(mesh, point(l.head)),
            )
        })
        .collect();
    let (i, direction) = first_hop(&ends, from, to)?;
    Some(Hop {
        link: links[i].id,
        direction,
        entry: links[i].entry(direction),
    })
}

/// A bot on a ladder: stepping on, climbing, stepping off.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Climb {
    pub(crate) link: u32,
    pub(crate) direction: Direction,
    path: [[f64; 3]; 4],
    /// When each of the three legs ends.
    ends: [Duration; 3],
    started: Duration,
    /// When the bot last published its position on the ladder.
    pub(crate) published: Option<Duration>,
    user_data: [u8; 3],
}
impl Climb {
    /// The climb of a bot at `from` (by the ladder's entry) over `link`.
    pub(crate) fn plan(
        link: &LadderLink,
        direction: Direction,
        from: [f64; 3],
        now: Duration,
    ) -> Self {
        let path = link.path(direction, from);
        let mut at = now;
        let mut ends = [now; 3];
        for (leg, speed) in [STEP_MPS, CLIMB_MPS, STEP_MPS].into_iter().enumerate() {
            at += Duration::from_secs_f64(length(path[leg], path[leg + 1]) / speed);
            ends[leg] = at;
        }
        Self {
            link: link.id,
            direction,
            path,
            ends,
            started: now,
            published: None,
            user_data: link.user_data,
        }
    }
    pub(crate) fn done(&self, now: Duration) -> bool {
        now >= self.ends[2]
    }
    pub(crate) fn duration(&self) -> Duration {
        self.ends[2].saturating_sub(self.started)
    }
    /// Where the body is at `now`.
    pub(crate) fn position(&self, now: Duration) -> [f64; 3] {
        let mut start = self.started;
        for (leg, end) in self.ends.into_iter().enumerate() {
            if now < end {
                let span = end.saturating_sub(start).as_secs_f64();
                let t = if span > 0. {
                    (now.saturating_sub(start).as_secs_f64() / span).clamp(0., 1.)
                } else {
                    1.
                };
                let (a, b) = (self.path[leg], self.path[leg + 1]);
                return std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
            }
            start = end;
        }
        self.exit()
    }
    /// Where the bot stands when it is off the ladder.
    pub(crate) fn exit(&self) -> [f64; 3] {
        self.path[3]
    }
    /// The Character state published while on the ladder.
    pub(crate) fn state(&self) -> replication::CharacterState {
        replication::CharacterState {
            state: LADDER_STATE,
            stance: 0,
            user_data: self.user_data,
        }
    }
}

fn point(p: replication::CharacterPosition) -> [f64; 3] {
    [p.x.into(), p.y.into(), p.z.into()]
}
fn position(p: [f64; 3]) -> replication::CharacterPosition {
    replication::CharacterPosition {
        x: p[0] as f32,
        y: p[1] as f32,
        z: p[2] as f32,
    }
}
fn length(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}
/// A body off the ground at `at` (on the ladder).
fn hanging(at: [f64; 3]) -> bot_physics::Motion {
    bot_physics::Motion {
        position: at,
        vertical_velocity: 0.,
        slide_velocity: [0.; 2],
        grounded: false,
        blocked: false,
    }
}

impl<W: Write> Engine<W> {
    /// The ladder links of the installed bot population.
    pub(crate) fn bot_ladder_links(&self) -> &[LadderLink] {
        self.bot_registry
            .config
            .as_ref()
            .map_or(&[], |c| c.ladder_links.as_slice())
    }
    /// Put living bot `id` on ladder `hop.link` from where it stands. False
    /// when the link is gone or the bot cannot climb now.
    pub(crate) fn start_bot_climb(&mut self, id: u16, hop: Hop, now: Duration) -> bool {
        let Some(link) = self
            .bot_ladder_links()
            .iter()
            .find(|l| l.id == hop.link)
            .cloned()
        else {
            return false;
        };
        let Some(bot) = self.bot_registry.bots.get_mut(&id) else {
            return false;
        };
        if bot.health == 0 || bot.descent.is_some() || bot.climb.is_some() {
            return false;
        }
        let Some(runtime) = bot.target.runtime.as_mut() else {
            return false;
        };
        let from = runtime.physical_position();
        let climb = Climb::plan(&link, hop.direction, from, now);
        runtime.physics_motion = Some(hanging(from));
        runtime.phase = development_target::BotPhase::Complete;
        runtime.last_update = now;
        bot.target.pending_move = None;
        bot.climb = Some(climb);
        true
    }
    /// Advance bot `id`'s climb, if it is climbing: its position every
    /// [`PUBLISH_INTERVAL`], then its step onto the far floor.
    pub(crate) fn tick_bot_climb(
        &mut self,
        id: u16,
        now: Duration,
        packets: &mut Vec<(u16, Vec<u8>)>,
        receipts: &mut Vec<Value>,
    ) -> Result<(), &'static str> {
        let profile = self.wire_profile;
        let body = self.bot_movement_body();
        let map = self.map_name().to_owned();
        let landing = {
            let Some(climb) = self.bot_registry.bots.get(&id).and_then(|b| b.climb) else {
                return Ok(());
            };
            climb.done(now).then(|| {
                bot_physics::WorldTerrain::new(self.collision_world.as_ref(), &map)
                    .ok()
                    .and_then(|terrain| terrain.start_motion(climb.exit(), body).ok())
            })
        };
        let bot = self
            .bot_registry
            .bots
            .get_mut(&id)
            .ok_or("bot_index_missing")?;
        let Some(mut climb) = bot.climb else {
            return Ok(());
        };
        if bot.health == 0 {
            // Killed on the ladder: the death is the body's own publication.
            bot.climb = None;
            return Ok(());
        }
        let done = landing.is_some();
        if !done
            && climb
                .published
                .is_some_and(|at| now < at + PUBLISH_INTERVAL)
        {
            return Ok(());
        }
        let runtime = bot.target.runtime.as_mut().ok_or("bot_runtime_missing")?;
        let at = climb.position(now);
        runtime.position = position(at);
        runtime.last_update = now;
        let fields = player_tracking::ClientCharacterFields {
            state: Some(if done {
                replication::CharacterState {
                    state: 1,
                    stance: 0,
                    user_data: [0; 3],
                }
            } else {
                climb.state()
            }),
            position: Some(runtime.position),
            ..Default::default()
        };
        let packet = replication::multiplayer::CharacterOwnerDelta {
            sequence: 2,
            timestamp_ms: now.as_millis() as u32,
            player: id,
            fields: &fields,
        }
        .encode_with_profile(profile)?;
        if let Some(motion) = landing {
            // Off the ladder: stand on the far floor and plan on from there.
            runtime.physics_motion = Some(motion.unwrap_or_else(|| hanging(at)));
            bot.climb = None;
            bot.task.ladder_crossed(now);
            bot.stance = 0;
            receipts.push(json!({"op":"bot_ladder_climbed","object_index":id,
                "generation":runtime.generation,"ladder":climb.link,
                "direction":climb.direction.code(),"position":runtime.position,
                "placed":motion.is_some(),"climb_ms":climb.duration().as_millis() as u64}));
        } else {
            runtime.physics_motion = Some(hanging(at));
            climb.published = Some(now);
            bot.climb = Some(climb);
        }
        packets.push((id, packet));
        Ok(())
    }
}
#[cfg(test)]
#[path = "ladders_tests.rs"]
mod tests;

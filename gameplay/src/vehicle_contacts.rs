//! People in the way of a moving vehicle, and what a bot driver does to them.
//!
//! A player's client reports whom its vehicle touches
//! (`events::vehicle_collision`). A bot has no client, so the server finds its
//! contacts itself: [`Engine::people_in_the_way`] lists everyone on foot whose
//! body meets the area the vehicle's outline sweeps, and
//! [`Engine::run_over`] does one of them the damage a player's report would.
//! See docs/vehicle-impact-damage.md, "Vehicles driven by bots".
use crate::{
    actor_collision::{ActorGrid, Bounds},
    bot_crews::Crew,
    seated_death::SeatIdentity,
    vehicle_collision::{ReportKind, closing_speed},
    *,
};
use std::{collections::BTreeMap, sync::OnceLock};

/// A person's body, round and upright.
const BODY_RADIUS_M: f64 = 0.4;
const BODY_HEIGHT_M: f64 = 1.9;
/// A body that shares less height than this with the vehicle only touches it:
/// someone standing on its roof, or under the bridge it is on.
const TOUCH_M: f64 = 0.1;
/// The sweep looks at the outline at least this often. It is well below a
/// body's width, so nobody fits between two looks.
const LOOK_EVERY_M: f64 = 0.2;
/// The most looks one sweep takes, far more than any tick's way needs.
const MAX_LOOKS: usize = 2000;
/// A person just hit is not hit again for this long, by any vehicle.
const HIT_AGAIN_AFTER: Duration = Duration::from_secs(1);

type Outline = [[f64; 2]; 4];

/// A person near the vehicle's path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InTheWay {
    pub character: u16,
    pub teammate: bool,
    /// Where it stands, on the ground plane.
    pub feet: [f64; 2],
    /// How many metres the vehicle's centre goes before the vehicle touches
    /// this person, 0 in contact. The centre of a vehicle that turns on the
    /// spot goes nowhere, so 0 there also means people its corners reach only
    /// later in the turn: ask about the outline as it stands to learn who is
    /// touched now.
    pub ahead_m: f64,
}

/// One person a bot's vehicle is about to hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RunOver {
    pub vehicle: u16,
    pub driver: Crew,
    pub victim: u16,
    pub speed_mps: f32,
}

#[derive(Default)]
pub(crate) struct State {
    /// When each Character was last hit. It follows the Character's index, so
    /// it also covers a life that begins right after the hit.
    hit_at: BTreeMap<u16, Duration>,
    /// During a world tick: where everyone on foot was when a vehicle first
    /// asked. Between ticks every question looks afresh.
    people: Option<OnceLock<People>>,
}

impl State {
    pub(crate) fn begin_tick(&mut self) {
        self.people = Some(OnceLock::new());
    }
    pub(crate) fn end_tick(&mut self) {
        self.people = None;
    }
    fn just_hit(&self, victim: u16, now: Duration) -> bool {
        self.hit_at
            .get(&victim)
            .is_some_and(|at| now.saturating_sub(*at) < HIT_AGAIN_AFTER)
    }
    fn note_hit(&mut self, victim: u16, now: Duration) {
        self.hit_at
            .retain(|_, at| now.saturating_sub(*at) < HIT_AGAIN_AFTER);
        self.hit_at.insert(victim, now);
    }
}

#[derive(Clone, Copy)]
struct Person {
    team: u8,
    feet: [f64; 3],
}

/// Everyone on foot, by Character index and by place.
#[derive(Default)]
struct People {
    persons: BTreeMap<u16, Person>,
    grid: ActorGrid,
}

impl People {
    fn insert(&mut self, character: u16, team: u8, feet: [f64; 3]) {
        let body = bot_physics::Body {
            radius: BODY_RADIUS_M,
            height: BODY_HEIGHT_M,
            ..Default::default()
        };
        // The grid refuses only a position outside any map, where no vehicle
        // is, and more bodies than a world has Characters.
        if self.grid.insert_body(character, feet, body).is_ok() {
            self.persons.insert(character, Person { team, feet });
        }
    }

    /// Those whose body meets the sweep, nearest first. Without a `team`
    /// everyone counts as a teammate.
    fn in_the_way(&self, team: Option<u8>, sweep: &Sweep, floor: f64, top: f64) -> Vec<InTheWay> {
        let mut found: Vec<_> = self
            .grid
            .near(sweep.bounds(floor, top))
            .into_iter()
            .filter_map(|character| {
                let person = self.persons.get(&character)?;
                let feet = person.feet;
                let shared = top.min(feet[1] + BODY_HEIGHT_M) - floor.max(feet[1]);
                if shared.is_nan() || shared <= TOUCH_M {
                    return None;
                }
                Some(InTheWay {
                    character,
                    teammate: team.is_none_or(|team| team == person.team),
                    feet: [feet[0], feet[2]],
                    ahead_m: sweep.reaches([feet[0], feet[2]])?,
                })
            })
            .collect();
        found.sort_by(|a, b| a.ahead_m.total_cmp(&b.ahead_m));
        found
    }
}

/// An outline on its way from one place to another. It goes round the circle
/// that joins the two at a steady turn, as a vehicle does, or straight if it
/// does not turn.
struct Sweep {
    /// Centre and heading at the start, the way to the end, and the turn.
    centre: [f64; 2],
    heading: f64,
    way: [f64; 2],
    turn: f64,
    /// The corners as seen from the centre, at the start and at the end.
    corners: [Outline; 2],
    /// Metres the centre goes.
    travel: f64,
    looks: Vec<Outline>,
}

fn rotate([x, z]: [f64; 2], angle: f64) -> [f64; 2] {
    let (sin, cos) = angle.sin_cos();
    [x * cos - z * sin, x * sin + z * cos]
}

fn middle(points: &[[f64; 2]]) -> [f64; 2] {
    let sum = points
        .iter()
        .fold([0.; 2], |s, p| [s[0] + p[0], s[1] + p[1]]);
    sum.map(|v| v / points.len() as f64)
}

impl Sweep {
    fn new(from: Outline, to: Outline) -> Self {
        use std::f64::consts::{PI, TAU};
        let place = |outline: &Outline| {
            let (front, rear) = (middle(&outline[..2]), middle(&outline[2..]));
            let heading = (front[1] - rear[1]).atan2(front[0] - rear[0]);
            let centre = middle(outline);
            let corners = outline.map(|c| rotate([c[0] - centre[0], c[1] - centre[1]], -heading));
            (centre, heading, corners)
        };
        let (centre, heading, start) = place(&from);
        let (end, last_heading, finish) = place(&to);
        let way = [end[0] - centre[0], end[1] - centre[1]];
        // The shorter way round.
        let turn = (last_heading - heading + PI).rem_euclid(TAU) - PI;
        let straight = way[0].hypot(way[1]);
        let half = turn / 2.;
        let travel = if half.abs() < 1e-9 {
            straight
        } else {
            straight * half / half.sin()
        };
        let mut sweep = Self {
            centre,
            heading,
            way,
            turn,
            corners: [start, finish],
            travel,
            looks: Vec::new(),
        };
        let reach = start
            .iter()
            .chain(&finish)
            .map(|c| c[0].hypot(c[1]))
            .fold(0., f64::max);
        let steps = ((travel + turn.abs() * reach) / LOOK_EVERY_M).ceil() as usize;
        let steps = steps.clamp(1, MAX_LOOKS);
        sweep.looks = (0..=steps)
            .map(|step| sweep.at(step as f64 / steps as f64))
            .collect();
        sweep
    }

    /// The outline after this part of the way, from 0 to 1.
    fn at(&self, part: f64) -> Outline {
        let half = self.turn / 2.;
        let way = if half.abs() < 1e-9 {
            self.way.map(|v| v * part)
        } else {
            // The chord to a point on the circle: shorter, and turned back.
            let share = (half * part).sin() / half.sin();
            rotate(self.way.map(|v| v * share), half * (part - 1.))
        };
        let heading = self.heading + self.turn * part;
        std::array::from_fn(|i| {
            let [start, finish] = [self.corners[0][i], self.corners[1][i]];
            let corner = std::array::from_fn(|k| start[k] + (finish[k] - start[k]) * part);
            let corner = rotate(corner, heading);
            std::array::from_fn(|k| self.centre[k] + way[k] + corner[k])
        })
    }

    fn bounds(&self, floor: f64, top: f64) -> Bounds {
        let corners = self.looks.iter().flatten();
        let (min, max) = corners.fold(
            ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]),
            |(min, max), c| {
                (
                    [min[0].min(c[0]), min[1].min(c[1])],
                    [max[0].max(c[0]), max[1].max(c[1])],
                )
            },
        );
        Bounds {
            min: [min[0], floor, min[1]],
            max: [max[0], top, max[1]],
        }
    }

    /// How far the vehicle goes before it touches a body here, if it does.
    fn reaches(&self, body: [f64; 2]) -> Option<f64> {
        let touches = |outline: &Outline| gap(outline, body) < BODY_RADIUS_M;
        let look = self.looks.iter().position(touches)?;
        if look == 0 {
            return Some(0.);
        }
        let steps = (self.looks.len() - 1) as f64;
        let (mut clear, mut touching) = ((look - 1) as f64 / steps, look as f64 / steps);
        for _ in 0..8 {
            let part = (clear + touching) / 2.;
            if touches(&self.at(part)) {
                touching = part;
            } else {
                clear = part;
            }
        }
        Some(clear * self.travel)
    }
}

/// Metres from a point to an outline, 0 inside it.
pub(crate) fn gap(outline: &Outline, [x, z]: [f64; 2]) -> f64 {
    let (mut left, mut right) = (false, false);
    let mut nearest = f64::INFINITY;
    for i in 0..4 {
        let (a, b) = (outline[i], outline[(i + 1) % 4]);
        let (edge, to) = ([b[0] - a[0], b[1] - a[1]], [x - a[0], z - a[1]]);
        let side = edge[0] * to[1] - edge[1] * to[0];
        left |= side > 0.;
        right |= side < 0.;
        let length = edge[0] * edge[0] + edge[1] * edge[1];
        let along = if length > 0. {
            ((edge[0] * to[0] + edge[1] * to[1]) / length).clamp(0., 1.)
        } else {
            0.
        };
        nearest = nearest.min((to[0] - edge[0] * along).hypot(to[1] - edge[1] * along));
    }
    if left && right { nearest } else { 0. }
}

/// Whether a vehicle can hit this bot: out of any seat, alive or downed, and
/// on the ground. While it hangs under its parachute the server already keeps
/// its body at the landing spot (`bot_parachute`).
fn bot_on_foot(bot: &bot_registry::WorldBot) -> bool {
    !bot.seated() && bot.descent.is_none() && (bot.health > 0 || bot.downed.is_some())
}

/// A run-over decided whole and not yet made.
struct Planned {
    impact: events::Impact,
    reservation: Option<String>,
    generation: u32,
    death: Option<events::BotKilledHuman>,
    assists: Option<firearm_assists::Settlement>,
    receipt: Value,
}

impl<W: Write> Engine<W> {
    /// Everyone on foot whose body (0.4 m round, 1.9 m high) meets the area
    /// swept from `from` to `to`, nearest first. Each outline is front left,
    /// front right, rear right, rear left; `floor` and `height` bound it
    /// upwards. The dead, the seated and bots under a parachute are not in the
    /// way; the downed are.
    ///
    /// The way between the outlines is one steady turn: ask about a road with
    /// several bends, or a long slope, in parts. During a world tick everyone
    /// is where they were at its first question, so whoever gets out of a
    /// vehicle in that tick is seen in the next.
    pub(crate) fn people_in_the_way(
        &self,
        vehicle: u16,
        from: Outline,
        to: Outline,
        floor: f64,
        height: f64,
    ) -> Vec<InTheWay> {
        let sweep = Sweep::new(from, to);
        let find = |people: &People| {
            people.in_the_way(self.vehicle_team(vehicle), &sweep, floor, floor + height)
        };
        match &self.vehicle_contacts.people {
            Some(tick) => find(tick.get_or_init(|| self.people_on_foot())),
            None => find(&self.people_on_foot()),
        }
    }

    fn people_on_foot(&self) -> People {
        let mut people = People::default();
        for actor in self.active.iter().chain(self.peers.values()) {
            if events::on_foot_in_the_world(actor)
                && let Some(sample) = actor.tracking.sample
            {
                let feet = [sample.position.x, sample.position.y, sample.position.z];
                people.insert(actor.reservation.player, actor.team(), feet.map(f64::from));
            }
        }
        for (&index, bot) in &self.bot_registry.bots {
            if bot_on_foot(bot)
                && let Some(runtime) = bot.target.runtime
            {
                people.insert(index, bot.target.squad.team(), runtime.physical_position());
            }
        }
        people
    }

    fn vehicle_team(&self, vehicle: u16) -> Option<u8> {
        let vehicle = self.ground_vehicles.as_ref()?.vehicle(vehicle)?;
        Some(vehicle.team)
    }

    /// Damage by a bot's vehicle, recorded and made. `Ok(false)`: no effect,
    /// because the vehicle is too slow, the victim just got out of it, was hit
    /// already or cannot be hit (gone, seated, under a parachute), the driver
    /// has died or left the wheel, or the match is over. A teammate is refused
    /// whatever friendly fire is. The caller has found the contact
    /// ([`Self::people_in_the_way`]).
    pub(crate) fn run_over(
        &mut self,
        hit: RunOver,
        now: Duration,
        wall: u64,
    ) -> Result<bool, &'static str> {
        if self.vehicle_collision_rules.is_none() {
            return Err("vehicle_collision_rules_missing");
        }
        if !self.match_started || self.match_terminal.is_some() || !self.round_combat_allowed(now) {
            return Ok(false);
        }
        // A contact goes on for many ticks: this comes before any search.
        if self.vehicle_contacts.just_hit(hit.victim, now) {
            return Ok(false);
        }
        let planned = match self.plan_run_over(hit, now) {
            Ok(Some(planned)) => planned,
            Ok(None) => return Ok(false),
            Err("run_over_teammate") => return Err("run_over_teammate"),
            // Something about this one victim cannot be resolved. It is on
            // record, and the world goes on.
            Err(code) => {
                self.record(
                    json!({"op":"bot_run_over_refused","timestamp_ms":now.as_millis() as u64,
                        "vehicle_id":0x0100_0000 | u32::from(hit.vehicle),
                        "driver":hit.driver.bot,"target":hit.victim,"reason":code}),
                    wall,
                )?;
                self.vehicle_contacts.note_hit(hit.victim, now);
                return Ok(false);
            }
        };
        self.record(planned.receipt.clone(), wall)?;
        self.commit_run_over(hit.victim, planned, now)?;
        Ok(true)
    }

    /// The bot at the wheel, if this life still has it.
    fn run_over_driver(&self, hit: &RunOver) -> Option<bot_firearm_kd::Life> {
        let bot = self.bot_registry.bots.get(&hit.driver.bot)?;
        let wheel = self.ground_driver_seat(hit.vehicle)?.seat;
        let SeatIdentity::Ground(seat) = bot.seat?.seat else {
            return None;
        };
        (bot_seats::living(bot) == Ok(hit.driver.generation)
            && seat.vehicle_index == hit.vehicle
            && seat.seat == wheel
            && self.ground_vehicle_is_operational(hit.vehicle))
        .then_some(bot_firearm_kd::Life {
            index: hit.driver.bot,
            generation: hit.driver.generation,
            team: bot.target.squad.team(),
            health: bot.health,
        })
    }

    /// The team and the known velocity of the person a vehicle can hit under
    /// this index. A bot counts as standing still, as in the damage itself.
    fn run_over_victim(&self, victim: u16, now: Duration) -> Option<(u8, Option<[f32; 3]>)> {
        let mut players = self.active.iter().chain(self.peers.values());
        if let Some(player) =
            players.find(|a| a.reservation.player == victim && events::on_foot_in_the_world(a))
        {
            let rules = self.vehicle_collision_rules.as_ref()?;
            let (previous, latest) = player.tracking.client_motion();
            let velocity = rules.estimated_velocity(previous, latest, now.as_millis() as u64);
            return Some((player.team(), velocity));
        }
        let bot = self.bot_registry.bots.get(&victim)?;
        bot_on_foot(bot).then(|| (bot.target.squad.team(), None))
    }

    fn plan_run_over(&self, hit: RunOver, now: Duration) -> Result<Option<Planned>, &'static str> {
        let mut players = self.active.iter().chain(self.peers.values());
        let Some(world) = players.next().map(|actor| actor.reservation.world) else {
            return Ok(None);
        };
        let Some((victim_team, victim_velocity)) = self.run_over_victim(hit.victim, now) else {
            return Ok(None);
        };
        let Some(team) = self.vehicle_team(hit.vehicle) else {
            return Ok(None);
        };
        if victim_team == team {
            return Err("run_over_teammate");
        }
        let Some(driver) = self.run_over_driver(&hit) else {
            return Ok(None);
        };
        if victim_team == driver.team {
            return Err("run_over_teammate");
        }
        // Whoever walks into a standing vehicle is not run over by it.
        if !hit.speed_mps.is_finite() || hit.speed_mps <= 0. {
            return Ok(None);
        }
        // A slow contact goes on for many ticks, and all that follows looks at
        // every character. The damage itself applies the same rule again.
        let vehicle_velocity = self.run_over_velocity(&hit, now);
        let speed = closing_speed(vehicle_velocity, victim_velocity);
        let rules = self.vehicle_collision_rules.as_ref();
        if rules
            .and_then(|rules| rules.raw_damage(ReportKind::CharacterCollision, speed, None))
            .is_none()
        {
            return Ok(None);
        }
        let defender = 0x0380_0000 | u32::from(hit.victim);
        let Some(victim) = events::ImpactVictim::find(self, world, defender, now) else {
            return Ok(None);
        };
        let vehicle_id = 0x0100_0000 | u32::from(hit.vehicle);
        let mut receipt = json!({"op":"bot_run_over","timestamp_ms":now.as_millis() as u64,
            "vehicle_id":vehicle_id,"driver":driver.index,"driver_generation":driver.generation,
            "target_id":defender});
        let Some(mut impact) = events::plan_vehicle_impact(
            self,
            &self.plan_leadership(now)?,
            &events::ImpactSource {
                kind: ReportKind::CharacterCollision,
                vehicle: hit.vehicle,
                vehicle_team: team,
                vehicle_velocity,
                driver: 0x0380_0000 | u32::from(driver.index),
                bot_driver: Some(driver),
                world,
                sequence: 2,
                now,
            },
            &victim,
            &mut receipt,
        )?
        else {
            return Ok(None);
        };
        let (generation, health) = victim.life().ok_or("stale_run_over_target")?;
        let mut reservation = None;
        let mut death = None;
        if let events::ImpactVictim::Human(player) = &victim {
            reservation = Some(player.reservation.id.clone());
            if impact.damage.health_quarter_points == 0 {
                // The one step of the commit that could still fail.
                for removal in player.projectile_replicas.clone().take_all_removals() {
                    removal.encode_with_profile(1, now.as_millis() as u32, player.wire_profile)?;
                }
            }
            if impact.killed {
                death = Some(events::plan_bot_killed_human(self, player, generation)?);
            }
        }
        receipt["target_reservation_id"] = json!(reservation);
        receipt["target_generation"] = json!(generation);
        receipt["health_before_quarter_points"] = json!(health);
        receipt["killed"] = json!(impact.killed);
        receipt["bot_firearm_kd"] = json!(impact.bot_kd.as_ref().map(|kd| kd.audit()));
        let assists = impact
            .assists
            .take()
            .map(|assist| {
                let position = match victim {
                    events::ImpactVictim::Human(player) => {
                        self.frago_character_position(player, frago::Frame::default())
                    }
                    events::ImpactVictim::Bot(bot) => Some(frago::point(bot.position)),
                };
                assist.stage(self, position, &mut receipt)
            })
            .transpose()?;
        Ok(Some(Planned {
            assists,
            impact,
            reservation,
            generation,
            death,
            receipt,
        }))
    }

    /// The speed the bot drives at, along the way its vehicle last moved.
    fn run_over_velocity(&self, hit: &RunOver, now: Duration) -> Option<[f32; 3]> {
        let rules = self.vehicle_collision_rules.as_ref()?;
        let runtime = self.ground_runtime.as_ref()?.get(hit.vehicle)?;
        let (previous, latest) = runtime.driver_motion();
        let way = rules
            .estimated_velocity(previous, latest, now.as_millis() as u64)
            .map(|way| (way, closing_speed(Some(way), None)))
            .filter(|(_, speed)| *speed > 0.);
        // Without two recent positions the way is unknown. Upwards is across
        // any runner's own way, so they count as standing still.
        Some(way.map_or([0., hit.speed_mps, 0.], |(way, speed)| {
            way.map(|v| v / speed * hit.speed_mps)
        }))
    }

    fn commit_run_over(
        &mut self,
        victim: u16,
        planned: Planned,
        now: Duration,
    ) -> Result<(), &'static str> {
        let Planned {
            impact,
            reservation,
            generation,
            death,
            assists,
            receipt: _,
        } = planned;
        if let Some(reservation) = &reservation {
            let player = self
                .active
                .as_mut()
                .filter(|a| a.reservation.id == *reservation)
                .or_else(|| self.peers.get_mut(reservation))
                .ok_or("stale_run_over_target")?;
            player.apply_peer_damage(generation, impact.damage, now)?;
            player.life = impact.life.ok_or("stale_run_over_target")?;
            self.broadcast_character_packets(impact.packets);
        } else {
            self.commit_planned_bot_damage(
                victim,
                generation,
                impact.damage,
                impact.bot_downed,
                now,
            )?;
            self.broadcast_bot_state_packet(victim, impact.packets.shared().clone());
        }
        if let Some(kd) = impact.bot_kd {
            kd.install(self)?;
        }
        if let Some(notice) = impact.notice {
            notice.commit(self);
        }
        let mut rows = death
            .map(|plan| plan.install(self))
            .transpose()?
            .unwrap_or_default();
        if let Some(assists) = assists {
            rows.extend(assists.commit(self)?);
        }
        // After the notice, in the same queue.
        for row in rows {
            if let Some(player) = self
                .active
                .iter_mut()
                .chain(self.peers.values_mut())
                .find(|player| player.reservation.id == row.reservation_id)
            {
                let row = protocol::decode_hex(&row.payload_hex);
                player.queue_round(match_flow::Publication::Application(row));
            }
        }
        self.prune_firearm_assist_victims(now);
        self.vehicle_contacts.note_hit(victim, now);
        Ok(())
    }
}

#[cfg(test)]
#[path = "vehicle_contacts_tests.rs"]
mod tests;

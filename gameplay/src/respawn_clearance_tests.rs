//! Whoever is where a vehicle appears, the vehicle appears and the world goes
//! on: an error here fails the whole world tick, and the vehicle, still due,
//! fails every later one. Synthetic shapes and places. Each way a vehicle
//! arrives runs [`every_arrival_succeeds`] from beside its own fixture.
use super::*;
use crate::{
    bot_incapacitation::BotDowned, development_target::BotPhase, replication::CharacterPosition,
};

/// The synthetic vehicle and a character this far from its middle overlap by
/// 0.05 m, which a push resolves. At the middle there is no room for one.
const EDGE: f32 = 1.45;
const BOT: u16 = 40;
const GENERATION: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Life {
    Alive,
    Downed,
    Dead,
    /// Admitted, never spawned.
    Waiting,
}

fn rules() -> incapacitation::Rules {
    incapacitation::Rules {
        schema_version: 1,
        incapacitated_damage_threshold_hp: 83.,
        incapacitated_duration_seconds: 300.,
        excluded_character_states: vec![],
        provenance: None,
    }
}

fn downed(now: Duration) -> incapacitation::Downed {
    rules().admit(40., 1, 0., now).unwrap().unwrap()
}

/// Items, a kit and incapacitation rules, so a character can be crushed.
fn arm(engine: &mut Engine<Vec<u8>>) -> replication::CharacterLoadout {
    let source = crate::human_kill_reward_tests::fixture();
    let armed = source.active.as_ref().unwrap();
    engine.item_catalog = crate::human_kill_reward_tests::vehicle_grenade_items_with_cover(100.);
    engine.incapacitation_rules = Some(rules());
    for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
        actor.spawned_loadout.clone_from(&armed.spawned_loadout);
        actor.current_inventory_handle = armed.current_inventory_handle;
    }
    armed.spawned_loadout.clone().unwrap()
}

fn add_bot(engine: &mut Engine<Vec<u8>>, life: Life, at: CharacterPosition, now: Duration) {
    let loadout = arm(engine);
    let mut source = crate::bot_registry::identity_tests::populated_engine("Synthetic Blocker");
    let (_, mut bot) = source.bot_registry.bots.pop_first().unwrap();
    bot.target.object_index = BOT;
    bot.target.position = at;
    bot.target.loadout = loadout;
    let runtime = bot.target.runtime.as_mut().unwrap();
    runtime.generation = GENERATION;
    runtime.position = at;
    runtime.physics_motion.as_mut().unwrap().position = [at.x, at.y, at.z].map(f64::from);
    if life != Life::Alive {
        let motion = runtime.physics_motion.take();
        runtime.phase = BotPhase::Dead;
        bot.health = 0;
        bot.damage.health_quarter_points = 0;
        if life == Life::Downed {
            bot.damage.conditions = 2;
            bot.downed = Some(BotDowned::new(downed(now), now, motion, &None));
        }
    }
    engine.bot_registry.bots.insert(BOT, bot);
}

fn bot_now(engine: &Engine<Vec<u8>>) -> (Life, f32) {
    let bot = &engine.bot_registry.bots[&BOT];
    let life = match (bot.health, bot.downed) {
        (0, None) => Life::Dead,
        (0, Some(_)) => Life::Downed,
        _ => Life::Alive,
    };
    (
        life,
        bot.target.runtime.unwrap().physical_position()[0] as f32,
    )
}

pub(crate) fn place_human(
    engine: &mut Engine<Vec<u8>>,
    life: Life,
    in_world: bool,
    at: CharacterPosition,
    now: Duration,
) {
    arm(engine);
    let actor = engine.active.as_mut().unwrap();
    actor.life = match life {
        Life::Alive => CharacterLife::Alive {
            generation: GENERATION,
            health_quarter_points: 400,
        },
        Life::Downed => CharacterLife::Incapacitated {
            generation: GENERATION,
            downed: downed(now),
        },
        Life::Dead => CharacterLife::AwaitingRespawn {
            generation: GENERATION,
        },
        Life::Waiting => CharacterLife::AwaitingFirstSpawn,
    };
    actor.ready_for_updates = in_world;
    actor
        .tracking
        .server_position(at, player_tracking::PositionOrigin::ServerSpawn, 0);
}

pub(crate) fn human_now(engine: &Engine<Vec<u8>>) -> (Life, f32) {
    let actor = engine.active.as_ref().unwrap();
    let life = match actor.life {
        CharacterLife::Alive { .. } => Life::Alive,
        CharacterLife::Incapacitated { .. } => Life::Downed,
        CharacterLife::AwaitingRespawn { .. } => Life::Dead,
        CharacterLife::AwaitingFirstSpawn => Life::Waiting,
    };
    (life, actor.tracking.sample.unwrap().position.x)
}

/// A vehicle about to appear at `place`; `active` is a player of the match.
pub(crate) struct Arrival {
    pub engine: Engine<Vec<u8>>,
    pub place: CharacterPosition,
    pub now: Duration,
}

/// Puts one character of every kind where the vehicle `prepare` sets up is due
/// and lets it `arrive`, which must succeed and put the vehicle in service.
pub(crate) fn every_arrival_succeeds(
    prepare: impl Fn() -> Arrival,
    arrive: impl Fn(&mut Engine<Vec<u8>>) -> Result<(), &'static str>,
) {
    let mut failures = Vec::new();
    for x in [EDGE, 0.] {
        // Pushed clear where there is room, crushed where there is none.
        let expected = |life: Life, in_world: bool, at: f32, after: (Life, f32)| match life {
            Life::Alive | Life::Downed if !in_world => after == (life, at),
            Life::Alive | Life::Downed if x == EDGE => after.0 == life && after.1 > at + 0.04,
            Life::Alive | Life::Downed => after.0 == Life::Dead,
            Life::Dead | Life::Waiting => after == (life, at),
        };
        for life in [Life::Alive, Life::Downed, Life::Dead] {
            let mut arrival = prepare();
            let at = CharacterPosition {
                x: arrival.place.x + x,
                ..arrival.place
            };
            add_bot(&mut arrival.engine, life, at, arrival.now);
            let result = arrive(&mut arrival.engine);
            let after = bot_now(&arrival.engine);
            if result.is_err() || !expected(life, true, at.x, after) {
                failures.push(format!("bot {life:?} at {x}: {result:?} {after:?}"));
            }
        }
        for (life, in_world) in [
            (Life::Alive, true),
            (Life::Downed, true),
            (Life::Dead, true),
            // The client is on its deploy screen or loading.
            (Life::Alive, false),
            (Life::Downed, false),
            (Life::Dead, false),
            (Life::Waiting, false),
        ] {
            let mut arrival = prepare();
            let at = CharacterPosition {
                x: arrival.place.x + x,
                ..arrival.place
            };
            place_human(&mut arrival.engine, life, in_world, at, arrival.now);
            let result = arrive(&mut arrival.engine);
            let after = human_now(&arrival.engine);
            if result.is_err() || !expected(life, in_world, at.x, after) {
                failures.push(format!(
                    "human {life:?} (in world: {in_world}) at {x}: {result:?} {after:?}"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// A medic brings a pushed bot back where the push left it, not where it went
/// down, which is inside the vehicle now.
pub(crate) fn a_pushed_downed_bot_revives_clear_of_the_vehicle(
    mut arrival: Arrival,
    arrive: impl Fn(&mut Engine<Vec<u8>>) -> Result<(), &'static str>,
) {
    let at = CharacterPosition {
        x: arrival.place.x + EDGE,
        ..arrival.place
    };
    let engine = &mut arrival.engine;
    add_bot(engine, Life::Downed, at, arrival.now);
    arrive(engine).unwrap();
    let (life, pushed) = bot_now(engine);
    assert_eq!(life, Life::Downed);
    let bot = &engine.bot_registry.bots[&BOT];
    assert!(matches!(bot.target.runtime.unwrap().phase, BotPhase::Dead));
    let damage = replication::CharacterDamage {
        health_quarter_points: 200,
        conditions: 0,
        ..bot.damage
    };
    engine
        .commit_bot_revive(BOT, GENERATION, damage, arrival.now)
        .unwrap();
    assert_eq!(bot_now(engine), (Life::Alive, pushed));
    assert!(pushed > at.x + 0.04);
}

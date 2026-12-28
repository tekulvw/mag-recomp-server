//! SYNTHETIC bot shots: who is credited, with which weapon, and what a hit
//! changes.
use crate::{
    bot_firearms::Policy,
    bot_seats::tests::{at, fixture, life, position, records, stand, turret},
    bot_shots::BotShot,
    bullet_hit::NetMessageHit,
    death_notifications::Weapon,
    hospital_turrets::QualifiedPrimary,
    human_kill_reward_tests::{self, bot_firearm_items, native_hit},
    replication::{CharacterDamage, InventoryItem},
    retail_combat::{RetailBulletProfile, hospital_primary_tests::combat_catalog},
    *,
};

/// The rifle and the turret primary of the synthetic catalogs.
const RIFLE: u16 = 2;
const TURRET: u16 = 4;

fn turret_primary() -> RetailBulletProfile {
    let qualified = QualifiedPrimary {
        item_id: TURRET,
        equipped: InventoryItem {
            inventory_update_id: 3,
            gear_slot: 0,
            ammo_pool: 0,
            ammo_count: 9,
            reloading: false,
        },
        definition_version: 3,
    };
    let hit = NetMessageHit::decode(&native_hit(0x0380_0000, 1)).unwrap();
    RetailBulletProfile::from_hospital_primary(&combat_catalog(), qualified, &hit).unwrap()
}

/// The bot of [`fixture`] and its player, now an enemy of the bot 5 m ahead of
/// it. Both carry the synthetic rifle and armour.
pub(crate) fn armed() -> (Engine<Vec<u8>>, u16, u16) {
    let (mut engine, bot) = fixture(2);
    let mut armed = human_kill_reward_tests::fixture().active.take().unwrap();
    engine.item_catalog = bot_firearm_items();
    for bot in engine.bot_registry.bots.values_mut() {
        bot.target.loadout = armed.equipped_loadout().unwrap();
    }
    let enemies = engine.spawn_catalog.as_ref().unwrap().for_squad(0).unwrap();
    let actor = engine.active.as_mut().unwrap();
    actor.squad_catalog = std::sync::Arc::new(enemies);
    actor.life = armed.life;
    actor.spawned_loadout = armed.spawned_loadout.take();
    actor.current_inventory_handle = armed.current_inventory_handle;
    actor.observed_primary = armed.observed_primary;
    let origin = player_tracking::PositionOrigin::ServerSpawn;
    actor
        .tracking
        .server_position(position([15., 0., 25.]), origin, 2);
    let player = actor.reservation.player;
    (engine, bot, player)
}

fn lethal(attacker: u16) -> CharacterDamage {
    CharacterDamage {
        health_quarter_points: 0,
        last_attacker: 0x0380_0000 | u32::from(attacker),
        ..bot_registry::initial_damage()
    }
}

/// The attacker and weapon a kill of `victim` by `bot` is credited to.
fn credited(
    engine: &Engine<Vec<u8>>,
    bot: u16,
    victim: u16,
    weapon: Weapon,
) -> Option<(Value, Value)> {
    let world = engine.active.as_ref().unwrap().reservation.world;
    engine
        .plan_weapon_death(world, bot, victim, weapon, 0, lethal(bot))
        .unwrap()
        .map(|plan| {
            let audit = plan.audit();
            (audit["attacker"].clone(), audit["weapon_item"].clone())
        })
}

#[test]
fn a_seated_bot_gunner_is_credited_with_the_turret() {
    let (mut engine, bot, player) = armed();
    let rifle = Weapon::Firearm(RIFLE);
    let gun = Weapon::MountedPrimary(turret_primary());
    let with = |item: u16| Some((json!(bot), json!(item)));
    assert_eq!(credited(&engine, bot, player, rifle), with(RIFLE));
    assert_eq!(credited(&engine, bot, player, gun), None);

    engine.seat_bot(bot, 5, 0, "test", at(1000), 1).unwrap();
    assert_eq!(credited(&engine, bot, player, gun), with(TURRET));
    assert_eq!(credited(&engine, bot, player, rifle), None);

    // In a passenger seat, or at a gun it was not granted, it fires nothing.
    engine.seat_bot(bot, 5, 1, "test", at(1100), 1).unwrap();
    assert_eq!(credited(&engine, bot, player, gun), None);
    assert_eq!(credited(&engine, bot, player, rifle), None);
    engine.seat_bot(bot, 5, 0, "test", at(1200), 1).unwrap();
    let turrets = &mut engine.bunker_world.as_mut().unwrap().hospital_turrets;
    turrets.get_mut(&5).unwrap().revoke();
    assert!(!turret(&engine, 5).has_grant());
    assert_eq!(credited(&engine, bot, player, gun), None);
    assert_eq!(credited(&engine, bot, player, rifle), None);

    engine.unseat_bot(bot, "test", at(1300), 1).unwrap();
    assert_eq!(credited(&engine, bot, player, rifle), with(RIFLE));
    assert_eq!(credited(&engine, bot, player, gun), None);
}

/// What a hit changes: the victim, the shooter's kills and the victim's
/// deaths, and what waits for the player's client.
fn outcome(engine: &Engine<Vec<u8>>, bot: u16) -> impl PartialEq + std::fmt::Debug + use<> {
    let actor = engine.active.as_ref().unwrap();
    let bots = &engine.bot_registry.bots;
    (
        format!("{:?} {:?}", actor.life, actor.reward_statistics),
        bots.values()
            .map(|bot| (bot.health, bot.firearm_kd))
            .collect::<Vec<_>>(),
        (bots[&bot].firearm.magazine, bots[&bot].yaw),
        (
            actor.pending_shared.len(),
            actor.pending_notifications.len(),
        ),
    )
}

#[test]
fn a_gunners_hit_changes_nothing_until_it_is_committed() {
    for on_a_bot in [false, true] {
        let (mut engine, bot, player) = armed();
        let world = engine.active.as_ref().unwrap().reservation.world;
        // The one who will be at the gun, as it stands before it sits down.
        let shooter = |engine: &Engine<Vec<u8>>| {
            let actors = engine.bot_shot_actors(world, at(1000)).unwrap();
            actors.into_iter().find(|actor| actor.life.id == bot)
        };
        let gunner = shooter(&engine).unwrap();
        engine.seat_bot(bot, 5, 0, "test", at(1000), 1).unwrap();
        // Nobody can shoot it there.
        assert!(shooter(&engine).is_none());

        let mut actors = engine.bot_shot_actors(world, at(1000)).unwrap();
        let victim = if on_a_bot { bot + 1 } else { player };
        let target = actors
            .iter()
            .find(|actor| actor.life.id == victim)
            .unwrap()
            .clone();
        let before = outcome(&engine, bot);
        let written = engine.writer.len();
        let (mut receipt, mut more) = (json!({}), Vec::new());
        let shot = BotShot {
            shooter: gunner,
            weapon: Weapon::MountedPrimary(turret_primary()),
            target,
            location: 0,
            amount: 40.,
            resolved: Some(lethal(bot)),
        };
        let planned = engine
            .plan_bot_shot(world, shot, &mut receipt, &mut more, at(1000))
            .unwrap();
        planned.check_before_record(&engine).unwrap();
        assert_eq!(outcome(&engine, bot), before);
        assert_eq!(engine.writer.len(), written);
        assert_eq!(receipt["bot_firearm_kd"][0]["object_index"], json!(bot));
        let death = &more.last().unwrap()["notification"];
        assert_eq!(death["weapon_item"], json!(TURRET));
        assert_eq!(death["defender"], json!(victim));

        let mut messages = Vec::new();
        let packet = engine
            .commit_bot_shot(planned, &mut actors, &mut messages, at(1000))
            .unwrap();
        assert!(packet.is_some());
        let now = actors.iter().find(|actor| actor.life.id == victim);
        assert_eq!(now.unwrap().health, 0);
        let bots = &engine.bot_registry.bots;
        assert_eq!(bots[&bot].firearm_kd.kills, 1);
        let actor = engine.active.as_ref().unwrap();
        assert_eq!(actor.life.is_alive(), on_a_bot);
        // The player's death row, and the notice to the squads of both.
        assert_eq!(messages.is_empty(), on_a_bot);
        assert_eq!(actor.pending_notifications.len(), 1);
        if on_a_bot {
            assert_eq!(
                (bots[&victim].health, bots[&victim].firearm_kd.deaths),
                (0, 1)
            );
        }
        // It keeps the gun.
        assert!(turret(&engine, 5).bot_grant(bot, life(&engine, bot)));
    }
}

/// Plans a lethal hit of `bot` on `victim` with the turret's primary.
fn lethal_turret_hit(
    engine: &Engine<Vec<u8>>,
    bot: u16,
    victim: u16,
    location: u8,
) -> Result<(bot_shots::PlannedBotShot, Vec<Value>), &'static str> {
    let world = engine.active.as_ref().unwrap().reservation.world;
    let actors = engine.bot_shot_actors(world, at(1000)).unwrap();
    let target = actors.iter().find(|actor| actor.life.id == victim);
    let target = target.unwrap().clone();
    let shooter = bot_firearms::Actor {
        life: bot_firearms::Life {
            id: bot,
            generation: life(engine, bot),
            reservation: None,
        },
        team: engine.bot_registry.bots[&bot].target.squad.team(),
        health: engine.bot_registry.bots[&bot].health,
        ..target.clone()
    };
    let shot = BotShot {
        shooter,
        weapon: Weapon::MountedPrimary(turret_primary()),
        target,
        location,
        amount: 40.,
        resolved: Some(lethal(bot)),
    };
    let (mut receipt, mut more) = (json!({}), Vec::new());
    engine
        .plan_bot_shot(world, shot, &mut receipt, &mut more, at(1000))
        .map(|planned| (planned, more))
}

#[test]
fn a_turret_shot_without_the_turret_is_refused() {
    let (mut engine, bot, player) = armed();
    let refused = |engine: &Engine<Vec<u8>>| lethal_turret_hit(engine, bot, player, 0).err();
    let reason = Some("bot_shot_requires_a_turret_grant");
    assert_eq!(refused(&engine), reason, "on foot");
    engine.seat_bot(bot, 5, 1, "test", at(1000), 1).unwrap();
    assert_eq!(refused(&engine), reason, "in a passenger seat");
    engine.seat_bot(bot, 5, 0, "test", at(1100), 1).unwrap();
    assert_eq!(refused(&engine), None);
}

#[test]
fn the_death_notice_names_the_hit_location_of_the_shot() {
    let (mut engine, bot, player) = armed();
    engine.seat_bot(bot, 5, 0, "test", at(1000), 1).unwrap();
    for location in [0, 3] {
        let (_, more) = lethal_turret_hit(&engine, bot, player, location).unwrap();
        let notice = &more.last().unwrap()["notification"];
        assert_eq!(notice["hit_location"], json!(location), "{notice}");
    }
}

#[test]
fn a_gunners_hit_can_down_a_bot() {
    let (engine, bot, _) = armed();
    let rules = incapacitation_tests::rules();
    let mut engine = engine.with_incapacitation_rules(rules).unwrap();
    engine.seat_bot(bot, 5, 0, "test", at(1000), 1).unwrap();
    let world = engine.active.as_ref().unwrap().reservation.world;
    let mut actors = engine.bot_shot_actors(world, at(1000)).unwrap();
    let (planned, more) = lethal_turret_hit(&engine, bot, bot + 1, 0).unwrap();
    assert!(engine.bot_registry.bots[&(bot + 1)].downed.is_none());
    engine
        .commit_bot_shot(planned, &mut actors, &mut Vec::new(), at(1000))
        .unwrap();
    let victim = &engine.bot_registry.bots[&(bot + 1)];
    assert!(victim.downed.is_some());
    assert_eq!((victim.health, victim.damage.conditions & 2), (0, 2));
    // Downed is a kill, with its notice.
    assert_eq!(engine.bot_registry.bots[&bot].firearm_kd.kills, 1);
    assert_eq!(
        more.last().unwrap()["notification"]["weapon_item"],
        json!(TURRET)
    );
}

#[test]
fn a_rifle_hit_whose_records_fail_hurts_nobody() {
    // The rifle fires on the second tick, and kills.
    let ready = || {
        let (mut engine, bot, _) = armed();
        stand(&mut engine, bot, [15., 0., 20.]);
        engine.bot_registry.config.as_mut().unwrap().firearms = Policy {
            reaction_ms: 1,
            turn_degrees_per_second: 720.,
            aim_tolerance_degrees: 15.,
            accuracy_per_mille: 1000,
            far_accuracy_per_mille: 1000,
            acquisition_fov_degrees: 360.,
            ..Default::default()
        };
        engine.active.as_mut().unwrap().life = CharacterLife::Alive {
            generation: 4,
            health_quarter_points: 4,
        };
        engine.tick_bot_firearms(at(1000), 1).unwrap();
        assert!(records(&engine, "bot_firearm_shot").is_empty());
        (engine, bot)
    };
    let (mut engine, _) = ready();
    let before = engine.writer.len();
    engine.tick_bot_firearms(at(1050), 1).unwrap();
    let lines: Vec<_> = engine.writer[before..]
        .split_inclusive(|byte| *byte == b'\n')
        .map(<[u8]>::len)
        .collect();
    let ops: Vec<_> = String::from_utf8_lossy(&engine.writer[before..])
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["op"].clone())
        .collect();
    assert_eq!(
        ops,
        [
            "bot_firearm_shot",
            "bot_firearm_lifecycle_planned",
            "bot_firearm_death_planned",
        ]
    );
    assert!(!engine.active.as_ref().unwrap().life.is_alive());

    for recorded in 0..lines.len() {
        let (mut engine, bot) = ready();
        let before = outcome(&engine, bot);
        engine.max_log = engine.written + lines[..recorded].iter().sum::<usize>() as u64;
        let failed = engine.tick_bot_firearms(at(1050), 1);
        assert_eq!(failed.err(), Some("log_limit_reached"));
        assert_eq!(outcome(&engine, bot), before, "{recorded}");
    }
}

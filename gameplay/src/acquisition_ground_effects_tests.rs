//! Vehicle Update consumers through the same transaction used by the world tick.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

fn destruction_scene(wall: bool) -> collision::CollisionWorld {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "mag-destruction-{}-{}.json",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut instances = vec![json!({
        "id":"invented-floor", "vertices_xyz":[[950.,2.,980.],[1120.,2.,980.],[950.,2.,1080.],[1120.,2.,1080.]],
        "triangles":[[0,1,2],[1,2,3]]
    })];
    if wall {
        instances.push(json!({
            "id":"invented-blocking-wall", "vertices_xyz":[[1001.5,2.,995.],[1001.5,9.,995.],
                [1001.5,2.,1005.],[1001.5,9.,1005.]],"triangles":[[0,1,2],[1,2,3]]
        }));
    }
    std::fs::write(
        &path,
        json!({
            "format":"mag_collision_world", "schema_version":1, "coordinate_space":"world",
            "metadata":{"map_name":"synthetic_arena","build":"synthetic","provenance":["synthetic"],
                "unknowns":[],"coverage":"provisional"},
            "instances":instances,
        })
        .to_string(),
    )
    .unwrap();
    let world = collision::CollisionWorld::load(&path, Default::default()).unwrap();
    std::fs::remove_file(path).unwrap();
    world
}

fn destruction_fixture(wall: bool) -> Engine<Vec<u8>> {
    destruction_fixture_with_bot_origin(wall, false)
}

fn destruction_fixture_with_bot_origin(wall: bool, detached: bool) -> Engine<Vec<u8>> {
    destruction_fixture_by(wall, detached.then_some(1))
}

/// Destroyed by the plant of a bot of this team, else by the other player.
fn destruction_fixture_by(wall: bool, planter: Option<u8>) -> Engine<Vec<u8>> {
    let mut engine = before_destruction_update(wall, planter);
    engine
        .tick_acquisition_objectives(Duration::from_millis(3300), 3)
        .unwrap();
    assert_eq!(
        engine
            .ground_runtime
            .as_ref()
            .unwrap()
            .get(4)
            .unwrap()
            .state,
        3
    );
    assert!(
        engine
            .ground_runtime
            .as_ref()
            .unwrap()
            .get(4)
            .unwrap()
            .health_quarter_points
            > 0
    );
    engine
}

fn before_destruction_update(wall: bool, planter: Option<u8>) -> Engine<Vec<u8>> {
    let mut engine = occupied_escort(wall);
    let key = engine.ground_runtime.as_ref().unwrap().get(4).unwrap().key;
    if let Some(team) = planter {
        let source = crate::objective_control::BotPlantSource {
            player: 1,
            allocation: 23,
            life: 1,
            team,
            world: 1,
            round: engine.round_number,
        };
        let runtime = engine.ground_runtime.as_mut().unwrap();
        runtime
            .apply_blast_with_bot_origin(key, 135., u32::MAX, Some(source))
            .unwrap();
    } else {
        ground_hit(&mut engine, 3300).unwrap();
    }

    engine
}

fn occupied_escort(wall: bool) -> Engine<Vec<u8>> {
    let mut engine =
        ground_firearm_fixture(135., false).with_collision_world(destruction_scene(wall));
    let sha = engine
        .spawn_catalog
        .as_ref()
        .unwrap()
        .source_sha256()
        .unwrap();
    let rules = character_damage_rules::Rules::from_json(&json!({
        "schema_version":1,"application_id":20231,"map_name":"synthetic_arena","game_type":1,
        "friendly_fire_multiplier":0.5,"provenance":{"spawn_catalog_sha256":sha,"source":"synthetic"}
    }).to_string()).unwrap();
    engine = engine.with_character_damage_rules(rules).unwrap();
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let key = runtime.get(4).unwrap().key;
    runtime
        .configure(
            key,
            ground::Capabilities {
                destruction: Some(ground::Destruction {
                    damage: 70.,
                    full_radius: 8.,
                    half_radius: 4.,
                }),
                ..Default::default()
            },
        )
        .unwrap();
    let shooter = engine.active.as_mut().unwrap();
    let occupant = engine.peers.get_mut("synthetic-reservation-0000").unwrap();
    occupant.ground_seat = Some(ground_seats::PassengerSeat {
        vehicle_index: 4,
        seat: 0,
    });
    for actor in [occupant, &mut *shooter] {
        actor.reservation.character.account_id = Some(format!(
            "invented-ground-actor-{}",
            actor.reservation.player
        ));
        actor
            .reservation
            .character
            .loadouts
            .as_mut()
            .unwrap()
            .inventories[0][12] = Some(3);
        actor.current_inventory_handle = Some(replication::InventoryHandle {
            update_id: 1,
            inventory_index: 0,
        });
        actor.spawned_loadout = actor.reservation.character.replication_loadout(
            &engine.item_catalog,
            0,
            actor.wire_profile,
        );
    }
    shooter.tracking.server_position(
        replication::CharacterPosition {
            x: 1003.,
            y: 3.,
            z: 1000.,
        },
        player_tracking::PositionOrigin::ServerExit,
        3300,
    );
    engine
}

#[test]
fn a_burning_vehicle_reaches_a_client_on_its_deploy_screen() {
    let mut engine = destruction_fixture(false);
    let profile = engine.wire_profile;
    let batches = engine.ground_vehicles.as_ref().unwrap().batch_count();
    super::super::super::reserve_faction(&mut engine, 2, 0);
    let away = engine.active.as_mut().unwrap();
    assert_eq!(away.reservation.player, 2);
    away.initial_objects.get_or_insert_default();
    away.ground_vehicle_batch = batches;
    away.ready_for_updates = false;
    away.pending_shared.clear();
    let ground_updates = |engine: &Engine<Vec<u8>>| {
        let queue = &engine.active.as_ref().unwrap().pending_shared;
        queue
            .iter()
            .filter(|wire| {
                replication::ObjectUpdate::decode_with_profile(wire, profile)
                    .is_ok_and(|update| update.header.object_type_mask == 1 << 1)
            })
            .count()
    };

    // It burns: only noted, however many ticks that takes.
    for ms in [3350, 3400, 3450] {
        engine
            .tick_acquisition_objectives(Duration::from_millis(ms), 4)
            .unwrap();
    }
    let vehicle = |engine: &Engine<Vec<u8>>| {
        engine
            .ground_runtime
            .as_ref()
            .unwrap()
            .get(4)
            .unwrap()
            .state
    };
    assert_eq!(vehicle(&engine), 3);
    assert_eq!(ground_updates(&engine), 0);
    assert_eq!(
        engine.active.as_ref().unwrap().missed_ground_damage,
        [4].into()
    );

    // It is destroyed: that waits in the queue.
    engine
        .tick_acquisition_objectives(Duration::from_millis(7300), 4)
        .unwrap();
    assert_eq!(vehicle(&engine), 4);
    assert!(ground_updates(&engine) > 0);
}

#[test]
fn acquisition_ground_effects_critical_death_kills_occupant_and_recapture_restores_same_vehicle() {
    let mut engine = destruction_fixture(false);
    let key = engine.ground_runtime.as_ref().unwrap().get(4).unwrap().key;
    engine
        .tick_acquisition_objectives(Duration::from_millis(7300), 4)
        .unwrap();
    let ground = engine.ground_runtime.as_ref().unwrap().get(4).unwrap();
    assert_eq!(ground.key, key);
    assert_eq!(ground.state, 4);
    assert_eq!(ground.body, ground::Body::Inactive);
    let occupant = &engine.peers["synthetic-reservation-0000"];
    assert!(!occupant.life.is_alive());
    assert!(occupant.ground_seat.is_none());
    // The vehicle's death publishes the occupant leaving its seat.
    let terminal = crate::seated_death::tests::terminal_for(
        occupant.pending_shared.iter().map(Vec::as_slice),
        occupant.reservation.player,
        engine.wire_profile,
    );
    crate::seated_death::tests::assert_seated_exit(&terminal);
    assert_eq!(occupant.last_damage.last_attacker, 0x0380_0001);
    let world = engine.objective_world.as_ref().unwrap();
    assert_eq!(
        world.state(FIRST_CAPTURE),
        Some(ObjectiveState::Deactivated)
    );
    assert_eq!(
        world.state(FIRST_CAPTURE + 1),
        Some(ObjectiveState::Inactive)
    );
    let record = engine
        .writer
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .find(|row| row["op"] == "acquisition_objective_tick" && row["timestamp_ms"] == 7300)
        .unwrap();
    let effects = record["effects"].as_array().unwrap();
    let ordered = [
        "KillOccupants",
        "DestructionExplosion",
        "RequestFspDeactivation",
        "RemovePhysics",
    ]
    .map(|phase| {
        effects
            .iter()
            .position(|row| {
                row["effect"]
                    .as_str()
                    .is_some_and(|effect| effect.starts_with(phase))
            })
            .unwrap()
    });
    assert!(ordered.windows(2).all(|pair| pair[0] < pair[1]));
    let victim_hp = engine
        .active
        .as_ref()
        .unwrap()
        .life
        .damage_health()
        .unwrap()
        .1;
    assert!(
        victim_hp > 0 && victim_hp < 400,
        "unoccluded on-foot player should take radial damage"
    );

    engine
        .tick_acquisition_objectives(Duration::from_millis(28_000), 5)
        .unwrap();
    assert_eq!(
        engine
            .ground_runtime
            .as_ref()
            .unwrap()
            .get(4)
            .unwrap()
            .state,
        4
    );
    let shooter = engine.active.take().unwrap();
    engine.peers.insert(shooter.reservation.id.clone(), shooter);
    engine.active = engine.peers.remove("synthetic-reservation-0000");
    let actor = engine.active.as_mut().unwrap();
    actor.life = CharacterLife::Alive {
        generation: 2,
        health_quarter_points: 400,
    };
    actor.tracking.server_position(
        replication::CharacterPosition {
            x: 100.,
            y: 3.,
            z: 100.,
        },
        player_tracking::PositionOrigin::ServerExit,
        28_100,
    );
    let request = protocol::ObjectiveInteraction {
        kind: protocol::ObjectiveInteractionKind::Activate,
        target_object_id: 0x0c80_0000 | u32::from(FIRST_CAPTURE),
        actor_index: 0,
        trigger_index: 0,
    };
    assert!(
        !dispatch(&mut engine, &request.encode(), 28_100)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        engine
            .objective_world
            .as_ref()
            .unwrap()
            .state(FIRST_CAPTURE),
        Some(ObjectiveState::Activating)
    );
    engine
        .tick_acquisition_objectives(Duration::from_millis(31_100), 6)
        .unwrap();
    engine.tick_acquisition_ground_registration(6).unwrap();
    let restored = engine.ground_runtime.as_ref().unwrap().get(4).unwrap();
    assert_eq!(restored.key, key);
    assert_eq!(restored.health_quarter_points, 600);
    assert!(engine.ground_vehicle_is_operational(4));
}

#[test]
fn acquisition_ground_effects_blocked_blast_and_failed_record_preserve_authority() {
    let mut engine = destruction_fixture(true);
    let ground = engine.ground_runtime.clone();
    engine.max_log = engine.written;
    assert_eq!(
        engine
            .tick_acquisition_objectives(Duration::from_millis(7300), 4)
            .err(),
        Some("log_limit_reached")
    );
    assert_eq!(engine.ground_runtime, ground);
    assert!(engine.peers["synthetic-reservation-0000"].life.is_alive());
    assert_eq!(
        engine
            .acquisition_gameplay
            .as_ref()
            .unwrap()
            .last_ground_update,
        Some(Duration::from_millis(3300))
    );

    let mut engine = destruction_fixture(true);
    engine
        .tick_acquisition_objectives(Duration::from_millis(7300), 4)
        .unwrap();
    assert!(!engine.peers["synthetic-reservation-0000"].life.is_alive());
    assert_eq!(
        engine
            .active
            .as_ref()
            .unwrap()
            .life
            .damage_health()
            .unwrap()
            .1,
        400
    );
}

#[test]
fn acquisition_ground_effects_delivery_inert_timer_advances_without_objective_changes() {
    let mut engine = delivery::delivery_fixture();
    delivery::position(&mut engine, 1000., 1040.);
    engine
        .tick_acquisition_objectives(Duration::from_millis(3400), 3)
        .unwrap();
    engine
        .tick_acquisition_objectives(Duration::from_millis(7400), 4)
        .unwrap();
    let v = engine.ground_runtime.as_ref().unwrap().get(4).unwrap();
    assert_eq!(v.state, 8);
    assert_eq!(v.inert_seconds, 8.);
    engine
        .tick_acquisition_objectives(Duration::from_millis(15400), 5)
        .unwrap();
    let v = engine.ground_runtime.as_ref().unwrap().get(4).unwrap();
    assert_eq!(v.state, 7);
    assert_eq!(v.body, ground::Body::Inactive);
}

fn second_escort_in_blast(engine: &mut Engine<Vec<u8>>) -> ground::Key {
    // Use the second existing synthetic Escort allocation and its own source
    // spawn identity. Place it within the first vehicle's inner blast radius.
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let second = runtime.get(5).unwrap();
    let second_key = second.key;
    let respawn = ground::QualifiedRespawn {
        spawn_point_index: second.source_spawn_point_index,
        spawn_point_token: second.source_spawn_point_token,
        active: true,
        pose: ground::Pose {
            position: replication::CharacterPosition {
                x: 997.,
                y: 3.,
                z: 1000.,
            },
            rotation: second.pose.rotation,
        },
    };
    runtime
        .respawn_existing(second_key, respawn, false)
        .unwrap();
    runtime.update(second_key, 0., 0).unwrap();

    second_key
}

#[test]
fn detached_bot_origin_reaches_ground_critical_occupant_blast_and_fsp() {
    let mut engine = destruction_fixture_with_bot_origin(false, true);
    let before = engine.ground_runtime.as_ref().unwrap().get(4).unwrap();
    // First 100 ms critical tick reduces 15 HP by 0.45 before projection.
    assert_eq!(before.health_quarter_points, 58);
    let origin = before.bot_plant_source.unwrap();
    assert_eq!(origin.team, 1);

    let second_key = second_escort_in_blast(&mut engine);
    engine
        .tick_acquisition_objectives(Duration::from_millis(7300), 4)
        .unwrap();
    let ground = engine.ground_runtime.as_ref().unwrap().get(4).unwrap();
    assert_eq!(ground.state, 4);
    assert_eq!(ground.bot_plant_source, Some(origin));
    assert_eq!(ground.damage_wire().last_attacker, u32::MAX);
    let second = engine.ground_runtime.as_ref().unwrap().get(5).unwrap();
    assert_eq!(second.key, second_key);
    let second_hp = second.health_quarter_points;
    assert_eq!(second.bot_plant_source, Some(origin));
    assert_eq!(second.damage_wire().last_attacker, u32::MAX);
    let occupant = &engine.peers["synthetic-reservation-0000"];
    assert!(!occupant.life.is_alive());
    assert_eq!(occupant.last_damage.last_attacker, u32::MAX);
    let nearby = engine.active.as_ref().unwrap();
    assert!(nearby.life.damage_health().unwrap().1 < 400);
    assert_eq!(nearby.last_damage.last_attacker, u32::MAX);
    let record = engine
        .writer
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .find(|row| row["op"] == "acquisition_objective_tick" && row["timestamp_ms"] == 7300)
        .unwrap();
    let effects = record["effects"].as_array().unwrap();
    let chained: Vec<_> = effects
        .iter()
        .filter(|row| {
            row["op"] == "acquisition_destruction_ground_blast"
                && row["target"] == second_key.object_id()
        })
        .collect();
    // This legacy destruction collector emits one dose for each overlapping
    // represented root. Each root observes the same model-origin falloff.
    assert_eq!(chained.len(), 2, "{chained:?}");
    assert_ne!(chained[0]["root"], chained[1]["root"]);
    assert!(chained.iter().all(|row| row["hp"] == 43.75));
    assert_eq!(second_hp, 250); // 150 HP minus two positive 43.75 HP root doses.
    assert!(effects.iter().any(|row| {
        row["op"] == "acquisition_ground_forced_fsp_source"
            && row["source_team"] == 1
            && row["attacker"] == u32::MAX
    }));
}

#[test]
fn detached_ground_damage_origin_survives_repair_and_changes_only_on_applied_damage() {
    let mut engine = ground_firearm_fixture(0., false);
    let source = crate::objective_control::BotPlantSource {
        player: 1,
        allocation: 23,
        life: 1,
        team: 1,
        world: 1,
        round: engine.round_number,
    };
    let ground = engine.ground_runtime.as_mut().unwrap();
    let key = ground.get(4).unwrap().key;
    ground
        .apply_blast_with_bot_origin(key, 50., u32::MAX, Some(source))
        .unwrap();
    assert_eq!(ground.get(4).unwrap().bot_plant_source, Some(source));
    ground.heal_percent(key, 2.).unwrap();
    assert_eq!(ground.get(4).unwrap().bot_plant_source, Some(source));
    assert!(
        ground
            .apply_explosion_damage(key, 0., 0x0380_0001)
            .unwrap()
            .is_empty()
    );
    assert_eq!(ground.get(4).unwrap().bot_plant_source, Some(source));
    ground.apply_explosion_damage(key, 1., 0x0380_0001).unwrap();
    assert_eq!(ground.get(4).unwrap().bot_plant_source, None);
    assert_eq!(
        ground.get(4).unwrap().damage_wire().last_attacker,
        0x0380_0001
    );
}

/// SYNTHETIC: a bot in `seat` since before the Escort of the fixture caught fire.
fn aboard_since_before(engine: &mut Engine<Vec<u8>>, seat: u8, shown: Option<u8>) -> u16 {
    crate::ground_turrets::tests::opt_in(engine, 4);
    let mut whole = ground_firearm_fixture(135., false);
    crate::ground_turrets::tests::opt_in(&mut whole, 4);
    let mut burning = std::mem::replace(&mut engine.ground_runtime, whole.ground_runtime).unwrap();
    let bot = crate::bot_ground_seats::tests::board(engine, 4, seat, shown, 3250);
    let used = engine.ground_runtime.take().unwrap();
    burning.install_turret(4, used.get(4).unwrap().turret.clone().unwrap());
    engine.ground_runtime = Some(burning);
    dress(engine, bot);
    bot
}

/// Dress `bot` as the fixture's people are, so that it can be hurt.
fn dress(engine: &mut Engine<Vec<u8>>, bot: u16) {
    let worn = engine.peers["synthetic-reservation-0000"]
        .spawned_loadout
        .clone();
    let bot = engine.bot_registry.bots.get_mut(&bot).unwrap();
    bot.target.loadout = worn.unwrap();
}

/// A player drives, one bot is at the gun, and the Escort burns out.
#[test]
fn a_destroyed_escort_kills_the_bots_and_players_aboard_once_each() {
    use crate::bot_ground_seats::tests::Sight;
    let mut engine = destruction_fixture(true);
    let gunner = aboard_since_before(&mut engine, 1, None);
    engine
        .tick_acquisition_objectives(Duration::from_millis(7300), 4)
        .unwrap();
    let vehicle = engine.ground_runtime.as_ref().unwrap().get(4).unwrap();
    assert_eq!(vehicle.state, 4);
    assert!(!vehicle.turret.as_ref().unwrap().has_grant());
    let player = &engine.peers["synthetic-reservation-0000"];
    assert!(!player.life.is_alive() && player.ground_seat.is_none());
    let bot = &engine.bot_registry.bots[&gunner];
    assert_eq!((bot.health, bot.seat), (0, None));
    assert_eq!(bot.damage.last_attacker, 0x0380_0001);
    assert_eq!(
        engine
            .ground_occupants(4, crate::character_seats::Count::Everyone)
            .count(),
        0
    );
    // Whoever burnt it is credited once for each of the two.
    let killer = engine.active.as_ref().unwrap();
    let kills: Vec<_> = killer.reward_statistics.values().collect();
    assert!(kills.contains(&&2), "{:?}", killer.reward_statistics);
    assert!(
        kills.iter().all(|count| **count <= 2),
        "{:?}",
        killer.reward_statistics
    );
    // Everyone is shown both dead outside, and the gun and wheel free.
    let sight = Sight::of(&engine);
    for reader in [0, 1] {
        assert_eq!(
            (sight.seat(reader, 0), sight.seat(reader, gunner)),
            (None, None)
        );
        assert_eq!(
            sight.wheel_and_gun(reader, 4),
            (Some(0x105), Some(u16::MAX))
        );
        for body in [0, gunner] {
            assert!((sight.place(reader, body).x - 1000.).abs() < 8.);
        }
    }
}

#[test]
fn a_destroyed_escort_with_only_a_bot_at_the_wheel_kills_it() {
    use crate::bot_ground_seats::tests::Sight;
    let mut engine = destruction_fixture(true);
    engine
        .peers
        .get_mut("synthetic-reservation-0000")
        .unwrap()
        .ground_seat = None;
    let driver = aboard_since_before(&mut engine, 0, Some(3));
    engine
        .tick_acquisition_objectives(Duration::from_millis(7300), 4)
        .unwrap();
    let bot = &engine.bot_registry.bots[&driver];
    assert_eq!((bot.health, bot.seat), (0, None));
    assert!(engine.bot_driver(4).is_none());
    assert!(engine.peers["synthetic-reservation-0000"].life.is_alive());
    let sight = Sight::of(&engine);
    assert_eq!(sight.seat(0, driver), None);
    assert_eq!(sight.wheel_and_gun(0, 4).0, Some(0x105));
}

/// SYNTHETIC: a whole Escort with bots at the wheel and the gun, on a floor that
/// 2.12 command abilities can hit, and a leader of either side to call them.
fn crew_under_212_abilities(
    change: impl Fn(&mut crate::active_ability_effects::EffectRules),
) -> (Engine<Vec<u8>>, [u16; 2]) {
    let mut engine = destruction_fixture(false);
    let occupant = engine.peers.get_mut("synthetic-reservation-0000").unwrap();
    occupant.ground_seat = None;
    // Not the burning one.
    engine.ground_runtime = ground_firearm_fixture(135., false).ground_runtime;
    let ground = engine.ground_runtime.as_mut().unwrap();
    let key = ground.get(4).unwrap().key;
    let blast = ground::Destruction {
        damage: 70.,
        full_radius: 8.,
        half_radius: 4.,
    };
    let abilities = ground::Capabilities {
        destruction: Some(blast),
        ..Default::default()
    };
    ground.configure(key, abilities).unwrap();
    crate::ground_turrets::tests::opt_in(&mut engine, 4);
    let mut board = |seat, shown| {
        let bot = crate::bot_ground_seats::tests::board(&mut engine, 4, seat, shown, 3350);
        dress(&mut engine, bot);
        bot
    };
    let (driver, gunner) = (board(0, Some(3)), board(1, None));
    let mut floor: Value = json!({
        "format":"mag_collision_world", "schema_version":1, "coordinate_space":"world",
        "metadata":{"map_name":"synthetic_arena","build":"synthetic","provenance":["synthetic"],
            "unknowns":[],"coverage":"provisional"}
    });
    floor["instances"] = json!([{
        "id":"invented-floor",
        "vertices_xyz":[[950.,2.,950.],[1120.,2.,950.],[950.,2.,1080.],[1120.,2.,1080.]],
        "triangles":[[0,1,2],[1,2,3]], "material_index":255,
        "collision":{"filter_info":9,"ray_child_filter_info":0,"convex_radius":0.,
            "provenance":"synthetic","child_filter_policy":"uniform"}
    }]);
    let floor = floor.to_string();
    let floor = collision::CollisionWorld::from_bytes(floor.as_bytes(), Default::default());
    engine.collision_world = Some(floor.unwrap());
    let runtime = engine.acquisition_gameplay.as_mut().unwrap();
    let setup = std::sync::Arc::get_mut(&mut runtime.setup).unwrap();
    let rows = &mut setup.filter_rows;
    rows[6] |= (1 << 6) | (1 << 21) | (1 << 22);
    rows[19] |= 1 | (1 << 9);
    rows[24] |= 1 | (1 << 9);
    let mut setup = crate::active_ability_v212_tests::setup();
    setup.map_name = engine.map_name().to_owned();
    setup.effects.iter_mut().for_each(|row| change(&mut row.3));
    engine.active_abilities = Some(std::sync::Arc::new(setup).runtime().unwrap());
    (engine, [driver, gunner])
}

/// Every update from `from` on until the ability is over; the last one's time.
fn until_over(
    engine: &mut Engine<Vec<u8>>,
    ability: crate::active_abilities::Ability,
    from: u64,
) -> u64 {
    let mut now = from;
    while engine.command_effect_active_for_test(ability) {
        now += 50;
        assert!(now < from + 30_000);
        engine
            .tick_acquisition_objectives(Duration::from_millis(now), 4)
            .unwrap();
    }
    now
}

#[test]
fn a_212_mortar_barrage_destroys_an_escort_with_its_bot_crew() {
    mortar_barrage(false);
}

#[test]
fn handover_mortar_barrage_cannot_pay_for_the_hull_or_crew() {
    mortar_barrage(true);
}

fn mortar_barrage(reused: bool) {
    use crate::{
        active_abilities::Ability, active_ability_effects::EffectRules,
        bot_ground_seats::tests::Sight,
    };
    let (mut engine, crew) = crew_under_212_abilities(|rules| {
        if let EffectRules::MortarBarrage(rules) = rules {
            (rules.damage, rules.inner_radius, rules.outer_radius) = (900., 6., 9.);
        }
    });
    enable_vehicle_rewards(&mut engine);
    let caller = engine.active.as_ref().unwrap().reservation.player;
    engine.active.as_mut().unwrap().tracking.server_position(
        replication::CharacterPosition {
            x: 1050.,
            y: 3.,
            z: 1050.,
        },
        player_tracking::PositionOrigin::ServerExit,
        3350,
    );
    let at = Duration::from_millis(3400);
    engine
        .arm_command_for_test(caller, Ability::MortarBarrage, [1000., 2., 1000.], at)
        .unwrap();
    if reused {
        engine.active.as_mut().unwrap().allocation_sequence += 1;
    }
    let ended = until_over(&mut engine, Ability::MortarBarrage, 3400);
    for now in (ended + 50..ended + 10_000).step_by(50) {
        let now = Duration::from_millis(now);
        engine.tick_acquisition_objectives(now, 4).unwrap();
    }
    let log = String::from_utf8_lossy(&engine.writer).into_owned();
    assert!(!log.contains("active_ability_effect_failed"), "{log}");
    let vehicle = engine.ground_runtime.as_ref().unwrap().get(4).unwrap();
    assert_eq!(vehicle.state, 4);
    assert!(!vehicle.turret.as_ref().unwrap().has_grant());
    let actor = engine.active.as_ref().unwrap();
    let rewards = engine.pending_reward_batch();
    assert_eq!(
        rewards
            .iter()
            .filter(|r| r.kind == progression::RewardKind::EnemyVehicleDestroyed)
            .count(),
        usize::from(!reused)
    );
    if reused {
        assert!(rewards.is_empty());
        for stat in [10, 14, 18] {
            assert!(!actor.reward_statistics.contains_key(&stat));
        }
    }
    let attacker = if reused {
        u32::MAX
    } else {
        0x0380_0000 | u32::from(caller)
    };
    for bot in crew {
        let bot = &engine.bot_registry.bots[&bot];
        assert_eq!((bot.health, bot.seat), (0, None));
        assert_eq!(bot.damage.last_attacker, attacker);
    }
    assert!(engine.bot_driver(4).is_none());
    let sight = Sight::of(&engine);
    for bot in crew {
        assert_eq!(sight.seat(caller, bot), None);
    }
    assert_eq!(
        sight.wheel_and_gun(caller, 4),
        (Some(0x105), Some(u16::MAX))
    );
}

/// They are seen in their seats, and no longer once they are dead there.
#[test]
fn a_212_recon_uav_marks_the_bot_crew_of_a_vehicle_until_it_dies() {
    use crate::{active_abilities::Ability, active_ability_effects::EffectRules};
    let (mut engine, crew) = crew_under_212_abilities(|rules| {
        if let EffectRules::ReconUav(rules) = rules {
            (rules.radius, rules.duration_ms, rules.detection_seconds) = (40., 3_000, 20.);
        }
    });
    let bots = &engine.bot_registry.bots;
    let theirs = bots[&crew[0]].target.squad.team();
    // Of the other side than the crew.
    let caller = engine.active.iter().chain(engine.peers.values());
    let caller = caller.filter(|actor| actor.team() != theirs);
    let caller = caller.map(|actor| actor.reservation.player).next().unwrap();
    let at = Duration::from_millis(3400);
    engine
        .arm_command_for_test(caller, Ability::ReconUav, [1000., 2., 1000.], at)
        .unwrap();
    let ended = until_over(&mut engine, Ability::ReconUav, 3400);
    let marked = |engine: &Engine<Vec<u8>>| {
        let marked = engine.active_abilities.as_ref().unwrap().marked_for_test();
        crew.map(|bot| marked.contains(&bot))
    };
    assert_eq!(marked(&engine), [true, true]);
    let generation = engine.bot_registry.bots[&crew[1]].target.runtime.unwrap();
    let dead = replication::CharacterDamage {
        health_quarter_points: 0,
        ..bot_registry::initial_damage()
    };
    let now = Duration::from_millis(ended + 50);
    engine
        .apply_bot_damage(crew[1], generation.generation, dead, now)
        .unwrap();
    engine.tick_acquisition_objectives(now, 4).unwrap();
    assert_eq!(marked(&engine), [true, false]);
}

/// The burning Escort explodes 3 m from another one with a bot in it: as with
/// a player there, the vehicle takes the blast and the bot does not.
#[test]
fn an_explosion_passes_over_a_bot_seated_in_another_vehicle() {
    let mut engine = destruction_fixture_with_bot_origin(false, true);
    second_escort_in_blast(&mut engine);
    let whole = engine
        .ground_runtime
        .as_ref()
        .unwrap()
        .get(5)
        .unwrap()
        .health_quarter_points;
    let bot = crate::bot_ground_seats::tests::board(&mut engine, 5, 2, None, 3350);
    dress(&mut engine, bot);
    let healthy = engine.bot_registry.bots[&bot].health;
    engine
        .tick_acquisition_objectives(Duration::from_millis(7300), 4)
        .unwrap();
    let second = engine.ground_runtime.as_ref().unwrap().get(5).unwrap();
    assert!(!second.is_dead() && second.health_quarter_points < whole);
    let bot = &engine.bot_registry.bots[&bot];
    assert!(bot.seat.is_some());
    assert_eq!(bot.health, healthy);
}

/// Where damage among teammates is switched off, whoever is aboard outlives a
/// vehicle that a teammate destroys. They get out, also where no place is free,
/// and the world goes on.
#[test]
fn whoever_outlives_a_destroyed_vehicle_gets_out_of_it() {
    for (walled_in, at_the_edge) in [(false, false), (true, false), (true, true)] {
        let mut engine = destruction_fixture_by(false, Some(0));
        let sha = engine.spawn_catalog.as_ref().unwrap().source_sha256();
        let rules = json!({"schema_version":1,"application_id":20231,
            "map_name":"synthetic_arena","game_type":1,"friendly_fire_multiplier":0.,
            "provenance":{"spawn_catalog_sha256":sha,"source":"synthetic"}});
        let rules = character_damage_rules::Rules::from_json(&rules.to_string()).unwrap();
        engine.character_damage_rules = Some(rules);
        let runtime = engine.ground_runtime.as_ref().unwrap();
        let vehicle = runtime.get(4).unwrap().clone();
        // Bots may stand at the doors.
        engine.bot_registry.ground_seats_used = true;
        if walled_in {
            engine.collision_world = Some(lidded_scene());
        }
        if at_the_edge {
            let mut pose = vehicle.pose;
            pose.position.x = 0.1;
            let runtime = engine.ground_runtime.as_mut().unwrap();
            runtime.force_pose(vehicle.key, pose).unwrap();
        }
        let place = engine.current_ground_vehicle(4).unwrap().position;
        let who = "synthetic-reservation-0000";
        for step in 0..3 {
            engine
                .tick_acquisition_objectives(Duration::from_millis(7300 + 50 * step), 4)
                .unwrap();
        }
        assert_ne!(
            engine
                .ground_runtime
                .as_ref()
                .unwrap()
                .get(4)
                .unwrap()
                .state,
            3
        );
        let rider = &engine.peers[who];
        assert!(rider.life.is_alive(), "{walled_in} {at_the_edge}");
        assert!(rider.ground_seat.is_none());
        let stands = rider.tracking.sample.unwrap().position;
        stands.validate().unwrap();
        assert!((stands.x - place.x).hypot(stands.z - place.z) < 20.);
    }
}

/// The floor with two lids over it, under which nobody can stand.
fn lidded_scene() -> collision::CollisionWorld {
    let sheet = |id: &str, y: f64| {
        json!({"id":id,"vertices_xyz":[[0.,y,980.],[1120.,y,980.],[0.,y,1080.],[1120.,y,1080.]],
            "triangles":[[0,1,2],[1,2,3]]})
    };
    collision::CollisionWorld::from_bytes(
        json!({
            "format":"mag_collision_world", "schema_version":1, "coordinate_space":"world",
            "metadata":{"map_name":"synthetic_arena","build":"synthetic",
                "provenance":["synthetic"],"unknowns":[],"coverage":"provisional"},
            "instances":[sheet("floor", 2.), sheet("lid", 2.6), sheet("lid-above", 4.2)],
        })
        .to_string()
        .as_bytes(),
        Default::default(),
    )
    .unwrap()
}

/// A client may say at any time that it is not ready. Its living character is
/// killed with the vehicle it sits in like any other, and the world goes on.
#[test]
fn a_dying_vehicle_kills_an_occupant_who_reports_not_ready() {
    let mut engine = destruction_fixture(false);
    let occupant = "synthetic-reservation-0000";
    peer_reports_ready(&mut engine, occupant, false, 7250);
    engine
        .tick_acquisition_objectives(Duration::from_millis(7300), 4)
        .unwrap();
    let occupant = &engine.peers[occupant];
    assert!(!occupant.life.is_alive());
    assert!(occupant.ground_seat.is_none());
}

#[test]
fn a_dying_vehicles_blast_hurts_a_player_who_reports_not_ready() {
    let mut engine = destruction_fixture(false);
    report_ready(&mut engine, false, 7250);
    engine
        .tick_acquisition_objectives(Duration::from_millis(7300), 4)
        .unwrap();
    let life = engine.active.as_ref().unwrap().life;
    assert!(life.damage_health().unwrap().1 < 400);
}

fn enable_vehicle_rewards(engine: &mut Engine<Vec<u8>>) {
    engine.v212 = Some(crate::protocol_v212::live::Dialect::new(
        crate::protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        crate::protocol_v212::live::LiveConfig::default()
            .with_vehicles(Some("ground"), None, None)
            .unwrap(),
    ));
    let actor = engine.active.as_mut().unwrap();
    crate::vehicle_rewards::enable(actor, 1);
}

#[test]
fn vehicle_destroyed_xp_credits_critical_once_and_is_separate_from_occupants() {
    for occupied in [false, true] {
        let mut engine = before_destruction_update(false, None);
        enable_vehicle_rewards(&mut engine);
        if !occupied {
            engine.peers.clear();
        }
        assert!(engine.pending_reward_batch().is_empty());
        for ms in [3300, 7300, 7350] {
            engine
                .tick_acquisition_objectives(Duration::from_millis(ms), 4)
                .unwrap();
            let rewards = engine.pending_reward_batch();
            let vehicle: Vec<_> = rewards
                .iter()
                .filter(|r| r.kind == progression::RewardKind::EnemyVehicleDestroyed)
                .collect();
            assert_eq!(vehicle.len(), 1, "{rewards:?}");
            assert_eq!((vehicle[0].player_id, vehicle[0].units), (1, 1));
            assert_eq!(
                rewards
                    .iter()
                    .filter(|r| r.kind == progression::RewardKind::EnemyKilled)
                    .count(),
                usize::from(occupied && ms >= 7300)
            );
        }
    }
}

#[test]
fn vehicle_destroyed_xp_requires_the_original_admitted_enemy_and_record() {
    for scenario in ["legacy", "disabled", "reused", "failed record", "bot"] {
        let mut engine = before_destruction_update(false, (scenario == "bot").then_some(1));
        enable_vehicle_rewards(&mut engine);
        match scenario {
            "legacy" => engine.v212 = None,
            "disabled" => {
                engine
                    .active
                    .as_mut()
                    .unwrap()
                    .reservation
                    .character
                    .vehicle_destroyed_rewards_enabled = None
            }
            "reused" => engine.retire_vehicle_attacker(1),
            "failed record" => engine.max_log = engine.written,
            _ => (),
        }
        let result = engine.tick_acquisition_objectives(Duration::from_millis(3300), 4);
        assert_eq!(
            result.err(),
            (scenario == "failed record").then_some("log_limit_reached")
        );
        assert!(
            !engine
                .pending_reward_batch()
                .iter()
                .any(|r| r.kind == progression::RewardKind::EnemyVehicleDestroyed),
            "{scenario}"
        );
    }
}

#[test]
fn vehicle_destroyed_xp_ack_publishes_one_native_stat_and_match_xp() {
    let mut engine = before_destruction_update(false, None);
    enable_vehicle_rewards(&mut engine);
    engine.peers.clear();
    engine
        .tick_acquisition_objectives(Duration::from_millis(7300), 4)
        .unwrap();
    let award = engine.pending_reward_batch().remove(0);
    let response = crate::extended_objective_reward_tests::ack(&mut engine, &award);
    assert!(response.ok, "{:?}", response.error);
    // CharacterStats for player 1: match XP, destroyed hulls, raw XP, live.
    assert!(
        response
            .messages
            .iter()
            .any(|m| protocol::decode_hex(&m.payload_hex)
                == [2, 21, 0, 1, 3, 2, 40, 22, 1, 3, 40, 0]),
        "{:?}",
        response
            .messages
            .iter()
            .map(|m| &m.payload_hex)
            .collect::<Vec<_>>()
    );
    let duplicate = crate::extended_objective_reward_tests::ack(&mut engine, &award);
    assert!(duplicate.ok && duplicate.messages.is_empty());
    let actor = engine.active.as_ref().unwrap();
    assert_eq!(actor.reward_statistics.get(&18), Some(&1));
    assert_eq!(actor.match_experience, 40);
}

fn add_bystander_and_replace_shooter(
    engine: &mut Engine<Vec<u8>>,
    replacement_team: Option<u8>,
) -> String {
    // A separate, wounded bystander is inside the radius. The driver dies
    // through the seat callback even when the radius excludes their seat.
    let id = crate::manual_ground_repair_domination_tests::add_peer(engine, 2, 0, 1);
    let nearby = engine.peers.get_mut(&id).unwrap();
    let shooter = engine.active.as_ref().unwrap();
    nearby.tracking = shooter.tracking.clone();
    nearby.spawned_loadout = shooter.spawned_loadout.clone();
    nearby.current_inventory_handle = shooter.current_inventory_handle;
    nearby.life = CharacterLife::Alive {
        generation: 1,
        health_quarter_points: 4,
    };
    if let Some(team) = replacement_team {
        let old = engine.active.take().unwrap();
        let mut candidate = old.reservation;
        candidate.id = "synthetic-replacement".into();
        candidate.account = 44;
        candidate.character.faction = 1 - team;
        candidate.character.character_id = Some(44);
        candidate.character.account_id = Some(candidate.id.clone());
        engine.install_reserved(
            crate::admission::PreparedAdmission {
                candidate,
                modifiers: old.modifiers,
                squad_catalog: engine
                    .spawn_catalog
                    .as_ref()
                    .unwrap()
                    .for_squad(16 * u16::from(team))
                    .unwrap(),
                shared_spawn: 0,
                round_number: engine.round_number,
            },
            Duration::from_millis(3500),
        );
        let newcomer = engine.active.as_mut().unwrap();
        ready(newcomer);
        newcomer.claimed = old.claimed;
        assert_eq!(newcomer.team(), team);
    }
    id
}

fn check_burnout(replacement_team: Option<u8>) {
    let mut engine = before_destruction_update(false, None);
    enable_vehicle_rewards(&mut engine);
    engine
        .tick_acquisition_objectives(Duration::from_millis(3300), 3)
        .unwrap();
    let original = engine.pending_reward_batch();
    assert_eq!(original.len(), 1);
    assert_eq!(
        original[0].kind,
        progression::RewardKind::EnemyVehicleDestroyed
    );

    let id = add_bystander_and_replace_shooter(&mut engine, replacement_team);
    engine
        .tick_acquisition_objectives(Duration::from_millis(7300), 4)
        .unwrap();
    assert_crew_and_bystander(&engine, &id, replacement_team.is_some());
    if replacement_team.is_some() {
        assert_eq!(engine.pending_reward_batch(), original);
    }
}

fn assert_crew_and_bystander(engine: &Engine<Vec<u8>>, id: &str, retired: bool) {
    let actor = engine.active.as_ref().unwrap();
    let expected = if retired { u32::MAX } else { 0x0380_0001 };
    assert_eq!(
        actor.reward_statistics.get(&10).copied().unwrap_or(0),
        if retired { 0 } else { 2 }
    );
    assert_eq!(actor.reward_statistics.get(&14), None);
    for victim in [
        &engine.peers[id],
        &engine.peers["synthetic-reservation-0000"],
    ] {
        assert!(!victim.life.is_alive());
        assert_eq!(victim.last_damage.last_attacker, expected);
        assert_eq!(victim.reward_statistics.get(&12), Some(&1));
        assert_eq!(victim.reward_statistics.get(&13), None);
        assert!(
            victim
                .pending_notifications
                .iter()
                .any(|notice| matches!(notice,
                    match_flow::Publication::Application(wire) if wire.starts_with(&[1, 255])
                        && wire[2..4] == (expected as u16).to_be_bytes()
                        && wire[4..6] == victim.reservation.player.to_be_bytes()
                ))
        );
    }
    if !retired {
        assert_eq!(
            engine
                .pending_reward_batch()
                .iter()
                .filter(|r| r.kind == progression::RewardKind::EnemyKilled && r.player_id == 1)
                .count(),
            2
        );
    }
}

#[test]
fn vehicle_burnout_does_not_pay_a_new_enemy_in_the_slot() {
    check_burnout(Some(1));
}

#[test]
fn vehicle_burnout_does_not_charge_a_new_teammate_with_friendly_kills() {
    check_burnout(Some(0));
}

#[test]
fn vehicle_burnout_still_credits_the_present_attacker() {
    check_burnout(None);
}

#[test]
fn vehicle_burnout_cannot_restore_a_retired_attacker_on_another_vehicle() {
    let mut engine = destruction_fixture(false);
    enable_vehicle_rewards(&mut engine);
    let key = second_escort_in_blast(&mut engine);
    engine
        .ground_runtime
        .as_mut()
        .unwrap()
        .apply_explosion_damage(key, 1., 0x0380_0001)
        .unwrap();
    engine.retire_vehicle_attacker(1);
    engine
        .tick_acquisition_objectives(Duration::from_millis(7300), 4)
        .unwrap();
    let ground = engine.ground_runtime.as_mut().unwrap();
    let other = ground.get(5).unwrap();
    assert!(other.health_hp() < 149.);
    assert!(other.attacker_retired);
    assert_eq!(other.last_attacker, u32::MAX);
    // A real hit, even from the reused slot, establishes fresh attribution.
    ground.apply_explosion_damage(key, 1., 0x0380_0001).unwrap();
    assert!(!ground.get(5).unwrap().attacker_retired);
    assert_eq!(ground.get(5).unwrap().last_attacker, 0x0380_0001);
}

#[test]
fn handover_charge_destroys_escort_without_transferring_hull_or_either_kill() {
    for replacement in [None, Some(0), Some(1)] {
        let mut engine = occupied_escort(false);
        enable_vehicle_rewards(&mut engine);
        crate::acquisition_structural::connected_tests::arm_near_escort(&mut engine);
        let id = add_bystander_and_replace_shooter(&mut engine, replacement);
        for ms in [3530, 3580, 7300] {
            engine
                .tick_acquisition_objectives(Duration::from_millis(ms), 4)
                .unwrap();
        }
        let vehicle = engine.ground_runtime.as_ref().unwrap().get(4).unwrap();
        assert_eq!(vehicle.state, 4);
        assert_eq!(
            vehicle.last_attacker,
            if replacement.is_some() {
                u32::MAX
            } else {
                0x0380_0001
            }
        );
        assert_crew_and_bystander(&engine, &id, replacement.is_some());
        let rewards = engine.pending_reward_batch();
        if replacement.is_some() {
            assert!(rewards.is_empty());
        } else {
            assert_eq!(
                rewards
                    .iter()
                    .filter(|r| r.kind == progression::RewardKind::EnemyVehicleDestroyed)
                    .count(),
                1
            );
        }
    }
}

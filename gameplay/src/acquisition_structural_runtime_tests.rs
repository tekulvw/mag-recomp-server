use super::*;
use crate::{
    CharacterLife, Direction, Transport,
    acquisition_gameplay_engine::{StructuralInput, objective_actors},
    events::EventInput,
    protocol::{ObjectiveInteraction, ObjectiveInteractionKind, encode_hex},
    replication::CharacterPosition,
};

const INDEX: u16 = 120;
const TARGET: u32 = 0x0c80_0078;

fn clock(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

fn tick(engine: &mut Engine<Vec<u8>>, now: u64) -> Result<Vec<OutboundMessage>, &'static str> {
    engine.tick_acquisition_objectives(clock(now), 1)
}

fn state(engine: &Engine<Vec<u8>>) -> ObjectiveState {
    engine
        .objective_world
        .as_ref()
        .unwrap()
        .state(INDEX)
        .unwrap()
}

fn sequences(engine: &Engine<Vec<u8>>) -> Vec<ObjectiveSequenceDelta> {
    engine
        .acquisition_gameplay
        .as_ref()
        .unwrap()
        .current_structural_sequences()
}

fn start_arm(engine: &mut Engine<Vec<u8>>) {
    let active = engine.active.as_ref().unwrap();
    let actor = objective_actors(engine)[&active.reservation.player];
    let request = ObjectiveInteraction {
        kind: ObjectiveInteractionKind::Activate,
        target_object_id: TARGET,
        actor_index: actor.player,
        trigger_index: 1,
    };
    let event = EventInput {
        reservation_id: active.reservation.id.clone(),
        world_id: active.reservation.world,
        player_id: actor.player,
        transport: Transport::Udp,
        direction: Direction::ClientToServer,
        rt_type: 0x3d,
        plugin_id: Some(1),
        payload_hex: encode_hex(&request.encode()),
    };
    let now = clock(100);
    let leadership = engine.plan_leadership(now).unwrap();
    engine
        .event_acquisition_structural(
            &event,
            StructuralInput::Interaction(request, actor, 0.),
            leadership,
            now,
            1,
        )
        .unwrap();
    assert_eq!(state(engine), ObjectiveState::Activating);
    tick(engine, 110).unwrap();
    assert_eq!(state(engine), ObjectiveState::Activated);
}

fn static_scene() -> crate::collision::CollisionWorld {
    let scene = json!({
        "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
        "metadata":{"map_name":"synthetic_arena","build":"synthetic","coverage":"provisional",
            "provenance":["synthetic"],"unknowns":[]},
        "instances":[{"id":"distant_floor",
            "collision":{"filter_info":9,"convex_radius":0.,
                "child_filter_policy":"uniform","provenance":"synthetic"},
            "vertices_xyz":[[0.,0.,0.],[3.,0.,0.],[0.,0.,3.]],"triangles":[[0,1,2]]}]
    });
    crate::collision::CollisionWorld::from_bytes(
        &serde_json::to_vec(&scene).unwrap(),
        Default::default(),
    )
    .unwrap()
}

fn last_record(engine: &Engine<Vec<u8>>) -> Value {
    serde_json::from_slice(
        engine
            .writer
            .split(|&b| b == b'\n')
            .rfind(|r| !r.is_empty())
            .unwrap(),
    )
    .unwrap()
}

#[test]
fn fuse_uses_selected_trigger_placement_and_rolls_back_failed_effects() {
    let mut engine = connected_tests::fixture_with_damage(20.);
    engine.item_catalog = crate::human_kill_reward_tests::combat_items_for_ground_test(0.);
    engine
        .active
        .as_mut()
        .unwrap()
        .spawned_loadout
        .as_mut()
        .unwrap()
        .inventories[1]
        .slots[12] = Some(3);
    start_arm(&mut engine);

    // Trigger index 1 has placement [24,3,10] and box center [20,3,10].
    // Stand at the placement, outside the box, after planting the charge.
    let active = engine.active.as_mut().unwrap();
    active.tracking.server_position(
        CharacterPosition {
            x: 24.,
            y: 3.,
            z: 10.,
        },
        crate::player_tracking::PositionOrigin::ServerSpawn,
        111,
    );
    let life = active.life.damage_health();
    let pending = active.pending_shared.clone();
    let ground = engine.ground_runtime.clone();
    let playback = sequences(&engine);
    let sequence = engine.sequence;

    assert_eq!(
        tick(&mut engine, 130).unwrap_err(),
        "domination_structural_static_collision_required"
    );
    assert_eq!(state(&engine), ObjectiveState::Activated);
    assert_eq!(engine.active.as_ref().unwrap().life.damage_health(), life);
    assert_eq!(engine.active.as_ref().unwrap().pending_shared, pending);
    assert_eq!(engine.ground_runtime, ground);
    assert_eq!(sequences(&engine), playback);
    assert_eq!(engine.sequence, sequence);

    engine.collision_world = Some(static_scene());
    let limit = engine.max_log;
    engine.max_log = engine.written;
    assert_eq!(tick(&mut engine, 130).unwrap_err(), "log_limit_reached");
    assert_eq!(state(&engine), ObjectiveState::Activated);
    assert_eq!(engine.active.as_ref().unwrap().life.damage_health(), life);
    assert_eq!(engine.active.as_ref().unwrap().pending_shared, pending);
    assert_eq!(engine.ground_runtime, ground);
    assert_eq!(sequences(&engine), playback);
    assert_eq!(engine.sequence, sequence);

    engine.failed = false;
    engine.max_log = limit;
    tick(&mut engine, 130).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Completed);
    assert_ne!(engine.active.as_ref().unwrap().life.damage_health(), life);
    assert_ne!(sequences(&engine), playback);
    let record = last_record(&engine);
    let hit = record["effects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|effect| effect["source_object"] == TARGET && effect["on_character_hit"] == true)
        .unwrap();
    // The standing sample is one metre above the raised blast origin.
    // At that distance within the two-metre inner radius, 20 HP scales to 15 HP.
    assert_eq!(hit["raw_amount_hp"], 15.0);
}

#[test]
fn native_precision_consumes_each_intermediate_entry_in_order() {
    let mut engine = connected_tests::fixture();
    let world = engine.objective_world.as_mut().unwrap();
    assert!(world.stage_precision_strike(INDEX, None).unwrap());
    tick(&mut engine, 100).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Completed);
    let record = last_record(&engine);
    let entries: Vec<_> = record["effects"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|effect| {
            effect["op"] == "acquisition_structural_entry" && effect["object"] == INDEX
        })
        .map(|effect| {
            (
                effect["state"].as_u64().unwrap(),
                effect["explosion"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        entries,
        [
            (ObjectiveState::Activating as u64, false),
            (ObjectiveState::Activated as u64, false),
            (ObjectiveState::Completed as u64, true),
        ]
    );
}

#[test]
fn redundant_queued_state_does_not_cancel_a_pending_precision_strike() {
    let mut engine = connected_tests::fixture();
    // MotorPool callbacks can queue the child's current state. Like the
    // legacy provider, that no-op must leave a separately staged strike alone.
    crate::acquisition_gameplay_engine::test_support::structural_fixture(
        engine.acquisition_gameplay.as_mut().unwrap(),
    )
    .queued
    .insert(INDEX, (ObjectiveState::Deactivated, u16::MAX));
    assert!(
        engine
            .objective_world
            .as_mut()
            .unwrap()
            .stage_precision_strike(INDEX, None)
            .unwrap()
    );
    tick(&mut engine, 100).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Completed);
}

#[test]
fn repairable_native_rows_require_a_tool_source() {
    let engine = connected_tests::fixture();
    let objectives = engine.objective_catalog.as_ref().unwrap();
    let mut setup = engine
        .acquisition_gameplay
        .as_ref()
        .unwrap()
        .setup
        .structural
        .clone()
        .unwrap();
    setup.validate_native_objectives(objectives).unwrap();

    setup.repair_tool = None;
    assert_eq!(
        setup.validate_native_objectives(objectives),
        Err("acquisition_structural_repair_catalog_required")
    );
}

#[test]
fn native_area_damage_requires_ground_seat_visibility_at_admission() {
    for (radius, damage, expected) in [
        (0., 5., Ok(())),
        (5., 0., Ok(())),
        (
            5.,
            5.,
            Err("acquisition_structural_ground_seat_visibility_required"),
        ),
    ] {
        let engine = connected_tests::fixture_with_damage_and_area(0., radius, damage);
        let setup = &engine.acquisition_gameplay.as_ref().unwrap().setup;
        let vehicles = engine.ground_vehicles.as_ref().unwrap();
        assert!(vehicles.driver_seat(4).is_some());
        assert_eq!(vehicles.seat_occupant_visible(4, 0), None);
        assert_eq!(setup.validate_ground_drivers(vehicles), expected);
    }
}

#[test]
fn startup_is_staged_before_later_native_script_requests() {
    let mut engine = connected_tests::fixture();
    engine.acquisition_gameplay.as_mut().unwrap().reset();
    {
        let structural = crate::acquisition_gameplay_engine::test_support::structural_fixture(
            engine.acquisition_gameplay.as_mut().unwrap(),
        );
        let world = engine.objective_world.as_mut().unwrap();
        structural.stage_mission_start(world).unwrap();
        assert!(
            world.has_script_transition(INDEX),
            "MissionStart must stage the direct target before callbacks"
        );
        // This request occurs after MissionStart and before the first Sim pass.
        world
            .stage_native_state(INDEX, ObjectiveState::Completed, None)
            .unwrap();
        structural.stage_mission_start(world).unwrap();
        for _ in 0..8 {
            world.tick_native_object(INDEX, clock(100), &BTreeMap::new());
            world.take_native_entries();
            if !world.has_script_transition(INDEX) {
                break;
            }
        }
    }
    assert_eq!(state(&engine), ObjectiveState::Completed);
}

fn registered_structural_operator() -> (Engine<Vec<u8>>, u16) {
    let mut engine = connected_tests::fixture();
    start_arm(&mut engine);
    register_structural_operator(engine)
}

fn register_structural_operator(mut engine: Engine<Vec<u8>>) -> (Engine<Vec<u8>>, u16) {
    engine.maximum_players = engine.admission_capacity();
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let identities =
        crate::bot_registry::identity_tests::engine(&format!("Structural Operator {id}"));
    engine.item_catalog = identities.item_catalog;
    engine.bot_names = identities.bot_names;
    let human = engine.active.as_mut().unwrap();
    human.tracking.server_position(
        CharacterPosition {
            x: 5.,
            y: 3.,
            z: 5.,
        },
        crate::player_tracking::PositionOrigin::ServerSpawn,
        111,
    );
    assert_eq!(human.team(), 0);
    let scene = json!({
        "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
        "metadata":{"map_name":"synthetic_arena","build":"synthetic","coverage":"provisional",
            "provenance":["synthetic"],"unknowns":[],
            "physics_regions":[{"min":[-2.,-2.,-2.],"max":[32.,12.,32.],
                "ground_verified":true,"obstacles_verified":true,"provenance":["invented floor"]}]},
        "instances":[{"id":"floor","vertices_xyz":[[0.,3.,0.],[30.,3.,0.],[30.,3.,30.],[0.,3.,30.]],
            "triangles":[[0,2,1],[0,3,2]]}]
    });
    engine.collision_world = Some(
        crate::collision::CollisionWorld::from_bytes(
            &serde_json::to_vec(&scene).unwrap(),
            Default::default(),
        )
        .unwrap(),
    );
    let population = serde_json::from_value(json!({
        "format":"mag_bot_population_v1","map_name":"synthetic_arena","firearms":{"enabled":false},
        "slots":[{"team":0,"position":{"x":10.,"y":3.5,"z":20.}},
            {"team":1,"position":{"x":20.,"y":3.5,"z":10.}}]
    }))
    .unwrap();
    let mut engine = engine.with_bot_population(population, 2).unwrap();
    engine.tick_bots(clock(112), 1).unwrap();
    let (&id, bot) = engine.bot_registry.bots.iter().next().unwrap();
    assert_eq!(bot.target.squad.team(), 1);
    let terrain =
        crate::bot_physics::WorldTerrain::new(engine.collision_world.as_ref(), engine.map_name())
            .unwrap();
    let motion = terrain
        .advance(
            bot.target.runtime.unwrap().physics_motion.unwrap(),
            [0.; 3],
            1.,
            Default::default(),
        )
        .unwrap();
    assert!(motion.grounded && !motion.blocked);
    let bot = engine.bot_registry.bots.get_mut(&id).unwrap();
    let runtime = bot.target.runtime.as_mut().unwrap();
    runtime.physics_motion = Some(motion);
    bot.task.operator = true;
    bot.task.objective = Some(INDEX);
    // This fixture isolates source action admission after normal operator selection.
    bot.task.set_life_for_test(runtime.generation);
    let config = engine.bot_registry.config.as_mut().unwrap();
    config.autonomous = true;
    config
        .objective_policy
        .as_mut()
        .unwrap()
        .interactions_enabled = true;
    (engine, id)
}

#[test]
fn registered_bot_defuses_at_the_human_charge_trigger() {
    let (mut engine, bot) = registered_structural_operator();
    assert_eq!(state(&engine), ObjectiveState::Activated);
    let rewards_before = engine.pending_reward_batch();
    tick(&mut engine, 113).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Deactivating);
    let owner = engine
        .objective_world
        .as_ref()
        .unwrap()
        .interaction_owner(INDEX)
        .unwrap();
    assert_eq!(owner.0, bot);
    assert_eq!(owner.2, 1);
    tick(&mut engine, 121).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Deactivated);
    tick(&mut engine, 130).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Deactivated);
    assert_eq!(engine.pending_reward_batch(), rewards_before);
}

#[test]
fn registered_bot_source_structural_start_is_record_first() {
    let (mut engine, bot) = registered_structural_operator();
    let before = engine.active.as_ref().unwrap().pending_shared.clone();
    let prior_goal = CharacterPosition {
        x: 21.,
        y: 3.,
        z: 10.,
    };
    let target = engine.bot_registry.bots.get_mut(&bot).unwrap();
    target.task.goal = Some(prior_goal);
    target.target.runtime.as_mut().unwrap().phase = crate::development_target::BotPhase::Moving;
    engine.max_log = engine.written;
    assert_eq!(tick(&mut engine, 113).unwrap_err(), "log_limit_reached");
    assert_eq!(state(&engine), ObjectiveState::Activated);
    assert!(
        engine
            .objective_world
            .as_ref()
            .unwrap()
            .interaction_owner(INDEX)
            .is_none()
    );
    assert_eq!(engine.active.as_ref().unwrap().pending_shared, before);
    let bot = &engine.bot_registry.bots[&bot];
    assert_eq!(bot.task.goal, Some(prior_goal));
    assert!(matches!(
        bot.target.runtime.unwrap().phase,
        crate::development_target::BotPhase::Moving
    ));
}

#[test]
fn retasked_registered_bot_releases_source_structural_hold() {
    let (mut engine, bot) = registered_structural_operator();
    tick(&mut engine, 113).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Deactivating);
    engine
        .bot_registry
        .bots
        .get_mut(&bot)
        .unwrap()
        .task
        .operator = false;
    tick(&mut engine, 114).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Activated);
    let record = last_record(&engine);
    assert_eq!(record["op"], "acquisition_objective_tick");
    assert!(record["objective_snapshot"].is_string());
    assert!(record["effects"].as_array().unwrap().iter().any(|effect| {
        effect["op"] == "acquisition_structural_entry"
            && effect["object"] == INDEX
            && effect["state"] == ObjectiveState::Activated as u8
    }));
    assert!(
        engine
            .objective_world
            .as_ref()
            .unwrap()
            .interaction_owner(INDEX)
            .is_none()
    );
    tick(&mut engine, 130).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Completed);
}

#[test]
fn registered_bot_defuse_does_not_survive_slot_reallocation() {
    let (mut engine, bot) = registered_structural_operator();
    tick(&mut engine, 113).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Deactivating);
    // Simulate slot reuse with an identical life counter and feet.
    engine
        .bot_registry
        .bots
        .get_mut(&bot)
        .unwrap()
        .allocation_generation += 1;
    tick(&mut engine, 121).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Activated);
    assert!(
        engine
            .objective_world
            .as_ref()
            .unwrap()
            .interaction_owner(INDEX)
            .is_none()
    );
}

#[test]
fn defender_bot_cannot_defuse_from_the_other_authored_box() {
    let (mut engine, bot) = registered_structural_operator();
    let runtime = engine
        .bot_registry
        .bots
        .get_mut(&bot)
        .unwrap()
        .target
        .runtime
        .as_mut()
        .unwrap();
    runtime.position.x = 10.;
    runtime.physics_motion.as_mut().unwrap().position[0] = 10.;
    tick(&mut engine, 113).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Activated);
    assert!(
        engine
            .objective_world
            .as_ref()
            .unwrap()
            .interaction_owner(INDEX)
            .is_none()
    );
}

#[test]
fn replacement_human_must_start_its_own_source_defuse() {
    let (mut engine, slot) = registered_structural_operator();
    tick(&mut engine, 113).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Deactivating);
    let original_life = engine.bot_registry.bots[&slot]
        .target
        .runtime
        .unwrap()
        .generation;
    engine.retire_bot_for_human(slot, clock(114), 1).unwrap();
    connected_tests::defender_at(&mut engine, slot, clock(114));
    let defender = std::sync::Arc::new(
        engine
            .spawn_catalog
            .as_ref()
            .unwrap()
            .for_squad(16)
            .unwrap(),
    );
    let actor = engine.active.as_mut().unwrap();
    assert_eq!(actor.reservation.player, slot);
    crate::spawn_progression::tests::ready(actor);
    actor.squad_catalog = defender;
    actor.life = CharacterLife::Alive {
        generation: original_life,
        health_quarter_points: 400,
    };
    actor.tracking.server_position(
        CharacterPosition {
            x: 20.,
            y: 3.,
            z: 10.,
        },
        crate::player_tracking::PositionOrigin::ServerSpawn,
        114,
    );
    assert_eq!(actor.team(), 1);
    actor.reservation.character.account_id = Some("synthetic-replacement-account".into());
    connected_tests::bind_repair_counter_squad(&mut engine, INDEX);
    let attempt =
        connected_tests::interact(&mut engine, ObjectiveInteractionKind::Deactivate, 1, 114)
            .unwrap();
    assert!(attempt.iter().any(|m| {
        ObjectiveInteraction::decode(&crate::protocol::decode_hex(&m.payload_hex))
            .is_ok_and(|packet| packet.kind == ObjectiveInteractionKind::Nak)
    }));
    let rewards_before = engine.pending_reward_batch();
    let cancelled = tick(&mut engine, 115).unwrap();
    assert!(!cancelled.iter().any(|m| {
        ObjectiveInteraction::decode(&crate::protocol::decode_hex(&m.payload_hex))
            .is_ok_and(|packet| packet.kind == ObjectiveInteractionKind::ActivatingOnExit)
    }));
    assert_eq!(state(&engine), ObjectiveState::Activated);
    assert_eq!(engine.pending_reward_batch(), rewards_before);
    let fresh =
        connected_tests::interact(&mut engine, ObjectiveInteractionKind::Deactivate, 1, 116)
            .unwrap();
    assert!(fresh.iter().any(|m| {
        ObjectiveInteraction::decode(&crate::protocol::decode_hex(&m.payload_hex))
            .is_ok_and(|packet| packet.kind == ObjectiveInteractionKind::Ack)
    }));
    assert_eq!(state(&engine), ObjectiveState::Deactivating);
    tick(&mut engine, 123).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Deactivating);
    tick(&mut engine, 124).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Deactivated);
    let awards = engine.pending_reward_batch();
    assert_eq!(awards.len(), rewards_before.len() + 1);
    assert!(awards.iter().any(|award| {
        award.player_id == slot && award.kind == crate::progression::RewardKind::ChargeDefused
    }));
}

#[test]
fn source_structural_defuse_cancels_when_bound_bot_stops_qualifying() {
    for condition in ["life", "health", "airborne", "disabled", "round", "world"] {
        let (mut engine, bot) = registered_structural_operator();
        tick(&mut engine, 113).unwrap();
        assert_eq!(state(&engine), ObjectiveState::Deactivating, "{condition}");
        let bot = engine.bot_registry.bots.get_mut(&bot).unwrap();
        let runtime = bot.target.runtime.as_mut().unwrap();
        match condition {
            "life" => runtime.generation += 1,
            "health" => bot.health = 0,
            "airborne" => runtime.physics_motion.as_mut().unwrap().grounded = false,
            "disabled" => {
                engine.bot_registry.config.as_mut().unwrap().autonomous = false;
            }
            "round" => engine.round_number += 1,
            "world" => engine.active.as_mut().unwrap().reservation.world += 1,
            _ => unreachable!(),
        }
        tick(&mut engine, 121).unwrap();
        assert_eq!(state(&engine), ObjectiveState::Activated, "{condition}");
    }
}

#[test]
fn source_structural_defuse_cannot_delay_the_human_fuse() {
    let (mut engine, _) = registered_structural_operator();
    tick(&mut engine, 130).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Completed);
    let record = last_record(&engine);
    let effects = record["effects"].as_array().unwrap();
    assert!(
        !effects
            .iter()
            .any(|effect| effect["op"] == "acquisition_bot_defuse_started")
    );
}

#[test]
fn source_structural_bot_defuse_leaves_damage_activated_fuse_unchanged() {
    let mut engine = connected_tests::fixture();
    engine
        .objective_world
        .as_mut()
        .unwrap()
        .activate_destroyed_trigger(
            INDEX,
            1,
            crate::structure_damage::Source {
                player: 0,
                generation: 1,
            },
            clock(100),
            0.,
        )
        .unwrap();
    tick(&mut engine, 110).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Activated);
    let (mut engine, _) = register_structural_operator(engine);
    tick(&mut engine, 113).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Activated);
}

#[test]
fn registered_hostile_bot_plants_and_fuse_survives_retirement() {
    let (mut engine, bot) =
        register_structural_operator(connected_tests::fixture_with_structural_team(0., 0., 0., 0));
    assert_eq!(state(&engine), ObjectiveState::Deactivated);
    let rewards = engine.pending_reward_batch();
    tick(&mut engine, 113).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Activating);
    let owner = engine
        .objective_world
        .as_ref()
        .unwrap()
        .interaction_owner(INDEX)
        .unwrap();
    assert_eq!((owner.0, owner.2), (bot, 1));
    tick(&mut engine, 123).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Activated);
    engine.bot_registry.bots.remove(&bot);
    tick(&mut engine, 143).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Completed);
    assert_eq!(engine.pending_reward_batch(), rewards);
}

#[test]
fn retired_planters_replacement_is_an_independent_friendly_victim() {
    let (mut engine, bot) = register_structural_operator(
        connected_tests::fixture_with_structural_team(20., 0., 0., 0),
    );
    tick(&mut engine, 113).unwrap();
    tick(&mut engine, 123).unwrap();
    let original_life = engine.bot_registry.bots[&bot]
        .target
        .runtime
        .unwrap()
        .generation;
    engine.retire_bot_for_human(bot, clock(124), 1).unwrap();
    connected_tests::defender_at(&mut engine, bot, clock(124));
    engine.item_catalog = crate::human_kill_reward_tests::combat_items_for_ground_test(0.);
    let mut engine = with_bot_plant_damage_rules(engine);
    engine.collision_world = Some(static_scene());
    let active = engine.active.as_mut().unwrap();
    let defender = std::sync::Arc::new(
        engine
            .spawn_catalog
            .as_ref()
            .unwrap()
            .for_squad(16)
            .unwrap(),
    );
    crate::spawn_progression::tests::ready(active);
    active.squad_catalog = defender;
    active.life = CharacterLife::Alive {
        generation: original_life,
        health_quarter_points: 400,
    };
    active.tracking.server_position(
        CharacterPosition {
            x: 24.,
            y: 3.,
            z: 10.,
        },
        crate::player_tracking::PositionOrigin::ServerSpawn,
        124,
    );
    let mut loadout = engine.peers["synthetic-reservation-0000"]
        .spawned_loadout
        .clone()
        .unwrap();
    loadout.inventories[1].slots[12] = Some(3);
    active.spawned_loadout = Some(loadout);
    active.reservation.character.account_id = Some("synthetic-plant-slot-replacement".into());
    let rewards = engine.pending_reward_batch();
    tick(&mut engine, 143).unwrap();
    let active = engine.active.as_ref().unwrap();
    assert_eq!(state(&engine), ObjectiveState::Completed);
    assert_eq!(active.reservation.player, bot);
    assert_eq!(active.team(), 1);
    assert_eq!(active.last_damage.last_attacker, u32::MAX);
    assert_eq!(active.life.damage_health().unwrap().1, 400 - 30);
    assert_eq!(engine.pending_reward_batch(), rewards);
}

#[test]
fn retasked_bot_planter_cancels_before_the_fuse_exists() {
    let (mut engine, bot) =
        register_structural_operator(connected_tests::fixture_with_structural_team(0., 0., 0., 0));
    tick(&mut engine, 113).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Activating);
    engine
        .bot_registry
        .bots
        .get_mut(&bot)
        .unwrap()
        .task
        .operator = false;
    tick(&mut engine, 123).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Deactivated);
    tick(&mut engine, 143).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Deactivated);
}

#[test]
fn human_defuse_of_bot_charge_keeps_its_own_personal_award() {
    let (mut engine, _) =
        register_structural_operator(connected_tests::fixture_with_structural_team(0., 0., 0., 0));
    let active = engine.active.as_mut().unwrap();
    active.reservation.character.account_id = Some("synthetic-human-defuser".into());
    connected_tests::bind_repair_counter_squad(&mut engine, INDEX);
    tick(&mut engine, 113).unwrap();
    tick(&mut engine, 123).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Activated);
    let before = engine.pending_reward_batch();
    engine.active.as_mut().unwrap().tracking.server_position(
        CharacterPosition {
            x: 20.,
            y: 3.,
            z: 10.,
        },
        crate::player_tracking::PositionOrigin::ServerSpawn,
        124,
    );
    connected_tests::interact(&mut engine, ObjectiveInteractionKind::Deactivate, 1, 124).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Deactivating);
    tick(&mut engine, 132).unwrap();
    assert_eq!(state(&engine), ObjectiveState::Deactivated);
    let awards = engine.pending_reward_batch();
    assert_eq!(awards.len(), before.len() + 1);
    assert!(awards.iter().any(|award| {
        award.player_id == 0 && award.kind == crate::progression::RewardKind::ChargeDefused
    }));
}

#[test]
fn refused_bot_plant_start_keeps_body_task_and_world_unchanged() {
    let (mut engine, bot) =
        register_structural_operator(connected_tests::fixture_with_structural_team(0., 0., 0., 0));
    let owner = engine.bot_registry.bots.get_mut(&bot).unwrap();
    let goal = CharacterPosition {
        x: 21.,
        y: 3.,
        z: 10.,
    };
    owner.task.goal = Some(goal);
    owner.target.runtime.as_mut().unwrap().phase = crate::development_target::BotPhase::Moving;
    let before_messages = engine.active.as_ref().unwrap().pending_shared.clone();
    engine.max_log = engine.written;
    assert_eq!(tick(&mut engine, 113).unwrap_err(), "log_limit_reached");
    assert_eq!(state(&engine), ObjectiveState::Deactivated);
    assert!(
        engine
            .objective_world
            .as_ref()
            .unwrap()
            .interaction_owner(INDEX)
            .is_none()
    );
    assert_eq!(
        engine.active.as_ref().unwrap().pending_shared,
        before_messages
    );
    let owner = &engine.bot_registry.bots[&bot];
    assert_eq!(owner.task.goal, Some(goal));
    assert!(matches!(
        owner.target.runtime.unwrap().phase,
        crate::development_target::BotPhase::Moving
    ));
}

fn with_bot_plant_damage_rules(engine: Engine<Vec<u8>>) -> Engine<Vec<u8>> {
    let sha = engine
        .spawn_catalog
        .as_ref()
        .unwrap()
        .source_sha256()
        .unwrap()
        .to_owned();
    engine.with_character_damage_rules(
        crate::character_damage_rules::Rules::from_json(&json!({
            "schema_version":1,"application_id":20231,"map_name":"synthetic_arena","game_type":1,
            "friendly_fire_multiplier":0.5,
            "provenance":{"spawn_catalog_sha256":sha,"source":"synthetic"}
        }).to_string()).unwrap(),
    ).unwrap()
}

#[test]
fn bot_plant_self_damage_requires_the_exact_allocation_and_life() {
    let (engine, player) = register_structural_operator(
        connected_tests::fixture_with_structural_team(20., 0., 0., 0),
    );
    let mut engine = with_bot_plant_damage_rules(engine);
    engine.item_catalog = crate::human_kill_reward_tests::combat_items_for_ground_test(0.);
    let bot = engine.bot_registry.bots.get_mut(&player).unwrap();
    let inventory = usize::from(bot.target.loadout.handle.inventory_index);
    bot.target.loadout.inventories[inventory].slots[12] = Some(3);
    let generation = bot.target.runtime.unwrap().generation;
    let source = crate::objective_control::BotPlantSource {
        player,
        allocation: bot.allocation_generation,
        life: generation,
        team: 1,
        world: 1,
        round: engine.round_number,
    };
    let target = crate::acquisition_character_effects::Target {
        character_id: 0x0380_0000 | u32::from(player),
        generation,
        world: 1,
    };
    let request = crate::acquisition_character_effects::Request::StructuralExplosion {
        raw_hp: 20.,
        from_direction: [0., 1., 0.],
        attacker: u32::MAX,
        objective_id: TARGET,
    };
    let native = engine.owned_acquisition_characters()[&target.character_id];
    for (origin, expected) in [
        (source, 1.),
        (
            crate::objective_control::BotPlantSource {
                allocation: source.allocation + 1,
                ..source
            },
            0.5,
        ),
        (
            crate::objective_control::BotPlantSource {
                life: source.life + 1,
                ..source
            },
            0.5,
        ),
    ] {
        let plan = engine
            .plan_character_effect_with_bot_origin(
                target,
                request,
                native,
                clock(123),
                Some(origin),
            )
            .unwrap();
        assert_eq!(
            plan.audit()["calculation"]["incoming_damage_base"],
            expected
        );
    }
}

#[test]
fn handover_acquisition_charge_keeps_the_blast_but_not_the_reused_slot() {
    for (v212, reused) in [(true, true), (true, false), (false, true)] {
        let mut engine = with_bot_plant_damage_rules(connected_tests::fixture_with_damage(20.));
        engine.item_catalog = crate::human_kill_reward_tests::combat_items_for_ground_test(0.);
        engine.collision_world = Some(static_scene());
        if v212 {
            engine.v212 = crate::dev_placement::tests::v212();
        }
        start_arm(&mut engine);
        let player = engine.active.as_ref().unwrap().reservation.player;
        if reused {
            engine.retire_damage_attacker(player);
            let replacement = engine.active.as_mut().unwrap();
            replacement.reservation.id = "synthetic-replacement".into();
            replacement.allocation_sequence += 1;
        }
        let actor = engine.active.as_mut().unwrap();
        actor.spawned_loadout.as_mut().unwrap().inventories[1].slots[12] = Some(3);
        actor.tracking.server_position(
            CharacterPosition {
                x: 24.,
                y: 3.,
                z: 10.,
            },
            crate::player_tracking::PositionOrigin::ServerSpawn,
            111,
        );
        tick(&mut engine, 130).unwrap();
        assert_eq!(state(&engine), ObjectiveState::Completed);
        let record = last_record(&engine);
        let hit = record["effects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["source_object"] == TARGET && row["on_character_hit"] == true)
            .unwrap();
        assert_eq!(
            hit["attacker"],
            if v212 && reused {
                u32::MAX
            } else {
                0x0380_0000 | u32::from(player)
            }
        );
        assert_eq!(hit["raw_amount_hp"], 15.);
    }
}

#[test]
fn handover_acquisition_retires_queued_spawn_and_precision_callers_on_departure() {
    let mut engine = connected_tests::fixture();
    engine.v212 = crate::dev_placement::tests::v212();
    let actor = engine.active.take().unwrap();
    let player = actor.reservation.player;
    let runtime = crate::acquisition_gameplay_engine::test_support::structural_fixture(
        engine.acquisition_gameplay.as_mut().unwrap(),
    );
    runtime
        .queued
        .insert(INDEX, (ObjectiveState::Completed, player));
    let source = crate::structure_damage::Source {
        player,
        generation: 1,
    };
    engine
        .objective_world
        .as_mut()
        .unwrap()
        .stage_precision_strike_with_actor(
            INDEX,
            Some(source),
            Some(crate::objective_control::PrecisionRewardActor::Attacker(
                player,
            )),
        )
        .unwrap();
    engine.remember_round_participant(&actor);
    let runtime = crate::acquisition_gameplay_engine::test_support::structural_fixture(
        engine.acquisition_gameplay.as_mut().unwrap(),
    );
    assert_eq!(
        runtime.queued[&INDEX],
        (ObjectiveState::Completed, u16::MAX)
    );
    let world = engine.objective_world.as_mut().unwrap();
    for ms in 100..103 {
        world.begin_native_tick(clock(ms));
        world.tick_native_object(INDEX, clock(ms), &BTreeMap::new());
    }
    let entry = world.take_native_entries().pop().unwrap();
    assert!(entry.requires_authored_explosion());
    assert_eq!(entry.reward_actor, None);
    assert_eq!(entry.delta.state_actor.actor_index, u16::MAX);
}

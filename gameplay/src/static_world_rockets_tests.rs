//! SYNTHETIC Sabotage launcher checks. The arena, launcher rows and loadouts
//! are invented; no game files or captures are used.
use super::*;
use crate::{
    human_kill_reward_tests::{enable_incoming_base, fixture as human_fixture, victim},
    spawn_progression::dispatch,
};

const LAUNCH: [f32; 3] = [100., 4.5, 100.];

/// A flat synthetic floor at y=3 with an optional wall across +Z.
fn arena(map_name: &str, wall_z: Option<f64>) -> CollisionWorld {
    let mut instances = vec![json!({"id":"floor",
        "vertices_xyz":[[0.,3.,0.],[200.,3.,0.],[200.,3.,200.],[0.,3.,200.]],
        "triangles":[[0,2,1],[0,3,2]]})];
    if let Some(z) = wall_z {
        instances.push(json!({"id":"wall",
            "vertices_xyz":[[80.,0.,z],[120.,0.,z],[120.,20.,z],[80.,20.,z]],
            "triangles":[[0,1,2],[0,2,3]]}));
    }
    CollisionWorld::from_bytes(
        &serde_json::to_vec(&json!({"format":"mag_collision_world","schema_version":1,
            "coordinate_space":"world","metadata":{"map_name":map_name,"build":"synthetic",
            "coverage":"provisional","provenance":["synthetic"],"unknowns":["Not a game map"]},
            "instances":instances}))
        .unwrap(),
        Default::default(),
    )
    .unwrap()
}

fn catalog() -> Catalog {
    infantry_rockets::tests::synthetic_catalog()
}

fn variant(faction: u8) -> infantry_rockets::Variant {
    catalog().variants()[usize::from(faction)]
}

fn equip(actor: &mut Active, item: Option<u16>) {
    let kit = actor.spawned_loadout.as_mut().unwrap();
    kit.inventories[0].slots[usize::from(infantry_rockets::GEAR_SLOT)] = item;
}

/// Two humans on opposing teams; the shooter carries `faction`'s launcher.
fn sabotage(faction: u8, wall_z: Option<f64>) -> Engine<Vec<u8>> {
    let engine = human_fixture().with_collision_world(arena("synthetic_arena", wall_z));
    let mut engine = enable_incoming_base(engine, 1.0)
        .with_static_world_infantry_rockets(catalog())
        .unwrap();
    engine.match_started = true;
    let actor = engine.active.as_mut().unwrap();
    actor.reservation.character.faction = faction;
    equip(actor, Some(variant(faction).item_id));
    place_victim(&mut engine, [100., 3., 120.], 400);
    engine
}

fn place_victim(engine: &mut Engine<Vec<u8>>, feet: [f32; 3], health: u16) {
    let peer = engine.peers.get_mut("synthetic-reservation-0000").unwrap();
    peer.tracking.server_position(
        replication::CharacterPosition {
            x: feet[0],
            y: feet[1],
            z: feet[2],
        },
        player_tracking::PositionOrigin::ServerSpawn,
        0,
    );
    peer.life = CharacterLife::Alive {
        generation: 4,
        health_quarter_points: health,
    };
    peer.last_damage.health_quarter_points = health;
}

/// Authenticated `0210` launch along +Z from `LAUNCH` at full power.
fn fire(engine: &mut Engine<Vec<u8>>, slot: u16, now_ms: u64) -> Vec<OutboundMessage> {
    fire_from(engine, LAUNCH, [0., 0., 0., 1.], slot, now_ms)
}

fn fire_from(
    engine: &mut Engine<Vec<u8>>,
    origin: [f32; 3],
    rotation_xyzw: [f32; 4],
    slot: u16,
    now_ms: u64,
) -> Vec<OutboundMessage> {
    fire_equipped(
        engine,
        origin,
        rotation_xyzw,
        slot,
        now_ms,
        (infantry_rockets::GEAR_SLOT, u32::MAX),
    )
}

fn fire_equipped(
    engine: &mut Engine<Vec<u8>>,
    origin: [f32; 3],
    rotation_xyzw: [f32; 4],
    slot: u16,
    now_ms: u64,
    (gear, target): (u8, u32),
) -> Vec<OutboundMessage> {
    let player = engine.active.as_ref().unwrap().reservation.player;
    let mut bits = replication::BitWriter::with_profile(engine.wire_profile);
    bits.write(
        if engine.v212.is_some() {
            0x0222
        } else {
            0x0210
        },
        16,
    )
    .unwrap();
    for value in origin.into_iter().chain(rotation_xyzw).chain([0.; 3]) {
        bits.write(value.to_bits(), 32).unwrap();
    }
    for (value, width) in [
        (u32::from(gear), 8),
        (511, 10),
        (target, 32),
        (0x0380_0000 | u32::from(player), 32),
        (u32::from(player), 16),
        (u32::from(slot), 16),
        (0, 6),
    ] {
        bits.write(value, width).unwrap();
    }
    let mut bytes = bits.finish();
    if let Some(dialect) = engine.v212 {
        let protocol_v212::live::Inbound::Forward(mapped) = dialect.inbound(&bytes).unwrap() else {
            panic!("2.12 FireGrenade must reach the engine")
        };
        bytes = mapped;
    }
    dispatch(engine, &bytes, now_ms).unwrap()
}

fn records(engine: &Engine<Vec<u8>>, operation: &str) -> Vec<Value> {
    engine
        .writer
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .filter(|row| row["op"] == operation)
        .collect()
}

fn denials(engine: &Engine<Vec<u8>>) -> Vec<String> {
    records(engine, "event")
        .into_iter()
        .filter_map(|row| row["gameplay_denial"].as_str().map(str::to_owned))
        .collect()
}

fn fly(engine: &mut Engine<Vec<u8>>, from_ms: u64) {
    for step in 1..=20 {
        engine
            .tick_infantry_rockets(Duration::from_millis(from_ms + step * 50), 1)
            .unwrap();
    }
}

fn victim_health(engine: &Engine<Vec<u8>>) -> u16 {
    victim(engine)
        .life
        .damage_health()
        .map_or(0, |(_, health)| health)
}

/// The authored dose after the native falloff, in quarter points before armour.
fn falloff(faction: u8, distance: f32) -> f32 {
    let blast = variant(faction).blast;
    blast.character_hp
        * armor::native_radial_scale(distance, blast.half_radius_m, blast.outer_radius_m).unwrap()
}

#[test]
fn every_faction_launcher_hits_an_enemy_directly_with_authored_damage() {
    for faction in 0..3 {
        let mut engine = sabotage(faction, None);
        assert!(!fire(&mut engine, 1, 1000).is_empty(), "{faction}");
        assert_eq!(denials(&engine), Vec::<String>::new());
        fly(&mut engine, 1000);
        let terminal = &records(&engine, "infantry_rocket_terminal")[0];
        assert_eq!(terminal["terminal"], "contact", "{terminal}");
        assert!(
            terminal["contact"]["obstacle"]
                .as_str()
                .unwrap()
                .contains(CHARACTER_ROOT)
        );
        // Contact one reach short of the body; the anchor is 2 m above the feet.
        let reach = body_radius() + variant(faction).flight.radius_m;
        let z = terminal["position"][2].as_f64().unwrap();
        assert!((z - (120. - reach)).abs() < 1e-6, "{z}");
        let distance = (0.5_f32.powi(2) + (reach as f32).powi(2)).sqrt();
        let expected = (falloff(faction, distance) * 4.).floor() as u16;
        let dealt = 400 - victim_health(&engine);
        assert!(
            dealt.abs_diff(expected) <= 4,
            "{dealt} vs {expected} {terminal}"
        );
    }
}

#[test]
fn a_rocket_that_strikes_the_world_splashes_a_nearby_enemy_with_falloff() {
    let mut engine = sabotage(1, Some(140.));
    // Beside the flight line, out of direct reach, 2 m from the wall.
    place_victim(&mut engine, [102.5, 3., 138.], 400);
    fire(&mut engine, 1, 1000);
    fly(&mut engine, 1000);
    let terminal = &records(&engine, "infantry_rocket_terminal")[0];
    assert_eq!(terminal["terminal"], "contact");
    assert!(
        terminal["contact"]["obstacle"]
            .as_str()
            .unwrap()
            .contains("wall")
    );
    let position: Vec<f32> = terminal["position"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap() as f32)
        .collect();
    let distance =
        ((102.5 - position[0]).powi(2) + (5. - position[1]).powi(2) + (138. - position[2]).powi(2))
            .sqrt();
    let expected = (falloff(1, distance) * 4.).floor() as u16;
    let dealt = 400 - victim_health(&engine);
    assert!(
        dealt > 0 && dealt.abs_diff(expected) <= 4,
        "{dealt} vs {expected}"
    );
    assert!(f32::from(dealt) < falloff(1, 0.) * 4.);
}

#[test]
fn splash_stops_at_the_outer_radius_and_behind_static_geometry() {
    let world = arena("synthetic_arena", Some(140.));
    let blast = super::Variant::Rocket(variant(0)).blast();
    let body = |feet: [f64; 3], id: u32| Body {
        team: 1,
        target: Target {
            character_id: 0x0380_0000 | id,
            generation: 1,
            world: 1,
        },
        feet,
        anchor_height: 2.,
    };
    let origin = [100., 5., 130.];
    let inside = body([100., 3., 131.], 1);
    let edge = body([100., 3., 130. + f64::from(blast.outer_radius_m)], 2);
    let covered = body([100., 3., 141.], 3);
    let effects = static_blast(
        &world,
        &[inside, edge, covered],
        origin,
        blast,
        0x0380_0000,
        0x1080_0000,
    )
    .unwrap();
    assert_eq!(effects.len(), 1);
    let (target, Request::HospitalRocketExplosion { raw_hp, .. }) = effects[0] else {
        panic!("rocket dose expected");
    };
    assert_eq!(target, inside.target);
    assert_eq!(raw_hp, falloff(0, 1.));
    // The covered body is in range from a blast on the near side of the wall.
    let open = static_blast(&world, &[covered], [100., 5., 141.5], blast, 0, 0x1080_0000);
    assert_eq!(open.unwrap().len(), 1);
}

#[test]
fn teammates_take_rocket_damage_through_the_friendly_fire_rule() {
    let mut enemy = enable_incoming_base(sabotage(2, None), 0.5);
    fire(&mut enemy, 1, 1000);
    fly(&mut enemy, 1000);
    let enemy_damage = 400 - victim_health(&enemy);

    let mut friendly = sabotage(2, None);
    let squads = Arc::clone(&victim(&friendly).squad_catalog);
    friendly.active.as_mut().unwrap().squad_catalog = squads;
    let mut friendly = enable_incoming_base(friendly, 0.5);
    fire(&mut friendly, 1, 1000);
    fly(&mut friendly, 1000);
    let friendly_damage = 400 - victim_health(&friendly);
    assert!(enemy_damage > 0);
    assert!(
        friendly_damage.abs_diff(enemy_damage / 2) <= 2,
        "{friendly_damage} vs {enemy_damage}"
    );

    let mut immune = sabotage(2, None);
    let squads = Arc::clone(&victim(&immune).squad_catalog);
    immune.active.as_mut().unwrap().squad_catalog = squads;
    let mut immune = enable_incoming_base(immune, 0.0);
    fire(&mut immune, 1, 1000);
    fly(&mut immune, 1000);
    assert_eq!(victim_health(&immune), 400);
}

#[test]
fn unsupported_launchers_are_refused_with_a_detailed_code() {
    let mut empty = sabotage(1, None);
    equip(empty.active.as_mut().unwrap(), None);
    fire(&mut empty, 1, 1000);
    assert_eq!(denials(&empty), ["infantry_rocket_gear_empty"]);

    let mut other = sabotage(1, None);
    // The shooter's rifle is not a launcher row.
    equip(other.active.as_mut().unwrap(), Some(2));
    fire(&mut other, 1, 1000);
    assert_eq!(denials(&other), ["infantry_rocket_weapon_unqualified"]);

    let mut foreign = sabotage(1, None);
    equip(foreign.active.as_mut().unwrap(), Some(variant(0).item_id));
    fire(&mut foreign, 1, 1000);
    assert_eq!(denials(&foreign), ["infantry_rocket_weapon_unqualified"]);
    assert_eq!(victim_health(&foreign), 400);
}

#[test]
fn the_static_scene_requires_sabotage_and_a_collision_world_for_its_map() {
    let refusal = Err("static_world_infantry_rockets_require_sabotage_collision");
    assert_eq!(
        human_fixture()
            .with_collision_world(arena("synthetic_arena", None))
            .with_static_world_infantry_rockets(catalog())
            .map(|_| ()),
        Err("static_world_infantry_rockets_require_character_damage_rules")
    );
    assert_eq!(
        human_fixture()
            .with_static_world_infantry_rockets(catalog())
            .map(|_| ()),
        refusal
    );
    assert_eq!(
        human_fixture()
            .with_collision_world(arena("other_map", None))
            .with_static_world_infantry_rockets(catalog())
            .map(|_| ()),
        refusal
    );
}

#[test]
fn first_contact_finds_the_earliest_approach_and_ignores_misses() {
    let core = [[0., 0., 10.], [0., 2., 10.]];
    let delta = [0., 0., 20.];
    let hit = first_contact([0., 1., 0.], delta, core, 0.5).unwrap();
    assert!((hit - 9.5 / 20.).abs() < 1e-9, "{hit}");
    assert_eq!(first_contact([3., 1., 0.], delta, core, 0.5), None);
    assert_eq!(first_contact([0., 1., 10.2], delta, core, 0.5), Some(0.));
}

#[test]
fn a_registered_enemy_bot_takes_the_authored_direct_hit() {
    let (dealt, records) = rocket_through_a_bot(false);
    let terminal = &records[0];
    assert_eq!(terminal["terminal"], "contact", "{terminal}");
    let reach = (body_radius() + variant(2).flight.radius_m) as f32;
    let expected = (falloff(2, (0.5_f32.powi(2) + reach.powi(2)).sqrt()) * 4.).floor() as u16;
    assert!(
        dealt.abs_diff(expected) <= 4,
        "{dealt} vs {expected} {terminal}"
    );
}

#[test]
fn a_rocket_passes_a_seated_bot() {
    assert_eq!(rocket_through_a_bot(true).0, 0);
}

/// Quarter points dealt to a bot in a rocket's path, and the rocket's end.
fn rocket_through_a_bot(seated: bool) -> (u16, Vec<Value>) {
    let mut engine = crate::bot_registry::identity_tests::engine("Synthetic Rocket");
    // The shared bot fixture leaves its mode unset; make it Sabotage.
    engine.spawn_catalog = Some(serde_json::from_value(json!({
        "format":"mag_spawn_catalog","schema_version":1,"source":"SYNTHETIC rocket test",
        "active":{"map_name":"synthetic_arena","squad_index":0,"default_spawn":0,"available":[0]},
        "match_profile":{"game_type":0,"has_bunkers":false,"has_objectives":false},
        "maps":[{"name":"synthetic_arena","owner_faction":2,"spawn_count":1,
            "locations":[{"index":0,"token":1,"kind":"on_foot","position":{"x":2.,"y":0.,"z":2.}}],
            "squads":[{"index":0,"team":0,"platoon":0,"squad":0,"faction":null,"available":[0],"default_spawn":0},
            {"index":16,"team":1,"platoon":0,"squad":0,"faction":2,"available":[0],"default_spawn":0}]}]
    })).unwrap());
    let response = engine.handle(
        crate::Request::Reserve {
            v: BRIDGE_VERSION,
            request_id: "synthetic-reserve-0".into(),
            reservation_id: "synthetic-reservation-0000".into(),
            world_id: 1,
            player_id: 0,
            account_id: 1,
            session_key: "aaaaaaaaaaaaaaaa".into(),
            access_key: "bbbbbbbbbbbbbbbb".into(),
            character: serde_json::from_value(json!({"name":"Synthetic 0","faction":2,
                "head":0,"voice":0,"universe_id":26,"character_id":7}))
            .unwrap(),
        },
        Duration::ZERO,
        1,
    );
    assert!(response.ok, "{:?}", response.error);
    engine
        .reconcile_bot_population(Duration::ZERO, 1, &mut Default::default())
        .unwrap();
    let mut armed = human_fixture();
    let equipped = armed.active.take().unwrap();
    engine.item_catalog = armed.item_catalog;
    let actor = engine.active.as_mut().unwrap();
    crate::spawn_progression::ready(actor);
    actor.life = CharacterLife::Alive {
        generation: 4,
        health_quarter_points: 400,
    };
    actor.current_inventory_handle = equipped.current_inventory_handle;
    actor.spawned_loadout = equipped.spawned_loadout;
    equip(actor, Some(variant(2).item_id));
    let team = actor.team();
    let kit = actor.equipped_loadout().unwrap();
    let target = engine
        .bot_combat_snapshots()
        .into_iter()
        .find(|bot| bot.team != team)
        .unwrap();
    let bot = engine
        .bot_registry
        .bots
        .get_mut(&target.object_index)
        .unwrap();
    bot.target.loadout = kit;
    bot.health = 400;
    bot.damage.health_quarter_points = 400;
    let feet = bot.target.runtime.unwrap().physical_position();
    engine.character_damage_rules = Some(
        crate::character_damage_rules::Rules::from_json(
            &json!({"schema_version":1,"application_id":20231,"map_name":"synthetic_arena",
                "game_type":0,"friendly_fire_multiplier":1.0,
                "provenance":{"spawn_catalog_sha256":"0".repeat(64),"source":"synthetic"}})
            .to_string(),
        )
        .unwrap(),
    );
    let mut engine = engine
        .with_static_world_infantry_rockets(catalog())
        .unwrap();
    engine.match_started = true;
    if seated {
        let seat = crate::seated_death::SeatIdentity::Bunker {
            index: Some(5),
            seat: 0,
        };
        crate::character_seats::tests::sit(&mut engine, target.object_index, seat);
    }
    // Fired back along -Z from 12 m beyond the bot.
    let origin = [feet[0] as f32, feet[1] as f32 + 1.5, feet[2] as f32 + 12.];
    let sent = fire_from(&mut engine, origin, [0., 1., 0., 0.], 1, 1000);
    assert!(
        !sent.is_empty(),
        "{:?} {}",
        denials(&engine),
        String::from_utf8_lossy(&engine.writer)
            .lines()
            .last()
            .unwrap_or_default()
    );
    assert_eq!(denials(&engine), Vec::<String>::new());
    fly(&mut engine, 1000);
    let dealt = 400 - engine.bot_registry.bots[&target.object_index].health;
    (dealt, records(&engine, "infantry_rocket_terminal"))
}

/// A registry worker's Sabotage profile with its own arena world and
/// `friendly_fire` rules, selected before two humans are admitted.
fn registry_sabotage(faction: u8, friendly_fire: f32) -> Engine<Vec<u8>> {
    use crate::match_profiles::static_world::tests::{ARMED, selected_arena_engine};
    let items = Arc::new(infantry_rockets::tests::derivable_items(true));
    let mut engine = selected_arena_engine(items, friendly_fire, None, ARMED);
    // Selection installed rows derived from the worker's catalog; the shared
    // human fixture then admits and arms on its own synthetic items.
    engine.item_catalog = crate::spawn_progression::engine().item_catalog;
    let mut engine = crate::human_kill_reward_tests::configured_fixture(engine);
    engine.match_started = true;
    let actor = engine.active.as_mut().unwrap();
    actor.reservation.character.faction = faction;
    equip(actor, Some(variant(faction).item_id));
    place_victim(&mut engine, [100., 3., 120.], 400);
    engine
}

#[test]
fn a_registry_sabotage_profile_rocket_damages_by_its_own_friendly_fire_rule() {
    let mut enemy = registry_sabotage(2, 0.5);
    assert!(
        !fire(&mut enemy, 1, 1000).is_empty(),
        "{:?}",
        denials(&enemy)
    );
    assert_eq!(denials(&enemy), Vec::<String>::new());
    fly(&mut enemy, 1000);
    let terminal = &records(&enemy, "infantry_rocket_terminal")[0];
    assert_eq!(terminal["terminal"], "contact", "{terminal}");
    assert!(
        terminal["contact"]["obstacle"]
            .as_str()
            .unwrap()
            .contains(CHARACTER_ROOT)
    );
    let reach = (body_radius() + variant(2).flight.radius_m) as f32;
    let expected = (falloff(2, (0.5_f32.powi(2) + reach.powi(2)).sqrt()) * 4.).floor() as u16;
    let enemy_damage = 400 - victim_health(&enemy);
    assert!(
        enemy_damage > 0 && enemy_damage.abs_diff(expected) <= 4,
        "{enemy_damage} vs {expected}"
    );

    // The profile's own rules halve a teammate's dose.
    let mut friendly = registry_sabotage(2, 0.5);
    let squads = Arc::clone(&victim(&friendly).squad_catalog);
    friendly.active.as_mut().unwrap().squad_catalog = squads;
    fire(&mut friendly, 1, 1000);
    fly(&mut friendly, 1000);
    let friendly_damage = 400 - victim_health(&friendly);
    assert!(
        friendly_damage.abs_diff(enemy_damage / 2) <= 2,
        "{friendly_damage} vs {enemy_damage}"
    );
}

fn apc_scene(map_name: &str, x: f32, wall: bool) -> CollisionWorld {
    let z = if wall { 6. } else { -50. };
    let x = f64::from(x);
    CollisionWorld::from_bytes(
        &serde_json::to_vec(&json!({"format":"mag_collision_world","schema_version":1,
            "coordinate_space":"world","metadata":{"map_name":map_name,
            "build":"synthetic","coverage":"provisional","provenance":["synthetic"],
            "unknowns":["Not a game map"]},"instances":[{"id":"wall",
            "vertices_xyz":[[x - 20.,-5.,z],[x + 20.,-5.,z],[x + 20.,30.,z],[x - 20.,30.,z]],
            "triangles":[[0,1,2],[0,2,3]]}]}))
        .unwrap(),
        Default::default(),
    )
    .unwrap()
}

/// Interdiction's APCs stop a rocket at the hull and take its vehicle damage;
/// a wall in front of one takes the hit instead.
#[test]
fn a_rocket_damages_an_interdiction_apc_unless_a_wall_covers_it() {
    use crate::escalation_engine_tests::{
        World,
        interdiction_ground::{SIDES, apc, started},
    };
    for wall in [false, true] {
        let files = World::new();
        let mut engine = started(&files);
        engine.infantry_rockets = Some(Arc::new(catalog()));
        let shooter = engine.active.as_mut().unwrap();
        let team = usize::from(shooter.team());
        let item = variant(shooter.reservation.character.faction).item_id;
        equip(shooter, Some(item));
        let (_, x) = SIDES[1 - team];
        shooter.tracking.server_position(
            replication::CharacterPosition { x, y: 0., z: 30. },
            player_tracking::PositionOrigin::ServerSpawn,
            900,
        );
        engine.collision_world = Some(apc_scene(engine.map_name(), x, wall));
        let before = apc(&engine, 1 - team).health_quarter_points;
        // Half a turn about Y: along -Z, towards the APC at z = 0.
        fire_from(&mut engine, [x, 2., 28.], [0., 1., 0., 0.], 1, 1000);
        assert_eq!(denials(&engine), Vec::<String>::new());
        fly(&mut engine, 1000);
        let terminal = &records(&engine, "infantry_rocket_terminal")[0];
        assert_eq!(terminal["terminal"], "contact", "{terminal}");
        let hit = terminal["contact"]["obstacle"].as_str().unwrap();
        assert_eq!(hit.contains("wall"), wall, "{terminal}");
        assert_eq!(hit.contains("chassis"), !wall, "{terminal}");
        let after = apc(&engine, 1 - team).health_quarter_points;
        assert_eq!(after < before, !wall, "{before} -> {after}");
    }
}

fn depot_launchers(engine: &mut Engine<Vec<u8>>) {
    let rifles = underbarrel_launchers::tests::synthetic_four_rifle_catalog();
    let guided = guided_tests::synthetic_variants();
    let actor = engine.active.as_mut().unwrap();
    let f = usize::from(actor.reservation.character.faction);
    let rifle = rifles.variants()[6 + f];
    let kit = actor.spawned_loadout.as_mut().unwrap();
    let slots = &mut kit.inventories[usize::from(kit.handle.inventory_index)].slots;
    slots[0] = Some(rifle.host_item_id);
    slots[17] = Some(rifle.attachment_item_id);
    slots[3] = Some(guided[f].item_id);
    slots[21] = Some(guided[f].stock_sight_item_id);
    engine.underbarrel_launchers = Some(Arc::new(rifles));
    engine.guided_launchers = Some(Arc::new(crate::guided_launchers::Catalog::synthetic_v212(
        guided,
    )));
}

#[test]
fn v212_static_launcher_hits_credit_the_shooter_once() {
    for gear in [17, 3] {
        let mut engine = sabotage(0, None);
        engine.v212 = Some(protocol_v212::live::Dialect::new(
            protocol_v212::OptIn::from_value(Some("1")).unwrap(),
            protocol_v212::live::LiveConfig::default(),
        ));
        depot_launchers(&mut engine);
        place_victim(&mut engine, [100., 3., 109.], 4);
        fire_equipped(
            &mut engine,
            LAUNCH,
            [0., 0., 0., 1.],
            0,
            1000,
            (gear, u32::MAX),
        );
        assert!(denials(&engine).is_empty(), "{:?}", denials(&engine));
        fly(&mut engine, 1000);
        let terminals = records(&engine, "infantry_rocket_terminal");
        assert_eq!(terminals.len(), 1, "gear {gear}: {terminals:?}");
        assert!(terminals[0]["damage_denial"].is_null(), "{terminals:?}");
        assert_eq!(victim_health(&engine), 0, "{terminals:?}");
        assert_eq!(
            engine.active.as_ref().unwrap().reward_statistics.get(&10),
            Some(&1)
        );
        assert_eq!(
            engine
                .pending_reward_batch()
                .iter()
                .filter(|event| event.kind == progression::RewardKind::EnemyKilled)
                .count(),
            1
        );
    }
}

#[test]
fn launcher_sight_1793_interdiction_guided_with_stock_sight_tracks_and_damages_apc() {
    use crate::escalation_engine_tests::{
        World,
        interdiction_ground::{SIDES, apc, started},
    };
    let files = World::new();
    let mut engine = started(&files);
    depot_launchers(&mut engine);
    engine.infantry_rockets = Some(Arc::new(catalog()));
    let actor = engine.active.as_mut().unwrap();
    let team = usize::from(actor.team());
    let stock = variant(actor.reservation.character.faction);
    let kit = actor.spawned_loadout.as_mut().unwrap();
    kit.inventories[usize::from(kit.handle.inventory_index)].slots[21] =
        Some(stock.stock_sight_item_id);
    let before = apc(&engine, 1 - team).health_quarter_points;
    let (index, x) = SIDES[1 - team];
    let target = 0x0180_0000 | u32::from(index);
    engine.collision_world = Some(apc_scene(engine.map_name(), x, false));
    fire_equipped(
        &mut engine,
        [x + 0.5, 2., 28.],
        [0., 1., 0., 0.],
        1,
        1000,
        (3, target),
    );
    assert!(denials(&engine).is_empty(), "{:?}", denials(&engine));
    engine
        .tick_infantry_rockets(Duration::from_millis(1120), 1)
        .unwrap();
    let slot = engine.active.as_ref().unwrap().infantry_rocket_state.slots[1]
        .as_ref()
        .unwrap();
    let FlightMotion::Guided(motion) = &slot.flight.motion else {
        panic!()
    };
    assert!(!motion.lost());
    assert!(motion.heading()[0] < 0.);
    fly(&mut engine, 1120);
    let terminals = records(&engine, "infantry_rocket_terminal");
    assert_eq!(terminals.len(), 1);
    assert_eq!(terminals[0]["terminal"], "contact", "{terminals:?}");
    assert!(
        apc(&engine, 1 - team).health_quarter_points < before,
        "{terminals:?}"
    );
}

fn spent_depot() -> Engine<Vec<u8>> {
    let mut engine = sabotage(1, None);
    engine.v212 = Some(protocol_v212::live::Dialect::new(
        protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        protocol_v212::live::LiveConfig::default(),
    ));
    depot_launchers(&mut engine);
    for (slot, gear) in [(0, 17), (1, 3)] {
        for shot in 0..3 {
            fire_equipped(
                &mut engine,
                LAUNCH,
                [0., 0., 0., 1.],
                slot,
                1000 + slot as u64 * 3000 + shot * 1000,
                (gear, u32::MAX),
            );
            let state = &mut engine.active.as_mut().unwrap().infantry_rocket_state;
            // Retire this synthetic shot without advancing the world.
            assert!(
                state.slots[slot as usize].take().is_some(),
                "gear {gear} shot {shot}: {:?}",
                denials(&engine)
            );
        }
    }
    let actor = engine.active.as_mut().unwrap();
    actor.tracking.server_position(
        replication::CharacterPosition {
            x: LAUNCH[0],
            y: LAUNCH[1],
            z: LAUNCH[2],
        },
        player_tracking::PositionOrigin::ServerSpawn,
        6900,
    );
    engine
}

fn swap_back(engine: &mut Engine<Vec<u8>>) {
    let actor = engine.active.as_mut().unwrap();
    let original = actor
        .equipped_loadout()
        .unwrap()
        .current_inventory()
        .unwrap()
        .clone();
    let mut other = original.clone();
    other.slots[0] = Some(777);
    other.slots[17] = None;
    for inventory in [other, original] {
        let mut kit = actor.equipped_loadout().unwrap();
        kit.single = Some(inventory);
        kit.handle.inventory_index = replication::SINGLE_INVENTORY_INDEX;
        actor.install_single_inventory(kit);
    }
}

fn over_budget_shot(engine: &mut Engine<Vec<u8>>, gear: u8, slot: u16, now: u64) {
    fire_equipped(
        engine,
        LAUNCH,
        [0., 0., 0., 1.],
        slot,
        now,
        (gear, u32::MAX),
    );
    let log = records(engine, "event").pop().unwrap();
    assert_eq!(log["decoded"]["rounds_over_budget"], true, "{log}");
    assert_eq!(log["decoded"]["rounds_remaining"], 0);
    assert!(
        engine
            .active
            .as_ref()
            .unwrap()
            .infantry_rocket_state
            .occupies(slot as u8)
    );
}

#[test]
fn v212_launcher_client_only_refill_with_short_stop_or_no_supply_catalog() {
    for touch in [false, true] {
        let mut engine = spent_depot();
        if touch {
            let (supply, request) = human_static_resupply::tests::sabotage_supply_at(LAUNCH);
            engine.profile_static_resupply = Some(supply);
            dispatch(&mut engine, &request(0), 7000).unwrap();
            dispatch(&mut engine, &request(1), 7100).unwrap();
            assert!(records(&engine, "human_static_resupply_tick").is_empty());
            assert!(denials(&engine).is_empty());
        }
        over_budget_shot(&mut engine, 17, 0, 7200);
        over_budget_shot(&mut engine, 3, 1, 7300);
    }
}

#[test]
fn v212_launcher_new_life_does_not_inherit_exchange_limit() {
    let mut engine = spent_depot();
    swap_back(&mut engine);
    engine.active.as_mut().unwrap().life = CharacterLife::Alive {
        generation: 5,
        health_quarter_points: 400,
    };
    for slot in 0..3 {
        fire_equipped(
            &mut engine,
            LAUNCH,
            [0., 0., 0., 1.],
            slot,
            7000 + u64::from(slot) * 1000,
            (17, u32::MAX),
        );
        assert!(
            engine
                .active
                .as_ref()
                .unwrap()
                .infantry_rocket_state
                .occupies(slot as u8)
        );
    }
    over_budget_shot(&mut engine, 17, 3, 10000);
}

#[test]
fn v212_launcher_swap_cannot_bypass_exhaustion_and_supply_restores_both() {
    let mut engine = spent_depot();
    let (supply, request) = human_static_resupply::tests::sabotage_supply_at(LAUNCH);
    engine.profile_static_resupply = Some(supply);
    // A rifle exchange keeps gear 3 and its stale sight in the single inventory.
    let actor = engine.active.as_mut().unwrap();
    actor.spawned_loadout.as_mut().unwrap().inventories[0].slots[21] =
        Some(variant(actor.reservation.character.faction).stock_sight_item_id);
    swap_back(&mut engine);
    fire_equipped(
        &mut engine,
        LAUNCH,
        [0., 0., 0., 1.],
        0,
        7000,
        (17, u32::MAX),
    );
    assert!(
        !engine
            .active
            .as_ref()
            .unwrap()
            .infantry_rocket_state
            .occupies(0)
    );
    assert_eq!(denials(&engine), ["launcher_ammo_empty"]);
    over_budget_shot(&mut engine, 3, 1, 7050);
    engine.drain_shared(Vec::new(), 1).unwrap();
    dispatch(&mut engine, &request(0), 7100).unwrap();
    engine
        .tick_human_static_resupply(Duration::from_millis(8100), 1)
        .unwrap();
    let state = &engine.active.as_ref().unwrap().infantry_rocket_state;
    assert_eq!(state.guided_budget.unwrap().rounds.remaining(), 3);
    assert_eq!(state.underbarrel_budgets[0].unwrap().rounds.remaining(), 3);
}

#[test]
fn underbarrel_hits_a_back_facing_wall_at_the_leading_radius() {
    // The wall triangles face +Z, and the centre stops short of the wall.
    let world = arena("wall", Some(110.));
    let sweep = CapsuleSweep {
        start: [100., 5., 109.5],
        end: [100., 5., 109.98],
        radius: 0.05,
        spine: [[0.; 3]; 2],
        associated_character: None,
        rotation: rigid_rotation([0., 0., 0., 1.]).unwrap(),
    };
    let mut budget = QUERY_BUDGET;
    let hit = static_contact(&world, &[], sweep, true, None, &mut budget)
        .unwrap()
        .unwrap();
    assert!((hit.center[2] - 109.95).abs() < 1e-8);
    assert_eq!(hit.normal, Some([0., 0., -1.]));
    assert!(
        static_contact(&world, &[], sweep, false, None, &mut budget)
            .unwrap()
            .is_none()
    );
}

fn depot_flight(engine: &mut Engine<Vec<u8>>, gear: u8) -> Flight {
    depot_launchers(engine);
    engine.v212 = Some(protocol_v212::live::Dialect::new(
        protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        protocol_v212::live::LiveConfig::default(),
    ));
    fire_equipped(engine, LAUNCH, [0., 0., 0., 1.], 0, 1000, (gear, u32::MAX));
    engine.active.as_mut().unwrap().infantry_rocket_state.slots[0]
        .take()
        .unwrap()
        .flight
}

fn planned(engine: &Engine<Vec<u8>>, flight: &Flight, elapsed: u64) -> Step {
    let now = elapsed + 1000;
    engine
        .plan_infantry_steps(
            std::slice::from_ref(flight),
            Duration::from_millis(now),
            now,
        )
        .unwrap()
        .pop()
        .unwrap()
        .unwrap()
}

#[test]
fn v212_launcher_running_victim_always_triggers_armed_contact() {
    let mut engine = sabotage(0, None);
    let initial = depot_flight(&mut engine, 17);
    for speed in [0., 2., 4., 6.] {
        for offset in 0..20 {
            for phase in 1..=20 {
                let mut flight = initial.clone();
                let mut hit = false;
                for ms in (phase..=600).step_by(50) {
                    let z = 109. + offset as f32 * 0.1 - speed * ms as f32 / 1000.;
                    place_victim(&mut engine, [100., 3., z], 400);
                    match planned(&engine, &flight, ms) {
                        Step::Move(motion) => flight.motion = motion,
                        Step::Explode {
                            contact:
                                Some(OwnedContact {
                                    obstacle: OwnedObstacleId::Dynamic { .. },
                                    ..
                                }),
                            ..
                        } => {
                            hit = true;
                            break;
                        }
                        _ => break,
                    }
                }
                assert!(hit, "speed {speed}, offset {offset}, phase {phase}");
            }
        }
    }
}

#[test]
fn v212_launcher_unarmed_round_clears_teammate_at_muzzle_and_hits_wall() {
    for z in [99.9, 100., 100.1, 100.7] {
        let mut engine = sabotage(0, Some(109.));
        engine.active.as_mut().unwrap().squad_catalog = Arc::clone(&victim(&engine).squad_catalog);
        place_victim(&mut engine, [100., 3., z], 400);
        let mut flight = depot_flight(&mut engine, 17);
        for ms in (50..=350).step_by(50) {
            let Step::Move(motion) = planned(&engine, &flight, ms) else {
                panic!("early impact at {ms}")
            };
            flight.motion = motion;
        }
        assert!(
            matches!(
                planned(&engine, &flight, 450),
                Step::Explode {
                    contact: Some(OwnedContact {
                        obstacle: OwnedObstacleId::Static { .. },
                        ..
                    }),
                    ..
                }
            ),
            "muzzle {z}"
        );
    }
}

#[test]
#[ignore = "local launcher timing probe"]
fn v212_launcher_timing() {
    for domination in [false, true] {
        let mut engine = if domination {
            super::super::tests::fixture()
        } else {
            sabotage(0, None)
        };
        let flight = depot_flight(&mut engine, 3);
        // Force all other bodies through the bounds check, even during
        // the first 50 ms when friendly muzzle contacts are excluded.
        let enemy = engine
            .peers
            .values()
            .find(|peer| peer.team() != flight.source.team)
            .unwrap();
        let squad = Arc::clone(&enemy.squad_catalog);
        engine.peers.clear();
        for i in 0..255 {
            let mut peer = human_fixture().active.unwrap();
            peer.squad_catalog = Arc::clone(&squad);
            assert_ne!(peer.team(), flight.source.team);
            peer.reservation.world = flight.source.world;
            peer.reservation.player = i + 10;
            peer.tracking.server_position(
                replication::CharacterPosition {
                    x: 25. + f32::from(i % 16) * 10.,
                    y: 3.,
                    z: 20. + f32::from(i / 16) * 10.,
                },
                player_tracking::PositionOrigin::ServerSpawn,
                1000,
            );
            engine.peers.insert(format!("synthetic-{i}"), peer);
        }
        if !domination {
            assert_eq!(engine.static_rocket_bodies(flight.source.world).len(), 256);
        }
        let flights = vec![flight; 16];
        let mut times = Vec::new();
        for _ in 0..21 {
            let start = std::time::Instant::now();
            let steps = engine
                .plan_infantry_steps(&flights, Duration::from_millis(1050), 1050)
                .unwrap();
            times.push(start.elapsed());
            for step in steps {
                assert!(matches!(step.unwrap(), Step::Move(_)));
            }
        }
        times.sort();
        eprintln!(
            "domination={domination} 16 flights x 256 characters x 50ms: median {:?}, min {:?}",
            times[10], times[0]
        );
    }
}

#[test]
fn v212_launcher_scene_overlap_is_an_armed_impact() {
    let mut engine = super::super::tests::fixture();
    let mut flight = depot_flight(&mut engine, 17);
    let Step::Move(motion) = planned(&engine, &flight, 300) else {
        panic!("free flight")
    };
    flight.motion = motion;
    let [x, y, z] = flight.motion.position().map(|v| v as f32);
    engine
        .peers
        .get_mut("synthetic-rocket-target")
        .unwrap()
        .tracking
        .server_position(
            replication::CharacterPosition {
                x,
                y: y - 1.,
                z: z + 0.2,
            },
            player_tracking::PositionOrigin::ServerSpawn,
            1300,
        );
    assert!(matches!(
        planned(&engine, &flight, 350),
        Step::Explode {
            contact: Some(OwnedContact {
                obstacle: OwnedObstacleId::Dynamic { .. },
                fraction: 0.,
                ..
            }),
            ..
        }
    ));
}

#[test]
fn bounded_launcher_search_preserves_exact_contact_times() {
    let mut seed = 0x5399_41ac_u32;
    let mut sample = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(seed) / f64::from(u32::MAX) - 0.5
    };
    let mut hits = 0;
    for i in 0..10_000 {
        let start = std::array::from_fn(|_| sample() * 10_000.);
        let delta: [f64; 3] = std::array::from_fn(|_| sample() * 6.);
        let reach = 0.4 + sample() * 0.4;
        let t = sample() + 0.5;
        let spread = if i % 2 == 0 { 1. } else { 100. };
        let a: [f64; 3] =
            std::array::from_fn(|k| delta[k].mul_add(t, start[k]) + sample() * spread);
        let core = [a, [a[0], a[1] + (sample() + 0.5) * 2., a[2]]];
        let expected = search_contact(start, delta, core, reach);
        hits += usize::from(expected.is_some());
        assert_eq!(
            first_contact(start, delta, core, reach),
            expected,
            "case {i}"
        );
    }
    assert!((1000..5000).contains(&hits));
}

#[test]
fn v212_launcher_teammate_at_muzzle_does_not_block_a_catch_up_step() {
    for domination in [false, true] {
        for gear in [17, 3] {
            let mut engine = if domination {
                super::super::tests::fixture()
            } else {
                sabotage(0, None)
            };
            let flight = depot_flight(&mut engine, gear);
            let actor = engine.active.as_ref().unwrap();
            let peer = engine.peers.values_mut().next().unwrap();
            peer.squad_catalog = Arc::clone(&actor.squad_catalog);
            assert_eq!(peer.team(), flight.source.team);
            peer.tracking.server_position(
                replication::CharacterPosition {
                    x: 100.,
                    y: 3.,
                    z: 100.1,
                },
                player_tracking::PositionOrigin::ServerSpawn,
                1000,
            );
            let Step::Move(motion) = planned(&engine, &flight, 250) else {
                panic!("muzzle contact")
            };
            assert!(motion.position()[2] > 105.);
        }
    }
}

#[test]
fn rocket_timing_1793_guided_and_rifle_impacts_follow_motion_without_waiting_for_a_sample() {
    for gear in [17, 3] {
        let mut engine = sabotage(0, None);
        engine.v212 = Some(protocol_v212::live::Dialect::new(
            protocol_v212::OptIn::from_value(Some("1")).unwrap(),
            protocol_v212::live::LiveConfig::default(),
        ));
        depot_launchers(&mut engine);
        place_victim(&mut engine, [100., 3., 109.], 4);
        fire_equipped(
            &mut engine,
            LAUNCH,
            [0., 0., 0., 1.],
            0,
            1000,
            (gear, u32::MAX),
        );
        let mut motion = Vec::new();
        for now in (1050..=2000).step_by(50) {
            let direct = engine
                .tick_infantry_rockets(Duration::from_millis(now), 1)
                .unwrap();
            let reply = engine.drain_world_frame(direct, 1).unwrap();
            let packets: Vec<_> = reply
                .iter()
                .filter(|m| m.reservation_id == "synthetic-reservation-0000")
                .map(|m| protocol::decode_hex(&m.payload_hex))
                .collect();
            let updates: Vec<_> = packets
                .iter()
                .filter_map(|p| {
                    replication::ObjectUpdate::decode_with_profile(p, engine.wire_profile).ok()
                })
                .collect();
            if victim_health(&engine) == 0 {
                let impact = updates
                    .iter()
                    .position(|u| u.header.object_type_mask == 1 << 16)
                    .unwrap();
                let hp = updates
                    .iter()
                    .position(|u| u.header.object_type_mask == 8)
                    .unwrap();
                assert!(impact < hp);
                assert_eq!(updates[impact].header.timestamp_ms, now as u32);
                assert_eq!(updates[hp].header.timestamp_ms, now as u32);
                let terminal = &records(&engine, "infantry_rocket_terminal")[0];
                super::super::tests::assert_impact(
                    &engine,
                    updates[impact].wire,
                    0,
                    &terminal["position"],
                    gear == 3,
                );
                break;
            }
            for update in updates {
                if update.header.object_type_mask == 1 << 16 {
                    let fields = projectile::decode_projectile_updates_with_profile(
                        &update,
                        engine.wire_profile,
                    )
                    .unwrap()[0]
                        .fields;
                    assert!(fields.position.is_some() && fields.state.is_none());
                    motion.push(update.header.timestamp_ms);
                }
            }
        }
        assert_eq!(victim_health(&engine), 0);
        if gear == 17 {
            assert!(motion.starts_with(&[1200]), "{motion:?}");
        }
    }
}

//! SYNTHETIC three-team bot populations (docs/three-team-design.md, "Bots"):
//! a generated floor, an Escalation profile whose team slots play factions
//! 2, 0 and 1, and two bot slots per team. No game data.
use super::*;
use crate::teams::TeamCount;

/// Team i plays `FACTIONS[i]`: the level slot is not the faction.
pub(crate) const FACTIONS: [u8; 3] = [2, 0, 1];

/// An idle three-team Escalation world with a six-bot population (two
/// slots per team, squads 0, 16 and 32) installed but not yet filled.
pub(crate) fn engine(prefix: &str) -> Engine<Vec<u8>> {
    let items = identity_tests::bootstrap_items();
    let names = crate::bot_names::Catalog::from_json(
        &serde_json::to_vec(&json!({"entries":(0..6)
            .map(|i| json!({"name":format!("{prefix} {i}")}))
            .collect::<Vec<_>>()}))
        .unwrap(),
    )
    .unwrap();
    let squads: Vec<_> = (0..3u16)
        .map(|team| {
            json!({"index":team * 16,"team":team,"platoon":0,"squad":0,
                "faction":FACTIONS[usize::from(team)],"available":[0],"default_spawn":0})
        })
        .collect();
    let spawns: spawn_catalog::SpawnCatalog = serde_json::from_value(json!({
        "format":"mag_spawn_catalog","schema_version":1,"source":"SYNTHETIC three teams",
        "active":{"map_name":"synthetic_arena","squad_index":0,"default_spawn":0,"available":[0]},
        "match_profile":{"game_type":4,"auto_assign_teams":true,"team_capacity":2,
            "squad_capacity":2,"factions":FACTIONS,"spawn_wave_ms":[20000,20000,20000],
            "initial_spawn_delay_ms":[15000,15000,15000],"maximum_points":[800,800,800],
            "has_bunkers":false,"has_objectives":false},
        "maps":[{"name":"synthetic_arena","owner_faction":0,"spawn_count":1,
            "locations":[{"index":0,"token":1,"kind":"on_foot","position":{"x":2.,"y":0.,"z":2.}}],
            "squads":squads}]}))
    .unwrap();
    let resources = EngineResources::for_application(
        std::sync::Arc::new(items),
        spawns,
        None,
        crate::resources::tests::wire_profiles(),
        20231,
    )
    .unwrap()
    .with_bot_names(names);
    let mut engine = Engine::from_resources(Vec::new(), 100_000, resources);
    let world = json!({"format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
        "metadata":{"map_name":"synthetic_arena","build":"synthetic","coverage":"provisional",
            "provenance":["Synthetic three-team floor"],"unknowns":["Not a game map"],
            "physics_regions":[{"min":[-1.,-5.,-1.],"max":[21.,8.,21.],"ground_verified":true,
                "obstacles_verified":true,"provenance":["Synthetic floor"]}]},
        "instances":[{"id":"floor","vertices_xyz":[[0.,0.,0.],[20.,0.,0.],[20.,0.,20.],[0.,0.,20.]],
            "triangles":[[0,2,1],[0,3,2]]}]});
    engine = engine.with_collision_world(
        collision::CollisionWorld::from_bytes(
            &serde_json::to_vec(&world).unwrap(),
            collision::CollisionLimits::default(),
        )
        .unwrap(),
    );
    engine.with_bot_population(population(), 6).unwrap()
}

/// Two slots per team, 4 m apart on the floor.
pub(crate) fn population() -> BotPopulation {
    let slots: Vec<_> = (0..6u8)
        .map(|i| json!({"team":i / 2,"position":{"x":2. + 3. * f32::from(i),"y":0.,"z":2.}}))
        .collect();
    serde_json::from_value(json!({"format":"mag_bot_population_v1",
        "map_name":"synthetic_arena","firearms":{"enabled":false},"slots":slots}))
    .unwrap()
}

fn per_team(engine: &Engine<Vec<u8>>) -> [usize; 3] {
    let mut counts = [0; 3];
    for bot in engine.bot_registry.bots.values() {
        counts[usize::from(bot.target.squad.team())] += 1;
    }
    counts
}

fn records(engine: &Engine<Vec<u8>>, op: &str) -> Vec<Value> {
    String::from_utf8_lossy(&engine.writer)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|row| row["op"] == op)
        .collect()
}

#[test]
fn a_three_team_population_fills_every_team_with_its_own_faction_and_squads() {
    let mut engine = engine("Three Fill");
    assert_eq!(engine.team_count(), TeamCount::THREE);
    engine
        .reconcile_bot_population(Duration::ZERO, 1, &mut Default::default())
        .unwrap();
    assert_eq!(per_team(&engine), [2, 2, 2]);
    for bot in engine.bot_registry.bots.values() {
        let team = bot.target.squad.team();
        // Squads 0, 16 and 32: team × 16.
        assert_eq!(bot.target.squad.squad_index(), u16::from(team) * 16);
        assert_eq!(bot.target.faction, FACTIONS[usize::from(team)]);
        assert_eq!(
            engine.bot_registry.squad_of(bot.target.object_index),
            u16::from(team) * 16
        );
    }
    let spawns = records(&engine, "bot_population_spawn");
    assert_eq!(spawns.len(), 6);
    assert_eq!(spawns.iter().filter(|r| r["team"] == 2).count(), 2);
    assert!(spawns.iter().any(|r| r["squad_index"] == 32));
    // Every team's bots started a wave clock of their own team.
    assert!(engine.team_waves.iter().all(Option::is_some));
    assert_eq!(engine.team_waves.len(), 3);
    assert!(engine.bot_registry.sides_started.iter().all(|s| *s));
    // Each team's spawn delay: the profile's 15 s first wave, then 20 s.
    let clock = engine.team_waves[2].unwrap();
    assert_eq!(clock.first_deadline, Duration::from_secs(15));
    assert_eq!(clock.period, Duration::from_secs(20));
}

#[test]
fn populations_shrink_from_the_fullest_side_and_grow_from_the_emptiest() {
    let sides = |counts: &[usize]| {
        counts
            .iter()
            .enumerate()
            .map(|(team, count)| (team as u8, *count))
            .collect::<Vec<_>>()
    };
    // Two teams: exactly the earlier rule (retire from team 0 only when it
    // has more; fill team 0 first unless it has more).
    for a in 0..4 {
        for b in 0..4 {
            let two = sides(&[a, b]);
            assert_eq!(fullest_side(two.iter().copied()), if a > b { 0 } else { 1 });
            let preferred = if a <= b { 0 } else { 1 };
            assert_eq!(fill_order(two.iter().copied()), [preferred, 1 - preferred]);
        }
    }
    // Three teams: ties go to the higher team when retiring and to the
    // lower team when filling.
    assert_eq!(fullest_side(sides(&[2, 2, 2]).into_iter()), 2);
    assert_eq!(fullest_side(sides(&[2, 2, 1]).into_iter()), 1);
    assert_eq!(fullest_side(sides(&[3, 2, 2]).into_iter()), 0);
    assert_eq!(fill_order(sides(&[1, 1, 1]).into_iter()), [0, 1, 2]);
    assert_eq!(fill_order(sides(&[2, 1, 1]).into_iter()), [1, 2, 0]);
    assert_eq!(fill_order(sides(&[2, 2, 0]).into_iter()), [2, 0, 1]);
}

#[test]
fn a_dead_third_team_bot_respawns_on_its_own_teams_wave() {
    let mut engine = engine("Three Wave");
    engine
        .reconcile_bot_population(Duration::ZERO, 1, &mut Default::default())
        .unwrap();
    let id = *engine
        .bot_registry
        .bots
        .iter()
        .find(|(_, b)| b.target.squad.team() == 2)
        .unwrap()
        .0;
    let bot = engine.bot_registry.bots.get_mut(&id).unwrap();
    bot.health = 0;
    bot.target.runtime.as_mut().unwrap().since = Duration::from_secs(16);
    let delays = engine.match_profile().spawn_wave_ms;
    assert_eq!(delays, [20000, 20000, 20000]);
    // Team 2's clock: 15 s, then every 20 s; a death at 16 s waits for 35 s.
    assert_eq!(
        engine
            .due_bot_respawn(id, Duration::from_secs(34), delays)
            .unwrap(),
        None
    );
    assert_eq!(
        engine
            .due_bot_respawn(id, Duration::from_secs(35), delays)
            .unwrap(),
        Some(Duration::from_secs(35))
    );
    // Without a running clock the team's own delay applies.
    engine.team_waves[2] = None;
    assert_eq!(
        engine
            .due_bot_respawn(id, Duration::from_secs(36), delays)
            .unwrap(),
        Some(Duration::from_secs(36))
    );
}

#[test]
fn bot_slots_must_play_a_team_the_world_has() {
    // A third team's slot or squad in a two-team world is refused at install.
    let mut config = identity_tests::engine("Two Teams")
        .bot_registry
        .config
        .take()
        .unwrap();
    config.slots[1].team = 2;
    assert_eq!(
        identity_tests::engine("Two Teams")
            .with_bot_population(config.clone(), 2)
            .err(),
        Some("invalid_bot_team")
    );
    // Teams beyond three are refused when the file loads.
    config.slots[1].team = 3;
    assert_eq!(config.validate(), Err("invalid_bot_team"));
    // A slot's bound squad belongs to its team.
    let mut bound = population();
    bound.slots[4].squad = Some(16);
    bound.slots[4].source_spawn = Some(0);
    assert_eq!(bound.validate(), Err("bot_spawn_binding_team_mismatch"));
    bound.slots[4].squad = Some(32);
    assert_eq!(bound.validate(), Ok(()));
    // Too few slots for a team's share of the bots.
    let mut short = population();
    short.slots.truncate(5);
    let mut world = engine("Three Short");
    world.bot_registry = Default::default();
    assert_eq!(
        world.with_bot_population(short, 6).err(),
        Some("bot_population_insufficient_slots")
    );
}

#[test]
fn the_third_teams_squads_and_factions_resolve_for_spawn_choices() {
    let engine = engine("Three Squads");
    assert_eq!(engine.bot_squad_team(32), Some(2));
    assert_eq!(engine.bot_squad_team(47), Some(2));
    assert_eq!(engine.bot_squad_team(48), None);
    let two = identity_tests::engine("Two Squads");
    assert_eq!(two.bot_squad_team(16), Some(1));
    assert_eq!(two.bot_squad_team(32), None);
    // The third team's spawn interval resolves (no strategics in Escalation).
    assert_eq!(engine.strategic_spawn_interval(2, 20000), Ok(20000));
    assert_eq!(
        two.strategic_spawn_interval(2, 20000),
        Err("invalid_strategic_spawn_interval")
    );
}

#[test]
fn starting_loadouts_and_kits_must_cover_every_teams_faction() {
    let mut engine = engine("Synthetic Cover");
    let missing = Err("bootstrap_catalog_missing_match_faction");
    let load = |factions: &[u8], engine: &Engine<Vec<u8>>| {
        identity_tests::bootstrap_items_for(factions)
            .validate_bootstrap_profile(&engine.match_profile())
    };
    assert_eq!(load(&[0, 1, 2], &engine), Ok(()));
    for absent in FACTIONS {
        let rest: Vec<u8> = (0..3).filter(|f| *f != absent).collect();
        assert_eq!(load(&rest, &engine), missing, "faction {absent}");
    }

    // Team 2 plays faction 1: neither of the first two teams names it.
    engine.item_catalog = crate::bot_kits::tests::items();
    let mut kits = crate::bot_kits::tests::document();
    kits["factions"]
        .as_array_mut()
        .unwrap()
        .retain(|row| row["faction"] != FACTIONS[2]);
    let kits = crate::bot_kits::Catalog::from_json(&serde_json::to_vec(&kits).unwrap()).unwrap();
    assert_eq!(
        engine.install_bot_kits(Some(std::sync::Arc::new(kits))),
        Err("bot_kits_missing_match_faction")
    );
    engine
        .install_bot_kits(Some(std::sync::Arc::new(crate::bot_kits::tests::catalog())))
        .unwrap();
}

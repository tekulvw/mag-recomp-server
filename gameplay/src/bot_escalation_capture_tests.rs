//! SYNTHETIC Escalation bots on a generated floor and navmesh: a three-team
//! world with only bots on the points, no objective catalog (Escalation has
//! none), and capture points whose triggers are small authored boxes. The
//! whole world tick runs; nothing places a bot by hand. No game data.
use super::*;
use crate::bot_registry::BotPopulation;
use crate::escalation_config::Token;
use crate::escalation_objectives::PointState;

/// Team i plays `FACTIONS[i]`.
const FACTIONS: [u8; 3] = [2, 0, 1];
const A: Token = Token(0xa1);
/// A's trigger: a 3.5 m × 1 m × 3.5 m box on the floor, about 20 m from the
/// spawns (the bots' attack roles stand 3 m and more from its centre).
const A_AT: [f32; 3] = [40., 0., 40.];

fn geometry_hash(vertices: &[[f64; 3]], triangles: &[[u32; 3]]) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"MAG-NAV-GEOMETRY-v1\0");
    hash.update((vertices.len() as u32).to_le_bytes());
    hash.update((triangles.len() as u32).to_le_bytes());
    for x in vertices.iter().flatten() {
        hash.update((*x as f32).to_le_bytes());
    }
    for index in triangles.iter().flatten() {
        hash.update(index.to_le_bytes());
    }
    format!("{:x}", hash.finalize())
}

/// The synthetic Escalation config with A, B, C and D as authored trigger
/// boxes on the floor.
fn config() -> crate::escalation_config::Config {
    let mut config = crate::escalation_config::tests::synthetic();
    config["map_name"] = json!("synthetic_arena");
    for (key, at) in [
        ("a", A_AT),
        ("b", [80., 0., 40.]),
        ("c", [60., 0., 80.]),
        ("d", [60., 0., 60.]),
    ] {
        let point = &mut config["objectives"][key];
        point["position"] = json!(at);
        point["maximum_distance_m"] = json!(1.0);
        point["distance_policy"] = json!("authored_trigger_box");
        point["trigger_volumes"] = json!([{"centre":at,
            "axes":[[1.,0.,0.],[0.,1.,0.],[0.,0.,1.]],"half_extents":[1.75,0.5,1.75]}]);
    }
    crate::escalation_config::Config::from_json(&config.to_string()).unwrap()
}

/// A 120 m floor and navmesh, two bots per team near (20, 20), the
/// Escalation rules for the map, and one ready human far from every point
/// (the bot world runs once a human has entered).
fn world() -> Engine<Vec<u8>> {
    let items = crate::bot_registry::identity_tests::bootstrap_items();
    let names = crate::bot_names::Catalog::from_json(
        &serde_json::to_vec(&json!({"entries":(0..6)
            .map(|i| json!({"name":format!("Synthetic Escalation {i}")}))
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
        "format":"mag_spawn_catalog","schema_version":1,"source":"SYNTHETIC escalation bots",
        "active":{"map_name":"synthetic_arena","squad_index":0,"default_spawn":0,"available":[0]},
        "match_profile":{"game_type":4,"auto_assign_teams":true,"team_capacity":4,
            "squad_capacity":4,"factions":FACTIONS,"spawn_wave_ms":[20000,20000,20000],
            "initial_spawn_delay_ms":[15000,15000,15000],"maximum_points":[800,800,800],
            "has_bunkers":false,"has_objectives":false},
        "maps":[{"name":"synthetic_arena","owner_faction":0,"spawn_count":1,
            "locations":[{"index":0,"token":1,"kind":"on_foot","position":{"x":20.,"y":0.,"z":20.}}],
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
    let mut engine = Engine::from_resources(Vec::new(), 1_000_000, resources);
    engine.maximum_players = 8;
    let floor = [
        [0., 0., 0.],
        [120., 0., 0.],
        [120., 0., 120.],
        [0., 0., 120.],
    ];
    let world = collision::CollisionWorld::from_bytes(
        &serde_json::to_vec(&json!({"format":"mag_collision_world","schema_version":1,
            "coordinate_space":"world",
            "metadata":{"map_name":"synthetic_arena","build":"synthetic","coverage":"provisional",
                "provenance":["Synthetic Escalation floor"],"unknowns":["Not a game map"],
                "physics_regions":[{"min":[-1.,-5.,-1.],"max":[121.,20.,121.],"ground_verified":true,
                    "obstacles_verified":true,"provenance":["Synthetic floor"]}]},
            "instances":[{"id":"floor","vertices_xyz":floor,"triangles":[[0,2,1],[0,3,2]]}]}))
        .unwrap(),
        collision::CollisionLimits::default(),
    )
    .unwrap();
    let walk = vec![
        [1., 0., 1.],
        [119., 0., 1.],
        [119., 0., 119.],
        [1., 0., 119.],
    ];
    let triangles = vec![[0, 2, 1], [0, 3, 2]];
    let artifact = navmesh::bake(navmesh::BakeInput {
        format: "mag_navmesh_bake_input_v1".into(),
        map_name: "synthetic_arena".into(),
        world_sha256: world.source_sha256().into(),
        geometry_sha256: geometry_hash(&walk, &triangles),
        bounds: navmesh::Bounds {
            min: [-1., -1., -1.],
            max: [121., 4., 121.],
        },
        physics_regions: world.metadata().physics_regions.clone(),
        vertices: walk.iter().map(|p| p.map(|x| x as f32)).collect(),
        triangles,
    })
    .unwrap();
    let mesh = navmesh::NavMesh::load(artifact, world.source_sha256(), "synthetic_arena").unwrap();
    engine = engine.with_collision_world(world).with_navmesh_world(mesh);
    let slots: Vec<_> = (0..6u8)
        .map(|i| json!({"team":i / 2,"position":{"x":14. + 2. * f32::from(i),"y":0.,"z":20.}}))
        .collect();
    let population: BotPopulation =
        serde_json::from_value(json!({"format":"mag_bot_population_v1",
        "map_name":"synthetic_arena","autonomous":true,"firearms":{"enabled":false},"slots":slots}))
        .unwrap();
    let mut engine = engine
        .with_bot_population(population, 6)
        .unwrap_or_else(|reason| panic!("{reason}"));
    engine
        .bot_registry
        .config
        .as_mut()
        .unwrap()
        .objective_policy
        .as_mut()
        .unwrap()
        .interactions_enabled = true;
    engine.wire_profile = engine
        .wire_profile
        .with_team_count(crate::teams::TeamCount::THREE)
        .unwrap();
    engine.escalation_config = Some(std::sync::Arc::new(config()));
    engine.escalation = engine.fresh_escalation().unwrap();
    assert!(engine.escalation.is_some());
    assert!(engine.objective_catalog.is_none());
    let reserve = engine.handle(
        Request::Reserve {
            v: BRIDGE_VERSION,
            request_id: "synthetic-escalation-reserve".into(),
            reservation_id: "synthetic-escalation-observer".into(),
            world_id: 1,
            player_id: 0,
            account_id: 1,
            session_key: "aaaaaaaaaaaaaaaa".into(),
            access_key: "bbbbbbbbbbbbbbbb".into(),
            character: serde_json::from_value(json!({"name":"Synthetic Observer",
                "faction":2,"head":0,"voice":0,"universe_id":26,"character_id":1}))
            .unwrap(),
        },
        Duration::ZERO,
        1,
    );
    assert!(reserve.ok, "{:?}", reserve.error);
    crate::spawn_progression::ready(engine.active.as_mut().unwrap());
    engine
        .reconcile_bot_population(Duration::ZERO, 1, &mut Default::default())
        .unwrap();
    // The observer takes one of its team's places.
    let mut teams = [0; 3];
    for bot in engine.bot_registry.bots.values() {
        teams[usize::from(bot.target.squad.team())] += 1;
    }
    assert!(teams.iter().all(|n| *n > 0), "{teams:?}");
    // Settle every body on the floor, as the first movement tick would.
    let body = bot_physics::Body::default();
    let terrain =
        bot_physics::WorldTerrain::new(engine.collision_world.as_ref(), engine.map_name()).unwrap();
    let settled: Vec<_> = engine
        .bot_registry
        .bots
        .iter()
        .map(|(&id, b)| {
            let p = b.target.runtime.unwrap().position;
            let start = terrain
                .start_motion([p.x.into(), 0.5, p.z.into()], body)
                .unwrap();
            (id, terrain.advance(start, [0.; 3], 1., body).unwrap())
        })
        .collect();
    for (id, motion) in settled {
        let runtime = engine
            .bot_registry
            .bots
            .get_mut(&id)
            .unwrap()
            .target
            .runtime
            .as_mut()
            .unwrap();
        runtime.physics_motion = Some(motion);
        runtime.position.y = motion.position[1] as f32;
    }
    engine.match_started = true;
    engine.match_epoch = Some(Duration::ZERO);
    engine.enable_world_ticks();
    engine
}

fn records(engine: &Engine<Vec<u8>>, op: &str) -> Vec<Value> {
    String::from_utf8_lossy(&engine.writer)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|row| row["op"] == op)
        .collect()
}

/// Run whole world ticks every 100 ms from `from_ms` until `done` holds
/// (returning that time) or `to_ms` passes.
fn run_until(
    engine: &mut Engine<Vec<u8>>,
    from_ms: u64,
    to_ms: u64,
    done: impl Fn(&Engine<Vec<u8>>) -> bool,
) -> Option<u64> {
    (from_ms..=to_ms).step_by(100).find(|&ms| {
        let response =
            engine.tick_world(Duration::from_millis(ms), ms / 1000, format!("tick-{ms}"));
        assert!(response.ok, "{:?}", response.error);
        done(engine)
    })
}

fn a_point(engine: &Engine<Vec<u8>>) -> &crate::escalation_objectives::Point {
    engine.escalation.as_ref().unwrap().game().point(A).unwrap()
}

/// Bots walk from their spawns to A, an operator steps into its 1 m tall
/// trigger and captures it through the Escalation rules, and the holding
/// team's bleed starts. No human acts on any point.
#[test]
fn bots_alone_walk_into_a_trigger_capture_it_and_start_the_bleed() {
    let mut engine = world();
    let done = run_until(&mut engine, 100, 90_000, |e| {
        a_point(e).published().state == PointState::Completed
    });
    assert!(
        done.is_some(),
        "A never captured: {:?} {:?}",
        records(&engine, "bot_objective_operator"),
        records(&engine, "bot_objective_waiting")
    );
    let team = a_point(&engine).held_by().unwrap();
    // The capture was a bot's request through the rules, made by the bot
    // drafted to operate A.
    let actions = records(&engine, "bot_objective_action");
    assert!(
        actions
            .iter()
            .any(|a| a["reason"] == "escalation_request_accepted"
                && a["objective"] == 1
                && a["team"] == team
                && a["action"] == protocol::ObjectiveInteractionKind::Activate as u8),
        "{actions:?}"
    );
    assert!(
        records(&engine, "bot_objective_operator")
            .iter()
            .any(|r| r["objective"] == 1 && r["selected"] == true)
    );
    // One hold: the holding team bleeds.
    let bleeds = records(&engine, "escalation_event");
    assert!(
        bleeds
            .iter()
            .any(|e| e["event"] == "bleed" && e["team"] == team && e["points"] == 15),
        "{bleeds:?}"
    );
    assert_eq!(
        engine.escalation.as_ref().unwrap().game().bleeds()[usize::from(team)].points,
        15
    );
    assert_eq!(
        engine.bot_escalation_board().unwrap().points[0].owner,
        Some(team)
    );
}

/// Team 0 holds A (the prehold lever). Team 1 takes it over: A owns on
/// activation, so the rules already name team 1 its owner while the
/// capture runs. Team 0's bot still sees its point under attack, walks
/// into the trigger and stops the capture before it completes.
#[test]
fn a_defending_bot_stops_a_capture_of_its_teams_point() {
    use crate::escalation_objectives::{Action, Actor};
    let mut engine = world();
    engine
        .escalation
        .as_mut()
        .unwrap()
        .set_prehold(vec![(0, A)])
        .unwrap();
    run_until(&mut engine, 100, 100, |_| true);
    assert_eq!(a_point(&engine).held_by(), Some(0));
    let (&id, bot) = engine
        .bot_registry
        .bots
        .iter()
        .find(|(_, b)| b.target.squad.team() == 1)
        .unwrap();
    let capturer = Actor {
        character: id,
        generation: u64::from(bot.target.runtime.unwrap().generation),
        team: 1,
    };
    let game = engine.escalation.as_mut().unwrap();
    game.request(A, Action::Capture, capturer, true, 200)
        .unwrap();
    game.tick(3_200, |_| true);
    assert_eq!(a_point(&engine).published().state, PointState::Activated);
    assert_eq!(a_point(&engine).owner(), Some(1));
    // The capture would complete at 23.2 s.
    let stopped = run_until(&mut engine, 3_300, 23_100, |e| {
        a_point(e).published().state == PointState::Deactivated
    });
    assert!(
        stopped.is_some(),
        "A was not defended: {:?} {:?}",
        records(&engine, "bot_objective_operator"),
        records(&engine, "bot_objective_action")
    );
    assert_eq!(a_point(&engine).held_by(), Some(0));
    let actions = records(&engine, "bot_objective_action");
    assert!(
        actions.iter().any(|a| a["team"] == 0
            && a["objective"] == 1
            && a["action"] == protocol::ObjectiveInteractionKind::Deactivate as u8),
        "{actions:?}"
    );
}

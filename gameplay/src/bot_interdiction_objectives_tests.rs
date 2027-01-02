//! SYNTHETIC Interdiction bots: boards built from the rules, and whole world
//! ticks on a generated floor and navmesh where only bots act on the posts.
//! No game data.
use super::*;
use crate::bot_escalation_objectives::Goal;
use crate::bot_registry::BotPopulation;
use crate::escalation_objectives::{Action, Actor};
use crate::interdiction_config::Token;
use crate::teams::PerTeam;
use protocol::ObjectiveInteractionKind::{Activate, Deactivate};
use replication::ObjectiveState as S;

const MAP: &str = "synthetic_arena";
/// Post 0's trigger: a 3.5 m × 1 m × 3.5 m box on the floor, about 20 m
/// from the spawns. Posts 1 and 2 are further away.
const POSTS: [[f32; 3]; 3] = [[40., 0., 40.], [80., 0., 40.], [60., 0., 80.]];
const FIRST: Token = Token(1);

fn config_json() -> Value {
    let mut config = crate::interdiction_config::tests::synthetic();
    config["map_name"] = json!(MAP);
    for (i, at) in POSTS.iter().enumerate() {
        let post = &mut config["objectives"][i];
        post["position"] = json!(at);
        post["activate_ms"] = json!(3000);
        post["complete_ms"] = json!(20000);
        post["deactivate_ms"] = json!(3000);
        post["maximum_distance_m"] = json!(1.0);
        post["distance_policy"] = json!("authored_trigger_box");
        post["trigger_volumes"] = json!([{"centre":at,
            "axes":[[1.,0.,0.],[0.,1.,0.],[0.,0.,1.]],"half_extents":[1.75,0.5,1.75]}]);
    }
    config["rules"]["starting_points"] = json!([1000, 1000]);
    config["rules"]["bleed_interval_ms"] = json!(15000);
    config["rules"]["clock_ms"] = json!(1_200_000);
    config["rules"]["restart_bleed_on_recheck"] = json!(false);
    config
}

fn config() -> crate::interdiction_config::Config {
    crate::interdiction_config::Config::from_json(&config_json().to_string()).unwrap()
}

fn actor(character: u16, team: u8) -> Actor {
    Actor {
        character,
        generation: 1,
        team,
    }
}

fn board(game: &crate::interdiction_rules::Interdiction) -> Board {
    Board::from_interdiction(game, &config()).unwrap()
}

#[test]
fn the_board_shows_settled_holders_and_running_captures_with_a_locked_placeholder() {
    let config = config();
    let mut game = crate::interdiction_rules::Interdiction::new(&config);
    game.start(0).unwrap();
    let start = board(&game);
    assert_eq!(start.holder(), None);
    assert!(start.points[3].locked);
    assert_eq!(start.points[3].objective, NO_PRIMARY);
    assert_eq!(start.points_left, PerTeam::from([1000, 1000]));
    for team in 0..2 {
        // Every neutral post is a capture goal for both teams, in post order.
        assert_eq!(
            start.goals(team),
            [Goal::Capture(0), Goal::Capture(1), Goal::Capture(2)]
        );
        assert_eq!(start.interaction(0, team), Some(Activate));
        assert_eq!(start.interaction(NO_PRIMARY, team), None);
    }
    assert_eq!(start.squad_goal(16 + 4 + 1), Some(Goal::Capture(2)));

    // Team 0 starts a capture of post 0: team 1 sees its stake under
    // attack and is told to stop it first; team 0 keeps working it.
    game.request(FIRST, Action::Capture, actor(5, 0), true, 100)
        .unwrap();
    let activating = board(&game);
    assert_eq!(activating.points[0].owner, Some(1));
    assert_eq!(activating.points[0].capturing, Some(0));
    assert_eq!(activating.goals(1)[0], Goal::Defend(0));
    assert_eq!(activating.interaction(0, 1), Some(Deactivate));
    // Team 0 keeps post 0 where it was among its goals.
    assert!(activating.points[0].neutral_capture);
    assert_eq!(
        activating.goals(0),
        [Goal::Capture(0), Goal::Capture(1), Goal::Capture(2)]
    );

    // Past the activation hold the capture runs on its own; team 1 may stop
    // it (and would then hold the post).
    game.tick_with_contact(3_100, |_, _| true);
    assert_eq!(game.point(FIRST).unwrap().published().state, S::Activated);
    let activated = board(&game);
    assert_eq!(activated.interaction(0, 1), Some(Deactivate));
    game.request(FIRST, Action::Stop, actor(9, 1), true, 4_000)
        .unwrap();
    // While team 1's stop runs the board is unchanged: team 1's operator
    // keeps defending, team 0 keeps attacking the stopper.
    let stopping = board(&game);
    assert_eq!(stopping, activated);
    assert_eq!(stopping.goals(1)[0], Goal::Defend(0));
    game.tick_with_contact(7_100, |_, _| true);
    assert_eq!(game.point(FIRST).unwrap().published().state, S::Deactivated);
    // Team 1 holds post 0 settled: it guards it last; team 0 attacks it
    // after the neutral posts.
    let held = board(&game);
    assert_eq!(held.points[0].owner, Some(1));
    assert_eq!(held.points[0].capturing, None);
    assert_eq!(held.interaction(0, 1), None);
    assert_eq!(held.interaction(0, 0), Some(Activate));
    assert_eq!(
        held.goals(0),
        [Goal::Capture(1), Goal::Capture(2), Goal::Capture(0)]
    );
    assert_eq!(
        held.goals(1),
        [Goal::Capture(1), Goal::Capture(2), Goal::Defend(0)]
    );
}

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

/// A 120 m floor and navmesh, two bots per team near (20, 20), the
/// Interdiction rules for the map, and one ready human far from every post
/// (the bot world runs once a human has entered).
fn world() -> Engine<Vec<u8>> {
    let items = crate::bot_registry::identity_tests::bootstrap_items();
    let names = crate::bot_names::Catalog::from_json(
        &serde_json::to_vec(&json!({"entries":(0..6)
            .map(|i| json!({"name":format!("Synthetic Interdiction {i}")}))
            .collect::<Vec<_>>()}))
        .unwrap(),
    )
    .unwrap();
    let squads: Vec<_> = (0..2u16)
        .map(|team| {
            let faction = [2, 1][usize::from(team)];
            json!({"index":team * 16,"team":team,"platoon":0,"squad":0,
                "faction":faction,"available":[0],"default_spawn":0})
        })
        .collect();
    let spawns: spawn_catalog::SpawnCatalog = serde_json::from_value(json!({
        "format":"mag_spawn_catalog","schema_version":1,"source":"SYNTHETIC interdiction bots",
        "active":{"map_name":MAP,"squad_index":0,"default_spawn":0,"available":[0]},
        "match_profile":{"game_type":crate::teams::INTERDICTION_GAME_TYPE,
            "auto_assign_teams":true,"team_capacity":4,"squad_capacity":4,"factions":[2,1],
            "spawn_wave_ms":[20000,20000],"initial_spawn_delay_ms":[15000,15000],
            "maximum_points":[1000,1000],"has_bunkers":false,"has_objectives":false},
        "maps":[{"name":MAP,"owner_faction":1,"spawn_count":1,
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
            "metadata":{"map_name":MAP,"build":"synthetic","coverage":"provisional",
                "provenance":["Synthetic Interdiction floor"],"unknowns":["Not a game map"],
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
        map_name: MAP.into(),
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
    let mesh = navmesh::NavMesh::load(artifact, world.source_sha256(), MAP).unwrap();
    engine = engine.with_collision_world(world).with_navmesh_world(mesh);
    let slots: Vec<_> = (0..4u8)
        .map(|i| json!({"team":i / 2,"position":{"x":14. + 2. * f32::from(i),"y":0.,"z":20.}}))
        .collect();
    let population: BotPopulation =
        serde_json::from_value(json!({"format":"mag_bot_population_v1",
        "map_name":MAP,"autonomous":true,"firearms":{"enabled":false},"slots":slots}))
        .unwrap();
    let mut engine = engine
        .with_bot_population(population, 4)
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
    engine.interdiction_config = Some(std::sync::Arc::new(config()));
    engine.interdiction = engine.fresh_interdiction().unwrap();
    assert!(engine.interdiction.is_some());
    assert!(engine.objective_catalog.is_none());
    let reserve = engine.handle(
        Request::Reserve {
            v: BRIDGE_VERSION,
            request_id: "synthetic-interdiction-reserve".into(),
            reservation_id: "synthetic-interdiction-observer".into(),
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
    let mut teams = [0; 2];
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

fn first_state(engine: &Engine<Vec<u8>>) -> S {
    engine
        .interdiction
        .as_ref()
        .unwrap()
        .point(FIRST)
        .unwrap()
        .published()
        .state
}

/// Bots walk from their spawns to the nearest post, an operator steps into
/// its trigger and captures it through the Interdiction rules, and the other
/// team's tickets start to bleed. No human acts on any post.
#[test]
fn bots_alone_walk_into_a_post_capture_it_and_bleed_the_other_team() {
    let mut engine = world();
    let done = run_until(&mut engine, 100, 120_000, |e| {
        matches!(first_state(e), S::Completed | S::Deactivated)
    });
    assert!(
        done.is_some(),
        "post 0 never captured: {:?} {:?} {:?}",
        first_state(&engine),
        records(&engine, "bot_objective_operator"),
        records(&engine, "bot_objective_waiting")
    );
    let holder = match first_state(&engine) {
        S::Completed => 0,
        _ => 1,
    };
    let actions = records(&engine, "bot_objective_action");
    assert!(
        actions
            .iter()
            .any(|a| a["reason"] == "interdiction_request_accepted"
                && a["objective"] == 0
                && a["action"] == Activate as u8),
        "{actions:?}"
    );
    assert!(
        records(&engine, "bot_objective_operator")
            .iter()
            .any(|r| r["objective"] == 0 && r["selected"] == true)
    );
    let board = engine.bot_escalation_board().unwrap();
    assert_eq!(board.points[0].owner, Some(holder));
    // A held post bleeds the other team 14 tickets every 15 s (the bots
    // may trade the post meanwhile; the bleed keeps its first deadline).
    let settled = done.unwrap();
    run_until(&mut engine, settled + 100, settled + 15_100, |_| false);
    let scores = engine.interdiction.as_ref().unwrap().scores();
    assert!(scores[0] + scores[1] <= 2000 - 14, "{scores:?}");
}

/// Team 1 has a running capture of post 0 (past its activation hold). Team
/// 0's bots see the post under attack, one walks into the trigger and stops
/// the capture before it completes, which settles the post for team 0.
#[test]
fn a_bot_stops_the_other_teams_running_capture_and_takes_the_post() {
    let mut engine = world();
    run_until(&mut engine, 100, 100, |_| true);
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
    let game = engine.interdiction.as_mut().unwrap();
    game.request(FIRST, Action::Capture, capturer, true, 200)
        .unwrap();
    game.tick_with_contact(3_200, |_, _| true);
    assert_eq!(first_state(&engine), S::Retaken);
    // The capture would complete at 23.2 s.
    let stopped = run_until(&mut engine, 3_300, 23_100, |e| {
        first_state(e) == S::Completed
    });
    assert!(
        stopped.is_some(),
        "post 0 was not stopped: {:?} {:?} {:?}",
        first_state(&engine),
        records(&engine, "bot_objective_operator"),
        records(&engine, "bot_objective_action")
    );
    let actions = records(&engine, "bot_objective_action");
    assert!(
        actions.iter().any(|a| a["team"] == 0
            && a["objective"] == 0
            && a["action"] == Deactivate as u8
            && a["reason"] == "interdiction_request_accepted"),
        "{actions:?}"
    );
}

#[test]
fn interaction_reach_interdiction_bot_starts_holds_and_releases_at_its_own_limit() {
    let mut engine = world();
    crate::objective_control::trigger_box_tests::enable_v212(&mut engine);
    engine.tick_match_clock(Duration::ZERO, 1).unwrap();
    let id = *engine.bot_registry.bots.keys().next().unwrap();
    for (ms, gap, held) in [(100, 0.40, true), (200, 0.49, true), (300, 0.52, false)] {
        let runtime = engine
            .bot_registry
            .bots
            .get_mut(&id)
            .unwrap()
            .target
            .runtime
            .as_mut()
            .unwrap();
        runtime.position.x = POSTS[0][0] + 1.75 + gap;
        runtime.position.z = POSTS[0][2];
        engine
            .tick_match_clock(Duration::from_millis(ms), 1)
            .unwrap();
        let point = engine.interdiction.as_ref().unwrap().point(FIRST).unwrap();
        assert_eq!(point.holder().is_some(), held, "gap={gap}");
    }
}

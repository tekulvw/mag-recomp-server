//! SYNTHETIC: a squad of bots drives its APC down the straight road and its
//! gunner aims at an enemy, while some clients take no updates: one on its
//! deploy screen, and one that has not been sent the vehicles yet. In the end
//! each shows what a client that joins now is sent.
use super::*;
use crate::spawn_progression::tests::ground_vehicle_runtime::{
    domination_ground_driver::{client_packet, empty_update, joining, ready_on_foot_for},
    ground_deploy_screen::View,
};
use crate::spawn_progression::tests::{from_deploy_screen, to_deploy_screen};

/// These players' clients: one that takes every update, one on its deploy
/// screen, and one that is there before it has the list of vehicles.
const STAYS: u16 = 30;
const AWAY: u16 = 31;
const WITHOUT: u16 = 32;
const EVERYONE: [u16; 3] = [STAYS, AWAY, WITHOUT];

struct Scene {
    engine: World,
    bots: Vec<u16>,
    now: u64,
    seen: BTreeMap<u16, (View, Client)>,
}

fn scene() -> Scene {
    let (engine, bots) = landing(&ROUND_IT);
    let (mut engine, bots, now) = drive_off((engine, bots));
    let foe = enemy(&mut engine, bots[0], 170.);
    // Whoever dies in the vehicle has armour that is looked up, as the enemy's.
    let armed = engine.bot_registry.bots[&foe].target.loadout.clone();
    for bot in &bots {
        engine
            .bot_registry
            .bots
            .get_mut(bot)
            .unwrap()
            .target
            .loadout = armed.clone();
    }
    let rules = json!({"schema_version":1,"application_id":20231,"map_name":engine.map_name(),
        "game_type":engine.match_profile().game_type,"friendly_fire_multiplier":0.5,
        "provenance":{"spawn_catalog_sha256":"0".repeat(64),"source":"synthetic"}});
    engine.character_damage_rules =
        Some(character_damage_rules::Rules::from_json(&rules.to_string()).unwrap());
    stand(&mut engine, foe, [170., FLOOR, 124.]);
    engine.maximum_players = 64;
    for player in EVERYONE {
        ready_on_foot(&mut engine, player, now);
    }
    populate(&mut engine);
    crate::bot_gunners::tests::vehicles::arm_apc(&mut engine, OURS);
    let mut scene = Scene {
        engine,
        bots,
        now,
        seen: BTreeMap::new(),
    };
    for player in EVERYONE {
        scene.seen.insert(player, Default::default());
        scene.create(player);
    }
    scene.run(500);
    assert!(
        !records(&scene.engine, "bot_gunner_shot").is_empty(),
        "the gun fires"
    );
    let actor = scene.actor(WITHOUT);
    actor.ground_vehicle_batch = 0;
    actor.emplacement_creation = None;
    to_deploy_screen(scene.actor(AWAY));
    to_deploy_screen(scene.actor(WITHOUT));
    scene
}

impl Scene {
    fn actor(&mut self, player: u16) -> &mut Active {
        let engine = &mut self.engine;
        let mut people = engine.active.iter_mut().chain(engine.peers.values_mut());
        people.find(|a| a.reservation.player == player).unwrap()
    }

    /// The client is sent the list of vehicles, as they are now.
    fn create(&mut self, player: u16) {
        let batches = self.engine.ground_vehicles.as_ref().unwrap().batch_count();
        assert_eq!(batches, 1);
        let list = self.engine.current_ground_batch(0, 2, self.now as u32);
        let (view, _) = self.seen.get_mut(&player).unwrap();
        view.apply(&list.unwrap(), self.engine.wire_profile, OURS);
        let actor = self.actor(player);
        actor.ground_vehicle_batch = batches;
        actor.emplacement_creation = Some(Vec::new());
    }

    /// One tick of the world in its order. `happens` is where the objectives
    /// would destroy a vehicle or bring it back.
    fn tick(&mut self, happens: impl FnOnce(&mut World, u64)) {
        self.now += 50;
        let now = self.now;
        let engine = &mut self.engine;
        for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
            actor.last_event = at(now);
        }
        step(engine, now);
        engine.tick_bots(at(now), 1).unwrap();
        engine.tick_bot_gunners(at(now), 1).unwrap();
        happens(engine, now);
        engine.show_regained_guns(at(now)).unwrap();
        let frames = engine.drain_shared(Vec::new(), 1).unwrap();
        self.read(frames);
    }

    /// Each client reads what it is sent.
    fn read(&mut self, frames: Vec<OutboundMessage>) {
        let profile = self.engine.wire_profile;
        for frame in frames {
            if let Some((view, client)) = self.seen.get_mut(&frame.player_id) {
                let wire = protocol::decode_hex(&frame.payload_hex);
                view.apply(&wire, profile, OURS);
                client.read(&wire, profile);
            }
        }
    }

    fn run(&mut self, ms: u64) {
        for _ in 0..ms / 50 {
            self.tick(|_, _| {});
        }
    }

    /// Both clients are back. Each ends with what one that joins now is sent.
    fn return_and_compare(&mut self, what: &str) {
        self.create(WITHOUT);
        for player in [AWAY, WITHOUT] {
            from_deploy_screen(self.actor(player));
        }
        // The first tick may find the vehicle moving on.
        for _ in 0..40 {
            self.tick(|_, _| {});
        }
        self.compare(&EVERYONE, what);
    }

    /// Each of `players` shows what a client that joins now is sent.
    fn compare(&mut self, players: &[u16], what: &str) {
        for &player in players {
            let actor = self.actor(player);
            assert!(!actor.replication_backlogged && actor.pending_shared.is_empty());
        }
        let list = self.engine.current_ground_batch(0, 2, self.now as u32);
        let mut joins = View::default();
        joins.apply(&list.unwrap(), self.engine.wire_profile, OURS);
        for &player in players {
            let (view, client) = &self.seen[&player];
            for (field, value) in &joins.0 {
                assert_eq!(
                    view.0.get(field),
                    Some(value),
                    "{what}: {player}, field {field}"
                );
            }
            for &bot in &self.bots {
                let seat = bot_seat(&self.engine, bot).map(|(_, shown)| shown);
                assert_eq!(client.seat(bot), seat, "{what}: {player}, {bot}");
            }
        }
    }
}

/// The APC is destroyed with everyone aboard, as in the tick of the objectives.
fn destroy(engine: &mut World, ms: u64) {
    use crate::{
        acquisition_ground_effects::GroundFrame,
        acquisition_vehicle_waves::VehicleWaves,
        domination_structural_world::{BlastCollision, SequenceCollisionState},
    };
    let mut ground = engine.ground_runtime.clone().unwrap();
    let key = ground.get(OURS).unwrap().key;
    let goes_up = ground::Capabilities {
        destruction: Some(ground::Destruction {
            damage: 0.,
            full_radius: 0.,
            half_radius: 0.,
        }),
        ..Default::default()
    };
    ground.configure(key, goes_up).unwrap();
    ground.apply_lethal(key, u32::MAX, true).unwrap();
    let mut waves = VehicleWaves::start(0, [100, 100]).unwrap();
    let mut changes = BTreeMap::new();
    let mut native = engine.owned_acquisition_characters();
    let frame = GroundFrame {
        now: at(ms),
        dt: 0.,
        waves: &mut waves,
        policy: None,
        filter_row: 0,
        limits: Default::default(),
        frago: Default::default(),
        domination_blast: Some((
            BlastCollision {
                filter_rows: &[0; 32],
                limits: Default::default(),
                sequences: &SequenceCollisionState::default(),
                material_costs: &Default::default(),
                terrain_materials: None,
            },
            0.,
        )),
    };
    // The blast, which hurts nobody here, is Domination's.
    let spawns = engine.spawn_catalog.as_mut().unwrap();
    spawns.set_game_type_for_test(2);
    let staged = engine.stage_ground_updates(frame, &mut ground, &mut native, &mut changes);
    assert!(staged.is_ok(), "{:?}", staged.err());
    let spawns = engine.spawn_catalog.as_mut().unwrap();
    spawns.set_game_type_for_test(teams::INTERDICTION_GAME_TYPE);
    *changes.get_mut(&OURS).unwrap() |= 1 << 18;
    publish(engine, ground, &changes, ms);
    assert!(has(0)(engine));
}

/// Another APC stands at the start of the road.
fn bring_back(engine: &mut World, ms: u64) {
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let key = runtime.get(OURS).unwrap().key;
    drop(runtime.update(key, 0., ms).unwrap());
    let ahead = turned([0., 1., 0.], 90.);
    bring(engine, OURS, [START, 3., LINE_Z], ahead);
    let ground = engine.ground_runtime.clone().unwrap();
    let fields = 1 << 5 | 1 << 18 | 1 << 25 | 1 << 26;
    publish(engine, ground, &[(OURS, fields)].into(), ms);
}

fn publish(engine: &mut World, ground: ground::Runtime, changes: &BTreeMap<u16, u32>, ms: u64) {
    let packet = engine.encode_ground_changes(&ground, changes, at(ms));
    engine.ground_runtime = Some(ground);
    engine.revoke_stale_bot_ground_turrets();
    engine.broadcast_ground_packet(packet.unwrap().unwrap());
}

/// Six others get in, whom no client has met.
fn man(engine: &mut World, crew: &mut Vec<u16>, ms: u64) {
    let known = &engine.bot_registry.bots;
    let mut like = known[known.keys().next_back().unwrap()].clone();
    like.health = 400;
    like.damage = bot_registry::initial_damage();
    like.seat = None;
    like.crew_walk = false;
    like.target.faction = 1;
    like.target.squad = replication::SquadAddress::from_index(SQUAD).unwrap();
    crew.clear();
    for ((_, x, z), seat) in ROUND_IT.into_iter().zip([0, 1, 5, 6, 7, 8]) {
        let bot = engine.bot_registry.bots.keys().next_back().unwrap() + 1;
        like.target.object_index = bot;
        engine.bot_registry.bots.insert(bot, like.clone());
        stand(engine, bot, [x, FLOOR, z]);
        engine
            .seat_bot_in_vehicle(bot, in_seat(OURS, seat), None, "test", at(ms), 1)
            .unwrap();
        crew.push(bot);
    }
    populate(engine);
}

#[test]
fn a_ride_does_not_fill_the_queue_of_a_client_that_is_away() {
    let mut scene = scene();
    scene.run(4000);
    for player in [AWAY, WITHOUT] {
        let actor = scene.actor(player);
        assert!(
            actor.pending_shared.len() < 5,
            "{}",
            actor.pending_shared.len()
        );
    }
    assert!(speed(&scene.engine, OURS) > 8.9);
    scene.return_and_compare("rides");
}

#[test]
fn an_apc_destroyed_under_its_crew_ends_the_same_for_every_client() {
    let mut scene = scene();
    scene.run(2000);
    scene.tick(destroy);
    scene.run(500);
    scene.return_and_compare("destroyed");
}

#[test]
fn the_next_apc_and_its_crew_end_the_same_for_every_client() {
    let mut scene = scene();
    scene.run(2000);
    scene.tick(destroy);
    scene.run(500);
    scene.tick(bring_back);
    scene.run(500);
    let mut crew = scene.bots.clone();
    scene.tick(|engine, ms| man(engine, &mut crew, ms));
    scene.bots = crew;
    scene.run(4000);
    scene.return_and_compare("the next one");
}

/// A player of the squad who takes the gun themselves.
const PLAYER: u16 = 33;

impl Scene {
    /// The player gets in or out at the gun.
    fn ask_for_the_gun(&mut self, gets_in: bool) {
        let now = self.now + 1;
        let engine = &mut self.engine;
        focus(engine, PLAYER);
        if gets_in {
            let beside = pose(engine, OURS).position;
            walk_to(engine, [beside.x, FLOOR, beside.z + 2.6], now);
        }
        let request = if gets_in { 0x0216u16 } else { 0x0217 };
        let mut wire = request.to_be_bytes().to_vec();
        for word in [
            0x0100_0000 | u32::from(OURS),
            GUN.into(),
            0x0380_0000 | u32::from(PLAYER),
        ] {
            wire.extend(word.to_be_bytes());
        }
        if !gets_in {
            wire.extend(90u32.to_be_bytes());
        }
        let before = engine.active.as_ref().unwrap().outbound_sequence;
        dispatch(engine, &wire, now + 1).unwrap();
        assert_eq!(own_seat(engine), gets_in.then_some(GUN));
        // As `apply_shared` does, the others are told what the player is told.
        let actor = engine.active.as_ref().unwrap();
        if actor.outbound_sequence > before {
            let packet = actor.replication_history.last().unwrap();
            for peer in engine.peers.values_mut() {
                peer.queue_shared(packet.clone());
            }
        }
    }

    /// The player turns the gun to `yaw`.
    fn turn_the_gun(&mut self, yaw: u16) {
        use crate::hospital_turret_wire::{Fields, Yaw};
        let engine = &mut self.engine;
        focus(engine, PLAYER);
        let version = engine.ground_turret(OURS).unwrap().version();
        let row = ground_vehicles::TurretUpdate {
            index: OURS,
            driver_owner: None,
            turret_owner: None,
            definition: None,
            fields: Fields {
                yaw: Some(Yaw::new(yaw).unwrap()),
                primary: Some(replication::InventoryItem {
                    inventory_update_id: version,
                    gear_slot: 0,
                    ammo_pool: 0,
                    ammo_count: 9,
                    reloading: false,
                }),
                ..Default::default()
            },
        };
        let sequence = engine.active.as_ref().unwrap().latest_owner_sequence + 1;
        let now = self.now + 1;
        ground_turrets::tests::report(engine, sequence, row, None, now).unwrap();
        assert_eq!(self.yaw(), row.fields.yaw);
    }

    fn yaw(&self) -> Option<crate::hospital_turret_wire::Yaw> {
        self.engine.ground_turret(OURS).unwrap().shown().yaw
    }
}

/// A player's aim waits for a client on its first deploy screen, which has been
/// sent neither bunkers nor vehicles. When it is, a bot has turned the gun since
/// and holds it still, so nothing else would tell the client.
#[test]
fn a_players_old_aim_does_not_undo_the_gun_a_bot_has_turned_since() {
    let mut scene = scene();
    ready_on_foot(&mut scene.engine, PLAYER, scene.now);
    join(&mut scene.engine, SQUAD);
    scene.create(WITHOUT);
    from_deploy_screen(scene.actor(WITHOUT));
    scene.ask_for_the_gun(true);
    scene.run(500);
    let joins = scene.actor(WITHOUT);
    assert!(joins.pending_shared.is_empty());
    joins.ground_vehicle_batch = 0;
    joins.emplacement_creation = None;
    to_deploy_screen(joins);
    scene.turn_the_gun(700);
    let old = scene.yaw();
    scene.run(200);
    scene.ask_for_the_gun(false);
    // The bot takes the gun again and fires, until nobody is left to aim at.
    scene.run(8000);
    for bot in scene.engine.bot_registry.bots.values_mut() {
        if bot.target.squad.team() == 1 {
            bot.health = 0;
        }
    }
    scene.run(3000);
    assert_ne!(scene.yaw(), old);
    scene.return_and_compare("an old aim");
}

/// The order of a real join: the client is ready, the world ticks on, its first
/// update brings it the bunkers and the vehicles in the replies, and it reads
/// what has waited since after those.
#[test]
fn a_client_that_joins_in_the_real_order_ends_with_the_gun_as_it_is() {
    const JOINS: u16 = 34;
    let mut scene = scene();
    ready_on_foot(&mut scene.engine, PLAYER, scene.now);
    join(&mut scene.engine, SQUAD);
    scene.ask_for_the_gun(true);
    scene.run(500);
    let bots = scene.engine.bot_registry.bots.clone();
    joining(&mut scene.engine, JOINS);
    // Nobody makes room for the newcomer.
    let registry = &mut scene.engine.bot_registry;
    registry.set_total_for_test(bots.len() + 6);
    let slots = &mut registry.config.as_mut().unwrap().slots;
    slots.resize(bots.len() + 6, slots[0].clone());
    registry.bots = bots;
    let joins = scene.actor(JOINS);
    joins.emplacement_creation = None;
    // Whoever is near the APC could want its gun, and no bot would take it.
    let away = CharacterPosition {
        x: 50.,
        y: 3.,
        z: 75.,
    };
    let origin = player_tracking::PositionOrigin::ServerSpawn;
    joins.tracking.server_position(away, origin, 1);
    assert_eq!(joins.ground_vehicle_batch, 0);
    scene.seen.insert(JOINS, Default::default());
    scene.turn_the_gun(700);
    let old = scene.yaw();
    scene.run(200);
    scene.ask_for_the_gun(false);
    scene.run(8000);
    for bot in scene.engine.bot_registry.bots.values_mut() {
        if bot.target.squad.team() == 1 {
            bot.health = 0;
        }
    }
    scene.run(3000);
    assert_ne!(scene.yaw(), old);
    assert!(!scene.actor(JOINS).pending_shared.is_empty());
    // Its own updates, one between two ticks, until it has everything.
    let batches = scene.engine.ground_vehicles.as_ref().unwrap().batch_count();
    for sequence in 1..=20 {
        let now = scene.now + 10;
        let hello = empty_update(scene.engine.wire_profile, sequence, now as u32);
        // As everything here is read before it is put into 2.12's encoding.
        let dialect = scene.engine.v212.take();
        let replies = client_packet(&mut scene.engine, JOINS, &hello, now);
        scene.engine.v212 = dialect;
        scene.read(replies);
        scene.tick(|_, _| {});
    }
    let joins = scene.actor(JOINS);
    assert_eq!(joins.ground_vehicle_batch, batches);
    assert!(joins.emplacement_creation.is_some());
    scene.compare(&[STAYS, JOINS], "joins");
}

/// Every vehicle there is room for moves at once, with all 32 clients in the
/// match and nothing but the world's ticks to send what waits. The news of 16
/// vehicles is all a reply holds for one client.
#[test]
fn sixteen_moving_vehicles_leave_the_queues_of_32_clients_short() {
    const CLIENTS: u16 = 32;
    const VEHICLES: usize = 16;
    let (mut engine, _) = landing(&ROUND_IT);
    let squads = [(1, 0), (2, 0), (ENEMIES, 1), (ENEMIES + 1, 1)];
    let squads = squads.map(|(squad, team)| (squad, team, team + 1, ON_FOOT));
    let mut catalog = spawns_with(&engine, 1, teams::INTERDICTION_GAME_TYPE, &squads);
    catalog["match_profile"]["team_capacity"] = json!(64);
    engine.spawn_catalog = Some(serde_json::from_value(catalog).unwrap());
    engine.maximum_players = 128;
    engine.per_recipient_reply_budget = true;
    engine.world_tick_enabled = true;
    engine.bot_registry.bots.clear();
    let batches = engine.ground_vehicles.as_ref().unwrap().batch_count();
    // The player who is there already is one of the first side.
    for player in 1..CLIENTS {
        let faction = if player < CLIENTS / 2 { 1 } else { 2 };
        ready_on_foot_for(&mut engine, player, faction, START_MS);
    }
    let clients = engine.active.iter_mut().chain(engine.peers.values_mut());
    for client in clients {
        client.ground_vehicle_batch = batches;
        client.emplacement_creation = Some(Vec::new());
    }
    clear(&mut engine);
    let (mut longest, mut most) = (0, 0);
    for tick in 0..200u64 {
        let ms = START_MS + 50 * (tick + 1);
        for vehicle in 0..VEHICLES {
            // Each is news of its own; which vehicle it names is all the same.
            let update = ground_vehicles::OwnerDynamics {
                index: OURS,
                position: Some(position([100. + vehicle as f32, 3., 100.])),
                rotation_xyzw: Some([0., 0., 0., 1.]),
                brake: Some(false),
                throttle: Some(1.),
                smoke_screen: None,
            };
            engine.show_vehicle(update, None, at(ms)).unwrap();
        }
        let sent = engine.drain_shared(Vec::new(), 1).unwrap();
        let clients = engine.active.iter().chain(engine.peers.values());
        assert_eq!(clients.clone().count(), usize::from(CLIENTS));
        for client in clients {
            assert!(!client.replication_backlogged, "{tick}");
            assert!(client.shared_queue_limit >= 512);
            longest = longest.max(client.pending_shared.len());
            let player = client.reservation.player;
            most = most.max(sent.iter().filter(|m| m.player_id == player).count());
        }
    }
    assert_eq!((longest, most), (0, VEHICLES));
}

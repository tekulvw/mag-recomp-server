//! SYNTHETIC gunners at a bunker's gun: what they shoot at, what a shot does,
//! and what clients see of the gun. Weapon, muzzle and geometry are invented.
use super::*;
use crate::spawn_progression::tests::{from_deploy_screen, to_deploy_screen};
use crate::{
    acquisition_ground_runtime as ground,
    bot_seats::tests::{
        at, character, clear_queue, fixture, life, position, qualify_damage, records, stand, turret,
    },
    bot_shots::tests::armed,
    dynamic_collision::Pose,
    hospital_turret_wire::decode_objects,
    human_kill_reward_tests as rewards,
    replication::BitReader,
    retail_combat::hospital_primary_tests::mounted_gun,
    structures::domination_bunker_seat_tests::add_hospital,
};
use std::sync::Arc;

#[path = "bot_gunners_vehicles_tests.rs"]
pub(crate) mod vehicles;

type World = Engine<Vec<u8>>;

/// The gun of the fixtures: hospital 5 at (20, 1.5, 20), pointing along +z.
const GUN: u16 = 5;
const HELD: GunMount = GunMount::Hospital(GUN);
const TURRET: u16 = 4;
const MAGAZINE: u8 = 30;
/// On the floor 30 m ahead of the gun's muzzle.
const AHEAD: [f32; 3] = [21.25, 0., 50.];
/// Out of the gun's arc.
const BEHIND: [f32; 3] = [20., 0., -40.];

/// A flat floor with `boxes` on it, all of it verified ground.
fn arena(map: &str, boxes: &[([f64; 3], [f64; 3])]) -> collision::CollisionWorld {
    let floor = [[-300., -1., -300.], [300., 0., 300.]];
    solid(map, &[&[(floor[0], floor[1])], boxes].concat())
}

/// `boxes` alone, with nothing around them.
fn solid(map: &str, boxes: &[([f64; 3], [f64; 3])]) -> collision::CollisionWorld {
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    for (low, high) in boxes {
        let first = vertices.len();
        for corner in 0..8 {
            vertices
                .push([0, 1, 2].map(|axis| if corner >> axis & 1 == 0 { low } else { high }[axis]));
        }
        for face in [
            [0, 1, 3, 2],
            [4, 6, 7, 5],
            [0, 4, 5, 1],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 5, 7, 3],
        ] {
            let [a, b, c, d] = face.map(|corner: usize| first + corner);
            triangles.extend([[a, b, c], [a, c, d]]);
        }
    }
    mesh(map, &vertices, &triangles)
}

fn mesh(map: &str, vertices: &[[f64; 3]], triangles: &[[usize; 3]]) -> collision::CollisionWorld {
    collision::CollisionWorld::from_bytes(
        json!({
            "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
            "metadata":{"map_name":map,"build":"synthetic",
                "coverage":"provisional","provenance":["synthetic"],"unknowns":[],
                "physics_regions":[{"min":[-301.,-5.,-301.],"max":[301.,60.,301.],
                    "ground_verified":true,"obstacles_verified":true,"provenance":["synthetic"]}]},
            "instances":[{"id":"arena","triangles":triangles,"vertices_xyz":vertices}]
        })
        .to_string()
        .as_bytes(),
        Default::default(),
    )
    .unwrap()
}

/// The rifle and an armour that holds back part of a hit, with the gun `row`.
fn items(row: Option<Value>) -> Arc<item_catalog::ItemCatalog> {
    items_with(row.map(|row| (TURRET, row)))
}

fn items_with(rows: impl IntoIterator<Item = (u16, Value)>) -> Arc<item_catalog::ItemCatalog> {
    let (raw, mut combat) = rewards::combat_fixture_documents(false, 0., 0., None, true, false);
    combat["armor"]["3"]["rating"] = json!(2.);
    combat["armor"]["3"]["prevention"] = json!(0.25);
    combat["armor"]["3"]["coverage"] = json!([1., 1., 1., 1.]);
    for (item, row) in rows {
        combat["bullets"][item.to_string()] = row;
    }
    let blast = rewards::synthetic_blast_rules();
    let items = item_catalog::ItemCatalog::from_value_for_application(raw, blast, 20231).unwrap();
    rewards::finish_combat_fixture(items, &combat)
}

/// Policy whose hits only the spread of the gun decides.
fn sharp(policy: &mut Policy) {
    policy.enabled = true;
    policy.accuracy_per_mille = 1000;
    policy.far_accuracy_per_mille = 1000;
}

fn policy(engine: &mut World) -> &mut Policy {
    let config = engine.bot_registry.config.as_mut().unwrap();
    &mut config.firearms
}

fn walk(engine: &mut World, to: [f32; 3]) {
    let actor = engine.active.as_mut().unwrap();
    let origin = player_tracking::PositionOrigin::ServerSpawn;
    actor.tracking.server_position(position(to), origin, 3);
}

/// Hospital 5 with a bot at its gun since second 1, the player, an enemy, on
/// foot [`AHEAD`] and the enemy bot out of the arc. The queue is empty.
fn manned() -> (World, u16, u16) {
    let (mut engine, bot, player) = armed();
    engine.collision_world = Some(arena(engine.map_name(), &[]));
    engine.item_catalog = items(Some(mounted_gun()));
    sharp(policy(&mut engine));
    walk(&mut engine, AHEAD);
    let actor = engine.active.as_mut().unwrap();
    let CharacterLife::Alive { generation, .. } = actor.life else {
        panic!("the fixture's player lives");
    };
    actor.life = CharacterLife::Alive {
        generation,
        health_quarter_points: 400,
    };
    stand(&mut engine, bot + 1, BEHIND);
    engine.seat_bot(bot, GUN, 0, "test", at(1000), 1).unwrap();
    clear_queue(&mut engine);
    assert_eq!(engine.unusable_bunker_gun(GUN), None);
    assert!(engine.gunners_may_fire(at(1000)).is_some());
    (engine, bot, player)
}

/// Put the torso of `bot` `distance` ahead of the muzzle of a gun at rest.
fn stand_at_muzzle(engine: &mut World, bot: u16, distance: f64) {
    stand(engine, bot, [0., 0., 0.]);
    let actors = engine.bot_shot_actors(1, at(1000)).unwrap();
    let body = actors.iter().find(|actor| actor.life.id == bot).unwrap();
    let above = body.torso()[1] - body.feet[1];
    let gun = engine.bunker_gun(GUN).unwrap();
    let (from, rotation) = muzzle_pose(gun.body, gun.muzzle, 0., 0.).unwrap();
    let [x, y, z] = ahead(from, rotation, [0., 0., 1.], distance);
    stand(engine, bot, [x, y - above, z].map(|part| part as f32));
}

/// Tick the gunners every 50 ms from `from` until before `to`.
fn run(engine: &mut World, from: u64, to: u64) {
    for ms in (from..to).step_by(50) {
        engine.tick_bot_gunners(at(ms), 1).unwrap();
    }
}

fn shots(engine: &World) -> Vec<Value> {
    records(engine, "bot_gunner_shot")
}

fn blocks(engine: &World) -> Vec<String> {
    records(engine, "bot_gunner_blocked")
        .iter()
        .map(|row| row["reason"].as_str().unwrap().to_owned())
        .collect()
}

fn health(engine: &World) -> u16 {
    match engine.active.as_ref().unwrap().life {
        CharacterLife::Alive {
            health_quarter_points,
            ..
        } => health_quarter_points,
        _ => 0,
    }
}

/// Every turret row of the packets waiting for the player.
fn shown(engine: &World) -> Vec<(u16, Fields)> {
    let actor = engine.active.as_ref().unwrap();
    actor
        .pending_shared
        .iter()
        .flat_map(|packet| turret_rows(packet, engine.wire_profile))
        .collect()
}

fn turret_rows(packet: &[u8], profile: wire_profile::WireProfile) -> Vec<(u16, Fields)> {
    let mask = replication::ObjectUpdate::decode_with_profile(packet, profile)
        .unwrap()
        .header
        .object_type_mask;
    if mask != 1 << 13 {
        return Vec::new();
    }
    let mut bits = BitReader::with_profile(packet, profile);
    bits.position = profile.header_bits();
    // An ownership row is not a turret's.
    decode_objects(&mut bits)
        .unwrap_or_default()
        .into_iter()
        .map(|row| (row.index, row.fields))
        .collect()
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    let size = |v: [f64; 3]| length([0.; 3], v);
    (0..3).map(|axis| a[axis] * b[axis]).sum::<f64>() / (size(a) * size(b))
}

fn minus(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|axis| a[axis] - b[axis])
}

fn point(row: &Value) -> [f64; 3] {
    [0, 1, 2].map(|axis| row[axis].as_f64().unwrap())
}

fn time(row: &Value) -> u64 {
    row["timestamp_ms"].as_u64().unwrap()
}

/// The way the barrel points when clients are shown `fields`.
fn barrel(engine: &World, fields: Fields) -> ([f64; 3], [f64; 3]) {
    let gun = engine.bunker_gun(GUN).unwrap();
    let (from, rotation) = muzzle_pose(
        gun.body,
        gun.muzzle,
        fields.yaw.unwrap().radians(),
        fields.pitch.unwrap().radians(),
    )
    .unwrap();
    (from, rotate(rotation, [0., 0., 1.]))
}

#[test]
fn the_aim_points_the_muzzle_at_the_target() {
    let node = |position_xyz| hospital_rockets::MuzzleNode {
        position_xyz,
        rotation_xyzw: [0., 0., 0., 1.],
    };
    let turned = |[x, y, z]: [f64; 3], angle: f64| {
        let (sin, cos) = (angle / 2.).sin_cos();
        [x * sin, y * sin, z * sin, cos]
    };
    let muzzle = Muzzle {
        root: node([0.1, 0.2, -0.3]),
        yaw: hospital_rockets::MuzzleNode {
            position_xyz: [0., 1.1, 0.2],
            rotation_xyzw: turned([0., 1., 0.], -0.4),
        },
        pitch: node([0.3, 0.6, 0.1]),
        firepoint: node([0.9, 0.25, 0.7]),
    };
    // Turned, and on a slope.
    let rotation = unit(multiply(
        turned([0., 1., 0.], 2.1),
        turned([1., 0., 0.], 0.15),
    ))
    .unwrap();
    let body = BunkerTransform {
        position: position([12., 3., -7.]),
        rotation_xyzw: rotation.map(|part| part as f32),
    };
    let mut checked = 0;
    for yaw in [-60, -42, -25, -8, 0, 11, 37, 60] {
        for (pitch, distance) in [(-30, 9.), (-14, 120.), (0, 25.), (6, 60.), (10, 14.)] {
            let (yaw, pitch) = (f64::from(yaw).to_radians(), f64::from(pitch).to_radians());
            let (from, turn) = muzzle_pose(body, muzzle, yaw as f32, pitch as f32).unwrap();
            let target = ahead(from, turn, [0., 0., 1.], distance);
            let (found_yaw, found_pitch) = turret_aim(body, muzzle, target).unwrap();
            assert!((found_yaw - yaw).abs() < 0.01 && (found_pitch - pitch).abs() < 0.01);
            let (from, turn) =
                muzzle_pose(body, muzzle, found_yaw as f32, found_pitch as f32).unwrap();
            let aligned = dot(rotate(turn, [0., 0., 1.]), minus(target, from));
            assert!(aligned > 0.9999, "{yaw} {pitch} {distance}: {aligned}");
            checked += 1;
        }
    }
    assert_eq!(checked, 40);
    // A barrel that rests at an angle is not one these angles describe.
    let mut bent = muzzle;
    bent.firepoint.rotation_xyzw = turned([1., 0., 0.], 0.2);
    assert_eq!(
        turret_aim(body, bent, [0.; 3]),
        Err("unsupported_turret_muzzle_rotation")
    );
}

#[test]
fn angles_round_to_the_nearest_wire_step_and_refuse_overflow() {
    let yaw = |radians| Yaw::from_radians(radians).map(Yaw::packed);
    let pitch = |radians| Pitch::from_radians(radians).map(Pitch::packed);
    assert_eq!(yaw(0.), Ok(0));
    assert_eq!(yaw(-0.0), Ok(0));
    assert_eq!(yaw(-0.4 / 128.), Ok(0), "no negative zero");
    assert_eq!(yaw(3.4 / 128.), Ok(3));
    assert_eq!(yaw(3.6 / 128.), Ok(4));
    assert_eq!(yaw(-3.6 / 128.), Ok(1 << 10 | 4));
    assert_eq!(yaw(1023.4 / 128.), Ok(1023));
    assert_eq!(pitch(-10.2 / 256.), Ok(1 << 9 | 10));
    assert_eq!(pitch(511.4 / 256.), Ok(511));
    for steps in [1023.6, -1023.6, f64::NAN, f64::INFINITY] {
        assert_eq!(yaw(steps / 128.), Err("hospital_turret_yaw_out_of_range"));
    }
    for steps in [511.6, -511.6, f64::NAN, f64::NEG_INFINITY] {
        let refused = Err("hospital_turret_pitch_out_of_range");
        assert_eq!(pitch(steps / 256.), refused);
    }
    for step in -1023..=1023 {
        let radians = f64::from(step) / 128.;
        let shown = Yaw::from_radians(radians).unwrap().radians();
        assert_eq!(f64::from(shown), radians);
    }
}

#[test]
fn a_gunner_hits_a_visible_enemy_with_the_turrets_own_damage() {
    let (mut engine, bot, player) = manned();
    run(&mut engine, 1000, 2600);
    let shots = shots(&engine);
    assert!(!shots.is_empty());
    let hits: Vec<_> = shots.iter().filter(|shot| shot["hit"] == true).collect();
    assert!(!hits.is_empty(), "{shots:?}");
    for shot in &shots {
        assert_eq!(shot["object_index"], json!(bot));
        assert_eq!(shot["generation"], json!(life(&engine, bot)));
        assert_eq!(shot["bunker_index"], json!(GUN));
        assert_eq!(shot["target"], json!(player));
        assert_eq!(shot["weapon_item"], json!(TURRET));
    }
    // 25 HP less a rating of 2, less a quarter: never the rifle's 40.
    let each = (25. - 2.) * 0.75;
    for hit in &hits {
        assert_eq!(hit["amount_hp"], json!(each));
    }
    // Health is told in quarter points, and each hit is rounded on its own.
    let lost = f64::from(400 - health(&engine)) / 4.;
    assert!((lost - each * hits.len() as f64).abs() <= 0.25 * hits.len() as f64);
    let after = shots.last().unwrap()["health_after"].as_u64().unwrap();
    assert_eq!(after, u64::from(health(&engine)));
    let damage = engine.active.as_ref().unwrap().last_damage;
    assert_eq!(damage.last_attacker, 0x0380_0000 | u32::from(bot));
}

#[test]
fn it_reacts_and_turns_no_faster_than_the_policy() {
    let (mut engine, _, _) = manned();
    // 45 degrees to the side, so half a second of turning at 90 degrees/s.
    walk(&mut engine, [50., 0., 50.]);
    policy(&mut engine).reaction_ms = 300;
    run(&mut engine, 1000, 3000);
    let first = time(&shots(&engine)[0]);
    assert!((1450..=1650).contains(&first), "{first}");
    let mut before = 0.;
    for (_, fields) in shown(&engine) {
        let yaw = fields.yaw.unwrap().radians();
        // At most 100 ms of turning between two updates, and a step's rounding.
        assert!((yaw - before).abs() <= 90_f32.to_radians() * 0.15 + 1. / 128.);
        before = yaw;
    }

    // Straight ahead only the reaction counts.
    let (mut engine, _, _) = manned();
    policy(&mut engine).reaction_ms = 1300;
    run(&mut engine, 1000, 2300);
    assert!(shots(&engine).is_empty());
    run(&mut engine, 2300, 2400);
    assert_eq!(shots(&engine).len(), 1);
}

#[test]
fn the_hit_chance_of_the_policy_counts() {
    let (mut engine, _, _) = manned();
    policy(&mut engine).accuracy_per_mille = 0;
    run(&mut engine, 1000, 6000);
    assert!(shots(&engine).len() > 10);
    assert!(shots(&engine).iter().all(|shot| shot["hit"] == false));
    assert_eq!(health(&engine), 400);
}

#[test]
fn it_holds_fire_outside_arc_or_range_or_behind_cover() {
    // Where a body stands so that the gun must turn `degrees` to it.
    let beside = |degrees: f64, distance: f64| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        [
            (21.25 + distance * sin) as f32,
            0.,
            (20.125 + distance * cos) as f32,
        ]
    };
    let fired = |place: [f32; 3], boxes: &[([f64; 3], [f64; 3])]| {
        let (mut engine, _, _) = manned();
        engine.collision_world = Some(arena(engine.map_name(), boxes));
        walk(&mut engine, place);
        run(&mut engine, 1000, 4000);
        let fired = !shots(&engine).is_empty();
        assert_eq!(fired, blocks(&engine).is_empty() && fired);
        (fired, blocks(&engine).first().cloned())
    };
    assert_eq!(fired(AHEAD, &[]), (true, None));
    // The muzzle is off the axis, so the angle is not quite the gun's own.
    assert_eq!(fired(beside(57., 60.), &[]), (true, None));
    assert_eq!(fired(beside(-59., 60.), &[]), (true, None));
    assert_eq!(fired(beside(62.5, 60.), &[]), (false, None));
    assert_eq!(fired(beside(-64., 60.), &[]), (false, None));
    assert_eq!(fired(BEHIND, &[]), (false, None));
    // Too steep below the gun, and up on a roof.
    assert_eq!(fired(beside(0., 8.), &[]), (false, None));
    let [x, _, z] = beside(0., 20.);
    assert_eq!(fired([x, 13., z], &[]), (true, None));
    assert_eq!(fired([x, 16., z], &[]), (false, None));
    assert_eq!(fired(beside(0., 119.), &[]), (true, None));
    assert_eq!(fired(beside(0., 121.), &[]), (false, None));
    let wall = ([15., 0., 35.], [30., 6., 36.]);
    let blocked = Some("world_blocked".to_owned());
    assert_eq!(fired(AHEAD, &[wall]), (false, blocked));
}

/// Engine whose placed structures the sight lines see: none yet.
fn with_structures(engine: &mut World) -> &mut domination_structural_world::SequenceCollisionState {
    let mut donor = hospital_rocket_runtime::tests::tick_fixture();
    engine.domination_gameplay = donor.domination_gameplay.take();
    let state = &mut engine.domination_gameplay.as_mut().unwrap().state;
    state.filter_rows[collision::PROJECTILE_QUERY_LAYER] = 1 << 22 | 1 << 17;
    &mut state.collisions
}

#[test]
fn a_structure_or_a_teammate_in_the_line_holds_its_fire() {
    let (mut engine, _, _) = manned();
    let wall = solid("synthetic", &[([-5., 0., 0.], [5., 6., 1.])]);
    with_structures(&mut engine).synthetic_structure_mesh(3, Pose::at([21., 0., 35.]), wall, None);
    run(&mut engine, 1000, 4000);
    assert!(shots(&engine).is_empty());
    assert_eq!(blocks(&engine)[0], "structure_blocked");
    // Destroyed, it hides nobody.
    with_structures(&mut engine);
    run(&mut engine, 4000, 6000);
    assert!(!shots(&engine).is_empty());

    let (mut engine, bot, _) = manned();
    let mate = bot_seats::tests::crewmate(&mut engine, bot);
    stand(&mut engine, mate, [21.25, 0.9, 40.]);
    run(&mut engine, 1000, 4000);
    assert!(shots(&engine).is_empty());
    assert_eq!(blocks(&engine)[0], "body_blocked");
}

/// The one vehicle of [`with_vehicle`].
const APC: u16 = 0;
/// Where it stands in the line from the gun to a player at [`AHEAD`].
const ACROSS: [f32; 3] = [21.25, 2., 35.];

/// Engine with an invented vehicle at `place`, a box of 2.2 m on a wheel. The
/// others stand where nobody shoots.
fn with_vehicle(mut engine: World, place: [f32; 3]) -> World {
    let mut bodies = synthetic_dynamic_collision::fixture();
    let mut hulk = bodies["templates"][0].clone();
    hulk["id"] = json!("invented-hulk");
    bodies["templates"].as_array_mut().unwrap().push(hulk);
    let vehicles = [(110, 0), (111, 1)].map(|(vehicle_type_token, faction)| {
        dynamic_collision_runtime::VehicleBinding {
            vehicle_type_token,
            faction,
            template: "invented-vehicle".into(),
            hulk_template: None,
        }
    });
    let active = engine.active.take();
    let mut engine = engine
        .with_dynamic_collision_bodies(
            dynamic_collision::Catalog::from_json(&bodies.to_string()).unwrap(),
            dynamic_collision_runtime::RuntimeBindings {
                character_template: "invented-character".into(),
                vehicles: vehicles.into(),
            },
        )
        .unwrap();
    engine.active = active;
    let (_, catalog) = manual_ground_repair_domination_tests::source_catalogs(0, false);
    engine.active.as_mut().unwrap().ground_vehicle_batch = catalog.batch_count();
    engine.ground_runtime = Some(ground::Runtime::from_catalog(&catalog).unwrap());
    engine.ground_vehicles = Some(catalog);
    // The clients are sent it.
    engine.v212 = Some(protocol_v212::live::Dialect::new(
        protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        protocol_v212::live::LiveConfig::default()
            .with_vehicles(Some("emplacement,turret,ground"), None, None)
            .unwrap()
            .with_bot_crews(Some("turrets"))
            .unwrap(),
    ));
    for index in 0..16 {
        park(&mut engine, index, [f32::from(index) * 8., 1.5, 100.]);
    }
    park(&mut engine, APC, place);
    engine
}

fn park(engine: &mut World, index: u16, place: [f32; 3]) {
    let ground = engine.ground_runtime.as_mut().unwrap();
    let key = ground.get(index).unwrap().key;
    let pose = ground::Pose {
        position: position(place),
        rotation: [0., 0., 0., 1.],
    };
    ground.force_pose(key, pose).unwrap();
}

/// Destroy the vehicle. Vaporized, it leaves no hulk.
fn destroy_vehicle(engine: &mut World, vaporize: bool) {
    let ground = engine.ground_runtime.as_mut().unwrap();
    let key = ground.get(APC).unwrap().key;
    let hulk = ground::Capabilities {
        destruction: Some(ground::Destruction {
            damage: 0.,
            full_radius: 0.,
            half_radius: 0.,
        }),
        hulk_template: Some("invented-hulk".into()),
        delivered_inert_seconds: None,
    };
    ground.configure(key, hulk).unwrap();
    ground.apply_lethal(key, 0, vaporize).unwrap();
    for _ in 0..100 {
        ground.update(key, 0.1, 1_000_000).unwrap();
        if ground.get(APC).unwrap().body != ground::Body::Operational {
            return;
        }
    }
    panic!("the vehicle stands");
}

#[test]
fn a_vehicle_in_the_line_hides_whoever_is_behind_it() {
    // It stands in the way, or beside the line.
    for (place, hides) in [(ACROSS, true), ([24., 2., 35.], false)] {
        let mut engine = with_vehicle(manned().0, place);
        run(&mut engine, 1000, 4000);
        assert_eq!(shots(&engine).is_empty(), hides, "{place:?}");
        let blocked = blocks(&engine).first().cloned();
        assert_eq!(blocked, hides.then(|| "vehicle_blocked".to_owned()));
        assert_eq!(health(&engine) == 400, hides);
    }
}

#[test]
fn a_vehicle_that_drives_into_the_line_stops_the_fire_and_out_of_it_no_longer() {
    let mut engine = with_vehicle(manned().0, [24., 2., 35.]);
    policy(&mut engine).accuracy_per_mille = 0;
    run(&mut engine, 1000, 2100);
    let before = shots(&engine).len();
    assert!(before > 0);
    park(&mut engine, APC, ACROSS);
    run(&mut engine, 2100, 4000);
    assert_eq!(shots(&engine).len(), before);
    park(&mut engine, APC, [24., 2., 35.]);
    run(&mut engine, 4000, 6000);
    assert!(shots(&engine).len() > before);
}

/// As a rocket finds it: a hulk is as solid as its own shape, and a vehicle
/// that left none is nothing.
#[test]
fn a_destroyed_vehicle_hides_nobody_unless_its_hulk_does() {
    for vaporize in [false, true] {
        let mut engine = with_vehicle(manned().0, ACROSS);
        destroy_vehicle(&mut engine, vaporize);
        run(&mut engine, 1000, 4000);
        assert_eq!(shots(&engine).is_empty(), !vaporize);
    }
}

#[test]
fn only_what_stops_a_bullet_counts_as_a_vehicle() {
    // Only its wheel, 1 m below its middle, is in the line.
    let under = [21.25, 3.95, 35.];
    let hidden = |change: fn(&mut World)| {
        let mut engine = with_vehicle(manned().0, under);
        change(&mut engine);
        run(&mut engine, 1000, 4000);
        shots(&engine).is_empty()
    };
    assert!(hidden(|_| ()));
    // The loaded contacts name roots that nothing touches.
    assert!(!hidden(|engine| {
        let contacts = domination_projectile_collision::acquisition_tests::acquisition();
        let raw = serde_json::to_vec(&contacts).unwrap();
        engine.projectile_contacts = Some(Arc::new(
            domination_projectile_collision::ContactBindings::from_acquisition_json(&raw).unwrap(),
        ));
    }));
    // The mode's row leaves out the layer of vehicles, or not.
    assert!(hidden(|engine| {
        with_structures(engine);
    }));
    assert!(!hidden(|engine| {
        with_structures(engine);
        let world = engine.domination_gameplay.as_mut().unwrap();
        world.state.filter_rows[collision::PROJECTILE_QUERY_LAYER] = 1 << 17;
    }));
}

#[test]
fn looking_past_vehicles_is_paid_from_the_ticks_work() {
    let engine = with_vehicle(manned().0, ACROSS);
    let line = ([21.25, 1.5, 21.], [21.25, 1.5, 50.]);
    let mut work = 1000;
    assert_eq!(
        engine.vehicle_between(line.0, line.1, None, &mut work),
        Ok(true)
    );
    let cost = 1000 - work;
    assert!(cost > 1);
    // Close to a vehicle, but beside its boxes: one step for each of the 16
    // vehicles and for the two bodies of this one.
    let engine_beside = with_vehicle(manned().0, [23., 2., 35.]);
    let mut work = 1000;
    let beside = engine_beside.vehicle_between(line.0, line.1, None, &mut work);
    assert_eq!((beside, 1000 - work), (Ok(false), 18));
    for work in [0, 1, cost - 1] {
        let short = engine.vehicle_between(line.0, line.1, None, &mut { work });
        assert_eq!(short, Err("body_query_budget"));
    }
}

#[test]
fn someone_stepping_into_the_line_stops_the_fire_at_once() {
    let (mut engine, bot, _) = manned();
    let mate = bot_seats::tests::crewmate(&mut engine, bot);
    run(&mut engine, 1000, 2100);
    let before = shots(&engine).len();
    assert!(before > 0);
    stand(&mut engine, mate, [21.25, 0.9, 40.]);
    run(&mut engine, 2100, 2700);
    assert_eq!(shots(&engine).len(), before);

    // A player who gets behind a wall is not followed through it, and is a new
    // target when it comes out: the gunner needs its reaction again.
    let (mut engine, _, _) = manned();
    run(&mut engine, 1000, 2100);
    let before = shots(&engine).len();
    let wall = ([15., 0., 35.], [30., 6., 36.]);
    engine.collision_world = Some(arena(engine.map_name(), &[wall]));
    run(&mut engine, 2100, 2500);
    let aimed = engine.bot_gunners.guns[&HELD].yaw;
    walk(&mut engine, [35., 0., 50.]);
    run(&mut engine, 2500, 3500);
    assert_eq!(engine.bot_gunners.guns[&HELD].yaw, aimed);
    engine.collision_world = Some(arena(engine.map_name(), &[]));
    run(&mut engine, 3500, 4300);
    assert_eq!(shots(&engine).len(), before);
    run(&mut engine, 4300, 5500);
    assert!(shots(&engine).len() > before);
}

#[test]
fn somebody_at_the_muzzle_silences_the_gun_for_nobody() {
    for distance in [0.05, 0.1, 0.3, OWN_GUN_M, OWN_GUN_M + 1e-9, 0.6, 0.74, 0.8] {
        let (mut engine, bot, player) = manned();
        let near = bot + 1;
        stand_at_muzzle(&mut engine, near, distance);
        run(&mut engine, 1000, 6000);
        let shots = shots(&engine);
        let hit = |target: u16| shots.iter().any(|shot| shot["target"] == json!(target));
        assert!(hit(near), "{distance}: {:?}", blocks(&engine));
        assert_eq!(engine.bot_registry.bots[&near].health, 0, "{distance}");
        // And then whoever stood behind it.
        assert!(hit(player), "{distance}: {:?}", blocks(&engine));
    }
}

/// The arena with so much in front of the point 30 m to the gun's right that no
/// tick's geometry work is enough for one line to it. None of it is in the way.
fn overgrown(map: &str) -> collision::CollisionWorld {
    let mut vertices = vec![
        [-300., 0., -300.],
        [-300., 0., 300.],
        [300., 0., 300.],
        [300., 0., -300.],
    ];
    let mut triangles = vec![[0, 1, 2], [0, 2, 3]];
    for leaf in 0..GEOMETRY_WORK_PER_TICK {
        // Slanted, beside the line, with the line in its box.
        let z = 34. + leaf as f64 * 1e-4;
        let first = vertices.len();
        vertices.extend([[45., 0.1, z], [45., 0.1, z + 0.5], [25., 9., z]]);
        triangles.push([first, first + 1, first + 2]);
    }
    mesh(map, &vertices, &triangles)
}

#[test]
fn someone_who_cannot_be_checked_does_not_stop_the_look_at_the_others() {
    let hidden = [44., 0., 42.];
    let open = [2., 0., 60.];
    // Nearest from the start, or a target that got there.
    for from_the_start in [true, false] {
        let (mut engine, bot, player) = manned();
        let other = bot + 1;
        policy(&mut engine).accuracy_per_mille = 0;
        engine.collision_world = Some(overgrown(engine.map_name()));
        if from_the_start {
            walk(&mut engine, hidden);
            stand(&mut engine, other, open);
            run(&mut engine, 1000, 1050);
            assert_eq!(blocks(&engine), ["geometry_query_budget"], "as intended");
        } else {
            walk(&mut engine, [6., 0., 45.]);
            run(&mut engine, 1000, 2500);
            assert!(!shots(&engine).is_empty());
            walk(&mut engine, hidden);
            stand(&mut engine, other, open);
        }
        engine.writer.clear();
        run(&mut engine, 2500, 7500);
        let shots = shots(&engine);
        assert!(!shots.is_empty(), "{:?}", blocks(&engine));
        assert!(shots.iter().all(|shot| shot["target"] == json!(other)));
        assert_ne!(player, other);
    }
}

#[test]
fn a_teammate_crossing_the_line_does_not_cost_the_reaction_time() {
    let (mut engine, bot, player) = manned();
    policy(&mut engine).reaction_ms = 1000;
    policy(&mut engine).accuracy_per_mille = 0;
    let mate = bot_seats::tests::crewmate(&mut engine, bot);
    run(&mut engine, 1000, 2500);
    let before = shots(&engine).len();
    assert!(before > 0);
    // In the line for longer than it takes to look again.
    stand(&mut engine, mate, [21.25, 0.9, 40.]);
    run(&mut engine, 2500, 2900);
    assert_eq!(shots(&engine).len(), before);
    stand(&mut engine, mate, [50., 0., 10.]);
    engine.bot_gunners.guns.get_mut(&HELD).unwrap().pause_until = at(2900);
    run(&mut engine, 2900, 3000);
    assert!(shots(&engine).len() > before);

    // One who stays there does not keep the gun from somebody else.
    let (mut engine, bot, _) = manned();
    policy(&mut engine).accuracy_per_mille = 0;
    let mate = bot_seats::tests::crewmate(&mut engine, bot);
    run(&mut engine, 1000, 2500);
    stand(&mut engine, mate, [21.25, 0.9, 40.]);
    stand(&mut engine, bot + 1, [2., 0., 70.]);
    engine.writer.clear();
    run(&mut engine, 2500, 6000);
    let shots = shots(&engine);
    assert!(!shots.is_empty());
    assert!(shots.iter().all(|shot| shot["target"] != json!(player)));
}

#[test]
fn it_never_fires_at_vehicles_seated_people_teammates_or_the_downed() {
    let quiet = |change: fn(&mut World, u16)| {
        let (mut engine, bot, _) = manned();
        change(&mut engine, bot);
        run(&mut engine, 1000, 4000);
        assert!(shots(&engine).is_empty());
        assert!(blocks(&engine).is_empty());
    };
    // Its own side.
    quiet(|engine, _| {
        let own = engine.spawn_catalog.as_ref().unwrap().for_squad(17);
        engine.active.as_mut().unwrap().squad_catalog = Arc::new(own.unwrap());
    });
    // In a seat: the vehicle it is in is no target either.
    quiet(|engine, _| {
        let actor = engine.active.as_mut().unwrap();
        actor.mounted_bunker = Some(6);
        actor.mounted_seat = Some(1);
    });
    quiet(|engine, _| {
        engine.active.as_mut().unwrap().ground_seat = Some(ground_seats::PassengerSeat {
            vehicle_index: 3,
            seat: 0,
        });
    });
    quiet(|engine, bot| {
        walk(engine, BEHIND);
        stand(engine, bot + 1, AHEAD);
        let enemy = engine.bot_registry.bots.get_mut(&(bot + 1)).unwrap();
        enemy.seat = Some(character_seats::BotSeat::at(
            seated_death::SeatIdentity::Bunker {
                index: Some(6),
                seat: 1,
            },
            at(0),
        ));
    });
    // Dead, downed and not in the world yet.
    quiet(|engine, _| engine.active.as_mut().unwrap().life = CharacterLife::AwaitingFirstSpawn);
    quiet(|engine, _| engine.active.as_mut().unwrap().entered_game = false);
    quiet(|engine, bot| {
        walk(engine, BEHIND);
        stand(engine, bot + 1, AHEAD);
        // What a downed bot is: no health, but not dead.
        engine.bot_registry.bots.get_mut(&(bot + 1)).unwrap().health = 0;
    });
}

#[test]
fn a_downed_enemy_is_left_alone() {
    let (engine, bot, _) = manned();
    let mut engine = engine
        .with_incapacitation_rules(incapacitation_tests::rules())
        .unwrap();
    walk(&mut engine, BEHIND);
    stand(&mut engine, bot + 1, AHEAD);
    engine.bot_registry.bots.get_mut(&(bot + 1)).unwrap().health = 60;
    let mut now = 1000;
    while engine.bot_registry.bots[&(bot + 1)].downed.is_none() {
        run(&mut engine, now, now + 50);
        now += 50;
        assert!(now < 20_000, "never downed");
    }
    let fired = shots(&engine).len();
    run(&mut engine, now, now + 4000);
    assert_eq!(shots(&engine).len(), fired);
    assert!(engine.bot_registry.bots[&(bot + 1)].downed.is_some());
}

#[test]
fn it_fires_in_bursts_and_reloads_at_the_loaded_schedule() {
    let (mut engine, _, _) = manned();
    // Nobody dies in this one.
    policy(&mut engine).accuracy_per_mille = 0;
    run(&mut engine, 1000, 12_000);
    let shots: Vec<_> = shots(&engine).iter().map(time).collect();
    let gaps: Vec<_> = shots.windows(2).map(|pair| pair[1] - pair[0]).collect();
    // A tick is 50 ms, so 0.12 s between shots is three ticks.
    assert!(gaps.iter().all(|&gap| gap >= 120), "{gaps:?}");
    assert_eq!(gaps.iter().min(), Some(&150));
    let mut start = shots[0];
    let mut bursts = 1;
    for pair in shots.windows(2) {
        if pair[1] - pair[0] >= 750 {
            assert!(pair[0] < start + 1000, "a burst lasts a second at most");
            assert!(pair[1] >= start + 1800, "and is followed by a pause");
            start = pair[1];
            bursts += 1;
        }
    }
    assert!(bursts >= 5);

    // 29 shots, and then the reload.
    let (mut engine, _, _) = manned();
    policy(&mut engine).accuracy_per_mille = 0;
    let mut previous = MAGAZINE;
    let mut reload = None;
    for ms in (1000..16_000).step_by(50) {
        run(&mut engine, ms, ms + 50);
        let state = &engine.bot_gunners.guns[&HELD];
        match (reload, state.reload_until) {
            (None, Some(_)) => {
                assert_eq!((previous, state.ammo), (2, 1));
                reload = Some(ms);
            }
            (Some(begun), None) => {
                assert_eq!(ms - begun, 600);
                assert_eq!(state.ammo, MAGAZINE);
                return;
            }
            _ => {}
        }
        previous = state.ammo;
    }
    panic!("never reloaded");
}

#[test]
fn every_shot_lowers_the_published_ammunition_and_it_never_reaches_zero() {
    let (mut engine, _, _) = manned();
    policy(&mut engine).accuracy_per_mille = 0;
    let version = turret(&engine, GUN).version();
    let mut last = MAGAZINE;
    let mut lowest = MAGAZINE;
    let mut refills = 0;
    let mut fired = 0;
    for ms in (1000..14_000).step_by(50) {
        clear_queue(&mut engine);
        run(&mut engine, ms, ms + 50);
        let shots = shots(&engine);
        let shot = shots.get(fired).cloned();
        fired = shots.len();
        let rows = shown(&engine);
        assert!(rows.len() <= 1, "one update of a gun per tick");
        if ms == 1000 {
            let first = rows[0].1.primary.unwrap();
            assert_eq!((first.ammo_count, first.reloading), (MAGAZINE, false));
        }
        let Some((index, fields)) = rows.first() else {
            assert!(shot.is_none(), "a shot nobody was told of");
            continue;
        };
        assert_eq!(*index, GUN);
        let item = fields.primary.unwrap();
        assert_eq!(
            (item.inventory_update_id, item.gear_slot, item.ammo_pool),
            (version, 0, 0)
        );
        if let Some(shot) = shot {
            assert_eq!(item.ammo_count, last - 1);
            assert_eq!(shot["magazine"], json!(item.ammo_count));
            // Shown in the same update: the way the shot went.
            let (from, way) = barrel(&engine, *fields);
            let went = minus(point(&shot["aim_endpoint"]), point(&shot["origin"]));
            let most = (SPREAD_DEGREES + 0.5).to_radians().cos();
            assert!(dot(way, went) >= most, "{shot}");
            assert!(length(from, point(&shot["origin"])) < 0.02);
        } else if item.ammo_count != last {
            assert_eq!((last, item.ammo_count), (1, MAGAZINE), "refilled at one");
            refills += 1;
        }
        assert_eq!(item.reloading, item.ammo_count == 1);
        last = item.ammo_count;
        lowest = lowest.min(last);
    }
    assert!(refills > 0);
    assert_eq!(lowest, 1);
}

#[test]
fn a_kill_is_credited_to_the_bot_with_the_turret_as_weapon() {
    for human in [true, false] {
        let (mut engine, bot, player) = manned();
        let victim = if human { player } else { bot + 1 };
        if human {
            let actor = engine.active.as_mut().unwrap();
            let CharacterLife::Alive { generation, .. } = actor.life else {
                unreachable!()
            };
            actor.life = CharacterLife::Alive {
                generation,
                health_quarter_points: 100,
            };
        } else {
            walk(&mut engine, BEHIND);
            stand(&mut engine, victim, AHEAD);
            let enemy = engine.bot_registry.bots.get_mut(&victim).unwrap();
            enemy.health = 100;
            enemy.damage.health_quarter_points = 100;
        }
        let mut messages = Vec::new();
        for ms in (1000..12_000).step_by(50) {
            messages.extend(engine.tick_bot_gunners(at(ms), 1).unwrap());
        }
        let deaths = records(&engine, "bot_firearm_death_planned");
        assert_eq!(deaths.len(), 1, "human {human}");
        let notice = &deaths[0]["notification"];
        assert_eq!(notice["attacker"], json!(bot));
        assert_eq!(notice["defender"], json!(victim));
        assert_eq!(notice["weapon_item"], json!(TURRET));
        // The shot that killed it names its credit, and none came after it.
        let shots = shots(&engine);
        let last = shots.last().unwrap();
        assert_eq!(last["health_after"], json!(0));
        assert!(last["bot_firearm_kd"].is_array(), "{last}");
        assert_eq!(engine.bot_registry.bots[&bot].firearm_kd.kills, 1);
        if human {
            assert!(matches!(
                engine.active.as_ref().unwrap().life,
                CharacterLife::AwaitingRespawn { .. }
            ));
        } else {
            let bots = &engine.bot_registry.bots;
            assert_eq!(
                (bots[&victim].health, bots[&victim].firearm_kd.deaths),
                (0, 1)
            );
        }
    }
}

/// A world that lets people take a dead enemy's weapon says which deaths are
/// final (`weapon_scavenge`), also when a bunker's gun killed.
#[test]
fn a_kill_is_shown_as_final_where_weapons_can_be_taken() {
    let (mut engine, bot, player) = manned();
    let config = engine.v212.map(|dialect| dialect.config());
    engine.v212 = Some(protocol_v212::live::Dialect::new(
        protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        config
            .unwrap_or_default()
            .with_weapon_scavenge(Some("prompt"))
            .unwrap(),
    ));
    let watcher = crate::bot_crews::tests::join(&mut engine, player + 1);
    let actor = engine.active.as_mut().unwrap();
    let CharacterLife::Alive { generation, .. } = actor.life else {
        unreachable!()
    };
    actor.life = CharacterLife::Alive {
        generation,
        health_quarter_points: 100,
    };
    clear_queue(&mut engine);
    run(&mut engine, 1000, 12_000);
    assert!(!engine.active.as_ref().unwrap().life.is_alive(), "{bot}");
    let stage = |actor: &Active| {
        let death = actor
            .pending_shared
            .iter()
            .filter_map(|wire| crate::seated_death::tests::decode(wire, engine.wire_profile))
            .find(|update| update.character == player && update.health == Some(0));
        death.unwrap().state.unwrap().user_data
    };
    // Its own client keeps the plain death.
    assert_eq!(stage(engine.active.as_ref().unwrap()), [0; 3]);
    assert_eq!(stage(&engine.peers[&watcher]), [3, 0, 0]);
}

#[test]
fn a_yielding_bot_does_not_fire_and_starts_a_new_reaction_when_back() {
    let (mut engine, bot, _) = manned();
    run(&mut engine, 1000, 2500);
    let before = shots(&engine).len();
    assert!(before > 0);
    engine.seat_bot(bot, GUN, 3, "test", at(2500), 1).unwrap();
    run(&mut engine, 2500, 5000);
    assert_eq!(shots(&engine).len(), before);
    assert!(engine.bot_gunners.guns.is_empty());
    engine.seat_bot(bot, GUN, 0, "test", at(5000), 1).unwrap();
    run(&mut engine, 5000, 5800);
    assert_eq!(shots(&engine).len(), before);
    run(&mut engine, 5800, 6300);
    assert!(shots(&engine).len() > before);
}

/// Everything a shot or a turn of the gun changes.
fn gun_state(engine: &World) -> impl PartialEq + std::fmt::Debug + use<> {
    let actor = engine.active.as_ref().unwrap();
    (
        engine.bot_gunners.guns.clone(),
        turret(engine, GUN).clone(),
        health(engine),
        actor.pending_shared.len(),
        actor.pending_notifications.len(),
    )
}

#[test]
fn a_failed_record_keeps_ammunition_health_and_aim() {
    let (mut engine, _, _) = manned();
    // One damaging shot is enough to see that a failed one does none.
    let mut now = 1000;
    while shots(&engine).iter().all(|shot| shot["hit"] == false) {
        run(&mut engine, now, now + 50);
        now += 50;
        assert!(now < 10_000, "never hit");
    }
    let mut failures = 0;
    for ms in (now..now + 3000).step_by(50) {
        let limit = engine.max_log;
        let before = gun_state(&engine);
        engine.max_log = engine.written;
        let failed = engine.tick_bot_gunners(at(ms), 1);
        engine.max_log = limit;
        if let Err(error) = failed {
            assert_eq!(error, "log_limit_reached");
            assert_eq!(gun_state(&engine), before);
            failures += 1;
            break;
        }
    }
    assert_eq!(failures, 1);
}

#[test]
fn a_recipient_with_a_full_queue_misses_aim_but_is_not_evicted() {
    let (mut engine, _, _) = manned();
    policy(&mut engine).accuracy_per_mille = 0;
    run(&mut engine, 1000, 1050);
    let actor = engine.active.as_mut().unwrap();
    // Just over half: what is left is for updates it cannot do without.
    let full = actor.shared_queue_limit / 2 + 1;
    actor.pending_shared.clear();
    actor.pending_shared.extend(vec![Vec::new(); full]);
    run(&mut engine, 1050, 4000);
    assert!(!shots(&engine).is_empty());
    let actor = engine.active.as_mut().unwrap();
    assert_eq!(actor.pending_shared.len(), full);
    assert!(!actor.replication_backlogged);

    // With room again it gets the whole state at once, even if the gun rests.
    actor.pending_shared.clear();
    walk(&mut engine, BEHIND);
    let state = engine.bot_gunners.guns[&HELD].clone();
    run(&mut engine, 4000, 4050);
    let rows = shown(&engine);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, GUN);
    assert_eq!(rows[0].1.primary.unwrap().ammo_count, state.ammo);
    assert_eq!(rows[0].1, turret(&engine, GUN).shown());
    clear_queue(&mut engine);
    run(&mut engine, 4050, 5000);
    assert!(shown(&engine).is_empty(), "once");
}

#[test]
fn without_a_loaded_muzzle_or_weapon_row_the_turret_is_not_manned() {
    type Change = fn(&mut World);
    let no_schedule: Change = |engine| {
        let mut row = mounted_gun();
        row.as_object_mut().unwrap().remove("firearm");
        engine.item_catalog = items(Some(row));
    };
    let cases: [(&str, Change); 5] = [
        ("turret_muzzle_missing", |engine| {
            engine.hospital_rockets = None;
        }),
        ("turret_muzzle_missing", |engine| {
            let other = hospital_rockets::tests::catalog_with_secondary(77);
            engine.hospital_rockets = Some(Arc::new(other));
        }),
        ("unsupported_hospital_primary_bullet", |engine| {
            engine.item_catalog = items(None);
        }),
        ("unsupported_firearm_schedule", no_schedule),
        ("unsupported_turret_magazine", |engine| {
            let mut row = mounted_gun();
            row["magazine_capacity"] = json!(1);
            engine.item_catalog = items(Some(row));
        }),
    ];
    for (reason, change) in cases {
        let (mut engine, _) = fixture(2);
        change(&mut engine);
        for ms in [1000, 1050, 9000] {
            engine.tick_bot_crews(at(ms), 1).unwrap();
        }
        let mut found: Vec<_> = records(&engine, "bot_crew_unavailable")
            .iter()
            .map(|row| {
                assert_eq!(row["reason"], json!(reason));
                row["bunker_index"].as_u64().unwrap()
            })
            .collect();
        found.sort();
        assert_eq!(found, [5, 6], "{reason}: once for each turret");
        assert!(engine.bot_registry.bots.values().all(|bot| !bot.crew_walk));
        // A bot put there all the same sits still.
        let bot = *engine.bot_registry.bots.keys().next().unwrap();
        engine.seat_bot(bot, GUN, 0, "test", at(9000), 1).unwrap();
        run(&mut engine, 9000, 12_000);
        assert!(shots(&engine).is_empty());
        engine.unseat_bot(bot, "test", at(12_000), 1).unwrap();
    }
    let (mut engine, _) = fixture(2);
    engine.tick_bot_crews(at(1000), 1).unwrap();
    assert!(records(&engine, "bot_crew_unavailable").is_empty());
}

#[test]
fn a_match_that_ends_while_a_gunner_fires_ends_the_fire() {
    let ends: [fn(&mut World); 4] = [
        |engine| {
            engine.match_terminal = Some(match_flow::MatchTerminal {
                world_id: 1,
                match_id: "synthetic-ending".into(),
                reason: "synthetic".into(),
                reservation_ids: Vec::new(),
            });
        },
        |engine| engine.match_started = false,
        |engine| policy(engine).enabled = false,
        |engine| to_deploy_screen(engine.active.as_mut().unwrap()),
    ];
    for end in ends {
        let (mut engine, _, _) = manned();
        run(&mut engine, 1000, 2200);
        let before = shots(&engine).len();
        assert!(before > 0);
        end(&mut engine);
        run(&mut engine, 2200, 4000);
        assert_eq!(shots(&engine).len(), before);
        assert!(engine.bot_gunners.guns[&HELD].target.is_none());
    }
}

#[test]
fn whoever_takes_the_gun_over_finds_it_full_and_where_it_pointed() {
    type Leave = fn(&mut World, u16);
    let ways: [Leave; 3] = [
        |engine, bot| engine.seat_bot(bot, GUN, 3, "test", at(2200), 1).unwrap(),
        |engine, bot| {
            engine.unseat_bot(bot, "test", at(2200), 1).unwrap();
        },
        |engine, bot| engine.release_bot_seat(bot, at(2200)).unwrap(),
    ];
    for leave in ways {
        let (mut engine, bot, _) = manned();
        policy(&mut engine).accuracy_per_mille = 0;
        run(&mut engine, 1000, 2200);
        let version = turret(&engine, GUN).version();
        let aim = turret(&engine, GUN).shown();
        assert!(aim.primary.unwrap().ammo_count < MAGAZINE);
        // Even a client that takes no more ordinary updates is told.
        let actor = engine.active.as_mut().unwrap();
        actor.pending_shared.clear();
        actor
            .pending_shared
            .extend(vec![Vec::new(); actor.shared_queue_limit - 1]);
        let waiting = actor.pending_shared.len();
        leave(&mut engine, bot);
        let actor = engine.active.as_ref().unwrap();
        let sent: Vec<_> = actor.pending_shared.iter().skip(waiting).collect();
        // Before the update that empties the seat: after it, nobody holds the
        // inventory the count belongs to.
        let rows = turret_rows(sent[0], engine.wire_profile);
        assert_eq!(rows.len(), 1);
        let (index, fields) = rows[0];
        assert_eq!(index, GUN);
        assert_eq!((fields.yaw, fields.pitch), (aim.yaw, aim.pitch));
        assert_eq!(fields.primary, Some(primary(version, MAGAZINE, false)));
        assert!(sent.len() > 1);
        assert_eq!(turret(&engine, GUN).shown().yaw, aim.yaw);
        assert_eq!(turret(&engine, GUN).shown().primary, None);
        // Nothing of the bot's reaches the gun after that.
        clear_queue(&mut engine);
        run(&mut engine, 2250, 4000);
        assert!(shown(&engine).is_empty());
    }
}

/// A client on its deploy screen through hundreds of gunners who each fire once.
#[test]
fn a_client_that_is_away_is_not_disconnected_by_guns_left_half_empty() {
    let (mut engine, bot, player) = manned();
    policy(&mut engine).accuracy_per_mille = 0;
    let away = crate::bot_crews::tests::join(&mut engine, player + 1);
    let peer = engine.peers.get_mut(&away).unwrap();
    peer.created_bots = Arc::new([bot].into());
    to_deploy_screen(peer);
    let changes = peer.shared_queue_limit as u64 + 10;
    engine.unseat_bot(bot, "test", at(1000), 1).unwrap();
    for change in 0..changes {
        let since = 1000 + 100 * change;
        engine
            .bunker_world
            .as_mut()
            .unwrap()
            .hospital_turrets
            .get_mut(&GUN)
            .unwrap()
            .reset();
        engine.seat_bot(bot, GUN, 0, "test", at(since), 1).unwrap();
        // The last one turns the gun, long after the client's updates ran over.
        let until = since + if change + 1 == changes { 2000 } else { 50 };
        if change + 1 == changes {
            walk(&mut engine, [50., 0., 50.]);
        }
        run(&mut engine, since, until);
        engine.bot_gunners.guns.get_mut(&HELD).unwrap().ammo = 5;
        engine.unseat_bot(bot, "test", at(until), 1).unwrap();
        clear_queue(&mut engine);
        engine.active.as_mut().unwrap().state_frames.clear();
    }
    let end = 3000 + 100 * changes;
    engine.tick_bot_gunners(at(end), 1).unwrap();
    let turned = turret(&engine, GUN).shown();
    assert!(turned.yaw.unwrap().radians() > 0.5);
    let version = turret(&engine, GUN).version();
    let peer = &engine.peers[&away];
    assert!(!peer.replication_backlogged);
    assert!(peer.state_frames.is_empty());
    assert!(peer.pending_shared.len() < peer.shared_queue_limit);

    // Back, it ends with the gun as it is, and nobody at it.
    from_deploy_screen(engine.peers.get_mut(&away).unwrap());
    engine
        .tell_missed_guns(std::slice::from_ref(&away), at(end))
        .unwrap();
    let mut gun = Fields::default();
    let mut owner = None;
    for wire in &engine.peers[&away].pending_shared {
        for (_, fields) in turret_rows(wire, engine.wire_profile) {
            gun = fields;
        }
        let update = crate::seated_death::tests::decode(wire, engine.wire_profile);
        owner = update.and_then(|update| update.bunker).or(owner);
    }
    assert_eq!(gun.primary, Some(primary(version, MAGAZINE, false)));
    assert_eq!((gun.yaw, gun.pitch), (turned.yaw, turned.pitch));
    assert_eq!(owner.unwrap().2, u16::MAX);
}

/// All that a gunner's death touches, beside the bot and its turret.
fn around_the_gun(engine: &World) -> impl PartialEq + std::fmt::Debug + use<> {
    let people = engine.active.iter().chain(engine.peers.values());
    let clients: Vec<_> = people
        .map(|actor| {
            (
                engine
                    .bot_registry
                    .known_bots(&actor.reservation.id)
                    .cloned(),
                actor.created_bots.clone(),
                actor.pending_shared.clone(),
                (actor.state_frames.clone(), actor.absent_frames.clone()),
                (actor.missed_guns.clone(), actor.replication_backlogged),
            )
        })
        .collect();
    (engine.bot_gunners.guns.clone(), clients)
}

/// A gunner's death is prepared before it is recorded. If it comes to nothing,
/// the bot shoots on as if it had not been.
#[test]
fn a_gunners_death_that_comes_to_nothing_leaves_no_trace() {
    use acquisition_character_effects::{Request, Target};
    for recorded in [false, true] {
        let (mut engine, bot, player) = manned();
        qualify_damage(&mut engine);
        policy(&mut engine).accuracy_per_mille = 0;
        let away = crate::bot_crews::tests::join(&mut engine, player + 1);
        engine.bot_registry.known_for_test(&away).insert(bot);
        let peer = engine.peers.get_mut(&away).unwrap();
        peer.created_bots = Arc::new([bot].into());
        to_deploy_screen(peer);
        run(&mut engine, 1000, 2200);
        let gun = &engine.bot_gunners.guns[&HELD];
        assert!(gun.ammo < MAGAZINE && gun.shot_number > 0);
        let victim = Target {
            character_id: character(bot),
            generation: life(&engine, bot),
            world: engine.active.as_ref().unwrap().reservation.world,
        };
        let prepare = |engine: &mut World, native: &_| {
            let gas = Request::AirStrikeGas {
                raw_hp: 900.,
                from_direction: [0., -1., 0.],
                attacker: character(bot + 1),
            };
            engine
                .prepare_acquisition_character_effects(&[(victim, gas)], native, at(2200))
                .unwrap()
        };
        let before = around_the_gun(&engine);
        let mut native = engine.owned_acquisition_characters();
        drop(prepare(&mut engine, &native));
        assert_eq!(around_the_gun(&engine), before);

        let candidate = prepare(&mut engine, &native);
        if !recorded {
            engine.max_log = engine.written;
        }
        let result = engine.record_acquisition_character_effects(candidate, &mut native, 1);
        if !recorded {
            assert_eq!(result.err(), Some("log_limit_reached"));
            assert_eq!(around_the_gun(&engine), before);
            continue;
        }
        result.unwrap();
        assert!(engine.bot_gunners.guns.is_empty());
        let known = engine.bot_registry.known_bots(&away).unwrap();
        assert!(!known.contains(&bot));
        let told = &engine.active.as_ref().unwrap().state_frames;
        assert!(!told.is_empty());
    }
}

#[test]
fn a_gun_taken_over_starts_from_where_it_points() {
    let (mut engine, bot, _) = manned();
    policy(&mut engine).accuracy_per_mille = 0;
    walk(&mut engine, [50., 0., 50.]);
    run(&mut engine, 1000, 3000);
    let aim = turret(&engine, GUN).shown();
    assert!(aim.yaw.unwrap().radians() > 0.7);
    engine.unseat_bot(bot, "test", at(3000), 1).unwrap();
    walk(&mut engine, BEHIND);
    stand(&mut engine, bot, [15., 0., 20.]);
    engine.seat_bot(bot, GUN, 0, "test", at(4000), 1).unwrap();
    clear_queue(&mut engine);
    run(&mut engine, 4000, 5000);
    let rows = shown(&engine);
    assert_eq!(rows.len(), 1, "it says what it has once, and waits");
    assert_eq!((rows[0].1.yaw, rows[0].1.pitch), (aim.yaw, aim.pitch));
    assert_eq!(rows[0].1.primary.unwrap().ammo_count, MAGAZINE);
}

/// The first turret, the fixture's gun, of a late joiner's packet.
fn turret_fields(packet: &[u8], engine: &World) -> Fields {
    let mut bits = BitReader::with_profile(packet, engine.wire_profile);
    bits.position = engine.wire_profile.header_bits();
    assert_eq!(bits.read(1 + 16).unwrap(), 1 << 16 | u32::from(GUN));
    let mut found = Fields::default();
    for field in 0..25 {
        if bits.read(1).unwrap() == 0 {
            continue;
        }
        if field == 10 {
            // The inventory whoever holds it was granted.
            bits.read(8).unwrap();
            for _ in 0..3 {
                if bits.read(1).unwrap() != 0 {
                    bits.read(12).unwrap();
                }
            }
        } else {
            assert!(found.read_present(field, &mut bits).unwrap());
        }
    }
    found
}

#[test]
fn a_late_joiner_sees_the_gun_as_it_is() {
    let (mut engine, _, _) = manned();
    run(&mut engine, 1000, 2600);
    let now = turret(&engine, GUN).shown();
    assert!(now.primary.unwrap().ammo_count < MAGAZINE);
    let packets = engine.hospital_turret_late_join(at(2600)).unwrap();
    assert_eq!(turret_fields(&packets[0], &engine), now);
}

/// One Turret (21) of a 2.12 client's update: slot, yaw, pitch, ammunition and
/// whether it reloads. None: the update holds no turret.
fn client_turret(packet: &[u8], engine: &World) -> Option<(u32, u32, u32, u32, u32)> {
    let map = &engine.v212.as_ref().unwrap().config().indices;
    let done = protocol_v212::live_objects::to_v212(packet, 1, u32::MAX, map);
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    assert!(done.ahead.is_none());
    let mut bits = BitReader::with_profile(&done.bytes, engine.wire_profile);
    bits.position = 16 + 32 + 32 + 16;
    let mask = bits.read(23).unwrap();
    bits.read(32).unwrap();
    if mask & 1 << 21 == 0 {
        return None;
    }
    // The bunker the gun belongs to, with nothing changed.
    assert_eq!(mask, 1 << 21 | 1 << 14);
    assert_eq!(bits.read(1 + 16).unwrap(), 1 << 16 | u32::from(GUN));
    assert_eq!(bits.read(16 + 1).unwrap(), 0);
    assert_eq!(bits.read(1).unwrap(), 1);
    let slot = bits.read(16).unwrap();
    assert_eq!(bits.read(3).unwrap(), 0, "active, owner, turret_owner");
    assert_eq!(bits.read(1).unwrap(), 1);
    let yaw = bits.read(11).unwrap();
    assert_eq!(bits.read(1).unwrap(), 1);
    let pitch = bits.read(10).unwrap();
    assert_eq!(bits.read(2).unwrap(), 1, "no inventory, a primary");
    assert_eq!(bits.read(8 + 5 + 2).unwrap() >> 7, 3, "the grant's version");
    let ammo = bits.read(8).unwrap();
    let reloading = bits.read(1).unwrap();
    assert_eq!(bits.read(2 + 1).unwrap(), 0, "nothing else, and the end");
    Some((slot, yaw, pitch, ammo, reloading))
}

#[test]
fn a_v212_client_sees_the_gun_turn_and_its_count_fall() {
    let (mut engine, _, _) = manned();
    policy(&mut engine).accuracy_per_mille = 0;
    walk(&mut engine, [40., 0., 50.]);
    run(&mut engine, 1000, 2800);
    let engine = &engine;
    let actor = engine.active.as_ref().unwrap();
    let seen: Vec<_> = actor
        .pending_shared
        .iter()
        .filter_map(|packet| client_turret(packet, engine))
        .collect();
    assert!(seen.iter().all(|row| row.0 == 2 * u32::from(GUN)));
    assert_eq!((seen[0].1, seen[0].3), (0, u32::from(MAGAZINE)));
    let last = seen.last().unwrap();
    // To the right and down: the sign bit is clear in both.
    assert!(last.1 > 60 && last.1 < 1 << 10, "yaw {}", last.1);
    assert!(last.2 > 0 && last.2 < 1 << 9, "pitch {}", last.2);
    assert_eq!(last.3, u32::from(MAGAZINE) - shots(engine).len() as u32);
    for pair in seen.windows(2) {
        assert!(pair[0].1 <= pair[1].1, "it turns one way");
        assert!(pair[0].3 - pair[1].3 <= 1, "no count is left out");
    }
}

#[test]
fn a_gun_that_does_not_move_is_sent_to_nobody() {
    let (mut engine, _, _) = manned();
    walk(&mut engine, BEHIND);
    run(&mut engine, 1000, 1050);
    clear_queue(&mut engine);
    run(&mut engine, 1050, 9000);
    assert!(engine.active.as_ref().unwrap().pending_shared.is_empty());
    // A target that keeps moving is shown ten times a second at most.
    policy(&mut engine).reaction_ms = 10_000;
    for ms in (9000..12_000).step_by(50) {
        walk(&mut engine, [21.25 + (ms - 9000) as f32 / 200., 0., 50.]);
        run(&mut engine, ms, ms + 50);
    }
    let sent = shown(&engine).len();
    assert!((8..=30).contains(&sent), "{sent}");
}

#[test]
fn the_bunkers_own_walls_do_not_stop_its_gun_but_hide_what_is_behind_them() {
    let (mut engine, bot, _) = manned();
    // Shaped as the bunkers are: a body under the gun with a parapet behind the
    // muzzle's back and to both sides, and the seat inside.
    let bunker = solid(
        "synthetic",
        &[
            ([-3., -1.5, -4.], [3., 1.6, 1.5]),
            ([-3., 1.6, -4.], [3., 3.4, -3.4]),
            ([-3., 1.6, -3.4], [-2.6, 3.4, 1.]),
            ([2.6, 1.6, -3.4], [3., 3.4, 1.]),
        ],
    );
    let sequences = with_structures(&mut engine);
    sequences.synthetic_hospital_mesh(GUN, Pose::at([20., 1.5, 20.]), bunker);
    run(&mut engine, 1000, 2600);
    assert!(!shots(&engine).is_empty(), "{:?}", blocks(&engine));
    // To the side the parapet is in the way of whoever stands low behind it.
    engine.writer.clear();
    walk(&mut engine, BEHIND);
    stand(&mut engine, bot + 1, [43., 0., 34.]);
    run(&mut engine, 2600, 5000);
    assert!(shots(&engine).is_empty());
    assert_eq!(blocks(&engine)[0], "structure_blocked");
}

#[test]
fn a_guns_own_barrel_in_the_bunkers_shape_does_not_stop_it() {
    // The bunkers' shapes hold the gun as it stands at rest. Turned to the
    // side, the muzzle is beside that barrel and fires past where it was.
    let barrel = ([1.15, 2.4, -0.5], [1.3, 2.6, 0.3]);
    let other_side = ([0.5, 2.4, 1.1], [0.65, 2.6, 1.3]);
    let turned_barrel = ([0.75, 2.3, -0.9], [0.9, 2.7, -0.6]);
    let mut silent = Vec::new();
    for (case, place, boxes, rests_at) in [
        ("right", [60., 0., 60.], vec![barrel], 0.),
        ("left", [-20., 0., 60.], vec![other_side], 0.),
        ("ahead", AHEAD, vec![barrel], 0.),
        // A gun that rests turned away sees whoever it could turn to.
        ("turned away", AHEAD, vec![barrel, turned_barrel], 1.),
    ] {
        let (mut engine, _, player) = manned();
        let sequences = with_structures(&mut engine);
        let bunker = solid("synthetic", &boxes);
        sequences.synthetic_hospital_mesh(GUN, Pose::at([20., 1.5, 20.]), bunker);
        walk(&mut engine, place);

        // The barrel is in the line close to the muzzle and nowhere else, both
        // from where the gun will point and from where one turned away starts.
        let actors = engine.bot_shot_actors(1, at(1000)).unwrap();
        let target = actors.iter().find(|actor| actor.life.id == player);
        let torso = target.unwrap().torso();
        let gun = engine.bunker_gun(GUN).unwrap();
        let (yaw, pitch) = gun.aim(torso).unwrap();
        let structures = engine.bot_sight_structures().unwrap();
        let at_first = (rests_at != 0.).then_some((rests_at, 0.));
        for (yaw, pitch) in std::iter::once((yaw, pitch)).chain(at_first) {
            let (from, _) = muzzle_pose(gun.body, gun.muzzle, yaw as f32, pitch as f32).unwrap();
            let part = OWN_GUN_M / length(from, torso);
            let past = [0, 1, 2].map(|axis| from[axis] + (torso[axis] - from[axis]) * part);
            let mut work = usize::MAX;
            assert_eq!(
                structures.blocks(from, past, &mut work),
                Ok(true),
                "{case} {yaw}"
            );
            assert_eq!(
                structures.blocks(past, torso, &mut work),
                Ok(false),
                "{case} {yaw}"
            );
        }

        run(&mut engine, 1000, 1050);
        engine.bot_gunners.guns.get_mut(&HELD).unwrap().yaw = rests_at;
        run(&mut engine, 1050, 4000);
        if shots(&engine).is_empty() {
            silent.push((case, blocks(&engine)));
        }
    }
    assert!(silent.is_empty(), "{silent:?}");
    // What stands farther from the muzzle than the barrel is long still counts,
    // and so do the map and other structures right at it.
    let (mut engine, _, _) = manned();
    let gun = engine.bunker_gun(GUN).unwrap();
    let (muzzle, _) = muzzle_pose(gun.body, gun.muzzle, 0., 0.).unwrap();
    let wall = |ahead: f64| {
        let plate = ([-2., -1., ahead], [2., 1., ahead + 0.05]);
        (Pose::at(muzzle), solid("synthetic", &[plate]))
    };
    let (pose, own) = wall(OWN_GUN_M + 0.1);
    with_structures(&mut engine).synthetic_hospital_mesh(GUN, pose, own);
    run(&mut engine, 1000, 3000);
    assert!(shots(&engine).is_empty());
    assert_eq!(blocks(&engine)[0], "structure_blocked");
    for distance in [0.05, 0.3, 0.45, 0.7] {
        for another_bunker in [false, true] {
            let (mut engine, _, _) = manned();
            let sequences = with_structures(&mut engine);
            let (pose, other) = wall(distance);
            if another_bunker {
                sequences.synthetic_hospital_mesh(GUN + 1, pose, other);
            } else {
                sequences.synthetic_structure_mesh(3, pose, other, None);
            }
            run(&mut engine, 1000, 3000);
            assert!(shots(&engine).is_empty(), "{distance}");
            assert_eq!(blocks(&engine)[0], "structure_blocked");
        }
    }
    let (mut engine, _, _) = manned();
    let post = ([21., 3., 20.4], [21.5, 5., 20.5]);
    engine.collision_world = Some(arena(engine.map_name(), &[post]));
    run(&mut engine, 1000, 3000);
    assert!(shots(&engine).is_empty());
    assert_eq!(blocks(&engine)[0], "world_blocked");
}

#[test]
fn a_crowd_behind_a_wall_does_not_hide_who_stands_in_the_open() {
    let (mut engine, bot, _) = manned();
    let mate = bot_seats::tests::crewmate(&mut engine, bot);
    // Every candidate of both guns is hidden, so every look costs four rays.
    let wall = ([-100., 0., 47.], [100., 9., 48.]);
    engine.collision_world = Some(arena(engine.map_name(), &[wall]));
    walk(&mut engine, [22., 0., 60.]);
    let enemy = engine.bot_registry.bots[&(bot + 1)].clone();
    for index in 100..130 {
        let mut one = enemy.clone();
        one.target.object_index = index;
        engine.bot_registry.bots.insert(index, one);
        stand(&mut engine, index, [f32::from(index) - 90., 0., 62.]);
    }
    engine.seat_bot(mate, 6, 0, "test", at(1000), 1).unwrap();
    // Out in the open behind all of the others.
    engine.bot_registry.bots.insert(140, enemy);
    engine
        .bot_registry
        .bots
        .get_mut(&140)
        .unwrap()
        .target
        .object_index = 140;
    stand(&mut engine, 140, [21.25, 35., 110.]);
    run(&mut engine, 1000, 6000);
    let shots = shots(&engine);
    assert!(!shots.is_empty(), "the looks never got to it");
    assert!(shots.iter().all(|shot| shot["target"] == json!(140)));
}

/// All 16 guns manned: all but the last one see the player, and that one only the
/// enemy bot, far off to the side. Nobody is hurt.
fn all_guns_manned() -> (World, u16) {
    let (mut engine, bot, _) = manned();
    policy(&mut engine).accuracy_per_mille = 0;
    policy(&mut engine).far_accuracy_per_mille = 0;
    let gunner = engine.bot_registry.bots[&bot].clone();
    for index in (0..TURRETS).filter(|&index| index != GUN) {
        let mate = 100 + index;
        let mut other = gunner.clone();
        other.target.object_index = mate;
        other.seat = None;
        engine.bot_registry.bots.insert(mate, other);
        let place = if index == TURRETS - 1 {
            [100., 1.5, 20.]
        } else {
            [f32::from(index) * 3. + 2., 1.5, 20.]
        };
        add_hospital(&mut engine, GUN + 1, index, place);
        stand(&mut engine, mate, [place[0], 0., 10.]);
        engine
            .seat_bot(mate, index, 0, "test", at(1000), 1)
            .unwrap();
    }
    stand(&mut engine, bot + 1, [101.25, 0., 40.]);
    clear_queue(&mut engine);
    (engine, bot + 1)
}

#[test]
fn all_gunners_together_stay_within_the_ray_budget() {
    let (mut engine, _) = all_guns_manned();
    let mut spent = Vec::new();
    for ms in (1000..6000).step_by(50) {
        engine.tick_bot_gunners(at(ms), 1).unwrap();
        spent.push(engine.bot_gunners.rays_spent);
    }
    assert_eq!(spent.iter().max(), Some(&8), "{spent:?}");
}

#[test]
fn a_searching_gun_gets_its_turn_while_the_others_are_engaged() {
    let (mut engine, enemy) = all_guns_manned();
    // The last gun has nobody to see until the others are at work.
    stand(&mut engine, enemy, [101.25, 0., 0.]);
    run(&mut engine, 1000, 4000);
    let engaged = |engine: &World| {
        let guns = &engine.bot_gunners.guns;
        guns.values().filter(|gun| gun.target.is_some()).count()
    };
    assert_eq!(engaged(&engine), usize::from(TURRETS) - 1);
    // Every tick they want more rays than there are.
    for ms in (4000..9000).step_by(50) {
        for gun in engine.bot_gunners.guns.values_mut() {
            if gun.target.is_some() {
                gun.next_look = at(ms);
            }
        }
        if ms == 4000 {
            stand(&mut engine, enemy, [101.25, 0., 40.]);
        }
        engine.tick_bot_gunners(at(ms), 1).unwrap();
        assert_eq!(engine.bot_gunners.rays_spent, RAYS_PER_TICK);
        let last = &engine.bot_gunners.guns[&GunMount::Hospital(TURRETS - 1)];
        if last.target.is_some() {
            assert!(ms <= 5000, "{ms}: a second is long enough to wait");
            return;
        }
    }
    panic!("it never got a turn");
}

#[test]
fn a_players_heat_is_not_shown_for_the_bot_or_the_next_player() {
    let heat = |engine: &World| turret(engine, GUN).shown().overheat_info;
    let (mut engine, bot) = manned_for_a_teammate();
    engine.unseat_bot(bot, "test", at(1000), 1).unwrap();
    // A player leaves a hot gun, which whoever joins then is still told.
    let set = |engine: &mut World, info| {
        let world = engine.bunker_world.as_mut().unwrap();
        world
            .hospital_turrets
            .get_mut(&GUN)
            .unwrap()
            .heat_for_test(info);
    };
    set(&mut engine, Some(200));
    let joins = |engine: &World| {
        let packets = engine.hospital_turret_late_join(at(1000)).unwrap();
        turret_fields(&packets[0], engine).overheat_info
    };
    assert_eq!(joins(&engine), Some(200));

    // The bot gets a cool one, on every client's screen.
    stand(&mut engine, bot, [15., 0., 20.]);
    engine.seat_bot(bot, GUN, 0, "test", at(1000), 1).unwrap();
    assert_eq!((heat(&engine), joins(&engine)), (None, None));
    clear_queue(&mut engine);
    run(&mut engine, 1000, 2200);
    assert!(!shots(&engine).is_empty());

    // And so does the next player, before whose grant the gun is shown at rest.
    bot_crews::tests::board(&mut engine, GUN, 0, 2200);
    let rows = shown(&engine);
    assert!(rows.len() > 2);
    assert!(
        rows.iter()
            .all(|(_, fields)| fields.overheat_info.is_none())
    );
    assert!(turret(&engine, GUN).has_grant() && !turret(&engine, GUN).held_by_bot());
    assert_eq!((heat(&engine), joins(&engine)), (None, None));

    // The player's own heat is told as ever.
    let gun = turret(&engine, GUN);
    let fields = Fields {
        primary: Some(primary(gun.version(), MAGAZINE, false)),
        overheat_info: Some(90),
        ..Default::default()
    };
    let (next, relay) = gun.report(fields).unwrap();
    assert_eq!(relay.overheat_info, Some(90));
    assert_eq!(next.shown().overheat_info, Some(90));
}

#[test]
fn an_enemy_of_the_gunner_hears_its_shots() {
    let (mut engine, bot, _) = manned();
    engine.set_bot_perception_override(Some(true));
    engine.tick_bot_perception(at(950), 1).unwrap();
    run(&mut engine, 1000, 2000);
    let heard = engine.bot_perception.pending();
    assert!(heard.iter().any(|sound| sound.source == bot
        && sound.kind == bot_perception::SoundKind::Firearm
        && sound.path_end.is_some()));
}

#[test]
fn without_a_bot_at_a_gun_nothing_is_done() {
    let (mut engine, bot, _) = manned();
    engine.unseat_bot(bot, "test", at(1000), 1).unwrap();
    clear_queue(&mut engine);
    let written = engine.written;
    run(&mut engine, 1050, 4000);
    assert_eq!(engine.written, written);
    assert!(engine.active.as_ref().unwrap().pending_shared.is_empty());
}

/// [`manned`] with the player on the gunner's side and the enemy bot [`AHEAD`].
fn manned_for_a_teammate() -> (World, u16) {
    let (mut engine, bot, _) = manned();
    let own = engine.spawn_catalog.as_ref().unwrap().for_squad(16);
    engine.active.as_mut().unwrap().squad_catalog = Arc::new(own.unwrap());
    walk(&mut engine, [10., 0., 0.]);
    stand(&mut engine, bot + 1, AHEAD);
    (engine, bot)
}

#[test]
fn a_player_who_takes_the_gun_in_mid_burst_gets_all_of_it() {
    let (mut engine, bot) = manned_for_a_teammate();
    policy(&mut engine).accuracy_per_mille = 0;
    run(&mut engine, 1000, 2200);
    let version = turret(&engine, GUN).version();
    let aim = turret(&engine, GUN).shown();
    assert!(aim.primary.unwrap().ammo_count < MAGAZINE);
    clear_queue(&mut engine);
    bot_crews::tests::board(&mut engine, GUN, 0, 2200);
    let actor = engine.active.as_ref().unwrap();
    assert_eq!(
        (actor.mounted_bunker, actor.mounted_seat),
        (Some(GUN), Some(0))
    );
    let order: Vec<_> = actor.pending_shared.iter().cloned().collect();
    // The gun, full and still; the bot out of its seat; the player into it.
    let rows: Vec<_> = order
        .iter()
        .map(|packet| turret_rows(packet, engine.wire_profile))
        .collect();
    assert_eq!(rows[0].len(), 1);
    assert_eq!((rows[0][0].1.yaw, rows[0][0].1.pitch), (aim.yaw, aim.pitch));
    let full = Some(primary(version, MAGAZINE, false));
    assert_eq!(rows[0][0].1.primary, full);
    assert!(rows[1..].iter().all(Vec::is_empty));
    let seats: Vec<_> = order[1..]
        .iter()
        .filter_map(|packet| seated_death::tests::decode(packet, engine.wire_profile))
        .collect();
    let last = seats.last().unwrap();
    assert_eq!(
        last.bunker.map(|(index, _, owner)| (index, owner)),
        Some((GUN, 0))
    );
    assert_eq!(last.inventory, Some(version + 1));
    // The bot, now a passenger, does nothing more to it.
    let fired = shots(&engine).len();
    let held = turret(&engine, GUN).clone();
    clear_queue(&mut engine);
    run(&mut engine, 2250, 5000);
    assert_eq!(shots(&engine).len(), fired);
    assert_eq!(*turret(&engine, GUN), held);
    assert!(shown(&engine).is_empty());
    assert!(engine.bot_registry.bots[&bot].seat.is_some());
}

#[test]
fn two_guns_share_a_kill() {
    let (engine, bot, _) = manned();
    let mut engine = engine
        .with_firearm_assist_rules(firearm_assists::Rules {
            schema_version: 1,
            application_id: 20231,
            assist_timeout_ms: 60_000,
        })
        .unwrap();
    let mate = bot_seats::tests::crewmate(&mut engine, bot);
    engine.seat_bot(mate, 6, 0, "test", at(1000), 1).unwrap();
    walk(&mut engine, BEHIND);
    stand(&mut engine, bot + 1, [30., 0., 75.]);
    engine.bot_registry.bots.get_mut(&(bot + 1)).unwrap().health = 400;
    run(&mut engine, 1000, 15_000);
    let shots = shots(&engine);
    let hit = |by: u16| {
        let mut hits = shots.iter().filter(|shot| shot["hit"] == true);
        hits.any(|shot| shot["object_index"] == json!(by))
    };
    assert!(hit(bot) && hit(mate), "both hit it");
    let last = shots.last().unwrap();
    assert_eq!(last["health_after"], json!(0));
    let killer = last["object_index"].as_u64().unwrap() as u16;
    let other = if killer == bot { mate } else { bot };
    let bots = &engine.bot_registry.bots;
    assert_eq!(
        (
            bots[&killer].firearm_kd.kills,
            bots[&other].firearm_kd.kills
        ),
        (1, 0)
    );
    assert!(
        last["firearm_assists"]
            .to_string()
            .contains(&other.to_string()),
        "{last}"
    );
    let notices = records(&engine, "bot_firearm_death_planned");
    assert_eq!(notices.len(), 1);
    assert_eq!(notices[0]["notification"]["attacker"], json!(killer));
    assert_eq!(notices[0]["notification"]["weapon_item"], json!(TURRET));
}

#[test]
fn a_wrecked_turret_falls_silent() {
    let (mut engine, _, _) = manned();
    run(&mut engine, 1000, 2100);
    let fired = shots(&engine).len();
    assert!(fired > 0);
    clear_queue(&mut engine);
    structures::domination_bunker_seat_tests::destroy_hospital(&mut engine, GUN);
    run(&mut engine, 2100, 4000);
    assert_eq!(shots(&engine).len(), fired);
    assert!(shown(&engine).is_empty());
}

#[test]
fn v212_gun_deploy_return_after_a_player_left_the_bunker() {
    let (mut engine, bot) = manned_for_a_teammate();
    engine.unseat_bot(bot, "test", at(1000), 1).unwrap();
    check_missed_player_gun(&mut engine, HELD);
}

fn check_missed_player_gun(engine: &mut World, mount: GunMount) {
    let actor = engine.active.as_ref().unwrap();
    let id = actor.reservation.id.clone();
    let (gun, def) = engine.turret_at(mount).unwrap().mount(actor, true).unwrap();
    let fields = Fields {
        primary: Some(primary(def.version, 3, false)),
        ..Default::default()
    };
    let (mut gun, _) = gun.report(fields).unwrap();
    gun.revoke();
    engine.install_turret_at(mount, gun);
    clear_queue(engine);
    engine.active.as_mut().unwrap().missed_guns.insert(mount);
    engine.tell_missed_guns(&[id], at(2000)).unwrap();
    let actor = engine.active.as_ref().unwrap();
    assert_eq!(actor.pending_shared.len(), 1);
    let expected = match mount {
        GunMount::Hospital(index) => {
            let mut owner = engine.bunker_ownership_after(index, u16::MAX, None);
            owner.turret_fields = fields;
            engine
                .bunker_ownership_alone(index, owner, Some(def), at(2000))
                .unwrap()
        }
        GunMount::Ground(index) => crate::ground_vehicles::TurretUpdate::encode_rows(
            1,
            2000,
            &[crate::ground_vehicles::TurretUpdate {
                index,
                turret_owner: Some(u16::MAX),
                definition: Some(def),
                fields,
                ..Default::default()
            }],
            engine.wire_profile,
        )
        .unwrap()
        .remove(0),
    };
    assert_eq!(actor.pending_shared[0], expected);
}

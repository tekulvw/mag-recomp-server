//! SYNTHETIC gunners at the gun of a vehicle, on the ground of the bunkers'
//! tests: they fire as those do, and only what a vehicle changes is here. The
//! policy's gun stands beside and above the vehicle's middle.
use super::*;
use crate::spawn_progression::tests::{from_deploy_screen, to_deploy_screen};
use crate::{
    bot_ground_seats::tests::{
        Clients, VehicleFixture, another_bot, ask, bot_seat, fixture as vehicle_fixture, in_seat,
        own_seat, player, put_vehicle, turned, walk_to,
    },
    ground_turrets::{
        PolicyKind,
        tests::{opt_in_at, opt_in_primary},
    },
    retail_combat::RetailBulletProfile,
    spawn_progression::tests::ground_vehicle_runtime::domination_ground_driver::ready_on_foot,
};
use VehicleFixture::{Apc, Escort};

const SEAT: u8 = 1;
/// Where the vehicle stands, facing +z, and the gun at the fixtures' offset.
const PLACE: [f32; 3] = [150., 1., 150.];
const UPRIGHT: [f32; 4] = [0., 0., 0., 1.];
/// On the floor, about 30 m ahead of the gun.
const BEFORE: [f32; 3] = from_middle([1., 0., 33.]);
/// Farther away than a gun shoots.
const FAR: [f32; 3] = [20., 0., 20.];
const ENEMIES: u16 = 17;

/// A place on the arena, whose floor is at 0, from the vehicle's middle.
const fn from_middle([x, y, z]: [f32; 3]) -> [f32; 3] {
    [PLACE[0] + x, y, PLACE[2] + z]
}

struct Scene {
    engine: World,
    vehicle: u16,
    gunner: u16,
    enemy: u16,
    /// Another vehicle, if the map has one. It stands where nobody shoots.
    other: Option<u16>,
}

fn dialect(crews: Option<&str>) -> protocol_v212::live::Dialect {
    protocol_v212::live::Dialect::new(
        protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        protocol_v212::live::LiveConfig::default()
            .with_vehicles(Some("emplacement,turret,ground"), None, None)
            .unwrap()
            .with_bot_crews(crews)
            .unwrap(),
    )
}

/// The gun of a vehicle: more damage than a bunker's, or the rifle's.
fn row(kind: VehicleFixture) -> Value {
    let mut row = mounted_gun();
    row["authored_ref"] = json!("Synthetic:vehicle");
    row["name"] = json!("synthetic_vehicle_gun");
    row["usage"] = json!(match kind {
        Escort => "ground_escort_primary",
        Apc => "ground_apc_primary",
    });
    row["damage"]["character"] = json!(66.);
    row
}

/// A vehicle at [`PLACE`] with a bot at its gun since second 1, an enemy bot at
/// [`BEFORE`] and the player, of the vehicle's side, far away.
fn scene(kind: VehicleFixture) -> Scene {
    let (mut engine, vehicle, gunner) = vehicle_fixture(kind);
    opt_in_primary(&mut engine, vehicle, TURRET);
    engine.v212 = Some(dialect(Some("escorts")));
    engine.collision_world = Some(arena(engine.map_name(), &[]));
    let enemy = another_bot(&mut engine, gunner, ENEMIES);
    crate::bot_seats::tests::arm(&mut engine);
    engine.item_catalog = items(Some(row(kind)));
    let firearms = policy(&mut engine);
    *firearms = Policy::default();
    sharp(firearms);
    // The other vehicles stand where nobody shoots.
    let ground = engine.ground_runtime.as_ref().unwrap();
    let others: Vec<_> = (0..32)
        .filter(|&index| index != vehicle && ground.get(index).is_some())
        .collect();
    for &index in &others {
        let place = [8. * f32::from(index) + 4., 1., 290.];
        put_vehicle(&mut engine, index, place, UPRIGHT);
    }
    put_vehicle(&mut engine, vehicle, PLACE, UPRIGHT);
    walk_to(&mut engine, FAR, 900);
    stand(&mut engine, enemy, BEFORE);
    let seat = in_seat(vehicle, SEAT);
    engine
        .seat_bot_in_vehicle(gunner, seat, None, "test", at(1000), 1)
        .unwrap();
    clear_queue(&mut engine);
    engine.writer.clear();
    assert!(engine.gunners_may_fire(at(1000)).is_some());
    Scene {
        engine,
        vehicle,
        gunner,
        enemy,
        other: others.first().copied(),
    }
}

/// The gun of an APC as here, and a policy with which every bot sees and none
/// hits.
pub(crate) fn arm_apc(engine: &mut World, vehicle: u16) {
    opt_in_primary(engine, vehicle, TURRET);
    crate::bot_seats::tests::arm(engine);
    engine.item_catalog = items(Some(row(Apc)));
    policy(engine).enabled = true;
}

/// An enemy who cannot die within a test.
fn sturdy(engine: &mut World, bot: u16) {
    engine.bot_registry.bots.get_mut(&bot).unwrap().health = 4000;
}

/// The vehicle rows of `packet`, after making sure that it creates nothing.
fn vehicle_rows(packet: &[u8], profile: wire_profile::WireProfile) -> Vec<(u16, Fields)> {
    let header = replication::ObjectUpdate::decode_with_profile(packet, profile)
        .unwrap()
        .header;
    let mut rows = Vec::new();
    if header.object_type_mask != 1 << 1 {
        return rows;
    }
    let mut bits = BitReader::with_profile(packet, profile);
    bits.position = profile.header_bits();
    while bits.read(1) == Ok(1) {
        let index = bits.read(16).unwrap() as u16;
        let mut fields = Fields::default();
        for field in 0..30 {
            if bits.read(1).unwrap() == 0 {
                continue;
            }
            match field {
                1 | 6 => bits.position += 16,
                10 => {
                    crate::seated_death::tests::inventory_version(&mut bits).unwrap();
                }
                // Among them 0, with which a client makes the vehicle anew.
                _ => assert!(fields.read_present(field, &mut bits).unwrap(), "{field}"),
            }
        }
        rows.push((index, fields));
    }
    rows
}

/// The rows of a gun, waiting for the player, that say something of it.
fn told(engine: &World) -> Vec<(u16, Fields)> {
    let actor = engine.active.as_ref().unwrap();
    let packets = actor.pending_shared.iter();
    packets
        .flat_map(|packet| vehicle_rows(packet, engine.wire_profile))
        .filter(|(_, fields)| fields.has_changes())
        .collect()
}

/// The way the gun of `vehicle` points in the world, as `(yaw, pitch)` has it.
fn points(engine: &World, vehicle: u16, (yaw, pitch): (f64, f64)) -> ([f64; 3], [f64; 3]) {
    let gun = engine.gun_at(GunMount::Ground(vehicle)).unwrap();
    let (from, turn) = muzzle_pose(gun.body, gun.muzzle, yaw as f32, pitch as f32).unwrap();
    (from, rotate(turn, [0., 0., 1.]))
}

/// By how many degrees the gun points beside the torso of `person`.
fn beside(scene: &Scene, aim: (f64, f64)) -> f64 {
    let actors = scene.engine.bot_shot_actors(1, at(1000)).unwrap();
    let person = actors.iter().find(|actor| actor.life.id == scene.enemy);
    let (from, way) = points(&scene.engine, scene.vehicle, aim);
    let off = dot(way, minus(person.unwrap().torso(), from));
    off.min(1.).acos().to_degrees()
}

fn aim(scene: &Scene) -> (f64, f64) {
    let state = &scene.engine.bot_gunners.guns[&GunMount::Ground(scene.vehicle)];
    (state.yaw, state.pitch)
}

#[test]
fn a_gunner_hits_from_a_standing_and_a_moving_vehicle_with_that_vehicles_damage() {
    for kind in [Escort, Apc] {
        for moving in [false, true] {
            let mut scene = scene(kind);
            sturdy(&mut scene.engine, scene.enemy);
            for step in 0..60_u16 {
                if moving {
                    // 9 m/s across the line, on a slope and turning.
                    let place = from_middle([f32::from(step) * 0.45 - 10., 1., 0.]);
                    let turn = turned([0.1, 0.995, 0.], f32::from(step));
                    put_vehicle(&mut scene.engine, scene.vehicle, place, turn);
                }
                let ms = 1000 + 50 * u64::from(step);
                run(&mut scene.engine, ms, ms + 50);
            }
            let shots = shots(&scene.engine);
            let hits: Vec<_> = shots.iter().filter(|shot| shot["hit"] == true).collect();
            assert!(hits.len() > 3, "{kind:?} {moving}: {shots:#?}");
            // 66 HP less a rating of 2, less a quarter: nobody else's gun.
            for hit in &hits {
                assert_eq!(hit["amount_hp"], json!((66. - 2.) * 0.75));
            }
            for shot in &shots {
                assert_eq!(shot["object_index"], json!(scene.gunner));
                assert_eq!(shot["vehicle_index"], json!(scene.vehicle));
                assert_eq!(shot["bunker_index"], Value::Null);
                assert_eq!(shot["weapon_item"], json!(TURRET));
                assert_eq!(shot["target"], json!(scene.enemy));
            }
            // From where the vehicle was then: its middle is over the floor.
            let from = |shot: &Value| point(&shot["origin"])[0];
            let went = from(shots.last().unwrap()) - from(&shots[0]);
            assert_eq!(went > 5., moving, "{went}");
        }
    }
}

#[test]
fn the_weapon_of_each_kind_of_vehicle_is_its_own() {
    let catalog = crate::retail_combat::hospital_primary_tests::combat_catalog();
    let of = |kind, item| RetailBulletProfile::from_ground_item(&catalog, kind, item);
    let (apc, escort) = (5, 6);
    assert_eq!(of(PolicyKind::Apc, apc).unwrap().item_id(), apc);
    assert_eq!(of(PolicyKind::Escort, escort).unwrap().item_id(), escort);
    assert_eq!(
        of(PolicyKind::Apc, escort).err(),
        Some("unsupported_ground_apc_primary_bullet")
    );
    // Not an APC's, a bunker's or a rifle's.
    for other in [apc, TURRET, 2] {
        assert_eq!(
            of(PolicyKind::Escort, other).err(),
            Some("unsupported_ground_escort_primary_bullet")
        );
    }
}

#[test]
fn the_aim_follows_the_vehicles_turn_within_one_update() {
    let mut scene = scene(Escort);
    sturdy(&mut scene.engine, scene.enemy);
    policy(&mut scene.engine).accuracy_per_mille = 0;
    policy(&mut scene.engine).turn_degrees_per_second = 60.;
    run(&mut scene.engine, 1000, 2000);
    assert!(beside(&scene, aim(&scene)) < 0.5);
    // Far more than the gunner turns the gun by in a tick, and round the back.
    let mut now = 2000;
    for degrees in [40., 100., 170., 200., 330., 15.] {
        let turn = turned([0., 1., 0.], degrees);
        put_vehicle(&mut scene.engine, scene.vehicle, PLACE, turn);
        clear_queue(&mut scene.engine);
        run(&mut scene.engine, now, now + 50);
        let off = beside(&scene, aim(&scene));
        // The gun stands beside the middle, so it has moved a little too.
        assert!(off < 9., "{degrees}: {off}");
        run(&mut scene.engine, now + 50, now + 250);
        let off = beside(&scene, aim(&scene));
        assert!(off < 0.5, "{degrees}: {off}");
        // Clients are shown it within 100 ms, as a change of what they have.
        let rows = told(&scene.engine);
        let (vehicle, first) = rows[0];
        assert_eq!(vehicle, scene.vehicle);
        let shown = (first.yaw.unwrap().radians(), first.pitch.unwrap().radians());
        let off = beside(&scene, (shown.0.into(), shown.1.into()));
        assert!(off < 9., "{degrees}: {off}");
        now += 250;
    }

    // Without a target it goes round with the vehicle.
    stand(&mut scene.engine, scene.enemy, FAR);
    run(&mut scene.engine, now, now + 1500);
    let before = aim(&scene);
    clear_queue(&mut scene.engine);
    put_vehicle(&mut scene.engine, scene.vehicle, PLACE, UPRIGHT);
    run(&mut scene.engine, now + 1500, now + 2500);
    assert_eq!(aim(&scene), before);
    assert!(told(&scene.engine).is_empty());
}

#[test]
fn it_turns_all_the_way_round_and_takes_the_short_way() {
    // On every side, up to as steep as a bunker's gun goes.
    for (place, fires) in [
        ([1., 0., -27.], true),
        ([31., 0., 3.], true),
        ([-29., 0., 3.], true),
        ([-29., 15., 3.], true),
        ([-29., 25., 3.], false),
        ([1., 0., 5.], false),
        ([1., 0., 130.], false),
    ] {
        let mut scene = scene(Escort);
        sturdy(&mut scene.engine, scene.enemy);
        stand(&mut scene.engine, scene.enemy, from_middle(place));
        run(&mut scene.engine, 1000, 5000);
        assert_eq!(!shots(&scene.engine).is_empty(), fires, "{place:?}");
        assert!(blocks(&scene.engine).is_empty());
    }
    // From one side of the back to the other: 40 degrees, not 320.
    let mut scene = scene(Escort);
    sturdy(&mut scene.engine, scene.enemy);
    policy(&mut scene.engine).accuracy_per_mille = 0;
    let behind = |degrees: f32| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        from_middle([1. + 30. * sin, 0., 3. - 30. * cos])
    };
    stand(&mut scene.engine, scene.enemy, behind(20.));
    run(&mut scene.engine, 1000, 5000);
    assert!(beside(&scene, aim(&scene)) < 0.5);
    let mut before = aim(&scene).0;
    stand(&mut scene.engine, scene.enemy, behind(-20.));
    for ms in (5000..5700).step_by(50) {
        run(&mut scene.engine, ms, ms + 50);
        let yaw = aim(&scene).0;
        assert!(yaw.abs() > 159_f64.to_radians(), "{ms}: {yaw}");
        assert!(yaw.abs() <= std::f64::consts::PI);
        before = before.min(yaw);
    }
    assert!(beside(&scene, aim(&scene)) < 0.5 && before < 0.);
}

#[test]
fn it_never_fires_at_vehicles_seated_people_teammates_or_the_downed() {
    let quiet = |change: fn(&mut Scene)| {
        let mut scene = scene(Apc);
        change(&mut scene);
        run(&mut scene.engine, 1000, 4000);
        assert!(shots(&scene.engine).is_empty());
        assert!(blocks(&scene.engine).is_empty());
    };
    let enemy = |scene: &mut Scene, change: fn(&mut bot_registry::WorldBot)| {
        change(
            scene
                .engine
                .bot_registry
                .bots
                .get_mut(&scene.enemy)
                .unwrap(),
        );
    };
    // An enemy's vehicle, with the enemy in it.
    quiet(|scene| {
        let other = scene.other.unwrap();
        put_vehicle(
            &mut scene.engine,
            other,
            from_middle([1., 1., 33.]),
            UPRIGHT,
        );
        let seat = character_seats::BotSeat::at(
            seated_death::SeatIdentity::Ground(in_seat(other, 0)),
            at(0),
        );
        let bots = &mut scene.engine.bot_registry.bots;
        bots.get_mut(&scene.enemy).unwrap().seat = Some(seat);
    });
    // A teammate, on foot or in the back of the same vehicle.
    quiet(|scene| {
        let own = scene.engine.bot_registry.bots[&scene.gunner].target.squad;
        let bots = &mut scene.engine.bot_registry.bots;
        bots.get_mut(&scene.enemy).unwrap().target.squad = own;
    });
    // Downed: no health, but not dead.
    let downed: fn(&mut Scene) = |scene| {
        let bots = &mut scene.engine.bot_registry.bots;
        bots.get_mut(&scene.enemy).unwrap().health = 0;
    };
    quiet(downed);
    // It would have fired at the same place.
    let mut scene = scene(Apc);
    enemy(&mut scene, |bot| bot.health = 400);
    run(&mut scene.engine, 1000, 4000);
    assert!(!shots(&scene.engine).is_empty());
}

#[test]
fn its_own_vehicle_is_not_in_its_line_and_every_other_is() {
    // The gun stands behind the body of its vehicle and shoots through it.
    let scene_inside = || {
        let mut scene = scene(Apc);
        sturdy(&mut scene.engine, scene.enemy);
        let engine = &mut scene.engine;
        opt_in_at(engine, scene.vehicle, TURRET, [0., 0.2, -2.]);
        // That was a new gun, which the bot takes.
        for seat in [2, SEAT] {
            let seat = in_seat(scene.vehicle, seat);
            engine
                .seat_bot_in_vehicle(scene.gunner, seat, None, "test", at(1000), 1)
                .unwrap();
        }
        stand(engine, scene.enemy, from_middle([0., 0., 27.]));
        scene
    };
    let mut scene = scene_inside();
    let line = ([150., 1.2, 148.], [150., 1.2, 177.]);
    let between = |engine: &World, except| {
        let mut work = GEOMETRY_WORK_PER_TICK;
        engine
            .vehicle_between(line.0, line.1, except, &mut work)
            .unwrap()
    };
    assert!(between(&scene.engine, None));
    assert!(!between(&scene.engine, Some(scene.vehicle)));
    assert!(between(&scene.engine, scene.other));
    run(&mut scene.engine, 1000, 5000);
    assert!(!shots(&scene.engine).is_empty());

    let mut scene = scene_inside();
    let other = scene.other.unwrap();
    put_vehicle(
        &mut scene.engine,
        other,
        from_middle([0., 1.5, 12.]),
        UPRIGHT,
    );
    run(&mut scene.engine, 1000, 4000);
    assert!(shots(&scene.engine).is_empty());
    assert_eq!(blocks(&scene.engine)[0], "vehicle_blocked");
    let row = &records(&scene.engine, "bot_gunner_blocked")[0];
    assert_eq!(row["vehicle_index"], json!(scene.vehicle));
}

#[test]
fn it_stops_in_the_update_in_which_a_player_takes_the_gun() {
    let mut scene = scene(Escort);
    sturdy(&mut scene.engine, scene.enemy);
    policy(&mut scene.engine).accuracy_per_mille = 0;
    let who = player(&scene.engine);
    walk_to(&mut scene.engine, from_middle([4., 0., -3.]), 1010);
    clear_queue(&mut scene.engine);
    run(&mut scene.engine, 1050, 2300);
    let fired = shots(&scene.engine).len();
    assert!(fired > 0);
    let before = scene.engine.ground_turret(scene.vehicle).unwrap().clone();
    assert!(before.shown().primary.unwrap().ammo_count < MAGAZINE);
    clear_queue(&mut scene.engine);

    let mut seen = Clients::default();
    walk_to(&mut scene.engine, from_middle([4., 0., -3.]), 2310);
    let refused = ask(&mut scene.engine, &mut seen, scene.vehicle, SEAT, 2320);
    assert_eq!((refused, own_seat(&scene.engine)), (None, Some(SEAT)));
    assert_eq!(bot_seat(&scene.engine, scene.gunner), Some((2, 2)));
    assert!(scene.engine.bot_gunners.guns.is_empty());
    let gun = scene.engine.ground_turret(scene.vehicle).unwrap();
    assert!(!gun.held_by_bot() && gun.has_grant());
    assert_eq!(gun.shown().yaw, before.shown().yaw);
    assert_eq!(gun.shown().primary, None);
    assert_eq!(
        scene
            .engine
            .ground_turret_snapshot(scene.vehicle)
            .unwrap()
            .turret_owner,
        Some(who)
    );
    clear_queue(&mut scene.engine);
    run(&mut scene.engine, 2350, 5000);
    assert_eq!(shots(&scene.engine).len(), fired);
    assert!(told(&scene.engine).is_empty());
}

/// A player who times out or whose connection is lost frees the gun if it was theirs, and leaves
/// a bot at it alone.
#[test]
fn a_player_who_times_out_frees_only_a_gun_of_their_own() {
    for takes_the_gun in [false, true] {
        let mut scene = scene(Escort);
        let (vehicle, bot) = (scene.vehicle, scene.gunner);
        sturdy(&mut scene.engine, scene.enemy);
        let engine = &mut scene.engine;
        let mut seen = Clients::default();
        walk_to(engine, from_middle([4., 0., -3.]), 1010);
        let seat = if takes_the_gun { SEAT } else { 3 };
        assert_eq!(ask(engine, &mut seen, vehicle, seat, 1020), None);
        assert_eq!(own_seat(engine), Some(seat));
        let owner = |engine: &World| engine.ground_turret_snapshot(vehicle).unwrap().turret_owner;
        let held = if takes_the_gun { player(engine) } else { bot };
        assert_eq!(owner(engine), Some(held));

        // Somebody else stays, or the world would end.
        let now = at(1100);
        let lost = engine.active.as_ref().unwrap().reservation.id.clone();
        crate::spawn_progression::tests::reserve_faction(engine, 9, 1);
        crate::spawn_progression::tests::ready(engine.active.as_mut().unwrap());
        let lost = [lost].into();
        engine.expire_world_peers_with(now, 1, &lost).unwrap();
        assert!(engine.peers.is_empty() && player(engine) == 9);
        let by_bot = |engine: &World| engine.ground_turret(vehicle).unwrap().held_by_bot();
        assert_eq!(by_bot(engine), !takes_the_gun);
        if takes_the_gun {
            assert_eq!(owner(engine), Some(u16::MAX));
            let gun = in_seat(vehicle, SEAT);
            engine
                .seat_bot_in_vehicle(bot, gun, None, "test", now, 1)
                .unwrap();
            assert!(by_bot(engine));
        }
        assert_eq!(owner(engine), Some(bot));
        let from = now.as_millis() as u64;
        run(engine, from, from + 3000);
        assert!(!shots(engine).is_empty());
    }
}

#[test]
fn whoever_takes_the_gun_over_finds_it_full_and_nobody_is_sent_the_vehicle_again() {
    type Leave = fn(&mut World, u16, u16);
    let ways: [Leave; 3] = [
        |engine, bot, vehicle| {
            let seat = in_seat(vehicle, 2);
            engine
                .seat_bot_in_vehicle(bot, seat, None, "test", at(2200), 1)
                .unwrap();
        },
        |engine, bot, _| {
            engine.bot_leaves_vehicle(bot, "test", at(2200), 1).unwrap();
        },
        |engine, bot, _| engine.release_bot_seat(bot, at(2200)).unwrap(),
    ];
    for leave in ways {
        let mut scene = scene(Escort);
        let Scene {
            ref mut engine,
            vehicle,
            gunner,
            enemy,
            ..
        } = scene;
        sturdy(engine, enemy);
        policy(engine).accuracy_per_mille = 0;
        run(engine, 1000, 2200);
        let turret = engine.ground_turret(vehicle).unwrap();
        let (version, aim) = (turret.version(), turret.shown());
        // Every row that was sent changes a gun, and creates nothing.
        let rows = told(engine);
        assert!(rows.len() > 3 && rows.iter().all(|row| row.0 == vehicle));
        assert_eq!(rows.last().unwrap().1, aim);
        assert!(aim.primary.unwrap().ammo_count < MAGAZINE);
        clear_queue(engine);
        leave(engine, gunner, vehicle);
        // First the gun as the next one finds it, then that it is free.
        let sent = engine.active.as_ref().unwrap().pending_shared.clone();
        let rows = vehicle_rows(&sent[0], engine.wire_profile);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, vehicle);
        assert_eq!((rows[0].1.yaw, rows[0].1.pitch), (aim.yaw, aim.pitch));
        assert_eq!(rows[0].1.primary, Some(primary(version, MAGAZINE, false)));
        assert!(sent.len() > 1);
        assert!(engine.bot_gunners.guns.is_empty());
        clear_queue(engine);
        run(engine, 2250, 4000);
        assert!(told(engine).is_empty());
    }
}

#[test]
fn a_kill_is_credited_to_the_bot_with_the_vehicles_gun_as_weapon() {
    for human in [true, false] {
        let mut scene = scene(Escort);
        let victim = if human {
            // The player is one of the enemies, armed and armoured as in the
            // bunkers' tests.
            let armed = armed().0.active.take().unwrap();
            let mate = player(&scene.engine);
            let catalog = scene.engine.spawn_catalog.as_ref().unwrap();
            let enemies = catalog.for_squad(ENEMIES).unwrap();
            let actor = scene.engine.active.as_mut().unwrap();
            actor.squad_catalog = Arc::new(enemies);
            actor.spawned_loadout = armed.spawned_loadout;
            actor.current_inventory_handle = armed.current_inventory_handle;
            actor.observed_primary = armed.observed_primary;
            stand(&mut scene.engine, scene.enemy, FAR);
            walk(&mut scene.engine, BEFORE);
            mate
        } else {
            scene.enemy
        };
        run(&mut scene.engine, 1000, 9000);
        let deaths = records(&scene.engine, "bot_firearm_death_planned");
        assert_eq!(deaths.len(), 1, "human {human}");
        let notice = &deaths[0]["notification"];
        assert_eq!(notice["attacker"], json!(scene.gunner));
        assert_eq!(notice["defender"], json!(victim));
        assert_eq!(notice["weapon_item"], json!(TURRET));
        let shots = shots(&scene.engine);
        let last = shots.last().unwrap();
        assert_eq!(last["health_after"], json!(0));
        assert!(last["bot_firearm_kd"].is_array(), "{last}");
        let kd = scene.engine.bot_registry.bots[&scene.gunner].firearm_kd;
        assert_eq!(kd.kills, 1);
    }
}

/// The vehicle is destroyed. Nobody aboard has been dealt with yet.
fn wreck(scene: &mut Scene) {
    let ground = scene.engine.ground_runtime.as_mut().unwrap();
    let key = ground.get(scene.vehicle).unwrap().key;
    let none = ground::Capabilities {
        destruction: Some(ground::Destruction {
            damage: 0.,
            full_radius: 0.,
            half_radius: 0.,
        }),
        ..Default::default()
    };
    ground.configure(key, none).unwrap();
    ground.apply_lethal(key, 0, true).unwrap();
}

/// The next one stands in its place.
fn respawn(scene: &mut Scene) {
    let ground = scene.engine.ground_runtime.as_mut().unwrap();
    let known = ground.get(scene.vehicle).unwrap();
    let key = known.key;
    let place = ground::QualifiedRespawn {
        spawn_point_index: known.source_spawn_point_index,
        spawn_point_token: known.source_spawn_point_token,
        pose: known.pose,
        active: true,
    };
    ground.enable_cycle(key, 0x0c80_0000).unwrap();
    ground.update(key, 0., 0).unwrap();
    ground.respawn_existing(key, place, false).unwrap();
    ground.update(key, 0., 0).unwrap();
    assert!(scene.engine.ground_vehicle_is_operational(scene.vehicle));
}

/// One whole world tick; what the player is sent of guns in it.
fn world_tick(engine: &mut World, ms: u64) -> Vec<(u16, Fields)> {
    engine.enable_world_ticks();
    let me = player(engine);
    engine.active.as_mut().unwrap().last_event = at(ms);
    let response = engine.tick_world_v1(at(ms), 1, format!("tick-{ms}"));
    assert!(response.error.is_none(), "{:?}", response.error);
    let own = response.messages.iter().filter(|sent| sent.player_id == me);
    own.map(|sent| protocol::decode_hex(&sent.payload_hex))
        .flat_map(|packet| vehicle_rows(&packet, engine.wire_profile))
        .filter(|(_, fields)| fields.has_changes())
        .collect()
}

#[test]
fn what_the_gunner_was_doing_goes_with_the_vehicle() {
    let mut scene = scene(Escort);
    sturdy(&mut scene.engine, scene.enemy);
    policy(&mut scene.engine).accuracy_per_mille = 0;
    run(&mut scene.engine, 1000, 2200);
    assert_eq!(scene.engine.bot_gunners.guns.len(), 1);
    let fired = shots(&scene.engine).len();
    // Its vehicle is lost, and the bot has not been let out yet.
    wreck(&mut scene);
    run(&mut scene.engine, 2200, 3500);
    assert_eq!(shots(&scene.engine).len(), fired);
    assert!(scene.engine.bot_gunners.guns.is_empty());
}

/// Clients keep the last count they were shown for the next vehicle too: it is
/// the same object.
#[test]
fn the_gun_of_a_vehicle_that_comes_back_is_full_for_the_next_player() {
    type Lost = fn(&mut World, u16);
    let dies: Lost = |engine, bot| {
        engine.bot_registry.bots.get_mut(&bot).unwrap().health = 0;
        engine.vacate_bot_seat(bot).unwrap();
    };
    let gets_out: Lost = |engine, bot| engine.release_bot_seat(bot, at(2200)).unwrap();
    for (kind, lost, away) in [
        (Escort, dies, false),
        (Apc, dies, false),
        (Escort, dies, true),
        (Escort, gets_out, false),
    ] {
        let mut scene = scene(kind);
        sturdy(&mut scene.engine, scene.enemy);
        policy(&mut scene.engine).accuracy_per_mille = 0;
        run(&mut scene.engine, 1000, 2200);
        let last = told(&scene.engine).pop().unwrap().1;
        assert!(last.primary.unwrap().ammo_count < MAGAZINE);
        clear_queue(&mut scene.engine);
        wreck(&mut scene);
        lost(&mut scene.engine, scene.gunner);
        stand(&mut scene.engine, scene.enemy, FAR);
        let mut rows = told(&scene.engine);
        for ms in (2200..2500).step_by(50) {
            rows.extend(world_tick(&mut scene.engine, ms));
        }
        // Nobody can take the gun of a wreck.
        assert!(rows.is_empty(), "{rows:?}");
        if away {
            to_deploy_screen(scene.engine.active.as_mut().unwrap());
        }
        respawn(&mut scene);
        // As fast as the server's limit per tick lets them go.
        for ms in (2500..3000).step_by(50) {
            rows.extend(world_tick(&mut scene.engine, ms));
        }
        if away {
            assert!(rows.is_empty());
            rows.extend(told(&scene.engine));
            from_deploy_screen(scene.engine.active.as_mut().unwrap());
        }
        assert_eq!(rows.len(), 1, "{kind:?} away {away}");
        let turret = scene.engine.ground_turret(scene.vehicle).unwrap();
        let full = Some(primary(turret.version(), MAGAZINE, false));
        assert_eq!((rows[0].0, rows[0].1.primary), (scene.vehicle, full));
        assert_eq!((rows[0].1.yaw, rows[0].1.pitch), (last.yaw, last.pitch));

        // Nothing less follows when a player takes it.
        clear_queue(&mut scene.engine);
        let beside = scene.engine.current_ground_vehicle(scene.vehicle);
        let beside = beside.unwrap().position;
        walk_to(&mut scene.engine, [beside.x + 4., 0., beside.z - 3.], 3010);
        let mut seen = Clients::default();
        let refused = ask(&mut scene.engine, &mut seen, scene.vehicle, SEAT, 3020);
        assert_eq!((refused, own_seat(&scene.engine)), (None, Some(SEAT)));
        let mut rows = told(&scene.engine);
        for ms in (3050..3500).step_by(50) {
            rows.extend(world_tick(&mut scene.engine, ms));
        }
        assert!(rows.iter().all(|row| row.1.primary.is_none()), "{rows:?}");
    }
}

/// What a player at the gun has left is that player's to tell.
#[test]
fn a_player_at_the_gun_of_the_next_vehicle_keeps_the_count() {
    let mut scene = scene(Escort);
    sturdy(&mut scene.engine, scene.enemy);
    policy(&mut scene.engine).accuracy_per_mille = 0;
    run(&mut scene.engine, 1000, 2200);
    wreck(&mut scene);
    scene.engine.vacate_bot_seat(scene.gunner).unwrap();
    stand(&mut scene.engine, scene.enemy, FAR);
    run(&mut scene.engine, 2200, 2300);
    respawn(&mut scene);
    let beside = scene.engine.current_ground_vehicle(scene.vehicle);
    let beside = beside.unwrap().position;
    walk_to(&mut scene.engine, [beside.x + 4., 0., beside.z - 3.], 2310);
    let mut seen = Clients::default();
    let refused = ask(&mut scene.engine, &mut seen, scene.vehicle, SEAT, 2320);
    assert_eq!((refused, own_seat(&scene.engine)), (None, Some(SEAT)));
    clear_queue(&mut scene.engine);
    for ms in (2350..2600).step_by(50) {
        assert!(world_tick(&mut scene.engine, ms).is_empty());
    }
}

/// It is sent the vehicles as they are, and then what waited for it.
#[test]
fn what_waits_for_a_client_without_the_vehicles_does_not_undo_what_they_show() {
    let mut scene = scene(Escort);
    let (vehicle, gunner, enemy) = (scene.vehicle, scene.gunner, scene.enemy);
    let engine = &mut scene.engine;
    sturdy(engine, enemy);
    policy(engine).accuracy_per_mille = 0;
    let actor = engine.active.as_mut().unwrap();
    actor.emplacement_creation = None;
    let batches = std::mem::take(&mut actor.ground_vehicle_batch);
    run(engine, 1000, 2200);
    engine
        .bot_leaves_vehicle(gunner, "test", at(2200), 1)
        .unwrap();
    let full = told(engine).pop().unwrap().1;
    // The next gunner turns it, and rests before the client has the vehicles.
    let mate = another_bot(engine, gunner, 1);
    let seat = in_seat(vehicle, SEAT);
    engine
        .seat_bot_in_vehicle(mate, seat, None, "test", at(2250), 1)
        .unwrap();
    stand(engine, enemy, from_middle([31., 0., 3.]));
    run(engine, 2250, 4000);
    stand(engine, enemy, FAR);
    run(engine, 4000, 6000);
    let now = engine.ground_turret(vehicle).unwrap().shown();
    assert_ne!((now.yaw, now.primary), (full.yaw, full.primary));
    engine.active.as_mut().unwrap().ground_vehicle_batch = batches;
    run(engine, 6000, 6050);
    assert_eq!(told(engine).last(), Some(&(vehicle, now)));
}

#[test]
fn a_gun_that_is_gone_is_named_as_what_it_stood_on() {
    let mut scene = scene(Escort);
    let mount = GunMount::Ground(scene.vehicle);
    run(&mut scene.engine, 1000, 1050);
    let mut gun = scene.engine.gun_at(mount).unwrap();
    let catalog = scene.engine.ground_vehicles.as_mut().unwrap();
    catalog.set_turret_policies(Default::default());
    let ground = scene.engine.ground_runtime.as_mut().unwrap();
    ground.configure_turrets(catalog);
    gun.gun.max_range = 0.;
    let post = Post {
        mount,
        bot: scene.gunner,
        generation: life(&scene.engine, scene.gunner),
        team: 0,
        gun,
    };
    let (policy, world) = scene.engine.gunners_may_fire(at(1050)).unwrap();
    let mut tick = Tick {
        now: at(1050),
        wall: 1,
        world,
        map: scene.engine.map_name().to_owned(),
        policy,
        rays: 0,
        work: 0,
        actors: None,
        changed: Vec::new(),
        damage: Vec::new(),
        messages: Vec::new(),
    };
    let failed = scene.engine.advance_gunner(&post, &mut tick);
    assert_eq!(failed, Err("ground_turret_unqualified"));
}

/// Never beyond what the game lets the gun of either kind do.
#[test]
fn it_points_no_farther_up_or_down_than_the_guns_of_its_kind_do() {
    for (kind, down, tilt) in [(Escort, 10., -25.), (Apc, 8., -25.), (Apc, 8., 45.)] {
        let mut scene = scene(kind);
        let gun = scene
            .engine
            .gun_at(GunMount::Ground(scene.vehicle))
            .unwrap();
        let reaches = |degrees: f64| {
            let way = points(&scene.engine, scene.vehicle, (0.4, degrees.to_radians()));
            let target = [0, 1, 2].map(|axis| way.0[axis] + way.1[axis] * 40.);
            gun.aim(target).is_some()
        };
        assert!(reaches(down - 0.1) && !reaches(down + 0.1), "{kind:?}");
        assert!(reaches(-29.9) && !reaches(-30.1), "{kind:?}");

        // Nor when its vehicle tilts under it, front up and front down.
        sturdy(&mut scene.engine, scene.enemy);
        policy(&mut scene.engine).accuracy_per_mille = 0;
        run(&mut scene.engine, 1000, 2000);
        assert!(beside(&scene, aim(&scene)) < 0.5);
        clear_queue(&mut scene.engine);
        let turn = turned([1., 0., 0.], tilt);
        put_vehicle(&mut scene.engine, scene.vehicle, PLACE, turn);
        run(&mut scene.engine, 2000, 2300);
        let shown = told(&scene.engine);
        assert!(!shown.is_empty());
        for (_, fields) in shown {
            let pitch = f64::from(fields.pitch.unwrap().radians()).to_degrees();
            // As near as the wire has it.
            assert!((-30.2..=down + 0.2).contains(&pitch), "{kind:?}: {pitch}");
        }
    }
}

#[test]
fn only_vehicle_crews_fire_the_guns_of_vehicles() {
    for (crews, fires) in [
        (None, false),
        (Some("turrets"), false),
        (Some("escorts"), true),
        (Some("turrets,escorts"), true),
        (Some("apcs"), true),
    ] {
        let mut scene = scene(Escort);
        scene.engine.v212 = Some(dialect(crews));
        run(&mut scene.engine, 1000, 4000);
        assert_eq!(!shots(&scene.engine).is_empty(), fires, "{crews:?}");
        assert_eq!(!told(&scene.engine).is_empty(), fires, "{crews:?}");
        let seat = in_seat(scene.vehicle, 2);
        clear_queue(&mut scene.engine);
        scene
            .engine
            .seat_bot_in_vehicle(scene.gunner, seat, None, "test", at(4000), 1)
            .unwrap();
        assert_eq!(!told(&scene.engine).is_empty(), fires, "{crews:?}");
    }
}

#[test]
fn a_client_that_was_away_or_behind_gets_the_gun_as_it_is() {
    let mut scene = scene(Escort);
    sturdy(&mut scene.engine, scene.enemy);
    policy(&mut scene.engine).accuracy_per_mille = 0;
    let engine = &mut scene.engine;
    let mount = GunMount::Ground(scene.vehicle);
    // Its queue is more than half full, and later has room.
    let actor = engine.active.as_mut().unwrap();
    // A map without bunkers.
    actor.emplacement_creation = None;
    let full = actor.shared_queue_limit / 2 + 1;
    actor.pending_shared.extend(vec![Vec::new(); full]);
    run(engine, 1000, 3000);
    let actor = engine.active.as_ref().unwrap();
    assert_eq!(actor.pending_shared.len(), full);
    clear_queue(engine);
    stand(engine, scene.enemy, FAR);
    run(engine, 3000, 3050);
    let shown = engine.ground_turret(scene.vehicle).unwrap().shown();
    assert_eq!(told(engine), [(scene.vehicle, shown)]);
    clear_queue(engine);
    run(engine, 3050, 4000);
    assert!(told(engine).is_empty(), "once");

    // On its deploy screen it misses a gunner who leaves the gun half empty.
    stand(engine, scene.enemy, from_middle([31., 0., 3.]));
    let actor = engine.active.as_mut().unwrap();
    to_deploy_screen(actor);
    let id = actor.reservation.id.clone();
    ready_on_foot(engine, 9, 4000);
    run(engine, 4000, 6000);
    let shown = engine.ground_turret(scene.vehicle).unwrap().shown();
    assert!(shown.yaw.unwrap().radians() > 1.);
    assert!(engine.bot_gunners.guns[&mount].ammo < MAGAZINE);
    let absent = |engine: &World| {
        let mut people = engine.active.iter().chain(engine.peers.values());
        let actor = people.find(|actor| actor.reservation.id == id).unwrap();
        let packets = actor.pending_shared.iter();
        packets
            .flat_map(|packet| vehicle_rows(packet, engine.wire_profile))
            .filter(|(_, fields)| fields.has_changes())
            .collect::<Vec<_>>()
    };
    assert!(absent(engine).is_empty());
    engine
        .bot_leaves_vehicle(scene.gunner, "test", at(6000), 1)
        .unwrap();
    let rest = absent(engine);
    assert_eq!(rest.len(), 1);
    assert_eq!(rest[0].1.yaw, shown.yaw);
    assert_eq!(rest[0].1.primary.unwrap().ammo_count, MAGAZINE);
}

#[test]
fn a_gun_the_loaded_rules_cannot_fire_stays_silent_and_is_named() {
    type Change = fn(&mut Value);
    let cases: [(&str, Change); 3] = [
        ("unsupported_ground_escort_primary_bullet", |row| {
            row["usage"] = json!("ground_apc_primary");
        }),
        ("unsupported_firearm_schedule", |row| {
            row.as_object_mut().unwrap().remove("firearm");
        }),
        ("unsupported_turret_magazine", |row| {
            row["magazine_capacity"] = json!(1);
        }),
    ];
    for (reason, change) in cases {
        let mut scene = scene(Escort);
        let mut row = row(Escort);
        change(&mut row);
        scene.engine.item_catalog = items(Some(row));
        run(&mut scene.engine, 1000, 4000);
        assert!(shots(&scene.engine).is_empty());
        let found = scene.engine.unusable_vehicle_gun(scene.vehicle);
        assert_eq!(found, Some(reason));
    }
    let scene = scene(Escort);
    assert_eq!(scene.engine.unusable_vehicle_gun(scene.vehicle), None);
}

/// The guns of 16 bunkers, all engaged, and that of a vehicle beside them.
#[test]
fn bunkers_and_vehicles_share_the_rays_and_both_fire() {
    const OWN: u16 = 5;
    let (engine, enemy) = all_guns_manned();
    let place = [70., 1., 90.];
    let mut engine = with_vehicle(engine, [0., 1.5, 290.]);
    let first = *engine.bot_registry.bots.keys().next().unwrap();
    let side = engine.bot_registry.bots[&first].target.clone();
    let catalog = engine.ground_vehicles.as_mut().unwrap();
    let vehicle = catalog.creations_mut().next().unwrap();
    (vehicle.team, vehicle.faction) = (side.squad.team(), side.faction);
    let vehicle = vehicle.index;
    put_vehicle(&mut engine, vehicle, place, UPRIGHT);
    opt_in_primary(&mut engine, vehicle, OWN);
    engine.v212 = Some(dialect(Some("turrets,escorts")));
    engine.item_catalog = items_with([(TURRET, mounted_gun()), (OWN, row(Apc))]);
    stand(&mut engine, enemy, FAR);
    let bot = *engine.bot_registry.bots.keys().next_back().unwrap() + 1;
    let mut gunner = engine.bot_registry.bots[&first].clone();
    gunner.target.object_index = bot;
    gunner.seat = None;
    engine.bot_registry.bots.insert(bot, gunner);
    stand(&mut engine, bot, place);
    engine
        .seat_bot_in_vehicle(bot, in_seat(vehicle, SEAT), None, "test", at(1000), 1)
        .unwrap();
    clear_queue(&mut engine);
    let mut most = 0;
    let (mut bunkers, mut vehicles) = (Vec::new(), Vec::new());
    for ms in (1000..8000).step_by(50) {
        engine.tick_bot_gunners(at(ms), 1).unwrap();
        most = most.max(engine.bot_gunners.rays_spent);
        bunkers.extend(shown(&engine).into_iter().map(|row| row.0));
        vehicles.extend(told(&engine).into_iter().map(|row| row.0));
        clear_queue(&mut engine);
    }
    assert_eq!(most, RAYS_PER_TICK);
    let fired = shots(&engine);
    let by = |key: &str| fired.iter().filter(|shot| !shot[key].is_null()).count();
    assert!(by("vehicle_index") > 3 && by("bunker_index") > 16);
    for shot in &fired {
        let (item, gunner) = match shot["vehicle_index"].is_null() {
            true => (TURRET, false),
            false => (OWN, true),
        };
        assert_eq!(shot["weapon_item"], json!(item));
        assert_eq!(shot["object_index"] == json!(bot), gunner);
    }
    assert!(bunkers.contains(&GUN) && vehicles.iter().all(|&index| index == vehicle));
    assert!(!vehicles.is_empty());
}

#[test]
fn a_client_that_missed_the_last_gunner_is_told_the_gun_is_full_and_free() {
    let mut scene = scene(Escort);
    let (vehicle, gunner) = (scene.vehicle, scene.gunner);
    sturdy(&mut scene.engine, scene.enemy);
    policy(&mut scene.engine).accuracy_per_mille = 0;
    let engine = &mut scene.engine;
    run(engine, 1000, 2200);
    clear_queue(engine);
    let actor = engine.active.as_mut().unwrap();
    to_deploy_screen(actor);
    let id = actor.reservation.id.clone();
    // More changes than wait for a client that is away.
    let mate = another_bot(engine, gunner, 1);
    for step in 0..600 {
        let seat = in_seat(vehicle, 2 + (step % 2) as u8);
        engine
            .seat_bot_in_vehicle(mate, seat, None, "test", at(2200 + step), 1)
            .unwrap();
    }
    run(engine, 2800, 4000);
    engine
        .bot_leaves_vehicle(gunner, "test", at(4000), 1)
        .unwrap();
    let actor = engine.active.as_mut().unwrap();
    assert!(actor.missed_guns.contains(&GunMount::Ground(vehicle)));
    from_deploy_screen(actor);
    clear_queue(engine);
    engine.tell_missed_guns(&[id], at(4100)).unwrap();
    let rows = told(engine);
    assert_eq!(rows.len(), 1);
    let turret = engine.ground_turret(vehicle).unwrap();
    let full = Some(primary(turret.version(), MAGAZINE, false));
    assert_eq!((rows[0].0, rows[0].1.primary), (vehicle, full));
    assert_eq!(rows[0].1.yaw, turret.shown().yaw);
}

#[test]
fn v212_assist_bot_gunner_shares_kill_with_confirmed_driver() {
    for confirmed in [false, true] {
        let mut scene = scene(Escort);
        let engine = &mut scene.engine;
        engine.enable_test_vehicle_assists();
        walk_to(engine, from_middle([4., 0., -3.]), 1010);
        assert_eq!(
            ask(engine, &mut Clients::default(), scene.vehicle, 0, 1020),
            None
        );
        let driver = engine.active.as_mut().unwrap();
        driver.owner_fields.state =
            confirmed.then(|| driver.ground_seat.unwrap().character_state());
        driver.reservation.character.assist_rewards_enabled = Some(true);
        driver.reservation.character.account_id = Some("synthetic-driver".into());
        driver.reservation.character.character_id = Some(42);
        assert!(engine.ground_driver_authority(engine.active.as_ref().unwrap(), scene.vehicle));
        run(engine, 1050, 9000);
        assert_eq!(engine.bot_registry.bots[&scene.gunner].firearm_kd.kills, 1);
        assert_eq!(
            engine
                .active
                .as_ref()
                .unwrap()
                .reward_statistics
                .get(&firearm_assists::STAT)
                .copied()
                .unwrap_or(0),
            i32::from(confirmed)
        );
        assert_eq!(
            engine
                .pending_reward_batch()
                .iter()
                .filter(
                    |r| r.kind == progression::RewardKind::EnemyKillAssist && r.character_id == 42
                )
                .count(),
            usize::from(confirmed)
        );
    }
}

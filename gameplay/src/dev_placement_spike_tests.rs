//! Lab spike requests on the synthetic APC driver and hospital fixtures.
//! Invented positions, identities and timings only.
use super::domination_ground_driver::{driver_engine, ready_on_foot};
use super::*;
use crate::dev_placement::tests::{records, request_path, write};
use crate::protocol_v212::live_objects::IndexMap;
use crate::protocol_v212::live_vehicles::{KIT_DETACH, KIT_REATTACH, Vehicles};
use std::{collections::BTreeMap, path::PathBuf};

const BOT: u16 = 205;
const APC: u32 = 0x0100_0000;

fn v212(engine: &mut Engine<Vec<u8>>) {
    engine.v212 = Some(crate::protocol_v212::live::Dialect::new(
        crate::protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        crate::protocol_v212::live::LiveConfig::default()
            .with_vehicles(Some("emplacement,turret,ground"), Some("3"), None)
            .unwrap(),
    ));
}
fn at(x: f32, z: f32) -> CharacterPosition {
    CharacterPosition { x, y: 2.25, z }
}
/// Bot [`BOT`] of the given side, standing at `position`.
fn add_bot(engine: &mut Engine<Vec<u8>>, team: u8, faction: u8, position: CharacterPosition) {
    let donor = crate::bot_registry::identity_tests::populated_engine("Synthetic Seat");
    let mut bot = donor
        .bot_registry
        .bots
        .values()
        .find(|b| b.target.squad.team() == team)
        .unwrap()
        .clone();
    bot.target.object_index = BOT;
    bot.target.faction = faction;
    let runtime = bot.target.runtime.as_mut().unwrap();
    runtime.position = position;
    runtime.physics_motion = Some(crate::bot_physics::Motion::new([
        position.x.into(),
        position.y.into(),
        position.z.into(),
    ]));
    engine.bot_registry.bots.insert(BOT, bot);
}
/// Human 0 on foot by APC 0 (with a gun), and a bot of its side.
fn apc_world(name: &str) -> (Engine<Vec<u8>>, PathBuf) {
    let mut engine = driver_engine(0);
    crate::ground_turrets::tests::opt_in(&mut engine, 0);
    ready_on_foot(&mut engine, 0, 10);
    stand(&mut engine, 750);
    v212(&mut engine);
    let vehicle = engine.current_ground_vehicle(0).unwrap();
    add_bot(&mut engine, vehicle.team, vehicle.faction, at(97., 97.));
    let path = request_path(name);
    let mut engine = engine.with_dev_placement_file(path.clone());
    place(&mut engine, 755);
    engine.active.as_mut().unwrap().pending_shared.clear();
    (engine, path)
}
/// The client reports itself at (100, 3, 100): a 2.12 mount needs that.
fn stand(engine: &mut Engine<Vec<u8>>, ms: u64) {
    engine.active.as_mut().unwrap().entered_game = true;
    let sequence = super::ground_mount_position::latest(engine) + 1;
    super::ground_mount_position::report(engine, sequence, Some(100), None, ms);
}
fn place(engine: &mut Engine<Vec<u8>>, ms: u64) {
    engine
        .tick_dev_placement(Duration::from_millis(ms), ms / 1000)
        .unwrap();
}
fn ask(engine: &mut Engine<Vec<u8>>, path: &std::path::Path, request: Value, ms: u64) -> Value {
    write(path, &request);
    place(engine, ms);
    records(engine, "dev_placement").pop().unwrap()
}
fn bot_state(engine: &Engine<Vec<u8>>) -> (bool, bool, CharacterPosition) {
    let bot = &engine.bot_registry.bots[&BOT];
    (
        bot.dev_held,
        bot.dev_seat.is_some(),
        bot.target.runtime.unwrap().position,
    )
}
/// The Character state in the first Character row of a v1.0 update.
fn character_state(engine: &Engine<Vec<u8>>, wire: &[u8]) -> Option<(u32, [u32; 3])> {
    let profile = engine.wire_profile;
    let update = ObjectUpdate::decode_with_profile(wire, profile).ok()?;
    if update.header.object_type_mask & 0xff != 1 << 3 {
        return None;
    }
    let mut bits = BitReader::with_profile(wire, profile);
    bits.position = profile.header_bits();
    if bits.read(1).ok()? != 1 || bits.read(16).ok()? != u32::from(BOT) {
        return None;
    }
    // Fields 0-3 are absent in a transition.
    if bits.read(5).ok()? != 1 {
        return None;
    }
    Some((
        bits.read(8).ok()?,
        std::array::from_fn(|_| bits.read(8).unwrap()),
    ))
}
fn wire(engine: &Engine<Vec<u8>>, v1: &[u8]) -> Vec<u8> {
    let map = IndexMap::default().with_vehicles(vehicles());
    let _ = engine;
    crate::protocol_v212::live_objects::to_v212(v1, 1, u32::MAX, &map).bytes
}
fn vehicles() -> Vehicles {
    Vehicles::parse(Some("emplacement,turret,ground"), Some("3")).unwrap()
}
/// A sparse 2.12 update as `(type, index, field) -> raw value`, for the
/// vehicle, emplacement and turret lists.
fn fields_212(bytes: &[u8]) -> BTreeMap<(u8, u64, usize), u64> {
    use crate::protocol_v212::live_objects::BitIn;
    let mut bits = BitIn::new(bytes);
    for width in [16, 32, 32, 16] {
        bits.read(width).unwrap();
    }
    let mask = bits.read(23).unwrap();
    bits.read(32).unwrap();
    let mut found = BTreeMap::new();
    let base = [1, 16, 16, 32, 8, 8, 16, 16, 16, 16, 120, 8, 16, 8, 8, 1];
    let ground: Vec<usize> = base.into_iter().chain([49, 44, 1, 10, 1]).collect();
    for (kind, widths) in [
        (1u8, ground),
        (14, base.to_vec()),
        // The inventory is read below.
        (21, vec![1, 16, 16, 11, 10, 0, 24, 24, 8]),
    ] {
        if mask & (1 << kind) == 0 {
            continue;
        }
        while bits.read(1).unwrap() == 1 {
            let index = bits.read(16).unwrap();
            for (field, &width) in widths.iter().enumerate() {
                if bits.read(1).unwrap() == 0 {
                    continue;
                }
                let value = if width == 0 {
                    let version = bits.read(8).unwrap();
                    for _ in 0..3 {
                        if bits.read(1).unwrap() == 1 {
                            bits.read(12).unwrap();
                        }
                    }
                    version
                } else if width > 64 {
                    bits.read(60).unwrap();
                    bits.read(60).unwrap()
                } else {
                    bits.read(width).unwrap()
                };
                found.insert((kind, index, field), value);
            }
        }
    }
    found
}
fn queued(engine: &mut Engine<Vec<u8>>) -> Vec<BTreeMap<(u8, u64, usize), u64>> {
    let packets: Vec<_> = engine
        .active
        .as_mut()
        .unwrap()
        .pending_shared
        .drain(..)
        .collect();
    packets
        .iter()
        .map(|p| fields_212(&wire(engine, p)))
        .collect()
}

#[test]
fn spike_requests_parse_and_refuse_mixed_or_bad_values() {
    let reason = |value: Value| {
        crate::dev_placement::parse(&value.to_string()).unwrap()[0]
            .as_ref()
            .err()
            .map(|e| e.1.clone())
    };
    for good in [
        json!({"id":"a","bot_seat":{"bot":205,"vehicle":0,"shown_seat":5}}),
        json!({"id":"a","bot_seat":{"bot":205,"hospital":1,"shown_seat":0}}),
        json!({"id":"a","bot_seat":{"bot":205,"release":true}}),
        json!({"id":"a","drive":{"vehicle":0,"points":[[1,2],[3,4]],"speed_mps":6,"rate_hz":10,
            "pose":"forced","throttle":0.5,"brake":true}}),
        json!({"id":"a","drive":{"vehicle":0,"stop":true}}),
        json!({"id":"a","gun":{"hospital":1,"gunner":205,"kit":"detached","yaw_deg":[-45,45],
            "pitch_deg":[0,10],"sweep_seconds":4,"rounds_per_second":10,"ammo":250,"seconds":15}}),
    ] {
        assert_eq!(reason(good.clone()), None, "{good}");
    }
    for (bad, why) in [
        (
            json!({"id":"a","bot_seat":{"bot":1,"shown_seat":0}}),
            "one_of_vehicle_or_hospital_required",
        ),
        (
            json!({"id":"a","bot_seat":{"bot":1,"vehicle":0}}),
            "invalid_shown_seat",
        ),
        (json!({"id":"a","drive":{"vehicle":0}}), "invalid_points"),
        (
            json!({"id":"a","drive":{"vehicle":0,"points":[[1,2]],"rate_hz":15}}),
            "invalid_drive",
        ),
        (
            json!({"id":"a","gun":{"vehicle":0,"seconds":0}}),
            "invalid_gun",
        ),
        (
            json!({"id":"a","player":1,"gun":{"vehicle":0}}),
            "one_request_type_only",
        ),
    ] {
        assert_eq!(reason(bad.clone()).as_deref(), Some(why), "{bad}");
    }
}

#[test]
fn a_bot_shown_as_a_passenger_leaves_wheel_and_gun_to_humans() {
    // From outside (on foot), then from a passenger seat of the same APC.
    for (seat, inside) in [(0u8, false), (1, false), (0, true), (1, true)] {
        let (mut engine, path) = apc_world("seat");
        let known = engine.active.as_ref().unwrap().reservation.id.clone();
        engine.bot_registry.test_known(&known, BOT);
        let row = ask(
            &mut engine,
            &path,
            json!({"id":"s1","bot_seat":{"bot":BOT,"vehicle":0,"shown_seat":5}}),
            760,
        );
        assert_eq!(row["outcome"], "applied", "{row}");
        assert_eq!(row["character_state"], json!([14, [1, 0, 5]]));
        // The client is told of the bot's own seat and nothing about seat 0.
        let sent: Vec<_> = engine
            .active
            .as_mut()
            .unwrap()
            .pending_shared
            .drain(..)
            .collect();
        assert_eq!(sent.len(), 1);
        assert_eq!(character_state(&engine, &sent[0]), Some((14, [1, 0, 5])));
        assert_eq!(engine.ground_driver_owner(0), None);
        if inside {
            assert!(!ground_seat_event(&mut engine, true, APC, 9, 0, 765).is_empty());
        }
        assert!(
            !ground_seat_event(&mut engine, true, APC, seat.into(), 0, 770).is_empty(),
            "seat {seat} inside {inside}: {}",
            String::from_utf8_lossy(&engine.writer)
                .lines()
                .last()
                .unwrap()
        );
        let human = engine.active.as_ref().unwrap();
        assert_eq!(human.ground_seat.unwrap().seat, seat);
        assert_eq!(engine.ground_driver_owner(0), (seat == 0).then_some(0));
        place(&mut engine, 810);
        let seen = records(&engine, "dev_bot_seat_humans").pop().unwrap();
        assert_eq!(seen["humans"][0]["seat"], seat);
        assert_eq!(
            seen["humans"][0]["role"],
            if seat == 0 { "driver" } else { "gunner" }
        );
        // The bot stays in its shown seat.
        assert_eq!((bot_state(&engine).0, bot_state(&engine).1), (true, true));
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn a_seated_bot_follows_its_vehicle_and_leaves_no_seat_behind() {
    let (mut engine, path) = apc_world("release");
    let known = engine.active.as_ref().unwrap().reservation.id.clone();
    engine.bot_registry.test_known(&known, BOT);
    // Shown in the driver's seat this time.
    ask(
        &mut engine,
        &path,
        json!({"id":"s1","bot_seat":{"bot":BOT,"vehicle":0,"shown_seat":0}}),
        760,
    );
    // A client meeting the bot now gets the seat in its snapshot.
    let snapshot = |engine: &Engine<Vec<u8>>| {
        engine.bot_registry.bots[&BOT]
            .snapshot(Duration::from_millis(800), engine.wire_profile)
            .unwrap()
    };
    let seated = snapshot(&engine);
    ask(
        &mut engine,
        &path,
        json!({"id":"d1","drive":{"vehicle":0,"points":[[110,100]],"speed_mps":10}}),
        800,
    );
    for ms in (850..=2000).step_by(50) {
        place(&mut engine, ms);
    }
    let vehicle = engine.current_ground_vehicle(0).unwrap().position;
    assert_eq!((vehicle.x, vehicle.z), (110., 100.));
    assert_eq!(bot_state(&engine).2, vehicle);
    engine.active.as_mut().unwrap().pending_shared.clear();
    let row = ask(
        &mut engine,
        &path,
        json!({"id":"s2","bot_seat":{"bot":BOT,"release":true}}),
        2050,
    );
    assert_eq!(row["outcome"], "applied", "{row}");
    let ended = records(&engine, "dev_bot_seat_ended").pop().unwrap();
    assert_eq!(ended["reason"], "released");
    assert_eq!(ended["on_foot"]["from"], "seat_exit", "{ended}");
    let (held, seat, on_foot) = bot_state(&engine);
    assert!(!held && !seat);
    assert_ne!((on_foot.x, on_foot.z), (vehicle.x, vehicle.z));
    let sent = engine.active.as_ref().unwrap().pending_shared.clone();
    assert_eq!(character_state(&engine, &sent[0]), Some((1, [0; 3])));
    assert_ne!(snapshot(&engine), seated);
    // Killed in the seat: nothing seated remains either.
    ask(
        &mut engine,
        &path,
        json!({"id":"s3","bot_seat":{"bot":BOT,"vehicle":0,"shown_seat":5}}),
        2100,
    );
    engine.bot_registry.bots.get_mut(&BOT).unwrap().health = 0;
    place(&mut engine, 2150);
    let ended = records(&engine, "dev_bot_seat_ended").pop().unwrap();
    assert_eq!(ended["reason"], "killed");
    assert!(engine.bot_registry.bots[&BOT].dev_seat.is_none());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_drive_follows_the_ground_until_a_human_takes_the_wheel() {
    let (mut engine, path) = apc_world("drive");
    let row = ask(
        &mut engine,
        &path,
        json!({"id":"d1","drive":{"vehicle":0,"points":[[106,100],[106,110]],"speed_mps":8,
            "rate_hz":10,"throttle":0.5}}),
        800,
    );
    assert_eq!(row["outcome"], "applied", "{row}");
    assert_eq!(row["clearance_m"], 1.0);
    for ms in (850..=1200).step_by(50) {
        place(&mut engine, ms);
    }
    let sent = queued(&mut engine);
    // Ten a second, each with pose and throttle, and never an owner.
    assert_eq!(sent.len(), 4);
    for update in &sent {
        let fields: Vec<_> = update.keys().map(|k| (k.0, k.1, k.2)).collect();
        assert_eq!(fields, [(1, 0, 16), (1, 0, 17), (1, 0, 19)]);
        assert_eq!(update[&(1, 0, 19)], 128);
    }
    let pose = engine.ground_runtime.as_ref().unwrap().get(0).unwrap().pose;
    assert!((pose.position.x - 103.2).abs() < 0.05, "{pose:?}");
    assert_eq!(pose.position.y, 3.);
    // Heading +x (90 degrees), reached within the turn rate.
    assert!(pose.rotation[1] > 0.3);
    // A human on foot beside it takes the wheel.
    assert!(!ground_seat_event(&mut engine, true, APC, 0, 0, 1210).is_empty());
    engine.active.as_mut().unwrap().pending_shared.clear();
    place(&mut engine, 1250);
    let ended = records(&engine, "dev_drive_ended").pop().unwrap();
    assert_eq!(
        (&ended["reason"], &ended["driver"]),
        (&json!("human_took_wheel"), &json!(0))
    );
    assert!(queued(&mut engine).is_empty(), "nothing goes to the driver");
    // Its reports are accepted from the pose the server left.
    let x = ((pose.position.x + 0.5) * 32.) as u32;
    let report = ground_driver_relay(engine.wire_profile, 0, 60, x);
    dispatch(&mut engine, &report, 1400).unwrap();
    let now = engine.current_ground_vehicle(0).unwrap().position.x;
    assert!((now - pose.position.x - 0.5).abs() < 0.05, "{now}");
    // A vehicle with a human driver is refused.
    let row = ask(
        &mut engine,
        &path,
        json!({"id":"d2","drive":{"vehicle":0,"points":[[100,100]]}}),
        1450,
    );
    assert_eq!(row["reason"], "vehicle_has_human_driver");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_driver_pose_and_a_forced_pose_are_the_same_on_the_2_12_wire() {
    let mut bytes = Vec::new();
    for pose in ["driver", "forced"] {
        let (mut engine, path) = apc_world(pose);
        ask(
            &mut engine,
            &path,
            json!({"id":"d1","drive":{"vehicle":0,"points":[[106,103]],"pose":pose}}),
            800,
        );
        place(&mut engine, 850);
        let update = queued(&mut engine).remove(0);
        assert_eq!(update.len(), 2);
        bytes.push(update);
        // Stopping settles every client on the server's own pose.
        ask(
            &mut engine,
            &path,
            json!({"id":"d2","drive":{"vehicle":0,"stop":true}}),
            900,
        );
        let ended = records(&engine, "dev_drive_ended").pop().unwrap();
        assert_eq!(ended["reason"], "stopped");
        std::fs::remove_file(path).unwrap();
    }
    assert_eq!(bytes[0], bytes[1]);
}

/// Runs one gun action and returns what a ready client got at the start,
/// while firing, and at the end; then what a later client gets.
fn fire(
    engine: &mut Engine<Vec<u8>>,
    path: &std::path::Path,
    mut gun: Value,
    turret: u64,
    parent: (u8, u64),
) {
    let kit = gun["kit"].as_str().unwrap().to_owned();
    let owner = gun["gunner"].as_u64().unwrap_or(0xffff);
    let extra = json!({"yaw_deg":[-45,45],"pitch_deg":[0,10],"sweep_seconds":1,
        "rounds_per_second":20,"ammo":250,"seconds":1});
    gun.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let row = ask(engine, path, json!({"id":"g1","gun":gun}), 1000);
    assert_eq!(row["outcome"], "applied", "{row}");
    let start = queued(engine).remove(0);
    assert_eq!(start[&(21, turret, 2)], owner);
    assert!(start.contains_key(&(21, turret, 5)), "inventory");
    let ammo = |update: &BTreeMap<_, u64>| (update[&(21, turret, 6)] >> 1) & 0xff;
    assert_eq!(ammo(&start), 250);
    let link = (parent.0, parent.1, 6);
    let expected = match kit.as_str() {
        "attached" => None,
        "reattach" => Some(turret),
        _ => Some(0xffff),
    };
    assert_eq!(start.get(&link).copied(), expected, "{kit}");
    for ms in (1050..2000).step_by(50) {
        place(engine, ms);
    }
    let fired = queued(engine);
    let counts: Vec<_> = fired
        .iter()
        .filter(|u| u.contains_key(&(21, turret, 6)))
        .map(ammo)
        .collect();
    assert!(counts.len() >= 18, "{counts:?}");
    assert!(counts.windows(2).all(|w| w[1] + 1 == w[0]), "{counts:?}");
    assert!(fired.iter().any(|u| u.contains_key(&(21, turret, 3))));
    assert!(fired.iter().all(|u| !u.contains_key(&(21, turret, 2))));
    // A client back from loading gets the current state.
    engine.active.as_mut().unwrap().ready_for_updates = false;
    place(engine, 1960);
    engine.active.as_mut().unwrap().ready_for_updates = true;
    place(engine, 1970);
    let late = queued(engine);
    let late = late
        .iter()
        .find(|u| u.contains_key(&(21, turret, 2)))
        .unwrap();
    assert_eq!(late[&(21, turret, 2)], owner);
    assert_eq!(
        late.get(&link).copied(),
        (kit == "detached").then_some(0xffff)
    );
    place(engine, 2000);
    let end = queued(engine).pop().unwrap();
    assert_eq!((end[&(21, turret, 2)], ammo(&end)), (0xffff, 250));
    assert_eq!(
        end.get(&link).copied(),
        (kit == "detached").then_some(turret)
    );
    let ended = records(engine, "dev_gun_ended").pop().unwrap();
    assert_eq!(ended["reason"], "finished");
}

#[test]
fn a_gun_fires_with_and_without_a_shown_gunner_and_kit() {
    assert_ne!(KIT_DETACH, KIT_REATTACH);
    for (kit, gunner) in [
        ("attached", Some(BOT)),
        ("attached", None),
        ("reattach", None),
        ("detached", None),
    ] {
        let (mut engine, path) = apc_world("apc-gun");
        fire(
            &mut engine,
            &path,
            json!({"vehicle":0,"gunner":gunner,"kit":kit}),
            32,
            (1, 0),
        );
        // A human still mounts it the ordinary way.
        stand(&mut engine, 2040);
        assert!(!ground_seat_event(&mut engine, true, APC, 1, 0, 2050).is_empty());
        std::fs::remove_file(path).unwrap();

        let mut engine = crate::structures::domination_bunker_seat_tests::fixture();
        crate::hospital_turrets::tests::enable_synthetic_hospital_turrets(&mut engine);
        v212(&mut engine);
        let (team, faction) = {
            let hospital = engine.bunker_world.as_ref().unwrap().hospital(5).unwrap();
            (hospital.team, hospital.faction)
        };
        add_bot(&mut engine, team, faction, at(3., 3.));
        let path = request_path("hospital-gun");
        let mut engine = engine.with_dev_placement_file(path.clone());
        place(&mut engine, 900);
        let row = ask(
            &mut engine,
            &path,
            json!({"id":"s1","bot_seat":{"bot":BOT,"hospital":5,"shown_seat":0}}),
            950,
        );
        assert_eq!(row["outcome"], "applied", "{row}");
        assert_eq!(row["character_state"], json!([14, [13, 5, 0]]));
        engine.active.as_mut().unwrap().pending_shared.clear();
        fire(
            &mut engine,
            &path,
            json!({"hospital":5,"gunner":gunner,"kit":kit}),
            10,
            (14, 5),
        );
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn a_human_taking_the_gun_ends_the_action_without_touching_the_grant() {
    let (mut engine, path) = apc_world("gun-taken");
    ask(
        &mut engine,
        &path,
        json!({"id":"g1","gun":{"vehicle":0,"gunner":BOT}}),
        760,
    );
    // The gun's own updates are still queued, so the grant waits behind them.
    let before = engine.active.as_ref().unwrap().pending_shared.len();
    assert!(before > 0);
    assert!(ground_seat_event(&mut engine, true, APC, 1, 0, 770).is_empty());
    let active = engine.active.as_ref().unwrap();
    assert!(active.pending_shared.len() > before);
    assert_eq!(active.ground_seat.unwrap().seat, 1);
    engine.active.as_mut().unwrap().pending_shared.clear();
    place(&mut engine, 810);
    let ended = records(&engine, "dev_gun_ended").pop().unwrap();
    assert_eq!(ended["reason"], "human_took_gun");
    assert!(queued(&mut engine).is_empty());
    assert_eq!(
        engine.ground_turret_snapshot(0).unwrap().turret_owner,
        Some(0)
    );
    std::fs::remove_file(path).unwrap();
}

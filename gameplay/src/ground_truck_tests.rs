//! SYNTHETIC crewed motor-pool trucks of a 2.12 Domination: the driver (0), the
//! roof gun (1) and the passengers (2..=9), four occupants in all. Every map,
//! vehicle and number here is invented.
use super::{
    domination_ground_driver::{
        armored_loadout, client_packet, destroy_vehicle, empty_update, joining, updates,
    },
    *,
};
use crate::{
    ground_seats::PassengerSeat,
    ground_turrets::{PolicyKind, bind_domination, tests::synthetic_policy},
    retail_build::V212,
};
use std::collections::BTreeMap;

/// The first defenders' truck of the fixture: spawn point 8 at our own number.
const TRUCK: u16 = 27;
const OBJECT: u32 = 0x0100_0000 | TRUCK as u32;
const DEFENDERS: u8 = 2;

fn crewed() -> (SpawnCatalog, Catalog) {
    let (spawns, mut value) = v212::canal(8);
    v212::with_drivers(&mut value, 8);
    v212::with_trucks(&mut value);
    let catalog = Catalog::from_json(&value.to_string(), &spawns).unwrap();
    assert_eq!(
        catalog.source_spawn_type(catalog.vehicle(TRUCK).unwrap()),
        Some(7)
    );
    (spawns, catalog)
}

fn engine() -> Engine<Vec<u8>> {
    let mut engine = acquisition_entry::acquisition()
        .with_match_limits(1, 64)
        .unwrap();
    let (spawns, mut catalog) = crewed();
    let guns: BTreeMap<_, _> = catalog
        .creations()
        .filter(|vehicle| catalog.source_spawn_type(vehicle) == Some(7))
        .map(|vehicle| (vehicle.index, synthetic_policy(PolicyKind::Truck, 6)))
        .collect();
    assert_eq!(guns.len(), 8);
    catalog.set_turret_policies(guns);
    engine.spawn_catalog = Some(spawns);
    let floor = ground_driver_test_floor(&engine);
    let mut engine = engine
        .with_ground_vehicles(catalog)
        .unwrap()
        .with_collision_world(floor);
    let spawns = engine.spawn_catalog.as_ref().unwrap();
    let rules = character_damage_rules::Rules::from_json(&json!({
        "schema_version":1,"application_id":20231,"map_name":spawns.map_name(),"game_type":2,
        "friendly_fire_multiplier":0.5,
        "provenance":{"spawn_catalog_sha256":spawns.source_sha256().unwrap(),"source":"synthetic"}
    }).to_string()).unwrap();
    engine = engine.with_character_damage_rules(rules).unwrap();
    engine.item_catalog = crate::human_kill_reward_tests::combat_items_for_ground_test(0.);
    engine
}

/// `player` of `faction` on foot beside the truck.
fn beside(engine: &mut Engine<Vec<u8>>, player: u16, faction: u8, now: u64) {
    reserve_faction(engine, player, faction);
    let actor = engine.active.as_mut().unwrap();
    ready(actor);
    actor.life = CharacterLife::Alive {
        generation: 1,
        health_quarter_points: 400,
    };
    owner_update(engine, now, 0);
    engine.active.as_mut().unwrap().tracking.server_position(
        CharacterPosition {
            x: 100.,
            y: 3.,
            z: 100.,
        },
        player_tracking::PositionOrigin::ServerSpawn,
        now,
    );
    armored_loadout(engine);
}

fn sit(engine: &mut Engine<Vec<u8>>, player: u16, seat: u8, now: u64) -> bool {
    !ground_seat_event(engine, true, OBJECT, seat.into(), player, now).is_empty()
}

fn seat(engine: &Engine<Vec<u8>>) -> Option<PassengerSeat> {
    engine.active.as_ref().unwrap().ground_seat
}

fn gunner(engine: &Engine<Vec<u8>>) -> Option<u16> {
    engine.ground_turret_snapshot(TRUCK)?.turret_owner
}

fn denial(engine: &Engine<Vec<u8>>) -> String {
    std::str::from_utf8(&engine.writer)
        .unwrap()
        .lines()
        .rev()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|record| record["op"] == "event")
        .unwrap()["gameplay_denial"]
        .to_string()
}

#[test]
fn a_defender_drives_takes_the_gun_and_gets_out_of_a_truck() {
    let mut engine = engine();
    let profile = engine.wire_profile;
    beside(&mut engine, 0, DEFENDERS, 10);
    assert!(sit(&mut engine, 0, 0, 20), "{}", denial(&engine));
    assert_eq!(engine.ground_driver_owner(TRUCK), Some(0));
    let drive = |sequence, x| ground_driver_relay(profile, TRUCK, sequence, x);
    dispatch(&mut engine, &drive(20, 3232), 120).unwrap();
    assert_eq!(
        engine.current_ground_vehicle(TRUCK).unwrap().position.x,
        101.
    );

    // To the gun: the wheel is given up, and so is moving the truck.
    assert!(sit(&mut engine, 0, 1, 130), "{}", denial(&engine));
    assert_eq!(engine.ground_driver_owner(TRUCK), None);
    assert_eq!(gunner(&engine), Some(0));
    assert_eq!(
        engine.ground_gunner_kind(engine.active.as_ref().unwrap()),
        Some(PolicyKind::Truck)
    );
    dispatch(&mut engine, &drive(40, 3248), 230).unwrap();
    assert_eq!(
        engine.current_ground_vehicle(TRUCK).unwrap().position.x,
        101.
    );

    // To each passenger seat, back to the wheel and out.
    for passenger in 2..=9 {
        assert!(sit(&mut engine, 0, passenger, 240 + u64::from(passenger)));
        assert_ne!(gunner(&engine), Some(0));
    }
    assert!(!sit(&mut engine, 0, 10, 260), "a truck ends at seat 9");
    assert!(sit(&mut engine, 0, 0, 270));
    let exit = ground_seat_event(&mut engine, false, OBJECT, 0, 0, 2300);
    assert!(!exit.is_empty(), "{}", denial(&engine));
    assert_eq!(seat(&engine), None);
    assert_eq!(engine.ground_driver_owner(TRUCK), None);
}

#[test]
fn a_truck_holds_four_defenders_and_no_attacker() {
    let mut engine = engine();
    beside(&mut engine, 0, 1, 10);
    assert!(!sit(&mut engine, 0, 0, 20));
    assert!(denial(&engine).contains("passenger_vehicle_side_mismatch"));
    for (player, wanted) in [(1u16, 0u8), (2, 1), (3, 2), (4, 9)] {
        let now = u64::from(player) * 100;
        beside(&mut engine, player, DEFENDERS, now);
        assert!(
            sit(&mut engine, player, wanted, now + 5),
            "{}",
            denial(&engine)
        );
    }
    beside(&mut engine, 5, DEFENDERS, 500);
    assert!(!sit(&mut engine, 5, 5, 505));
    assert!(denial(&engine).contains("ground_passenger_seats_full"));
    assert_eq!(engine.ground_driver_owner(TRUCK), Some(1));
    assert_eq!(gunner(&engine), Some(2));

    let vehicle = engine.current_ground_vehicle(TRUCK).unwrap();
    assert!(engine.ground_occupancy_full(&vehicle, character_seats::Count::Everyone));
}

/// What `updates` tell a 2.12 client of the truck, in its own layout: the owner
/// of the truck (the driver) and the one of its Turret (the gunner).
fn owners_212(updates: &[Vec<u8>]) -> (Option<u64>, Option<u64>) {
    use crate::protocol_v212::{
        OptIn,
        live::{Dialect, LiveConfig},
    };
    const GROUND: [usize; 21] = [
        1, 16, 16, 32, 8, 8, 16, 16, 16, 16, 120, 8, 16, 8, 8, 1, 49, 44, 1, 10, 1,
    ];
    const TURRET_OWNER: usize = 2;
    let dialect = Dialect::new(
        OptIn::from_value(Some("1")).unwrap(),
        LiveConfig::default()
            .with_vehicles(Some("emplacement,turret,ground"), None, None)
            .unwrap(),
    );
    let (mut driver, mut gunner) = (None, None);
    for wire in updates
        .iter()
        .flat_map(|update| dialect.outbound(update).messages)
    {
        let mut position = 96;
        let mut read = |width: usize| {
            (0..width).fold(0u64, |value, _| {
                let bit = wire[position / 8] >> (7 - position % 8) & 1;
                position += 1;
                value << 1 | u64::from(bit)
            })
        };
        let mask = read(23);
        read(32);
        if mask & (1 << 1) != 0 {
            while read(1) == 1 {
                let index = read(16);
                for (field, width) in GROUND.into_iter().enumerate() {
                    if read(1) == 1 {
                        let value = read(width);
                        if field == 1 && index == u64::from(TRUCK) {
                            driver = Some(value);
                        }
                    }
                }
            }
        }
        if mask & (1 << 3) != 0 {
            while read(1) == 1 {
                read(16);
                for field in 0..23 {
                    if read(1) == 1 {
                        read(match field {
                            4 => 32,
                            5 => 49,
                            7 => 10,
                            other => panic!("unexpected Character field {other}"),
                        });
                    }
                }
            }
        }
        if mask & (1 << 21) != 0 {
            while read(1) == 1 {
                let slot = read(16);
                for field in 0..9 {
                    if read(1) == 0 {
                        continue;
                    }
                    let value = match field {
                        0 => read(1),
                        1 | TURRET_OWNER => read(16),
                        3 => read(11),
                        4 => read(10),
                        5 => {
                            read(8);
                            for _ in 0..3 {
                                if read(1) == 1 {
                                    read(12);
                                }
                            }
                            0
                        }
                        other => panic!("unexpected Turret field {other}"),
                    };
                    if field == TURRET_OWNER && slot == 32 + u64::from(TRUCK) {
                        gunner = Some(value);
                    }
                }
            }
        }
    }
    (driver, gunner)
}

/// Seat changes and the first look of a player who joins later, both as a 2.12
/// client reads them.
#[test]
fn who_joins_later_is_told_the_driver_and_the_gunner_of_a_truck() {
    const FIRST: &str = "synthetic-reservation-0001";
    const JOINER: &str = "synthetic-reservation-0003";
    let mut engine = engine();
    let profile = engine.wire_profile;
    beside(&mut engine, 1, DEFENDERS, 100);
    let wheel = ground_seat_event(&mut engine, true, OBJECT, 0, 1, 105);
    assert_eq!(owners_212(&updates(&wheel, FIRST)).0, Some(1));
    beside(&mut engine, 2, DEFENDERS, 200);
    let gun = ground_seat_event(&mut engine, true, OBJECT, 1, 2, 205);
    assert_eq!(
        owners_212(&updates(&gun, "synthetic-reservation-0002")).1,
        Some(2)
    );

    joining(&mut engine, 3);
    let messages = client_packet(&mut engine, 3, &empty_update(profile, 1, 800), 800);
    assert_eq!(owners_212(&updates(&messages, JOINER)), (Some(1), Some(2)));
}

#[test]
fn a_destroyed_truck_takes_its_occupants_and_its_grants_with_it() {
    let mut engine = engine();
    for (player, wanted) in [(1u16, 0u8), (2, 1), (3, 4)] {
        let now = u64::from(player) * 100;
        beside(&mut engine, player, DEFENDERS, now);
        assert!(sit(&mut engine, player, wanted, now + 5));
    }
    destroy_vehicle(&mut engine, TRUCK, 500);
    assert_eq!(engine.ground_driver_owner(TRUCK), None);
    assert!(!sit(&mut engine, 3, 0, 510));
    let runtime = engine.ground_runtime.as_ref().unwrap();
    assert!(
        !runtime
            .get(TRUCK)
            .unwrap()
            .turret
            .as_ref()
            .unwrap()
            .has_grant()
    );
    for actor in engine.active.iter().chain(engine.peers.values()) {
        assert!(!actor.life.is_alive() && actor.ground_seat.is_none());
    }
}

/// One invented roof gun per faction, at the wire IDs its item list gives it.
fn guns() -> (item_catalog::ItemCatalog, [u16; 3]) {
    let ids = [1, 2, 3].map(|list: u16| ((list << 10) | 7) + 50);
    let mut items = serde_json::Map::new();
    let mut bullets = serde_json::Map::new();
    for (list, id) in (1..).zip(ids) {
        let (name, reference) = (
            format!("synthetic_gun_{list}"),
            format!("FactionItemList{list}:7"),
        );
        items.insert(
            reference.clone(),
            json!({"authored_ref":reference,"faction_list":format!("FactionItemList{list}"),
                "local_ordinal":7,"wire_item_id":null,"name":name,"item_type":"kWeapon",
                "definition":{"group":"weapons","name":name}}),
        );
        let mut bullet = crate::retail_combat::hospital_primary_tests::combat_catalog_bullet();
        bullet["authored_ref"] = json!(reference);
        bullet["name"] = json!(name);
        bullet["usage"] = json!("ground_escort_primary");
        bullets.insert(id.to_string(), bullet);
    }
    let definitions: serde_json::Map<_, _> = (1..=3)
        .map(|list| {
            (
                format!("synthetic_gun_{list}"),
                json!({"parameters":{"magazine_capacity":9}}),
            )
        })
        .collect();
    let catalog = item_catalog::ItemCatalog::from_value_for_application(
        json!({"schema_version":2,"application_id":20231,"items":items,
            "definitions":{"weapons":definitions},"resources":{}}),
        crate::human_kill_reward_tests::synthetic_blast_rules(),
        20231,
    )
    .unwrap();
    let combat = crate::retail_combat::RetailCombatCatalog::from_json(&json!({
        "schema_version":2,"application_id":20231,"status":"synthetic",
        "authority":{"bullet_damage":true,"armor_reduction":true,"body_damage":true,
            "grenade_damage":false,"grenade_physics":false,"healing_schedule":false,"ammo_tokens":false},
        "provenance":{"catalog_sha256":"1".repeat(64),"source_archive_sha256":"2".repeat(64)},
        "bullets":bullets,"armor":{},"grenades":{},"healing":{},"unsupported":{},"limitations":[],
        "body":(0..16).map(|location| json!({"location":location,"armor_area":0,"multiplier":1.0,
            "incapacitated_multiplier":1.0,"source":{}})).collect::<Vec<_>>()
    }).to_string()).unwrap();
    (catalog.with_retail_combat(combat), ids)
}

fn rules(spawns: &SpawnCatalog, catalog: &Catalog, ids: [u16; 3]) -> Value {
    let trucks: Vec<_> = catalog
        .creations()
        .filter(|vehicle| catalog.source_spawn_type(vehicle) == Some(7))
        .map(|vehicle| {
            json!({"vehicle_index":vehicle.index,"spawn_point_index":vehicle.spawn_point_index,
                "spawn_point_token":vehicle.spawn_point_token,"faction":vehicle.faction})
        })
        .collect();
    let row = |spawn: String, ground: String, map: &str| {
        json!({"map_name":map,"spawn_catalog_sha256":spawn,"ground_catalog_sha256":ground,
            "vehicles":trucks})
    };
    let mut profiles = vec![row(
        spawns.source_sha256().unwrap().into(),
        catalog.raw_sha256().into(),
        spawns.map_name(),
    )];
    profiles.extend((3..8).map(|n| {
        row(
            n.to_string().repeat(64),
            n.to_string().repeat(64),
            "invented",
        )
    }));
    json!({"schema":"mag_domination_truck_turrets_v1",
        "source":{"item_catalog_sha256":"1".repeat(64),"retail_elf_sha256":V212.engine,
            "retail_archive_sha256":"2".repeat(64),"retail_main_sha256":"3".repeat(64),
            "pose_proof_sha256":"4".repeat(64),"wire_proof_sha256":"5".repeat(64),
            "vehicle_type_token":12345},
        "variants":(0..3).zip(ids).map(|(faction, id)| json!({"faction":faction,"primary_item_id":id,
            "seat_node":"turret_01","seat_index":1,"turret_index":0,"occupant_visible":false,
            "local_position_xyz":[0.,1.,-0.5]})).collect::<Vec<_>>(),
        "profiles":profiles})
}

#[test]
fn crewed_trucks_and_their_gun_rules_come_together() {
    let (items, ids) = guns();
    let bind = |spawns: &SpawnCatalog, catalog: &mut Catalog, source: Option<&Value>| {
        let raw = source.map(|source| source.to_string().into_bytes());
        bind_domination(catalog, spawns, &items, V212.engine, None, raw.as_deref())
            .map_err(|error| error.to_string())
    };
    let (spawns, mut catalog) = crewed();
    let document = rules(&spawns, &catalog, ids);
    assert_eq!(
        catalog.validate_truck_turrets(),
        Err("ground_truck_turret_source_required")
    );
    assert_eq!(
        bind(&spawns, &mut catalog, None).unwrap_err(),
        "ground_truck_crew_source_mismatch"
    );
    bind(&spawns, &mut catalog, Some(&document)).unwrap();
    catalog.validate_truck_turrets().unwrap();
    assert!(catalog.turret_policy(TRUCK).is_some());
    assert_eq!(catalog.seat_occupant_visible(TRUCK, 1), Some(false));

    // Every truck needs its gun, of its own faction's list.
    let mut partial = document.clone();
    partial["profiles"][0]["vehicles"]
        .as_array_mut()
        .unwrap()
        .pop();
    assert_eq!(
        bind(&spawns, &mut catalog, Some(&partial)).unwrap_err(),
        "ground_turret_placement_mismatch"
    );
    let mut foreign = document.clone();
    foreign["variants"][0]["primary_item_id"] = json!(ids[1]);
    assert_eq!(
        bind(&spawns, &mut catalog, Some(&foreign)).unwrap_err(),
        "invalid_ground_turret_variant"
    );
    // APC rules do not bind trucks.
    let mut apc = document.clone();
    apc["schema"] = json!("mag_domination_apc_turrets_v1");
    assert_eq!(
        bind(&spawns, &mut catalog, Some(&apc)).unwrap_err(),
        "ground_turret_source_mismatch"
    );

    // Trucks without seats take no gun rules, and need none.
    let (spawns, mut value) = v212::canal(8);
    v212::with_drivers(&mut value, 8);
    let mut bare = Catalog::from_json(&value.to_string(), &spawns).unwrap();
    bind(&spawns, &mut bare, None).unwrap();
    bare.validate_truck_turrets().unwrap();
    assert_eq!(
        bind(&spawns, &mut bare, Some(&document)).unwrap_err(),
        "ground_truck_crew_source_mismatch"
    );
}

//! Synthetic source-bound catalog and real replication planner checks.
use super::*;
use crate::ground_vehicles::Catalog;

fn catalog(engine: &Engine<Vec<u8>>) -> Value {
    json!({"format":"mag_ground_vehicles","schema_version":1,
        "source":{"spawn_catalog_sha256":engine.spawn_catalog.as_ref().unwrap().source_sha256().unwrap(),
            "native_elf_sha256":"a".repeat(64),"native_binding_sha256":"b".repeat(64),
            "vehicle_properties_sha256":"c".repeat(64)},
        "vehicles":[{"index":0,"spawn_point_index":0,"spawn_point_token":1000,
            "vehicle_type_token":12345,"faction":1,"team":0,"modifier":0,
            "position":{"x":100.,"y":3.,"z":100.},"rotation":[0.,0.,0.,1.],
            "health_quarter_points":600}]})
}
fn configured() -> Engine<Vec<u8>> {
    let engine = acquisition_entry::acquisition()
        .with_match_limits(1, 64)
        .unwrap();
    let vehicles = Catalog::from_json(
        &catalog(&engine).to_string(),
        engine.spawn_catalog.as_ref().unwrap(),
    )
    .unwrap();
    engine.with_ground_vehicles(vehicles).unwrap()
}

#[test]
fn ground_vehicle_catalog_requires_exact_native_spawn_binding_and_match_side() {
    let engine = acquisition_entry::acquisition();
    let spawns = engine.spawn_catalog.as_ref().unwrap();
    let value = catalog(&engine);
    assert!(Catalog::from_json(&value.to_string(), spawns).is_ok());
    for (field, bad) in [
        ("spawn_point_token", json!(9999)),
        ("faction", json!(0)),
        ("spawn_point_index", json!(99)),
        ("team", json!(1)),
    ] {
        let mut bad_value = value.clone();
        bad_value["vehicles"][0][field] = bad;
        assert!(
            Catalog::from_json(&bad_value.to_string(), spawns).is_err(),
            "{field}"
        );
    }
    let mut bad = value.clone();
    bad["source"]["spawn_catalog_sha256"] = json!("0".repeat(64));
    assert!(Catalog::from_json(&bad.to_string(), spawns).is_err());
    let mut bad = value.clone();
    bad["vehicles"]
        .as_array_mut()
        .unwrap()
        .push(value["vehicles"][0].clone());
    assert!(Catalog::from_json(&bad.to_string(), spawns).is_err());
    let mut unverified = acquisition_entry::acquisition();
    let mut source = spawn_json();
    source["maps"][0]["runtime_indices_verified"] = json!(false);
    source["maps"][0]["forward_spawns"] = json!([]);
    unverified.spawn_catalog = Some(spawns_from_value(source));
    assert!(
        Catalog::from_json(
            &catalog(&unverified).to_string(),
            unverified.spawn_catalog.as_ref().unwrap()
        )
        .is_err()
    );
}
fn spawns_from_value(value: Value) -> SpawnCatalog {
    spawns(value).unwrap()
}

#[test]
fn ground_vehicle_creation_replays_exactly_and_late_join_gets_its_own_snapshot() {
    let mut engine = configured();
    reserve(&mut engine, 0);
    ready(engine.active.as_mut().unwrap());
    let frames = owner_update(&mut engine, 10, 0);
    let packet = protocol::decode_hex(&frames[0].payload_hex);
    let header = ObjectUpdate::decode_with_profile(&packet, engine.wire_profile)
        .unwrap()
        .header;
    assert_eq!(header.object_type_mask, 1 << 1);
    assert_eq!(engine.active.as_ref().unwrap().ground_vehicle_batch, 1);
    let replay = owner_update(&mut engine, 20, header.sequence);
    assert_eq!(protocol::decode_hex(&replay[0].payload_hex), packet);
    assert_eq!(engine.active.as_ref().unwrap().ground_vehicle_batch, 1);
    reserve(&mut engine, 1);
    ready(engine.active.as_mut().unwrap());
    let frames = owner_update(&mut engine, 30, 0);
    let packet = protocol::decode_hex(&frames[0].payload_hex);
    assert_eq!(
        ObjectUpdate::decode_with_profile(&packet, engine.wire_profile)
            .unwrap()
            .header
            .object_type_mask,
        1 << 1
    );
    assert_eq!(engine.active.as_ref().unwrap().ground_vehicle_batch, 1);
}

#[test]
fn ground_vehicle_creation_does_not_commit_when_evidence_recording_fails() {
    let mut engine = configured();
    reserve(&mut engine, 0);
    ready(engine.active.as_mut().unwrap());
    engine.max_log = engine.written;
    let header = UpdateHeader {
        sequence: 1,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 0,
        timestamp_ms: 10,
    };
    let packet = ObjectUpdate { header, wire: &[] }
        .encode_empty_with_profile(engine.wire_profile)
        .unwrap();
    assert!(dispatch(&mut engine, &packet, 10).is_err());
    assert_eq!(engine.active.as_ref().unwrap().ground_vehicle_batch, 0);
    assert!(
        engine
            .active
            .as_ref()
            .unwrap()
            .replication_history
            .is_empty()
    );
}

#[test]
fn apc_passenger_catalog_accepts_explicit_spawn_binding_and_exit_offsets() {
    let mut engine = acquisition_entry::acquisition();
    let mut source = apc_spawn_json(1);
    source["maps"][0]["locations"][1]["kind"] = json!("on_foot");
    engine.spawn_catalog = Some(spawns(source).unwrap());
    let mut value = catalog(&engine);
    value["vehicles"][0]["passenger_seats"] = json!([2, 3, 4, 5, 6, 7, 8, 9]);
    value["vehicles"][0]["maximum_occupancy"] = json!(8);
    value["passenger_spawns"] =
        json!([{ "spawn_point_index":0, "spawn_point_token":1000, "vehicle_index":0 }]);
    value["vehicles"][0]["passenger_exit_candidates"] =
        json!([{ "ranking_offset":[1.,0.,0.], "position_offset":[3.,0.,0.] }]);
    assert!(Catalog::from_json(&value.to_string(), engine.spawn_catalog.as_ref().unwrap()).is_ok());
}

fn area_vehicle_setup() -> (Engine<Vec<u8>>, Value) {
    let mut engine = acquisition_entry::acquisition();
    let mut source = apc_spawn_json(1);
    source["maps"][0]["locations"][1]["kind"] = json!("on_foot");
    engine.spawn_catalog = Some(spawns(source).unwrap());
    let mut value = catalog(&engine);
    value["vehicles"][0]["passenger_seats"] = json!([2, 3]);
    value["vehicles"][0]["maximum_occupancy"] = json!(2);
    value["passenger_spawns"] =
        json!([{ "spawn_point_index":0, "spawn_point_token":1000, "vehicle_index":0 }]);
    value["vehicles"][0]["passenger_exit_candidates"] =
        json!([{ "ranking_offset":[1.,0.,0.], "position_offset":[3.,0.,0.] }]);
    (engine, value)
}

fn area_vehicle_visibility(first: bool, second: bool) -> Value {
    json!({
        "archive_sha256":"1".repeat(64),"registry_member_sha256":"2".repeat(64),
        "vehicles":[{"vehicle_index":0,"properties_member_sha256":"3".repeat(64),
                     "seats":[{"seat":2,"occupant_visible":first},
                              {"seat":3,"occupant_visible":second}]}]
    })
}

pub(crate) fn area_vehicle_fixture(exposure: Option<bool>) -> Engine<Vec<u8>> {
    let (engine, mut value) = area_vehicle_setup();
    if let Some(exposure) = exposure {
        value["source"]["creation_scope"] = json!("native_vehicle_source_points");
        value["seat_visibility"] = area_vehicle_visibility(exposure, exposure);
    }
    let spawns = engine.spawn_catalog.as_ref().unwrap();
    let vehicles = Catalog::from_json(&value.to_string(), spawns).unwrap();
    let mut engine = engine.with_ground_vehicles(vehicles).unwrap();
    reserve(&mut engine, 0);
    let actor = engine.active.as_mut().unwrap();
    ready(actor);
    actor.life = CharacterLife::Alive {
        generation: 1,
        health_quarter_points: 400,
    };
    actor.ground_seat = Some(ground_seats::PassengerSeat {
        vehicle_index: 0,
        seat: 2,
    });
    actor.tracking.server_position(
        CharacterPosition {
            x: 2.,
            y: 3.,
            z: 2.,
        },
        player_tracking::PositionOrigin::ServerSpawn,
        0,
    );
    engine
}

#[test]
fn ground_vehicle_catalog_validates_complete_source_seat_visibility() {
    let (engine, mut value) = area_vehicle_setup();
    let spawns = engine.spawn_catalog.as_ref().unwrap();
    let legacy = Catalog::from_json(&value.to_string(), spawns).unwrap();
    assert_eq!(legacy.seat_occupant_visible(0, 2), None);
    value["source"]["creation_scope"] = json!("native_vehicle_source_points");
    value["seat_visibility"] = area_vehicle_visibility(false, true);
    let qualified = Catalog::from_json(&value.to_string(), spawns).unwrap();
    assert_eq!(qualified.seat_occupant_visible(0, 2), Some(false));
    assert_eq!(qualified.seat_occupant_visible(0, 3), Some(true));
    assert_eq!(qualified.seat_occupant_visible(0, 4), None);
    assert_eq!(qualified.seat_occupant_visible(1, 2), None);
    for (field, bad) in [
        ("properties_member_sha256", json!("bad digest")),
        ("vehicle_index", json!(1)),
        ("seats", json!([{"seat":2,"occupant_visible":false}])),
        (
            "seats",
            json!([{"seat":2,"occupant_visible":false},{"seat":2,"occupant_visible":true}]),
        ),
        (
            "seats",
            json!([{"seat":2,"occupant_visible":false},{"seat":4,"occupant_visible":true}]),
        ),
    ] {
        let mut bad_value = value.clone();
        bad_value["seat_visibility"]["vehicles"][0][field] = bad;
        assert!(
            Catalog::from_json(&bad_value.to_string(), spawns).is_err(),
            "{field}"
        );
    }
    value["seat_visibility"]["vehicles"] = json!([]);
    assert!(Catalog::from_json(&value.to_string(), spawns).is_err());
}

fn domination_apc_setup() -> (Engine<Vec<u8>>, Value) {
    domination_apc_setup_at(0)
}

/// SYNTHETIC: a Domination spawn pool whose points `first_apc..first_apc + 8`
/// are APC passenger points and whose squads all use the first two of them.
fn domination_apc_spawn_json(first_apc: u16) -> Value {
    let apcs = first_apc..first_apc + 8;
    let mut spawn = apc_spawn_json(1);
    spawn["match_profile"]["game_type"] = json!(2);
    let available = json!([first_apc, first_apc + 1]);
    spawn["active"]["default_spawn"] = json!(first_apc);
    spawn["active"]["available"] = available.clone();
    for squad in spawn["maps"][0]["squads"].as_array_mut().unwrap() {
        squad["default_spawn"] = json!(first_apc);
        squad["available"] = available.clone();
    }
    spawn["maps"][0]["spawn_count"] = json!(16);
    spawn["maps"][0]["locations"] = json!(
        (0..16)
            .map(|index| json!({
                "index":index,"token":1000+index,
                "kind":if apcs.contains(&index) {"vehicle_passenger"} else {"unsupported"},
                "position":{"x":100.,"y":3.,"z":100.}
            }))
            .collect::<Vec<_>>()
    );
    spawn
}

fn domination_apc_setup_at(first_apc: u16) -> (Engine<Vec<u8>>, Value) {
    let apcs = first_apc..first_apc + 8;
    let mut engine = acquisition_entry::acquisition()
        .with_match_limits(1, 64)
        .unwrap();
    engine.spawn_catalog = Some(spawns(domination_apc_spawn_json(first_apc)).unwrap());
    let mut value = catalog(&engine);
    value["source"]["creation_scope"] = json!("native_domination_vehicle_source_points");
    let template = value["vehicles"][0].clone();
    value["vehicles"] = json!(
        (0..16)
            .map(|index| {
                let mut vehicle = template.clone();
                vehicle["index"] = json!(index);
                vehicle["spawn_point_index"] = json!(index);
                vehicle["spawn_point_token"] = json!(1000 + index);
                if apcs.contains(&index) {
                    vehicle["passenger_seats"] = json!([2, 3, 4, 5, 6, 7, 8, 9]);
                    vehicle["maximum_occupancy"] = json!(8);
                    vehicle["passenger_exit_candidates"] =
                        json!([{"ranking_offset":[1.,0.,0.],"position_offset":[3.,0.,0.]}]);
                } else {
                    vehicle["team"] = json!(1);
                    vehicle["faction"] = json!(2);
                }
                vehicle
            })
            .collect::<Vec<_>>()
    );
    value["vehicle_sources"] = json!(
        (0..16)
            .map(|index| json!({
                "vehicle_index":index,"spawn_point_index":index,"spawn_point_token":1000+index,
                "vehicle_type_token":12345,"spawn_type":if apcs.contains(&index) {3} else {7},
                "user_class":u8::from(!apcs.contains(&index)),"source_family":35,"authored_active":true,
                "team":u8::from(!apcs.contains(&index))
            }))
            .collect::<Vec<_>>()
    );
    value["passenger_spawns"] = json!(
        apcs.clone()
            .map(|index| json!({
                "spawn_point_index":index,"spawn_point_token":1000+index,"vehicle_index":index
            }))
            .collect::<Vec<_>>()
    );
    value["seat_visibility"] = json!({
        "archive_sha256":"1".repeat(64),"registry_member_sha256":"2".repeat(64),
        "vehicles":apcs.clone().map(|index| json!({
            "vehicle_index":index,"properties_member_sha256":"3".repeat(64),
            "seats":(2..10).map(|seat| json!({"seat":seat,"occupant_visible":false}))
                .collect::<Vec<_>>()
        })).collect::<Vec<_>>()
    });
    (engine, value)
}

pub(crate) fn domination_apc_catalog(visibility: bool) -> Catalog {
    let (engine, mut value) = domination_apc_setup();
    if !visibility {
        value.as_object_mut().unwrap().remove("seat_visibility");
    }
    Catalog::from_json(&value.to_string(), engine.spawn_catalog.as_ref().unwrap()).unwrap()
}

#[test]
fn domination_apc_catalog_requires_exact_visibility_when_provided() {
    let (engine, mut value) = domination_apc_setup();
    let spawns = engine.spawn_catalog.as_ref().unwrap();
    let mut without = value.clone();
    without.as_object_mut().unwrap().remove("seat_visibility");
    Catalog::from_json(&without.to_string(), spawns).unwrap();
    let complete = Catalog::from_json(&value.to_string(), spawns).unwrap();
    assert_eq!(complete.seat_occupant_visible(7, 9), Some(false));
    assert_eq!(complete.seat_occupant_visible(8, 9), None);
    for foreign_or_duplicate in [8, 0] {
        let mut invalid = value.clone();
        invalid["seat_visibility"]["vehicles"][7]["vehicle_index"] = json!(foreign_or_duplicate);
        assert_eq!(
            Catalog::from_json(&invalid.to_string(), spawns)
                .unwrap_err()
                .to_string(),
            "invalid_ground_seat_visibility_inventory"
        );
    }
    let seats = value["seat_visibility"]["vehicles"][7]["seats"]
        .as_array_mut()
        .unwrap();
    seats.pop().unwrap();
    assert_eq!(
        Catalog::from_json(&value.to_string(), spawns)
            .unwrap_err()
            .to_string(),
        "invalid_ground_seat_visibility_inventory"
    );
}

pub(crate) fn reinforced_domination_apc() -> Engine<Vec<u8>> {
    let (engine, value) = domination_apc_setup();
    let catalog =
        Catalog::from_json(&value.to_string(), engine.spawn_catalog.as_ref().unwrap()).unwrap();
    let mut engine = engine.with_ground_vehicles(catalog).unwrap();
    spawn_apc(&mut engine, 0, 1, 0, 100);
    engine
}

fn apc_spawn_json(faction: u8) -> Value {
    let mut value = spawn_json();
    value["active"]["available"] = json!([0, 1]);
    value["match_profile"]["game_type"] = json!(1);
    value["match_profile"]["team_capacity"] = json!(32);
    value["match_profile"]["squad_capacity"] = json!(8);
    value["match_profile"]["attacking_faction"] = json!(faction);
    value["maps"][0]["owner_faction"] = json!((faction + 1) % 3);
    value["match_profile"]["has_objectives"] = json!(false);
    value["maps"][0]["forward_spawns"] = json!([]);
    value["maps"][0]["locations"] = json!([
        {"index":0,"token":1000,"kind":"vehicle_passenger","position":{"x":100.,"y":3.,"z":100.}},
        {"index":1,"token":1001,"kind":"vehicle_passenger","position":{"x":120.,"y":3.,"z":100.}}
    ]);
    value["maps"][0]["spawn_count"] = json!(2);
    for squad in value["maps"][0]["squads"].as_array_mut().unwrap() {
        squad["available"] = json!([0, 1]);
        squad["default_spawn"] = json!(0);
        if squad["team"] == 1 {
            squad["faction"] = json!((faction + 1) % 3);
        }
    }
    value
}
fn apc_engine(faction: u8, manual_mount: bool) -> Engine<Vec<u8>> {
    let mut engine = acquisition_entry::acquisition()
        .with_match_limits(1, 64)
        .unwrap();
    engine.spawn_catalog = Some(spawns(apc_spawn_json(faction)).unwrap());
    let mut value = catalog(&engine);
    value["vehicles"][0]["faction"] = json!(faction);
    value["vehicles"][0]["passenger_seats"] = json!([2, 3, 4, 5, 6, 7, 8, 9]);
    value["vehicles"][0]["maximum_occupancy"] = json!(8);
    if manual_mount {
        value["vehicles"][0]["maximum_mount_distance_m"] = json!(10.);
        value["vehicles"][0]["maximum_mount_position_age_ms"] = json!(100);
    }
    {
        value["vehicles"][0]["passenger_exit_candidates"] = json!([{"ranking_offset":[1.,0.,0.],"position_offset":[3.,0.,0.]},{"ranking_offset":[-1.,0.,0.],"position_offset":[-3.,0.,0.]}]);
    }
    let mut second = value["vehicles"][0].clone();
    second["index"] = json!(1);
    second["spawn_point_index"] = json!(1);
    second["spawn_point_token"] = json!(1001);
    value["vehicles"].as_array_mut().unwrap().push(second);
    value["passenger_spawns"] = json!([
        {"spawn_point_index":0,"spawn_point_token":1000,"vehicle_index":0},
        {"spawn_point_index":1,"spawn_point_token":1001,"vehicle_index":1}
    ]);
    let world =
        Catalog::from_json(&value.to_string(), engine.spawn_catalog.as_ref().unwrap()).unwrap();
    engine.with_ground_vehicles(world).unwrap()
}
/// One APC bound to point 0; point 1 is every squad's alternate insertion.
fn apc_engine_with_alternate() -> Engine<Vec<u8>> {
    let mut engine = acquisition_entry::acquisition()
        .with_match_limits(1, 64)
        .unwrap();
    let mut source = apc_spawn_json(1);
    source["maps"][0]["locations"][1]["kind"] = json!("alternate");
    engine.spawn_catalog = Some(spawns(source).unwrap());
    let mut value = catalog(&engine);
    value["vehicles"][0]["faction"] = json!(1);
    value["vehicles"][0]["passenger_seats"] = json!([2, 3, 4, 5, 6, 7, 8, 9]);
    value["vehicles"][0]["maximum_occupancy"] = json!(8);
    value["vehicles"][0]["passenger_exit_candidates"] =
        json!([{"ranking_offset":[1.,0.,0.],"position_offset":[3.,0.,0.]}]);
    value["passenger_spawns"] =
        json!([{"spawn_point_index":0,"spawn_point_token":1000,"vehicle_index":0}]);
    let world =
        Catalog::from_json(&value.to_string(), engine.spawn_catalog.as_ref().unwrap()).unwrap();
    engine.with_ground_vehicles(world).unwrap()
}
pub(crate) fn spawn_apc(
    engine: &mut Engine<Vec<u8>>,
    player: u16,
    faction: u8,
    point: u16,
    now: u64,
) -> Vec<OutboundMessage> {
    let game_type = engine
        .spawn_catalog
        .as_ref()
        .unwrap()
        .match_profile()
        .game_type;
    reserve_faction(engine, player, faction);
    ready(engine.active.as_mut().unwrap());
    engine.active.as_mut().unwrap().claimed = Some(Claimed {
        wire: Vec::new(),
        np_identity: [player as u8; 36],
        game_info: protocol::GameInfo {
            client_index: player,
            level_name: "synthetic_arena".into(),
            start_time_ms: 0,
            attacking_faction: faction,
            defending_faction: (faction + 1) % 3,
            maximum_points: [100, 100],
            current_points: [100, 100],
            game_type,
        },
    });
    engine.active.as_mut().unwrap().pending_shared.clear();
    // Vehicle creations precede mounted spawn, across as many batches as needed.
    let batches = engine.ground_vehicles.as_ref().unwrap().batch_count() as u64;
    for batch in 0..batches {
        owner_update(engine, now + batch, 0);
    }
    let now = now + batches.saturating_sub(1);
    engine.active.as_mut().unwrap().selected_spawn = Some(protocol::CharacterSpawnSelection {
        spawn_point_index: point,
    });
    engine.active.as_mut().unwrap().pending_spawn_deadline = Some(Duration::from_millis(now));
    owner_update(engine, now + 1, 0)
}
#[test]
fn apc_insertion_all_factions_emits_ground_state_and_replays_exactly() {
    for faction in 0..3 {
        let mut engine = apc_engine(faction, true);
        let frames = spawn_apc(&mut engine, 0, faction, 0, 100);
        let active = engine.active.as_ref().unwrap();
        assert_eq!(
            active.ground_seat,
            Some(ground_seats::PassengerSeat {
                vehicle_index: 0,
                seat: 9
            })
        );
        assert_eq!(active.mounted_seat, None);
        assert_eq!(active.owner_fields.state.unwrap().user_data, [1, 0, 9]);
        assert!(active.life.is_alive());
        assert_eq!(active.life.damage_health().unwrap().0, 1);
        assert_eq!(active.team(), 0);
        assert_eq!(active.reservation.character.faction, faction);
        assert_eq!(active.selected_spawn.unwrap().spawn_point_index, 0);
        assert!(active.pending_spawn_deadline.is_none());
        assert_eq!(active.current_inventory_handle.unwrap().inventory_index, 0);
        assert_eq!(
            active.spawned_loadout.as_ref().unwrap().primary.ammo_count,
            7
        );
        let packet = active.spawn_delta.clone().unwrap();
        assert!(
            frames
                .iter()
                .any(|f| protocol::decode_hex(&f.payload_hex) == packet)
        );
        let sequence = ObjectUpdate::decode_with_profile(&packet, engine.wire_profile)
            .unwrap()
            .header
            .sequence;
        assert_eq!(
            protocol::decode_hex(&owner_update(&mut engine, 102, sequence)[0].payload_hex),
            packet
        );
        let mut bits = BitReader::with_profile(&packet, engine.wire_profile);
        bits.position = engine.wire_profile.header_bits();
        assert_eq!(bits.read(1), Ok(1));
        assert_eq!(bits.read(16), Ok(0));
        assert_eq!(bits.read(4), Ok(0));
        assert_eq!(bits.read(1), Ok(1));
        assert_eq!(bits.read(8), Ok(14));
        for expected in [1, 0, 9] {
            assert_eq!(bits.read(8), Ok(expected));
        }
        let snapshot = engine
            .active
            .as_ref()
            .unwrap()
            .snapshot(Duration::from_millis(103), false)
            .unwrap();
        let mut bits = BitReader::with_profile(&snapshot, engine.wire_profile);
        bits.position = engine.wire_profile.header_bits();
        assert_eq!(bits.read(1), Ok(1));
        assert_eq!(bits.read(16), Ok(0));
        assert_eq!(bits.read(1), Ok(1));
        assert_eq!(bits.read(1), Ok(1)); // active
        assert_eq!(bits.read(1), Ok(1));
        assert_eq!(bits.read(16), Ok(0)); // owner
        assert_eq!(bits.read(1), Ok(0));
        assert_eq!(bits.read(1), Ok(1)); // info
        bits.read(17).unwrap();
        let name_length = bits.read(16).unwrap();
        for _ in 0..name_length {
            bits.read(8).unwrap();
        }
        for width in [16, 16, 32] {
            bits.read(width).unwrap();
        }
        for _ in 0..36 {
            bits.read(8).unwrap();
        }
        assert_eq!(bits.read(1), Ok(1));
        assert_eq!(bits.read(8), Ok(14));
        for expected in [1, 0, 9] {
            assert_eq!(bits.read(8), Ok(expected));
        }
    }
}
#[test]
fn apc_seats_descend_have_independent_capacity_and_require_exit_policy() {
    let mut engine = apc_engine(1, true);
    for player in 0..8 {
        spawn_apc(&mut engine, player, 1, 0, 100 + u64::from(player) * 10);
        assert_eq!(
            engine.active.as_ref().unwrap().ground_seat.unwrap().seat,
            9 - player as u8
        );
    }
    // A ninth life finds the APC full. These squads have no alternate
    // insertion, so it starts on foot at the APC point in the same wave.
    spawn_apc(&mut engine, 8, 1, 0, 200);
    let ninth = engine.active.as_ref().unwrap();
    assert!(ninth.ground_seat.is_none());
    assert!(ninth.life.is_alive());
    assert!(ninth.pending_spawn_deadline.is_none());
    assert_eq!(
        ninth.tracking.sample.unwrap().position,
        CharacterPosition {
            x: 100.,
            y: 3.,
            z: 100.
        }
    );
    spawn_apc(&mut engine, 9, 1, 1, 220);
    assert_eq!(
        engine.active.as_ref().unwrap().ground_seat,
        Some(ground_seats::PassengerSeat {
            vehicle_index: 1,
            seat: 9
        })
    );
    let engine = apc_engine(1, true);
    let mut value = catalog(&engine);
    value["vehicles"][0]["passenger_seats"] = json!([2, 3, 4, 5, 6, 7, 8, 9]);
    value["vehicles"][0]["maximum_occupancy"] = json!(8);
    value["passenger_spawns"] =
        json!([{"spawn_point_index":0,"spawn_point_token":1000,"vehicle_index":0}]);
    assert!(
        Catalog::from_json(&value.to_string(), engine.spawn_catalog.as_ref().unwrap()).is_err()
    );
}

#[test]
fn a_full_apc_starts_the_next_life_at_the_alternate_insertion_in_the_same_wave() {
    let mut engine = apc_engine_with_alternate();
    for player in 0..8 {
        spawn_apc(&mut engine, player, 1, 0, 100 + u64::from(player) * 10);
        assert_eq!(
            engine.active.as_ref().unwrap().ground_seat.unwrap().seat,
            9 - player as u8
        );
    }
    spawn_apc(&mut engine, 8, 1, 0, 200);
    let ninth = engine.active.as_ref().unwrap();
    assert!(ninth.life.is_alive());
    assert!(ninth.ground_seat.is_none());
    assert!(ninth.pending_spawn_deadline.is_none());
    assert_eq!(
        ninth.tracking.sample.unwrap().position,
        CharacterPosition {
            x: 120.,
            y: 3.,
            z: 100.
        }
    );
    let log = String::from_utf8(engine.writer.clone()).unwrap();
    assert!(
        log.contains(
            r#""spawn_fallback":{"reason":"ground_passenger_seats_full","selected":0,"used":1}"#
        ),
        "{log}"
    );
}

fn ground_seat_event(
    engine: &mut Engine<Vec<u8>>,
    mount: bool,
    vehicle: u32,
    seat: u32,
    player: u16,
    now: u64,
) -> Vec<OutboundMessage> {
    let mut wire = if mount { 0x0216u16 } else { 0x0217u16 }
        .to_be_bytes()
        .to_vec();
    wire.extend(vehicle.to_be_bytes());
    wire.extend(seat.to_be_bytes());
    wire.extend((0x03800000 | u32::from(player)).to_be_bytes());
    if !mount {
        wire.extend(90u32.to_be_bytes());
    }
    dispatch(engine, &wire, now).unwrap()
}
#[test]
fn apc_mount_rejects_repeated_occupied_wrong_side_and_invalid_seats() {
    let mut engine = apc_engine(1, true);
    spawn_apc(&mut engine, 0, 1, 0, 100);
    assert!(ground_seat_event(&mut engine, true, 0x01000000, 9, 0, 103).is_empty());
    ground_seat_event(&mut engine, false, 0x01000000, 9, 0, 104);
    assert!(!ground_seat_event(&mut engine, true, 0x01000000, 8, 0, 105).is_empty());
    assert!(ground_seat_event(&mut engine, true, 0x01000000, 8, 0, 106).is_empty());
    spawn_apc(&mut engine, 1, 1, 1, 110);
    ground_seat_event(&mut engine, false, 0x01000001, 9, 1, 112);
    assert!(ground_seat_event(&mut engine, true, 0x01000000, 8, 1, 113).is_empty());
    assert!(ground_seat_event(&mut engine, true, 0x01000000, 1, 1, 114).is_empty());
    assert!(ground_seat_event(&mut engine, true, 0x01000000, 256, 1, 115).is_empty());
    // A defensive actor cannot take the attacker's vehicle, even after an on-foot exit.
    reserve_faction(&mut engine, 2, 2);
    ready(engine.active.as_mut().unwrap());
    engine.active.as_mut().unwrap().life = CharacterLife::Alive {
        generation: 1,
        health_quarter_points: 400,
    };
    owner_update(&mut engine, 120, 0);
    assert!(ground_seat_event(&mut engine, true, 0x01000000, 7, 2, 121).is_empty());
}
#[test]
fn apc_exit_is_vehicle_relative_replays_and_releases_occupancy() {
    let mut engine = apc_engine(1, true);
    spawn_apc(&mut engine, 0, 1, 0, 100);
    let frames = ground_seat_event(&mut engine, false, 0x01000000, 9, 0, 103);
    let packet = protocol::decode_hex(&frames[0].payload_hex);
    let active = engine.active.as_ref().unwrap();
    assert!(!active.is_mounted());
    assert_eq!(active.tracking.sample.unwrap().position.x, 103.);
    assert_eq!(active.owner_fields.state.unwrap().state, 1);
    assert_eq!(active.owner_fields.yaw, Some(256));
    assert_eq!(
        ground_seat_event(&mut engine, false, 0x01000000, 9, 0, 104)[0].payload_hex,
        frames[0].payload_hex
    );
    let sequence = ObjectUpdate::decode_with_profile(&packet, engine.wire_profile)
        .unwrap()
        .header
        .sequence;
    assert_eq!(
        protocol::decode_hex(&owner_update(&mut engine, 105, sequence)[0].payload_hex),
        packet
    );
    spawn_apc(&mut engine, 1, 1, 0, 110);
    assert_eq!(engine.active.as_ref().unwrap().ground_seat.unwrap().seat, 9);
}
#[test]
fn apc_evidence_failure_preserves_pending_life_and_vacant_seat() {
    let mut engine = apc_engine(1, true);
    reserve(&mut engine, 0);
    ready(engine.active.as_mut().unwrap());
    owner_update(&mut engine, 100, 0);
    let active = engine.active.as_mut().unwrap();
    active.pending_spawn_deadline = Some(Duration::from_millis(100));
    engine.max_log = engine.written;
    let packet = ObjectUpdate {
        header: UpdateHeader {
            sequence: 2,
            nak_sequence: 0,
            client_index: 0,
            object_type_mask: 0,
            timestamp_ms: 101,
        },
        wire: &[],
    }
    .encode_empty_with_profile(engine.wire_profile)
    .unwrap();
    assert!(dispatch(&mut engine, &packet, 101).is_err());
    let active = engine.active.as_ref().unwrap();
    assert!(!active.life.is_alive());
    assert!(active.ground_seat.is_none());
    assert_eq!(
        active.pending_spawn_deadline,
        Some(Duration::from_millis(100))
    );
    assert!(active.spawn_delta.is_none());
}
#[test]
fn apc_late_join_mount_snapshot_waits_for_creation_and_lifecycle_frees_seats() {
    let mut engine = apc_engine(1, true);
    spawn_apc(&mut engine, 0, 1, 0, 100);
    let snapshot = engine
        .active
        .as_ref()
        .unwrap()
        .snapshot(Duration::from_millis(102), false)
        .unwrap();
    reserve(&mut engine, 1);
    ready(engine.active.as_mut().unwrap());
    engine
        .active
        .as_mut()
        .unwrap()
        .queue_shared(snapshot.clone());
    assert!(engine.drain_shared(Vec::new(), 1).unwrap().is_empty());
    let messages = owner_update(&mut engine, 103, 0);
    let messages = engine.drain_shared(messages, 1).unwrap();
    let mine: Vec<_> = messages.iter().filter(|m| m.player_id == 1).collect();
    assert!(mine.len() >= 2);
    assert_eq!(
        ObjectUpdate::decode_with_profile(
            &protocol::decode_hex(&mine[0].payload_hex),
            engine.wire_profile
        )
        .unwrap()
        .header
        .object_type_mask,
        1 << 1
    );
    // Release removes the occupied actor rather than retaining an external seat table.
    let response = engine.handle(
        Request::Release {
            v: BRIDGE_VERSION,
            request_id: "synthetic-release-seat0".into(),
            reservation_id: "synthetic-reservation-0000".into(),
        },
        Duration::from_millis(104),
        1,
    );
    assert!(response.ok, "{:?}", response.error);
    engine.active = engine.peers.remove("synthetic-reservation-0001");
    assert_eq!(
        engine
            .ground_passenger_seat(engine.ground_vehicles.as_ref().unwrap().vehicle(0).unwrap())
            .unwrap()
            .seat,
        9
    );
    engine.active.as_mut().unwrap().ground_seat = Some(ground_seats::PassengerSeat {
        vehicle_index: 0,
        seat: 9,
    });
    let damage = replication::CharacterDamage {
        health_quarter_points: 0,
        ..engine.active.as_ref().unwrap().last_damage
    };
    engine.active.as_mut().unwrap().life = CharacterLife::Alive {
        generation: 1,
        health_quarter_points: 400,
    };
    engine
        .active
        .as_mut()
        .unwrap()
        .apply_peer_damage(1, damage, Duration::from_millis(105))
        .unwrap();
    assert!(engine.active.as_ref().unwrap().ground_seat.is_none());
    engine.active.as_mut().unwrap().ground_seat = Some(ground_seats::PassengerSeat {
        vehicle_index: 0,
        seat: 9,
    });
    engine.reset_objective_world();
    assert!(engine.active.as_ref().unwrap().ground_seat.is_none());
}

#[test]
fn apc_allocation_uses_external_seats_and_capacity_without_authored_defaults() {
    let mut engine = apc_engine(1, true);
    reserve(&mut engine, 0);
    let mut vehicle = engine
        .ground_vehicles
        .as_ref()
        .unwrap()
        .vehicle(0)
        .unwrap()
        .clone();
    vehicle.passenger_seats = vec![2, 4, 9];
    vehicle.maximum_occupancy = Some(2);
    assert_eq!(engine.ground_passenger_seat(&vehicle).unwrap().seat, 9);
    engine.active.as_mut().unwrap().ground_seat = Some(ground_seats::PassengerSeat {
        vehicle_index: 0,
        seat: 9,
    });
    assert_eq!(engine.ground_passenger_seat(&vehicle).unwrap().seat, 4);
    reserve(&mut engine, 1);
    engine.active.as_mut().unwrap().ground_seat = Some(ground_seats::PassengerSeat {
        vehicle_index: 0,
        seat: 4,
    });
    assert!(engine.ground_passenger_seat(&vehicle).is_none());
}

#[test]
fn apc_manual_mount_requires_explicit_near_current_position() {
    for policy in [true, false] {
        for position_case in [
            "near",
            "far",
            "stale",
            "future",
            "missing",
            "stale_sequence",
        ] {
            let mut engine = apc_engine(1, policy);
            spawn_apc(&mut engine, 0, 1, 0, 100);
            ground_seat_event(&mut engine, false, 0x01000000, 9, 0, 103);
            let active = engine.active.as_mut().unwrap();
            match position_case {
                "far" => active.tracking.sample.as_mut().unwrap().position.x = 1000.,
                "stale" => active.tracking.sample.as_mut().unwrap().received_at_ms = 0,
                "future" => active.tracking.sample.as_mut().unwrap().received_at_ms = 1000,
                "missing" => active.tracking.sample = None,
                "stale_sequence" => {
                    let sample = active.tracking.sample.as_mut().unwrap();
                    sample.origin = player_tracking::PositionOrigin::ClientReported;
                    sample.client_sequence = Some(999);
                }
                _ => (),
            }
            let packets = ground_seat_event(&mut engine, true, 0x01000000, 8, 0, 104);
            assert_eq!(
                !packets.is_empty(),
                policy && position_case == "near",
                "{policy} {position_case}"
            );
        }
    }
}
#[test]
fn apc_same_vehicle_seat_switch_preserves_capacity_and_denies_exact_repeat() {
    let mut engine = apc_engine(1, false);
    spawn_apc(&mut engine, 0, 1, 0, 100);
    engine.active.as_mut().unwrap().tracking.sample = None;
    assert!(!ground_seat_event(&mut engine, true, 0x01000000, 8, 0, 103).is_empty());
    assert_eq!(engine.active.as_ref().unwrap().ground_seat.unwrap().seat, 8);
    assert!(ground_seat_event(&mut engine, true, 0x01000000, 8, 0, 104).is_empty());
    assert!(ground_seat_event(&mut engine, true, 0x01000001, 9, 0, 105).is_empty());
}

fn current_ground_fields(
    wire: &[u8],
    profile: wire_profile::WireProfile,
) -> (u8, u16, u32, [u32; 3]) {
    let mut bits = BitReader::with_profile(wire, profile);
    bits.position = profile.header_bits();
    assert_eq!(bits.read(1), Ok(1));
    bits.read(16).unwrap();
    let (mut state, mut health, mut attacker, mut position) = (0, 0, 0, [0; 3]);
    for field in 0..30 {
        if bits.read(1).unwrap() == 0 {
            continue;
        }
        match field {
            0 => {
                bits.read(1).unwrap();
            }
            1 => {
                bits.read(16).unwrap();
            }
            3 => {
                bits.read(32).unwrap();
            }
            4 | 19 => {
                bits.read(8).unwrap();
            }
            5 => state = bits.read(8).unwrap() as u8,
            6 | 7 | 20 => {
                bits.read(16).unwrap();
            }
            18 => {
                bits.read(8).unwrap();
                health = (bits.read(16).unwrap() & 0xfff) as u16;
                attacker = bits.read(32).unwrap();
                bits.read(32).unwrap();
                bits.read(32).unwrap();
            }
            25 => {
                position = [
                    bits.read(16).unwrap(),
                    bits.read(17).unwrap(),
                    bits.read(16).unwrap(),
                ]
            }
            26 => {
                for _ in 0..4 {
                    bits.read(11).unwrap();
                }
            }
            _ => panic!("unexpected synthetic vehicle field {field}"),
        }
    }
    (state, health, attacker, position)
}
#[test]
fn current_ground_authority_preserves_catalog_and_late_join_reads_latest_pose_and_damage() {
    use acquisition_ground_runtime::Pose;
    let mut engine = configured();
    let key = engine.ground_runtime.as_ref().unwrap().get(0).unwrap().key;
    reserve(&mut engine, 0);
    ready(engine.active.as_mut().unwrap());
    let first = owner_update(&mut engine, 10, 0);
    let first_wire = protocol::decode_hex(&first[0].payload_hex);
    let sequence = ObjectUpdate::decode_with_profile(&first_wire, engine.wire_profile)
        .unwrap()
        .header
        .sequence;
    let pose = Pose {
        position: CharacterPosition {
            x: 144.,
            y: 4.,
            z: 160.,
        },
        rotation: [0., 0., 0., 1.],
    };
    engine
        .ground_runtime
        .as_mut()
        .unwrap()
        .force_pose(key, pose)
        .unwrap();
    engine
        .ground_runtime
        .as_mut()
        .unwrap()
        .apply_damage(key, 80, 0x03800005)
        .unwrap();
    assert_eq!(
        engine.current_ground_vehicle(0).unwrap().position,
        pose.position
    );
    assert_eq!(
        engine
            .ground_vehicles
            .as_ref()
            .unwrap()
            .vehicle(0)
            .unwrap()
            .position
            .x,
        100.
    );
    assert_eq!(
        protocol::decode_hex(&owner_update(&mut engine, 20, sequence)[0].payload_hex),
        first_wire
    );
    reserve(&mut engine, 1);
    ready(engine.active.as_mut().unwrap());
    let late = owner_update(&mut engine, 30, 0);
    assert_eq!(
        current_ground_fields(
            &protocol::decode_hex(&late[0].payload_hex),
            engine.wire_profile
        ),
        (2, 520, 0x03800005, [4608, 128, 5120])
    );
}
#[test]
fn runtime_ground_packets_admit_lifecycle_states_without_relaxing_external_catalog() {
    use acquisition_ground_runtime::{Capabilities, Destruction, Runtime};
    for state in [4, 5, 7, 8] {
        let mut engine = configured();
        let creation = engine
            .ground_vehicles
            .as_ref()
            .unwrap()
            .vehicle(0)
            .unwrap()
            .clone();
        let mut runtime = Runtime::from_creation(&creation, Some(7)).unwrap();
        let key = runtime.get(0).unwrap().key;
        runtime
            .configure(
                key,
                Capabilities {
                    destruction: Some(Destruction {
                        damage: 40.,
                        full_radius: 3.,
                        half_radius: 2.,
                    }),
                    hulk_template: Some("synthetic-hulk".into()),
                    wreck_fades: None,
                    delivered_inert_seconds: Some(2.),
                },
            )
            .unwrap();
        if matches!(state, 4 | 5) {
            runtime.apply_lethal(key, 0x03800005, state == 5).unwrap();
            runtime.update(key, 0., 20000).unwrap();
        } else {
            runtime.deliver(key).unwrap();
            if state == 7 {
                runtime.update(key, 2., 20000).unwrap();
            }
        }
        engine.ground_runtime = Some(runtime);
        let wire = engine.current_ground_batch(0, 2, 0).unwrap();
        let fields = current_ground_fields(&wire, engine.wire_profile);
        assert_eq!(fields.0, state);
        assert_eq!(fields.1, if matches!(state, 4 | 5) { 0 } else { 600 });
        let mut external = catalog(&engine);
        external["vehicles"][0]["initial_state"] = json!(state);
        assert!(
            Catalog::from_json(
                &external.to_string(),
                engine.spawn_catalog.as_ref().unwrap()
            )
            .is_err()
        );
    }
}
#[test]
fn current_ground_mount_distance_and_exit_follow_mutable_pose() {
    let mut engine = apc_engine(1, true);
    spawn_apc(&mut engine, 0, 1, 0, 100);
    ground_seat_event(&mut engine, false, 0x01000000, 9, 0, 103);
    let key = engine.ground_runtime.as_ref().unwrap().get(0).unwrap().key;
    engine
        .ground_runtime
        .as_mut()
        .unwrap()
        .force_pose(
            key,
            acquisition_ground_runtime::Pose {
                position: CharacterPosition {
                    x: 500.,
                    y: 3.,
                    z: 100.,
                },
                rotation: [0., 0., 0., 1.],
            },
        )
        .unwrap();
    engine
        .active
        .as_mut()
        .unwrap()
        .tracking
        .sample
        .as_mut()
        .unwrap()
        .position
        .x = 503.;
    assert!(!ground_seat_event(&mut engine, true, 0x01000000, 8, 0, 104).is_empty());
    ground_seat_event(&mut engine, false, 0x01000000, 8, 0, 105);
    assert_eq!(
        engine
            .active
            .as_ref()
            .unwrap()
            .tracking
            .sample
            .unwrap()
            .position
            .x,
        503.
    );
}
#[test]
fn current_ground_passenger_spawn_and_manual_mount_reject_pending_death() {
    let mut engine = apc_engine(1, true);
    spawn_apc(&mut engine, 0, 1, 0, 100);
    ground_seat_event(&mut engine, false, 0x01000000, 9, 0, 103);
    let key = engine.ground_runtime.as_ref().unwrap().get(0).unwrap().key;
    engine
        .ground_runtime
        .as_mut()
        .unwrap()
        .apply_lethal(key, u32::MAX, true)
        .unwrap();
    assert!(ground_seat_event(&mut engine, true, 0x01000000, 8, 0, 104).is_empty());
    // The dead APC seats nobody; the life starts on foot at its point
    // (these squads have no alternate insertion).
    spawn_apc(&mut engine, 1, 1, 0, 110);
    assert!(engine.active.as_ref().unwrap().ground_seat.is_none());
    assert!(engine.active.as_ref().unwrap().life.is_alive());
}

#[test]
fn current_ground_mount_waits_for_respawn_world_registration() {
    use acquisition_ground_runtime::{
        Body, Capabilities, Destruction, Pose, QualifiedRespawn, Runtime,
    };
    let mut engine = apc_engine(1, true);
    spawn_apc(&mut engine, 0, 1, 0, 100);
    ground_seat_event(&mut engine, false, 0x01000000, 9, 0, 103);
    let creation = engine.current_ground_vehicle(0).unwrap();
    let mut runtime = Runtime::from_creation(&creation, Some(7)).unwrap();
    let key = runtime.get(0).unwrap().key;
    runtime
        .configure(
            key,
            Capabilities {
                destruction: Some(Destruction {
                    damage: 40.,
                    full_radius: 3.,
                    half_radius: 2.,
                }),
                hulk_template: None,
                wreck_fades: None,
                delivered_inert_seconds: None,
            },
        )
        .unwrap();
    runtime.apply_lethal(key, u32::MAX, true).unwrap();
    runtime.update(key, 0., 20000).unwrap();
    runtime
        .respawn_existing(
            key,
            QualifiedRespawn {
                spawn_point_index: creation.spawn_point_index,
                spawn_point_token: creation.spawn_point_token,
                active: true,
                pose: Pose {
                    position: creation.position,
                    rotation: creation.rotation,
                },
            },
            false,
        )
        .unwrap();
    assert_eq!(runtime.get(0).unwrap().state, 2);
    assert_eq!(runtime.get(0).unwrap().body, Body::Inactive);
    engine.ground_runtime = Some(runtime);
    assert!(ground_seat_event(&mut engine, true, 0x01000000, 8, 0, 104).is_empty());
    engine
        .ground_runtime
        .as_mut()
        .unwrap()
        .update(key, 0., 20000)
        .unwrap();
    assert!(!ground_seat_event(&mut engine, true, 0x01000000, 8, 0, 105).is_empty());
}
#[test]
fn current_ground_passenger_spawn_uses_current_pose_and_no_missing_runtime_fallback() {
    let mut engine = apc_engine(1, true);
    let key = engine.ground_runtime.as_ref().unwrap().get(0).unwrap().key;
    let pose = acquisition_ground_runtime::Pose {
        position: CharacterPosition {
            x: 450.,
            y: 5.,
            z: 160.,
        },
        rotation: [0., 0., 0., 1.],
    };
    engine
        .ground_runtime
        .as_mut()
        .unwrap()
        .force_pose(key, pose)
        .unwrap();
    spawn_apc(&mut engine, 0, 1, 0, 100);
    assert_eq!(
        engine
            .active
            .as_ref()
            .unwrap()
            .tracking
            .sample
            .unwrap()
            .position,
        pose.position
    );
    engine.ground_runtime = None;
    assert!(engine.current_ground_vehicle(0).is_none());
    assert_eq!(
        engine.current_ground_batch(0, 2, 0),
        Err("ground_vehicle_runtime_required")
    );
    assert!(!engine.ground_vehicle_creation_complete(1));
}

#[test]
fn runtime_ground_delta_contains_only_requested_existing_object_fields() {
    let mut engine = configured();
    let key = engine.ground_runtime.as_ref().unwrap().get(0).unwrap().key;
    let pose = acquisition_ground_runtime::Pose {
        position: CharacterPosition {
            x: 144.,
            y: 4.,
            z: 160.,
        },
        rotation: [0., 0., 0., 1.],
    };
    let runtime = engine.ground_runtime.as_mut().unwrap();
    runtime.force_pose(key, pose).unwrap();
    runtime.apply_lethal(key, 0x03800005, true).unwrap();
    let mask = (1 << 5) | (1 << 18) | (1 << 25) | (1 << 26);
    let wire = ground_vehicles::encode_runtime_delta(
        engine.ground_vehicles.as_ref().unwrap(),
        runtime,
        &[(0, mask)],
        2,
        100,
    )
    .unwrap();
    let mut bits = BitReader::with_profile(&wire, engine.wire_profile);
    bits.position = engine.wire_profile.header_bits();
    assert_eq!(bits.read(1), Ok(1));
    assert_eq!(bits.read(16), Ok(0));
    for field in 0..30 {
        let expected = mask & (1 << field) != 0;
        assert_eq!(bits.read(1), Ok(u32::from(expected)), "field{field}");
        if !expected {
            continue;
        }
        match field {
            5 => assert_eq!(bits.read(8), Ok(2)), // Pending death does not synchronously change state.
            18 => {
                assert_eq!(bits.read(8), Ok(0));
                assert_eq!(bits.read(16), Ok(0));
                assert_eq!(bits.read(32), Ok(0x03800005));
                assert_eq!(bits.read(32), Ok(u32::MAX));
                assert_eq!(bits.read(32), Ok(0));
            }
            25 => {
                assert_eq!(bits.read(16), Ok(4608));
                assert_eq!(bits.read(17), Ok(128));
                assert_eq!(bits.read(16), Ok(5120));
            }
            26 => {
                for expected in [0, 0, 0, 256] {
                    assert_eq!(bits.read(11), Ok(expected));
                }
            }
            _ => unreachable!(),
        }
    }
    assert_eq!(bits.read(1), Ok(0));
    let damage_only = ground_vehicles::encode_runtime_delta(
        engine.ground_vehicles.as_ref().unwrap(),
        runtime,
        &[(0, 1 << 18)],
        2,
        101,
    )
    .unwrap();
    assert!(damage_only.len() < wire.len());
    for bad in [
        vec![(0, 1 << 0)],
        vec![(0, 1 << 1)],
        vec![(0, 0)],
        vec![(31, mask)],
        vec![(0, mask), (0, mask)],
    ] {
        assert!(
            ground_vehicles::encode_runtime_delta(
                engine.ground_vehicles.as_ref().unwrap(),
                runtime,
                &bad,
                2,
                100
            )
            .is_err()
        );
    }
    let source = engine
        .ground_vehicles
        .as_ref()
        .unwrap()
        .vehicle(0)
        .unwrap()
        .clone();
    let mut dead = source;
    dead.health_quarter_points = 0;
    assert!(ground_vehicles::encode(2, 100, &[dead]).is_err());
}

pub(crate) fn escort_driver_engine() -> Engine<Vec<u8>> {
    escort_driver_engine_from(acquisition_entry::acquisition_spawns())
}

/// The same with a second Escort, 5, that waits to be spawned in the same place.
pub(crate) fn two_escorts_engine() -> Engine<Vec<u8>> {
    escorts_engine(acquisition_entry::acquisition_spawns(), true)
}

fn escort_driver_engine_from(spawn_input: Value) -> Engine<Vec<u8>> {
    escorts_engine(spawn_input, false)
}

fn escorts_engine(mut spawn_input: Value, another: bool) -> Engine<Vec<u8>> {
    let mut engine = acquisition_entry::acquisition()
        .with_match_limits(1, 64)
        .unwrap();
    spawn_input["maps"][0]["spawn_count"] = json!(17);
    spawn_input["maps"][0]["locations"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "index":16,"token":1016,"kind":"unsupported","active":false,
            "position":{"x":100.,"y":3.,"z":100.}
        }));
    if another {
        let map = &mut spawn_input["maps"][0];
        map["spawn_count"] = json!(18);
        let mut point = map["locations"][16].clone();
        (point["index"], point["token"]) = (json!(17), json!(1017));
        map["locations"].as_array_mut().unwrap().push(point);
    }
    engine.spawn_catalog = Some(spawns(spawn_input).unwrap());
    let mut input = catalog(&engine);
    input["source"]["creation_scope"] = json!("native_vehicle_source_points");
    let vehicle = &mut input["vehicles"][0];
    vehicle["index"] = json!(4);
    vehicle["spawn_point_index"] = json!(16);
    vehicle["spawn_point_token"] = json!(1016);
    vehicle["initial_state"] = json!(0);
    vehicle["maximum_mount_distance_m"] = json!(10.);
    vehicle["maximum_mount_position_age_ms"] = json!(1000);
    vehicle["passenger_seats"] = json!([2, 3]);
    vehicle["maximum_occupancy"] = json!(2);
    vehicle["passenger_exit_candidates"] =
        json!([{"ranking_offset":[1.,0.,0.],"position_offset":[3.,0.,0.]}]);
    input["vehicle_sources"] = json!([{
        "vehicle_index":4,"spawn_point_index":16,"spawn_point_token":1016,
        "vehicle_type_token":12345,"spawn_type":9,"user_class":1,
        "source_family":35,"authored_active":false,"team":0
    }]);
    input["driver_seats"] = json!([{"vehicle_index":4,"seat":0,"maximum_speed_mps":20.}]);
    if another {
        for (list, index) in [
            ("vehicles", "index"),
            ("vehicle_sources", "vehicle_index"),
            ("driver_seats", "vehicle_index"),
        ] {
            let mut row = input[list][0].clone();
            row[index] = json!(5);
            if list != "driver_seats" {
                row["spawn_point_index"] = json!(17);
                row["spawn_point_token"] = json!(1017);
            }
            input[list].as_array_mut().unwrap().push(row);
        }
    }
    let catalog =
        Catalog::from_json(&input.to_string(), engine.spawn_catalog.as_ref().unwrap()).unwrap();
    let source = catalog.vehicle(4).unwrap();
    let pose = acquisition_ground_runtime::Pose {
        position: source.position,
        rotation: source.rotation,
    };
    engine = engine.with_ground_vehicles(catalog).unwrap();
    let world = ground_driver_test_floor(&engine);
    engine = engine.with_collision_world(world);
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let key = runtime.get(4).unwrap().key;
    runtime
        .respawn_existing(
            key,
            acquisition_ground_runtime::QualifiedRespawn {
                spawn_point_index: 16,
                spawn_point_token: 1016,
                pose,
                active: true,
            },
            false,
        )
        .unwrap();
    runtime.update(key, 0., 0).unwrap();

    reserve_faction(&mut engine, 3, 1);
    let actor = engine.active.as_mut().unwrap();
    ready(actor);
    actor.life = CharacterLife::Alive {
        generation: 1,
        health_quarter_points: 400,
    };
    owner_update(&mut engine, 10, 0);
    engine
}

fn ground_driver_test_floor(engine: &Engine<Vec<u8>>) -> collision::CollisionWorld {
    static NEXT_EXIT_FIXTURE: std::sync::atomic::AtomicUsize =
        std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT_EXIT_FIXTURE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let world_path = std::env::temp_dir().join(format!(
        "ground-driver-exit-{}-{n}.json",
        std::process::id()
    ));
    let world = json!({
        "format":"mag_collision_world","schema_version":1,"coordinate_space":"world",
        "metadata":{"map_name":engine.spawn_catalog.as_ref().unwrap().map_name(),"build":"synthetic",
                    "provenance":["synthetic"],"coverage":"provisional","unknowns":[]},
        "instances":[{"id":"invented-floor","vertices_xyz":[[80.,2.,80.],[80.,2.,120.],[120.,2.,80.],[120.,2.,120.]],
                      "triangles":[[0,1,2],[1,2,3]]}]
    });
    std::fs::write(&world_path, world.to_string()).unwrap();
    let world = collision::CollisionWorld::load(&world_path, Default::default()).unwrap();
    std::fs::remove_file(world_path).unwrap();
    world
}

fn escort_driver_relay(
    profile: wire_profile::WireProfile,
    sequence: u32,
    position_x: u32,
) -> Vec<u8> {
    ground_driver_relay(profile, 4, sequence, position_x)
}

pub(crate) fn ground_driver_relay(
    profile: wire_profile::WireProfile,
    index: u16,
    sequence: u32,
    position_x: u32,
) -> Vec<u8> {
    let mut bits = replication::BitWriter::with_profile(profile);
    replication::UpdateHeader {
        sequence,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 1 << 1,
        timestamp_ms: 0,
    }
    .encode(&mut bits)
    .unwrap();
    for (value, width) in [
        (1, 1),
        (u32::from(index), 16),
        (0, 25),
        (1, 1),
        (position_x, 16),
        (96, 17),
        (3200, 16),
        (0, 1),
        (1, 1),
        (1, 1),
        (0, 2),
        (0, 1),
    ] {
        bits.write(value, width).unwrap();
    }
    bits.finish()
}

#[test]
fn escort_driver_grant_moves_vehicle_and_dismount_revokes_authority() {
    let mut engine = escort_driver_engine();
    let frames = ground_seat_event(&mut engine, true, 0x01000004, 0, 3, 20);
    let profile = engine.wire_profile;
    let grant = frames
        .iter()
        .find_map(|frame| {
            let wire = protocol::decode_hex(&frame.payload_hex);
            let update = ObjectUpdate::decode_with_profile(&wire, profile).ok()?;
            (update.header.object_type_mask == (1 << 1 | 1 << 3)).then_some(wire)
        })
        .expect("atomic owner and character state grant");
    let mut bits = BitReader::with_profile(&grant, profile);
    bits.position = profile.header_bits();
    assert_eq!(bits.read(1), Ok(1));
    assert_eq!(bits.read(16), Ok(4));
    assert_eq!(bits.read(2), Ok(1)); // Field0 absent, field1 present.
    assert_eq!(bits.read(16), Ok(3));

    let report = |sequence, position| escort_driver_relay(profile, sequence, position);
    dispatch(&mut engine, &report(20, 3232), 120).unwrap();
    assert_eq!(engine.current_ground_vehicle(4).unwrap().position.x, 101.);
    dispatch(&mut engine, &report(19, 3248), 140).unwrap();
    assert_eq!(engine.current_ground_vehicle(4).unwrap().position.x, 101.);
    dispatch(&mut engine, &report(21, 6400), 160).unwrap();
    assert_eq!(engine.current_ground_vehicle(4).unwrap().position.x, 101.);
    let end = ground_seat_event(&mut engine, false, 0x01000004, 0, 3, 180);
    assert_eq!(
        engine
            .active
            .as_ref()
            .unwrap()
            .tracking
            .sample
            .unwrap()
            .position
            .y,
        2.09375
    );

    let revoke = protocol::decode_hex(&end[0].payload_hex);
    let mut bits = BitReader::with_profile(&revoke, profile);
    bits.position = profile.header_bits();
    assert_eq!(bits.read(19), Ok((1 << 18) | (4 << 2) | 1));
    assert_eq!(bits.read(16), Ok(0x105));
    dispatch(&mut engine, &report(22, 3248), 220).unwrap();
    assert_eq!(engine.current_ground_vehicle(4).unwrap().position.x, 101.);
}

#[test]
fn escort_driver_switch_and_release_revoke_without_releasing_passengers() {
    let mut engine = escort_driver_engine();
    assert!(!ground_seat_event(&mut engine, true, 0x01000004, 2, 3, 20).is_empty());
    let profile = engine.wire_profile;
    let before = engine.current_ground_vehicle(4).unwrap().position;
    dispatch(&mut engine, &escort_driver_relay(profile, 4, 3232), 60).unwrap();
    assert_eq!(engine.current_ground_vehicle(4).unwrap().position, before);
    assert!(!ground_seat_event(&mut engine, true, 0x01000004, 0, 3, 70).is_empty());
    assert_eq!(engine.ground_driver_owner(4), Some(3));
    assert!(!ground_seat_event(&mut engine, true, 0x01000004, 2, 3, 80).is_empty());
    assert_eq!(engine.ground_driver_owner(4), None);
    assert_eq!(engine.active.as_ref().unwrap().ground_seat.unwrap().seat, 2);
    assert!(!ground_seat_event(&mut engine, true, 0x01000004, 0, 3, 100).is_empty());

    reserve_faction(&mut engine, 4, 1);
    let passenger = engine.active.as_mut().unwrap();
    ready(passenger);
    passenger.life = CharacterLife::Alive {
        generation: 1,
        health_quarter_points: 400,
    };
    owner_update(&mut engine, 110, 0);
    assert!(ground_seat_event(&mut engine, true, 0x01000004, 0, 4, 120).is_empty());
    assert!(!ground_seat_event(&mut engine, true, 0x01000004, 3, 4, 130).is_empty());

    let release = engine.handle(
        Request::Release {
            v: BRIDGE_VERSION,
            request_id: "synthetic-driver-release".into(),
            reservation_id: "synthetic-reservation-0003".into(),
        },
        Duration::from_millis(140),
        1,
    );
    assert!(release.ok, "{:?}", release.error);
    assert_eq!(engine.ground_driver_owner(4), None);
    assert_eq!(
        engine.peers["synthetic-reservation-0004"]
            .ground_seat
            .unwrap()
            .seat,
        3
    );
    assert!(release.messages.iter().any(|frame| {
        let wire = protocol::decode_hex(&frame.payload_hex);
        let Ok(update) = ObjectUpdate::decode_with_profile(&wire, profile) else {
            return false;
        };
        if update.header.object_type_mask != 1 << 1 {
            return false;
        }
        let mut bits = BitReader::with_profile(&wire, profile);
        bits.position = profile.header_bits();
        bits.read(19) == Ok((1 << 18) | (4 << 2) | 1) && bits.read(16) == Ok(0x105)
    }));
}

#[test]
fn escort_driver_pose_rolls_back_on_record_failure_and_rejects_new_pending_death() {
    let mut engine = escort_driver_engine();
    ground_seat_event(&mut engine, true, 0x01000004, 0, 3, 20);
    let profile = engine.wire_profile;
    let report = escort_driver_relay(profile, 20, 3232);
    let before = engine.ground_runtime.clone();
    engine.max_log = engine.written;
    assert!(dispatch(&mut engine, &report, 120).is_err());
    assert_eq!(engine.ground_runtime, before);

    let mut engine = escort_driver_engine();
    ground_seat_event(&mut engine, true, 0x01000004, 0, 3, 20);
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let key = runtime.get(4).unwrap().key;
    runtime.apply_lethal(key, u32::MAX, false).unwrap();
    dispatch(&mut engine, &report, 120).unwrap();
    assert_eq!(engine.current_ground_vehicle(4).unwrap().position.x, 100.);
    assert_eq!(engine.ground_driver_owner(4), None);
}

#[test]
fn escort_driver_with_no_floor_beside_it_leaves_at_the_squads_insertion() {
    let mut engine = escort_driver_engine();
    assert!(!ground_seat_event(&mut engine, true, 0x01000004, 0, 3, 20).is_empty());
    let runtime = engine.ground_runtime.as_mut().unwrap();
    let mut pose = runtime.get(4).unwrap().pose;
    pose.position.y = 10.;
    runtime
        .force_pose(runtime.get(4).unwrap().key, pose)
        .unwrap();
    // This exit used to be refused, which kept the driver in an Escort that
    // stood where no exit point was usable for as long as it stood there.
    assert!(!ground_seat_event(&mut engine, false, 0x01000004, 0, 3, 30).is_empty());
    assert_eq!(engine.ground_driver_owner(4), None);
    let actor = engine.active.as_ref().unwrap();
    assert!(actor.ground_seat.is_none() && actor.life.is_alive());
    // The squad's own on-foot insertion, at x 100 + 2 * point, on the floor.
    let spawn = actor
        .squad_catalog
        .alpha(actor.squad_catalog.default_spawn())
        .unwrap()
        .position;
    let feet = actor.tracking.sample.unwrap().position;
    assert_eq!((feet.x, feet.z), (spawn.x, spawn.z));
    assert!((2. ..2.1).contains(&feet.y), "{feet:?}");
}

#[path = "domination_ground_driver_tests.rs"]
pub(crate) mod domination_ground_driver;

#[path = "ground_vehicle_exit_tests.rs"]
mod ground_vehicle_exit;

#[path = "ground_mount_position_tests.rs"]
mod ground_mount_position;

#[path = "dev_placement_vehicle_tests.rs"]
mod dev_placement_vehicle;

#[path = "ground_redeploy_tests.rs"]
mod ground_redeploy;

#[path = "ground_vehicle_v212_tests.rs"]
mod v212;

#[path = "ground_truck_tests.rs"]
mod trucks;

#[test]
fn acquisition_apc_crew_requires_exact_v2_roster_and_bound_turrets() {
    let mut spawn = acquisition_entry::acquisition_spawns();
    let mut claim = catalog(&acquisition_entry::acquisition());
    claim["source"]["creation_scope"] = json!("native_vehicle_source_points");
    let example = claim["vehicles"][0].clone();
    let mut creations = Vec::new();
    let mut sources = Vec::new();
    let mut drivers = Vec::new();
    let mut passengers = Vec::new();
    let mut visibility = Vec::new();
    spawn["maps"][0]["spawn_count"] = json!(24);
    let points = spawn["maps"][0]["locations"].as_array_mut().unwrap();
    for index in 0..8 {
        let apc = index < 4;
        let point = 16 + index;
        let token = 1000 + point;
        let position = example["position"].clone();
        points.push(json!({
            "index":point,"token":token,"position":position,
            "kind":if apc {"vehicle_passenger"} else {"unsupported"},"active":apc
        }));
        let mut vehicle = example.clone();
        vehicle["index"] = json!(index);
        vehicle["spawn_point_index"] = json!(point);
        vehicle["spawn_point_token"] = json!(token);
        vehicle["initial_state"] = json!(if apc { 2 } else { 0 });
        vehicle["maximum_mount_distance_m"] = json!(8.);
        vehicle["maximum_mount_position_age_ms"] = json!(750);
        vehicle["passenger_exit_candidates"] = json!([
            {"position_offset":[3.,0.,0.],"ranking_offset":[3.,0.,0.]}
        ]);
        let seats: Vec<_> = if apc { (2..=9).collect() } else { Vec::new() };
        vehicle["passenger_seats"] = json!(seats);
        if apc {
            vehicle["maximum_occupancy"] = json!(8);
            passengers.push(json!({
                "vehicle_index":index,"spawn_point_index":point,"spawn_point_token":token
            }));
        }
        visibility.push(json!({
            "vehicle_index":index,"properties_member_sha256":"d".repeat(64),
            "seats":std::iter::once(0).chain(seats).map(|seat|
                json!({"seat":seat,"occupant_visible":false})).collect::<Vec<_>>()
        }));
        creations.push(vehicle);
        sources.push(json!({
            "vehicle_index":index,"spawn_point_index":point,"spawn_point_token":token,
            "vehicle_type_token":12345,"spawn_type":if apc {3} else {9},
            "user_class":if apc {0} else {1},"source_family":35,"authored_active":apc,"team":0
        }));
        drivers.push(json!({"vehicle_index":index,"seat":0,"maximum_speed_mps":25.}));
    }
    let spawns = spawns_from_value(spawn);
    claim["source"]["spawn_catalog_sha256"] = json!(spawns.source_sha256().unwrap());
    claim["vehicles"] = json!(creations);
    claim["vehicle_sources"] = json!(sources);
    claim["driver_seats"] = json!(drivers);
    claim["passenger_spawns"] = json!(passengers);
    claim["seat_visibility"] = json!({
        "archive_sha256":"e".repeat(64),"registry_member_sha256":"f".repeat(64),
        "vehicles":visibility
    });
    assert_eq!(
        Catalog::from_json(&claim.to_string(), &spawns)
            .unwrap_err()
            .to_string(),
        "invalid_ground_driver_policy"
    );
    claim["schema_version"] = json!(2);
    let crew = Catalog::from_json(&claim.to_string(), &spawns).unwrap();
    assert!(crew.has_acquisition_apc_crew());
    assert_eq!(
        crew.validate_acquisition_apc_turrets(),
        Err("acquisition_apc_turret_source_required")
    );
    assert_eq!(crew.driver_seat(0).unwrap().seat, 0);
    assert_eq!(crew.driver_seat(7).unwrap().seat, 0);
    assert_eq!(
        crew.vehicle(0).unwrap().passenger_seats,
        (2..=9).collect::<Vec<_>>()
    );
    // SYNTHETIC: the same crew at our server's own numbers (16..=23, the
    // Escorts first): roles come from the source rows, not from the index.
    let mut moved = claim.clone();
    for (list, key) in [
        ("vehicles", "index"),
        ("vehicle_sources", "vehicle_index"),
        ("driver_seats", "vehicle_index"),
        ("passenger_spawns", "vehicle_index"),
    ] {
        for row in moved[list].as_array_mut().unwrap() {
            row[key] = json!(16 + (row[key].as_u64().unwrap() + 4) % 8);
        }
    }
    for row in moved["seat_visibility"]["vehicles"].as_array_mut().unwrap() {
        row["vehicle_index"] = json!(16 + (row["vehicle_index"].as_u64().unwrap() + 4) % 8);
    }
    // The v1.0 allocation keeps its APCs at 0..4.
    assert_eq!(
        Catalog::from_json(&moved.to_string(), &spawns)
            .unwrap_err()
            .to_string(),
        "invalid_native_vehicle_source"
    );
    moved["source"]["index_basis"] = json!("server_rule");
    let server = Catalog::from_json(&moved.to_string(), &spawns).unwrap();
    for index in 16..24 {
        let vehicle = server.vehicle(index).unwrap();
        let apc = index >= 20;
        assert_eq!(
            server.source_spawn_type(vehicle),
            Some(if apc { 3 } else { 9 })
        );
        assert_eq!(vehicle.initial_state, if apc { 2 } else { 0 });
        // The spawn point stays the vehicle's own.
        let point = if apc { index - 4 } else { index + 4 };
        assert_eq!(vehicle.spawn_point_index, point);
    }
    // The client's pool holds 32; it does not check the index itself.
    let mut outside = moved.clone();
    for list in ["vehicles", "vehicle_sources", "driver_seats"] {
        let key = if list == "vehicles" {
            "index"
        } else {
            "vehicle_index"
        };
        for row in outside[list].as_array_mut().unwrap() {
            if row[key] == 16 {
                row[key] = json!(32);
            }
        }
    }
    assert!(Catalog::from_json(&outside.to_string(), &spawns).is_err());
    moved["source"]["index_basis"] = json!("v212_pool_census");
    assert_eq!(
        Catalog::from_json(&moved.to_string(), &spawns)
            .unwrap_err()
            .to_string(),
        "invalid_ground_vehicle_provenance"
    );
    claim["driver_seats"].as_array_mut().unwrap().remove(0);
    assert_eq!(
        Catalog::from_json(&claim.to_string(), &spawns)
            .unwrap_err()
            .to_string(),
        "invalid_acquisition_apc_crew_scope"
    );
}
#[path = "ground_deploy_screen_tests.rs"]
pub(crate) mod ground_deploy_screen;
#[path = "owner_movement_engine_tests.rs"]
mod owner_movement_engine;

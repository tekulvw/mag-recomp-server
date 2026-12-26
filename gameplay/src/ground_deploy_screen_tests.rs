//! SYNTHETIC: a client goes to its deploy screen between the two packets of its
//! ground vehicle creation list (more than 16 vehicles).
use super::*;

const VEHICLES: u16 = 17;

fn seventeen_vehicles() -> Engine<Vec<u8>> {
    let mut engine = acquisition_entry::acquisition()
        .with_match_limits(1, 64)
        .unwrap();
    let mut spawn = acquisition_entry::acquisition_spawns();
    spawn["maps"][0]["spawn_count"] = json!(VEHICLES);
    spawn["maps"][0]["locations"]
        .as_array_mut()
        .unwrap()
        .push(json!({"index":16,"token":1016,"kind":"insertion",
            "position":{"x":132.,"y":3.,"z":100.}}));
    engine.spawn_catalog = Some(spawns(spawn).unwrap());
    let mut value = catalog(&engine);
    let template = value["vehicles"][0].clone();
    value["vehicles"] = json!(
        (0..VEHICLES)
            .map(|index| {
                let mut vehicle = template.clone();
                vehicle["index"] = json!(index);
                vehicle["spawn_point_index"] = json!(index);
                vehicle["spawn_point_token"] = json!(1000 + index);
                vehicle
            })
            .collect::<Vec<_>>()
    );
    let vehicles =
        Catalog::from_json(&value.to_string(), engine.spawn_catalog.as_ref().unwrap()).unwrap();
    assert_eq!(vehicles.batch_count(), 2);
    engine.with_ground_vehicles(vehicles).unwrap()
}

/// The first vehicle a ground update names, and whether it creates it.
fn first_vehicle(wire: &[u8], profile: wire_profile::WireProfile) -> (u16, bool) {
    let update = ObjectUpdate::decode_with_profile(wire, profile).unwrap();
    assert_eq!(update.header.object_type_mask, 1 << 1);
    let mut bits = BitReader::with_profile(wire, profile);
    bits.position = profile.header_bits();
    assert_eq!(bits.read(1), Ok(1));
    let index = bits.read(16).unwrap() as u16;
    (index, bits.read(1) == Ok(1))
}

#[test]
fn updates_wait_for_the_second_creation_packet() {
    let mut engine = seventeen_vehicles();
    let profile = engine.wire_profile;
    reserve(&mut engine, 0);
    ready(engine.active.as_mut().unwrap());
    let empty = |sequence: u32| {
        ObjectUpdate {
            header: UpdateHeader {
                sequence,
                nak_sequence: 0,
                client_index: 0,
                object_type_mask: 0,
                timestamp_ms: sequence * 100,
            },
            wire: &[],
        }
        .encode_empty_with_profile(profile)
        .unwrap()
    };
    dispatch(&mut engine, &empty(1), 100).unwrap();
    assert_eq!(engine.active.as_ref().unwrap().ground_vehicle_batch, 1);
    engine.active.as_mut().unwrap().pending_shared.clear();

    // A vehicle of each packet changes while the client is away.
    engine.active.as_mut().unwrap().ready_for_updates = false;
    for index in [0, 16] {
        let ground = engine.ground_runtime.as_ref().unwrap();
        let packet = engine
            .encode_ground_changes(
                ground,
                &[(index, 1 << 5)].into(),
                Duration::from_millis(150),
            )
            .unwrap()
            .unwrap();
        engine.broadcast_ground_packet(packet);
    }
    assert!(engine.drain_shared(Vec::new(), 1).unwrap().is_empty());

    // It is back, but holds only the first packet: still nothing.
    engine.active.as_mut().unwrap().ready_for_updates = true;
    assert!(engine.drain_shared(Vec::new(), 1).unwrap().is_empty());
    dispatch(&mut engine, &empty(2), 200).unwrap();
    let actor = engine.active.as_ref().unwrap();
    assert_eq!(actor.ground_vehicle_batch, 2);
    let creation = actor.replication_history.last().unwrap();
    assert_eq!(first_vehicle(creation, profile), (16, true));
    let drained: Vec<_> = engine
        .drain_shared(Vec::new(), 1)
        .unwrap()
        .iter()
        .map(|message| first_vehicle(&protocol::decode_hex(&message.payload_hex), profile))
        .collect();
    assert_eq!(drained, [(0, false), (16, false)]);
}

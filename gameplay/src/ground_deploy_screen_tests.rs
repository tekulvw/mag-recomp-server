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

/// The client's own message as it goes to its deploy screen, or returns.
pub(crate) fn client_ready(engine: &mut Engine<Vec<u8>>, ready: bool, now: u64) {
    let level_name = engine.map_name().to_owned();
    let game_type = engine.match_profile().game_type;
    engine
        .active
        .as_mut()
        .unwrap()
        .claimed
        .get_or_insert_with(|| Claimed {
            wire: Vec::new(),
            np_identity: [0; 36],
            game_info: protocol::GameInfo {
                client_index: 0,
                level_name,
                start_time_ms: 0,
                attacking_faction: 1,
                defending_faction: 0,
                maximum_points: [1000, 1000],
                current_points: [1000, 1000],
                game_type,
            },
        });
    let mut bytes = engine
        .wire_profile
        .wire_message_type(0x0005)
        .to_be_bytes()
        .to_vec();
    bytes.push(u8::from(ready) << 7);
    dispatch(engine, &bytes, now).unwrap();
    assert_eq!(engine.active.as_ref().unwrap().ready_for_updates, ready);
}

/// The fields of one vehicle as a client holds them: the last value it was sent
/// of each.
#[derive(Debug, Default)]
pub(crate) struct View(pub(crate) std::collections::BTreeMap<usize, Vec<u32>>);
impl View {
    pub(crate) fn apply(&mut self, wire: &[u8], profile: wire_profile::WireProfile, vehicle: u16) {
        if !ObjectUpdate::decode_with_profile(wire, profile).is_ok_and(|update| {
            [1 << 1, (1 << 1) | (1 << 3)].contains(&update.header.object_type_mask)
        }) {
            return;
        }
        let mut bits = BitReader::with_profile(wire, profile);
        bits.position = profile.header_bits();
        while bits.read(1).unwrap() != 0 {
            let own = bits.read(16).unwrap() == u32::from(vehicle);
            for field in 0..30 {
                if bits.read(1).unwrap() == 0 {
                    continue;
                }
                let widths: &[usize] = match field {
                    0 | 27 | 29 => &[1],
                    1 | 6 | 7 | 20 => &[16],
                    3 => &[32],
                    4 | 5 | 19 | 21 => &[8],
                    8 => &[11],
                    9 | 28 => &[10],
                    // What the gun is, which goes with its owner.
                    10 => {
                        crate::seated_death::tests::inventory_version(&mut bits).unwrap();
                        continue;
                    }
                    11 | 12 => &[24],
                    18 => &[8, 16, 32, 32, 32],
                    25 => &[16, 17, 16],
                    26 => &[11; 4],
                    _ => panic!("field {field} in a ground update"),
                };
                let value = widths.iter().map(|&w| bits.read(w).unwrap()).collect();
                if own {
                    self.0.insert(field, value);
                }
            }
        }
    }
}

/// The active client is sent its whole creation list and then what waits in its
/// queue. It must end on the owner, state, damage and place of the vehicle that
/// the list has. Returns how many of the queued updates named other values.
pub(crate) fn assert_ends_on_the_current_state(
    engine: &mut Engine<Vec<u8>>,
    vehicle: u16,
    now: u64,
) -> usize {
    const FIELDS: [usize; 5] = [1, 5, 18, 25, 26];
    let profile = engine.wire_profile;
    let batches = engine.ground_vehicles.as_ref().unwrap().batch_count();
    let mut view = View::default();
    let mut updates = 0;
    while engine.active.as_ref().unwrap().ground_vehicle_batch < batches {
        assert!(updates < 20, "the creation list is not sent");
        let before = engine.active.as_ref().unwrap().ground_vehicle_batch;
        super::super::owner_update(engine, now + updates, 0);
        updates += 1;
        let actor = engine.active.as_ref().unwrap();
        if actor.ground_vehicle_batch > before {
            view.apply(actor.replication_history.last().unwrap(), profile, vehicle);
        }
    }
    let held = |view: &View| FIELDS.map(|field| view.0.get(&field).cloned());
    let current = held(&view);
    let health = current[2].as_ref().unwrap()[1] as u16 & 0xfff;
    let ground = engine.ground_runtime.as_ref().unwrap();
    assert_eq!(health, ground.get(vehicle).unwrap().health_quarter_points);

    let player = engine.active.as_ref().unwrap().reservation.player;
    let mut older = 0;
    loop {
        let messages = engine.drain_shared(Vec::new(), 1).unwrap();
        if messages.is_empty() {
            break;
        }
        for message in messages.iter().filter(|m| m.player_id == player) {
            view.apply(
                &protocol::decode_hex(&message.payload_hex),
                profile,
                vehicle,
            );
            older += usize::from(held(&view) != current);
        }
    }
    assert!(engine.active.as_ref().unwrap().pending_shared.is_empty());
    assert_eq!(held(&view), current, "after the queue");
    older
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

/// The client's own empty update, which the server answers with the next packet
/// of the creation list.
fn owner_update(engine: &mut Engine<Vec<u8>>, sequence: u32) {
    let update = ObjectUpdate {
        header: UpdateHeader {
            sequence,
            nak_sequence: 0,
            client_index: 0,
            object_type_mask: 0,
            timestamp_ms: sequence * 100,
        },
        wire: &[],
    }
    .encode_empty_with_profile(engine.wire_profile)
    .unwrap();
    dispatch(engine, &update, u64::from(sequence) * 100).unwrap();
}

/// Damages a vehicle and sends its `fields`.
fn damage_vehicle(engine: &mut Engine<Vec<u8>>, index: u16, fields: u32) {
    let ground = engine.ground_runtime.as_mut().unwrap();
    let key = ground.get(index).unwrap().key;
    ground.apply_damage(key, 40, 0x0380_0007).unwrap();
    let packet = engine
        .encode_ground_changes(
            engine.ground_runtime.as_ref().unwrap(),
            &[(index, fields)].into(),
            Duration::from_millis(150),
        )
        .unwrap()
        .unwrap();
    engine.broadcast_ground_packet(packet);
}

/// A change may be queued before the creation list is sent. The queue drains
/// after the list, so every later change must follow it there.
#[test]
fn the_queue_behind_the_creation_list_ends_on_the_current_state() {
    // Damage alone, and damage with the vehicle's state.
    for fields in [1 << 18, (1 << 5) | (1 << 18)] {
        for returns in [false, true] {
            let mut engine = seventeen_vehicles();
            reserve(&mut engine, 0);
            ready(engine.active.as_mut().unwrap());
            engine.active.as_mut().unwrap().pending_shared.clear();

            // The first change finds the client ready, the second on its deploy
            // screen, and perhaps a third ready again. It has none of the list.
            damage_vehicle(&mut engine, 0, fields);
            client_ready(&mut engine, false, 160);
            damage_vehicle(&mut engine, 0, fields);
            client_ready(&mut engine, true, 170);
            if returns {
                damage_vehicle(&mut engine, 0, fields);
            }
            assert!(assert_ends_on_the_current_state(&mut engine, 0, 200) > 0);
        }
    }
}

#[test]
fn updates_wait_for_the_second_creation_packet() {
    let mut engine = seventeen_vehicles();
    let profile = engine.wire_profile;
    reserve(&mut engine, 0);
    ready(engine.active.as_mut().unwrap());
    owner_update(&mut engine, 1);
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
    owner_update(&mut engine, 2);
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

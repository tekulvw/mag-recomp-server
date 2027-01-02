use super::*;
use crate::{
    protocol,
    spawn_progression::{
        dispatch,
        tests::ground_vehicle_runtime::domination_ground_driver::{driver_engine, ready_on_foot},
    },
};
use serde_json::{Value, json};

pub(crate) fn opt_in<W: Write>(engine: &mut Engine<W>, index: u16) {
    opt_in_primary(engine, index, 5);
}

pub(crate) fn synthetic_policy(kind: PolicyKind, primary: u16) -> Policy {
    Policy {
        kind,
        primary,
        local_position_xyz: [1., 2., 3.],
    }
}

pub(crate) fn opt_in_primary<W: Write>(engine: &mut Engine<W>, index: u16, primary: u16) {
    opt_in_at(engine, index, primary, [1., 2., 3.]);
}

/// With the gun at `place` in the vehicle's frame.
pub(crate) fn opt_in_at<W: Write>(
    engine: &mut Engine<W>,
    index: u16,
    primary: u16,
    place: [f32; 3],
) {
    let kind = match engine.match_profile().game_type {
        1 => PolicyKind::Escort,
        _ => PolicyKind::Apc,
    };
    let grounds = engine.ground_vehicles.as_mut().unwrap();
    let policy = Policy {
        local_position_xyz: place,
        ..synthetic_policy(kind, primary)
    };
    grounds.set_turret_policies(BTreeMap::from([(index, policy)]));
    engine
        .ground_runtime
        .as_mut()
        .unwrap()
        .configure_turrets(grounds);
}

pub(crate) fn equip_synthetic_ground_turret<W: Write>(engine: &mut Engine<W>, index: u16) {
    equip_gun(engine, index, 1);
}

pub(crate) fn equip_gun<W: Write>(engine: &mut Engine<W>, vehicle_index: u16, seat: u8) {
    let actor = engine.active.as_mut().unwrap();
    actor.ground_seat = Some(crate::ground_seats::PassengerSeat {
        vehicle_index,
        seat,
    });
    let index = gun_key(vehicle_index, seat.into()).unwrap();
    let (turret, definition) = engine
        .ground_turret_seat_change(engine.active.as_ref().unwrap(), index, true)
        .unwrap();
    let (turret, _) = turret
        .report(crate::hospital_turret_wire::Fields {
            primary: Some(InventoryItem {
                inventory_update_id: definition.unwrap().version,
                gear_slot: 0,
                ammo_pool: 0,
                ammo_count: 20,
                reloading: false,
            }),
            ..Default::default()
        })
        .unwrap();
    engine
        .ground_runtime
        .as_mut()
        .unwrap()
        .install_turret(index, turret);
}

fn mount(
    engine: &mut Engine<Vec<u8>>,
    index: u16,
    seat: u8,
    now: u64,
) -> Result<Vec<crate::OutboundMessage>, &'static str> {
    let mut bytes = 0x0216u16.to_be_bytes().to_vec();
    bytes.extend((0x0100_0000 | u32::from(index)).to_be_bytes());
    bytes.extend(u32::from(seat).to_be_bytes());
    bytes.extend(
        (0x0380_0000 | u32::from(engine.active.as_ref().unwrap().reservation.player)).to_be_bytes(),
    );
    dispatch(engine, &bytes, now)
}

#[test]
fn ground_turret_opt_in_enables_seat_one_without_granting_driver() {
    let mut engine = driver_engine(8);
    opt_in(&mut engine, 8);
    ready_on_foot(&mut engine, 0, 10);
    let packets = mount(&mut engine, 8, 1, 20).unwrap();
    assert!(!packets.is_empty());
    assert!(
        packets
            .iter()
            .all(|packet| !protocol::decode_hex(&packet.payload_hex).is_empty())
    );
    let active = engine.active.as_ref().unwrap();
    assert!(engine.is_ground_gunner(active));
    assert_eq!(engine.ground_driver_owner(8), None);
    assert_eq!(
        active.tracking.sample.unwrap().position,
        CharacterPosition {
            x: 101.,
            y: 5.,
            z: 103.
        }
    );
    let snapshot = engine.ground_turret_snapshot(8).unwrap();
    assert_eq!(snapshot.turret_owner, Some(0));
    assert_eq!(snapshot.definition.unwrap().version, 3);
    let packet = engine.current_ground_batch(0, 25, 30).unwrap();
    assert_eq!(
        read_creation_turret(&packet, engine.wire_profile, 8),
        (0x105, 0, 3, 0, 0)
    );
}

fn primary(version: u8) -> InventoryItem {
    InventoryItem {
        inventory_update_id: version,
        gear_slot: 0,
        ammo_pool: 0,
        ammo_count: 20,
        reloading: false,
    }
}

pub(crate) fn report(
    engine: &mut Engine<Vec<u8>>,
    sequence: u32,
    row: TurretUpdate,
    position: Option<CharacterPosition>,
    now: u64,
) -> Result<Vec<crate::OutboundMessage>, &'static str> {
    use crate::{
        DecodedEvent, Direction, Transport,
        events::EventInput,
        replication::{BitWriter, UpdateHeader},
    };
    let mut bits = BitWriter::with_profile(engine.wire_profile);
    UpdateHeader {
        sequence,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 1 << 1,
        timestamp_ms: now as u32,
    }
    .encode(&mut bits)?;
    bits.write(1, 1)?;
    bits.write(row.index.into(), 16)?;
    for field in 0..30 {
        if row.write_field(field, &mut bits)? {
            continue;
        }
        bits.write(u32::from(field == 25 && position.is_some()), 1)?;
        if field == 25
            && let Some(position) = position
        {
            position.encode(&mut bits)?;
        }
    }
    bits.write(0, 1)?;
    let bytes = bits.finish();
    let actor = engine.active.as_ref().unwrap();
    let event = EventInput {
        reservation_id: actor.reservation.id.clone(),
        world_id: actor.reservation.world,
        player_id: actor.reservation.player,
        transport: Transport::Udp,
        direction: Direction::ClientToServer,
        rt_type: 0x3d,
        plugin_id: Some(1),
        payload_hex: protocol::encode_hex(&bytes),
    };
    let decoded = DecodedEvent::with_vehicle_ownership(
        &bytes,
        event.player_id,
        engine.wire_profile,
        true,
        false,
        if engine
            .ground_vehicles
            .as_ref()
            .is_some_and(|g| g.gunport_mask() != 0)
        {
            crate::owner_update::GroundReports::WithPorts
        } else {
            crate::owner_update::GroundReports::Roof
        },
    );
    engine.handle_event(event, &decoded, Duration::from_millis(now), 1)
}

fn focus(engine: &mut Engine<Vec<u8>>, player: u16) {
    let previous = engine.active.take().unwrap();
    engine
        .peers
        .insert(previous.reservation.id.clone(), previous);
    engine.active = engine
        .peers
        .remove(&format!("synthetic-reservation-{player:04}"));
}

#[test]
fn ground_turret_and_driver_can_control_the_same_vehicle_independently() {
    use crate::hospital_turret_wire::{Fields, Yaw};
    let mut engine = driver_engine(8);
    opt_in(&mut engine, 8);
    ready_on_foot(&mut engine, 0, 10);
    mount(&mut engine, 8, 0, 20).unwrap();
    ready_on_foot(&mut engine, 1, 25);
    mount(&mut engine, 8, 1, 30).unwrap();

    let row = TurretUpdate {
        index: 8,
        driver_owner: None,
        turret_owner: None,
        definition: None,
        fields: Fields {
            primary: Some(primary(3)),
            yaw: Some(Yaw::new(128).unwrap()),
            ..Fields::default()
        },
    };
    let movement = Some(CharacterPosition {
        x: 101.,
        y: 3.,
        z: 100.,
    });
    // An authorized aim report may share the family row with forbidden movement.
    report(&mut engine, 20, row, movement, 130).unwrap();
    assert_eq!(engine.current_ground_vehicle(8).unwrap().position.x, 100.);
    assert_eq!(
        engine.ground_turret_snapshot(8).unwrap().fields.yaw,
        row.fields.yaw
    );
    assert_eq!(engine.ground_driver_owner(8), Some(0));
    assert_eq!(
        engine.ground_turret_snapshot(8).unwrap().turret_owner,
        Some(1)
    );

    focus(&mut engine, 0);
    let mut driver_row = row;
    driver_row.fields.yaw = Some(Yaw::new(256).unwrap());
    report(&mut engine, 20, driver_row, movement, 150).unwrap();
    assert_eq!(engine.current_ground_vehicle(8).unwrap().position.x, 101.);
    assert_eq!(
        engine.ground_turret_snapshot(8).unwrap().fields.yaw,
        row.fields.yaw
    );

    focus(&mut engine, 1);
    let seat = engine.active.as_ref().unwrap().ground_seat.unwrap();
    assert_eq!(
        engine.ground_seat_position(seat).unwrap(),
        CharacterPosition {
            x: 102.,
            y: 5.,
            z: 103.
        }
    );
    let snapshot = engine.ground_turret_snapshot(8).unwrap();
    assert_eq!(snapshot.definition.unwrap().items, [Some(5), None, None]);
    let wire = engine.current_ground_batch(0, 25, 160).unwrap();
    assert!(wire.len() <= 1397);
    assert_eq!(
        read_creation_turret(&wire, engine.wire_profile, 8),
        (0, 1, 3, 128, 3)
    );
}

fn read_creation_turret(
    packet: &[u8],
    profile: crate::wire_profile::WireProfile,
    target: u32,
) -> (u32, u32, u32, u32, u32) {
    use crate::replication::BitReader;
    let mut bits = BitReader::with_profile(packet, profile);
    bits.position = profile.header_bits();
    while bits.read(1).unwrap() != 0 {
        let index = bits.read(16).unwrap();
        let (mut driver, mut gunner, mut version, mut yaw, mut equipped) = (0, 0, 0, 0, 0);
        for field in 0..30 {
            if bits.read(1).unwrap() == 0 {
                continue;
            }
            match field {
                0 | 27 | 29 => {
                    bits.read(1).unwrap();
                }
                1 => driver = bits.read(16).unwrap(),
                3 => {
                    bits.read(32).unwrap();
                }
                4 | 5 | 19 | 21 => {
                    bits.read(8).unwrap();
                }
                6 => gunner = bits.read(16).unwrap(),
                7 | 20 => {
                    bits.read(16).unwrap();
                }
                8 => yaw = bits.read(11).unwrap(),
                9 => {
                    bits.read(10).unwrap();
                }
                10 => {
                    version = bits.read(8).unwrap();
                    for _ in 0..3 {
                        if bits.read(1).unwrap() != 0 {
                            bits.read(12).unwrap();
                        }
                    }
                }
                11 | 12 => {
                    equipped = bits.read(8).unwrap();
                    bits.read(16).unwrap();
                }
                18 => {
                    for width in [8, 16, 32, 32, 32] {
                        bits.read(width).unwrap();
                    }
                }
                25 => {
                    for width in [16, 17, 16] {
                        bits.read(width).unwrap();
                    }
                }
                26 => {
                    for _ in 0..4 {
                        bits.read(11).unwrap();
                    }
                }
                28 => {
                    bits.read(10).unwrap();
                }
                _ => panic!("unexpected family1 field {field}"),
            };
        }
        if index == target {
            return (driver, gunner, version, yaw, equipped);
        }
    }
    panic!("missing vehicle index {target}");
}

#[test]
fn ground_turret_revokes_on_release_and_keeps_grant_counter_after_vehicle_destruction() {
    use crate::acquisition_ground_runtime::{Capabilities, Destruction, QualifiedRespawn};
    let mut engine = driver_engine(8);
    opt_in(&mut engine, 8);
    ready_on_foot(&mut engine, 0, 10);
    mount(&mut engine, 8, 0, 12).unwrap();
    ready_on_foot(&mut engine, 1, 14);
    equip_synthetic_ground_turret(&mut engine, 8);
    let reply = engine.handle(
        crate::Request::Release {
            v: crate::BRIDGE_VERSION,
            request_id: "synthetic-apc-gunner-release".into(),
            reservation_id: "synthetic-reservation-0001".into(),
        },
        Duration::from_millis(20),
        1,
    );
    assert!(reply.ok, "{:?}", reply.error);
    assert_eq!(
        engine.ground_turret_snapshot(8).unwrap().turret_owner,
        Some(u16::MAX)
    );
    assert!(!engine.ground_turret(8).unwrap().has_grant());

    assert_eq!(engine.ground_driver_owner(8), Some(0));
    ready_on_foot(&mut engine, 2, 25);
    mount(&mut engine, 8, 1, 30).unwrap();
    assert_eq!(
        engine
            .ground_turret_snapshot(8)
            .unwrap()
            .definition
            .unwrap()
            .version,
        4
    );
    let ground = engine.ground_runtime.as_mut().unwrap();
    let selected = ground.get(8).unwrap();
    let key = selected.key;
    let spawn = QualifiedRespawn {
        spawn_point_index: selected.source_spawn_point_index,
        spawn_point_token: selected.source_spawn_point_token,
        pose: selected.pose,
        active: true,
    };
    ground
        .configure(
            key,
            Capabilities {
                destruction: Some(Destruction {
                    damage: 0.,
                    full_radius: 0.,
                    half_radius: 0.,
                }),
                ..Default::default()
            },
        )
        .unwrap();
    ground.apply_lethal(key, u32::MAX, true).unwrap();
    ground.update(key, 0., 100).unwrap();
    ground.respawn_existing(key, spawn, false).unwrap();
    assert!(!engine.ground_turret(8).unwrap().has_grant());
    assert_eq!(
        engine
            .ground_turret_seat_change(engine.active.as_ref().unwrap(), 8, true)
            .unwrap()
            .1
            .unwrap()
            .version,
        5
    );
}

/// A gunner who times out, or whose control plane is replaced, leaves the gun
/// empty for everybody else, as one who is released does. The driver stays.
#[test]
fn ground_turret_revokes_when_its_gunner_expires() {
    use crate::IDLE_TIMEOUT;
    const GUNNER: &str = "synthetic-reservation-0001";
    for kind in [PolicyKind::Apc, PolicyKind::Escort] {
        for detached in [false, true] {
            let mut engine = driver_engine(8);
            let grounds = engine.ground_vehicles.as_mut().unwrap();
            grounds.set_turret_policies(BTreeMap::from([(8, synthetic_policy(kind, 5))]));
            engine
                .ground_runtime
                .as_mut()
                .unwrap()
                .configure_turrets(grounds);
            ready_on_foot(&mut engine, 0, 10);
            mount(&mut engine, 8, 0, 12).unwrap();
            ready_on_foot(&mut engine, 1, 14);
            equip_synthetic_ground_turret(&mut engine, 8);
            let gunner = engine.active.as_ref().unwrap();
            assert_eq!(engine.ground_gunner_kind(gunner), Some(kind));
            assert_eq!(
                engine.ground_turret_snapshot(8).unwrap().turret_owner,
                Some(1)
            );

            let now = IDLE_TIMEOUT + Duration::from_secs(1);
            for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
                actor.pending_shared.clear();
                if detached || actor.reservation.player == 0 {
                    actor.last_event = now;
                }
            }
            let expired = detached.then(|| GUNNER.to_owned()).into_iter().collect();
            engine.expire_world_peers_with(now, 1, &expired).unwrap();

            let left: Vec<_> = engine.active.iter().chain(engine.peers.values()).collect();
            assert_eq!(left.len(), 1, "only the gunner is gone");
            let empty = engine.ground_turret_revocation_packet(8, now).unwrap();
            for packet in &empty {
                let told = left[0].pending_shared.iter().filter(|sent| *sent == packet);
                assert_eq!(told.count(), 1, "{kind:?} {detached}");
            }
            assert_eq!(engine.ground_driver_owner(8), Some(0));
            assert!(!engine.ground_turret(8).unwrap().has_grant());
            assert_eq!(
                engine.ground_turret_snapshot(8).unwrap().turret_owner,
                Some(u16::MAX)
            );
        }
    }
}

#[test]
fn ground_turret_record_failure_preserves_actor_and_grant() {
    let mut engine = driver_engine(8);
    opt_in(&mut engine, 8);
    ready_on_foot(&mut engine, 0, 10);
    engine.max_log = engine.written;
    assert!(mount(&mut engine, 8, 1, 20).is_err());
    assert!(engine.active.as_ref().unwrap().ground_seat.is_none());
    assert!(!engine.ground_turret(8).unwrap().has_grant());
    assert_eq!(
        engine
            .ground_turret_snapshot(8)
            .unwrap()
            .definition
            .unwrap()
            .version,
        2
    );
}

#[test]
fn ground_turret_current_pose_exit_and_remount_require_fresh_equipment() {
    use crate::{
        acquisition_ground_runtime::Pose,
        hospital_turret_wire::{Fields, Yaw},
    };
    let mut engine = driver_engine(8);
    opt_in(&mut engine, 8);
    ready_on_foot(&mut engine, 0, 10);
    mount(&mut engine, 8, 1, 20).unwrap();
    let mut row = TurretUpdate {
        index: 8,
        driver_owner: None,
        turret_owner: None,
        definition: None,
        fields: Fields {
            primary: Some(primary(3)),
            yaw: Some(Yaw::new(128).unwrap()),
            ..Default::default()
        },
    };
    report(&mut engine, 10, row, None, 30).unwrap();
    assert!(
        engine
            .ground_turret_snapshot(8)
            .unwrap()
            .fields
            .primary
            .is_some()
    );
    let ground = engine.ground_runtime.as_mut().unwrap();
    let key = ground.get(8).unwrap().key;
    ground
        .force_pose(
            key,
            Pose {
                position: CharacterPosition {
                    x: 104.,
                    y: 3.,
                    z: 100.,
                },
                rotation: [0., 0., 0., 1.],
            },
        )
        .unwrap();
    let dismount = |engine: &mut Engine<Vec<u8>>, now| {
        let mut bytes = 0x0217u16.to_be_bytes().to_vec();
        for word in [0x0100_0008u32, 1, 0x0380_0000, 90] {
            bytes.extend(word.to_be_bytes());
        }
        dispatch(engine, &bytes, now).unwrap()
    };
    let exit = dismount(&mut engine, 40);
    assert_eq!(
        exit[0].payload_hex,
        "0008000000040000000000000000a00000028800401ffff000000800004040000021a4000430c805000000"
    );
    assert_eq!(
        released_gun(&exit[0], engine.wire_profile, 8),
        (Fields::default(), None)
    );
    let active = engine.active.as_ref().unwrap();
    assert_eq!(active.tracking.sample.unwrap().position.x, 105.);
    assert!(active.ground_seat.is_none());
    assert_eq!(
        engine.ground_turret_snapshot(8).unwrap().turret_owner,
        Some(u16::MAX)
    );

    assert!(!mount(&mut engine, 8, 1, 50).unwrap().is_empty());
    assert_eq!(
        engine
            .ground_turret_snapshot(8)
            .unwrap()
            .definition
            .unwrap()
            .version,
        4
    );
    row.fields.yaw = Some(Yaw::new(256).unwrap());
    report(&mut engine, 11, row, None, 60).unwrap();
    assert!(
        engine
            .ground_turret_snapshot(8)
            .unwrap()
            .fields
            .primary
            .is_none()
    );
    assert_eq!(
        engine.ground_turret_snapshot(8).unwrap().fields.yaw,
        Some(Yaw::new(128).unwrap())
    );
    row.fields.primary = Some(primary(4));
    report(&mut engine, 12, row, None, 70).unwrap();
    assert_eq!(
        engine.ground_turret_snapshot(8).unwrap().fields.yaw,
        row.fields.yaw
    );
}

#[test]
fn ground_primary_only_accepts_current_native_empty_secondary_without_arming_it() {
    use crate::{
        hospital_turret_wire::{Fields, Yaw},
        spawn_progression::tests::dynamic_bodies::acquisition_gameplay_tests::delivery::delivery_fixture,
    };

    for kind in [PolicyKind::Apc, PolicyKind::Escort] {
        let (mut engine, index, now) = match kind {
            PolicyKind::Apc => (driver_engine(8), 8, 20),
            PolicyKind::Escort => (delivery_fixture(), 4, 3250),
            PolicyKind::Truck => unreachable!("its own tests: ground_truck_tests.rs"),
        };
        opt_in(&mut engine, index);
        ready_on_foot(&mut engine, 1, now - 5);
        let position = engine.current_ground_vehicle(index).unwrap().position;
        engine.active.as_mut().unwrap().tracking.server_position(
            position,
            crate::player_tracking::PositionOrigin::ServerExit,
            now - 5,
        );
        mount(&mut engine, index, 1, now).unwrap();
        let actor = engine.active.as_ref().unwrap();
        assert_eq!(engine.ground_gunner_kind(actor), Some(kind));
        let version = engine
            .ground_turret_snapshot(index)
            .unwrap()
            .definition
            .unwrap()
            .version;
        let empty = InventoryItem {
            ammo_count: 0,
            gear_slot: 1,
            ..primary(version)
        };
        let mut row = TurretUpdate {
            index,
            driver_owner: None,
            turret_owner: None,
            definition: None,
            fields: Fields {
                secondary: Some(empty),
                ..Default::default()
            },
        };
        report(&mut engine, 10, row, None, now + 1).unwrap();
        assert_eq!(
            engine.ground_turret_snapshot(index).unwrap().fields,
            Fields::default()
        );

        row.fields.primary = Some(primary(version));
        row.fields.yaw = Some(Yaw::new(72).unwrap());
        for (offset, item) in [
            InventoryItem {
                inventory_update_id: version - 1,
                ..empty
            },
            InventoryItem {
                gear_slot: 0,
                ..empty
            },
            InventoryItem {
                gear_slot: 2,
                ..empty
            },
            InventoryItem {
                ammo_pool: 1,
                ..empty
            },
            InventoryItem {
                ammo_count: 1,
                ..empty
            },
            InventoryItem {
                reloading: true,
                ..empty
            },
        ]
        .into_iter()
        .enumerate()
        {
            row.fields.secondary = Some(item);
            report(
                &mut engine,
                11 + offset as u32,
                row,
                None,
                now + 2 + offset as u64,
            )
            .unwrap();
            assert_eq!(
                engine.ground_turret_snapshot(index).unwrap().fields,
                Fields::default()
            );
        }
        row.fields.primary = Some(empty);
        row.fields.secondary = None;
        report(&mut engine, 18, row, None, now + 9).unwrap();
        assert_eq!(
            engine.ground_turret_snapshot(index).unwrap().fields,
            Fields::default()
        );

        row.fields.primary = Some(primary(version));
        row.fields.secondary = Some(empty);
        report(&mut engine, 19, row, None, now + 10).unwrap();
        let snapshot = engine.ground_turret_snapshot(index).unwrap();
        assert_eq!(snapshot.definition.unwrap().items, [Some(5), None, None]);
        assert_eq!(snapshot.fields, row.fields);
        assert_eq!(
            engine
                .ground_turret(index)
                .unwrap()
                .primary_for(engine.active.as_ref().unwrap()),
            Some((5, primary(version), version))
        );
    }
}

/// Driver (field 1) and gunner (field 6) owners carried by one seat transition.
/// `None` means the field is absent from the update. Also checks that the
/// same update moves the character into `seat`: occupancy is carried only by
/// the occupant's state14 vehicle/seat user data.
fn transition_owners(
    frames: &[crate::OutboundMessage],
    profile: crate::wire_profile::WireProfile,
    index: u16,
    seat: u8,
) -> (Option<u32>, Option<u32>) {
    use crate::replication::{BitReader, ObjectUpdate};
    let wire = frames
        .iter()
        .map(|frame| protocol::decode_hex(&frame.payload_hex))
        .find(|wire| {
            ObjectUpdate::decode_with_profile(wire, profile)
                .is_ok_and(|update| update.header.object_type_mask & (1 << 3) != 0)
        })
        .expect("seat transition");
    let update = ObjectUpdate::decode_with_profile(&wire, profile).unwrap();
    let mut bits = BitReader::with_profile(&wire, profile);
    bits.position = profile.header_bits();
    let owners = if update.header.object_type_mask & (1 << 1) != 0 {
        ground_row_owners(&mut bits, index)
    } else {
        (None, None)
    };
    assert_eq!(bits.read(1), Ok(1));
    bits.read(16).unwrap();
    for field in 0..22 {
        assert_eq!(bits.read(1), Ok(u32::from(field == 4)), "field {field}");
        if field == 4 {
            assert_eq!(bits.read(8), Ok(14));
            let user_data = [bits.read(8), bits.read(8), bits.read(8)].map(Result::unwrap);
            assert_eq!(user_data, [1, u32::from(index), u32::from(seat)]);
        }
    }
    assert_eq!(bits.read(1), Ok(0));
    owners
}

fn ground_row_owners(
    bits: &mut crate::replication::BitReader<'_>,
    index: u16,
) -> (Option<u32>, Option<u32>) {
    assert_eq!(bits.read(1), Ok(1));
    assert_eq!(bits.read(16), Ok(index.into()));
    let (mut driver, mut gunner) = (None, None);
    for field in 0..30 {
        if bits.read(1).unwrap() == 0 {
            continue;
        }
        match field {
            1 => driver = Some(bits.read(16).unwrap()),
            6 => gunner = Some(bits.read(16).unwrap()),
            10 => {
                bits.read(8).unwrap();
                for _ in 0..3 {
                    if bits.read(1).unwrap() != 0 {
                        bits.read(12).unwrap();
                    }
                }
            }
            _ => panic!("unexpected seat transition field {field}"),
        }
    }
    assert_eq!(bits.read(1), Ok(0), "one Ground row per seat transition");
    (driver, gunner)
}

/// Send one owner driving report and return whether the vehicle moved to `x`.
fn drives(engine: &mut Engine<Vec<u8>>, index: u16, sequence: u32, x: f32, now: u64) -> bool {
    use crate::spawn_progression::tests::ground_vehicle_runtime::ground_driver_relay;
    let report = ground_driver_relay(engine.wire_profile, index, sequence, (x * 32.) as u32);
    dispatch(engine, &report, now).unwrap();
    engine.current_ground_vehicle(index).unwrap().position.x == x
}

/// Name, engine, vehicle index, the seated human's player slot and a passenger
/// seat, for a vehicle with driver seat 0 and gunner seat 1.
type SeatChangeVehicle = (&'static str, Engine<Vec<u8>>, u16, u16, u8);

fn seat_change_vehicles() -> Vec<SeatChangeVehicle> {
    use crate::spawn_progression::tests::ground_vehicle_runtime::escort_driver_engine;
    let mut apc = driver_engine(8);
    opt_in(&mut apc, 8);
    ready_on_foot(&mut apc, 0, 10);
    let mut escort = escort_driver_engine();
    opt_in(&mut escort, 4);
    vec![
        ("domination_apc", apc, 8, 0, 2),
        ("acquisition_escort", escort, 4, 3, 2),
    ]
}

#[test]
fn in_place_seat_changes_grant_driving_exactly_like_a_fresh_driver_mount() {
    for (name, mut engine, index, player, passenger) in seat_change_vehicles() {
        let profile = engine.wire_profile;
        let owner = u32::from(player);
        let server = u32::from(crate::ground_vehicles::SERVER_OWNER);
        let unowned = u32::from(u16::MAX);
        let gunner_owner =
            |engine: &Engine<Vec<u8>>| engine.ground_turret_snapshot(index).unwrap().turret_owner;

        // Fresh driver mount: atomic owner grant, and driving is accepted.
        let frames = mount(&mut engine, index, 0, 20).unwrap();
        assert_eq!(
            transition_owners(&frames, profile, index, 0),
            (Some(owner), None),
            "{name}"
        );
        assert_eq!(engine.ground_driver_owner(index), Some(player), "{name}");
        assert!(drives(&mut engine, index, 20, 101., 120), "{name}");

        // Driver -> gunner in place releases driving and grants the turret.
        let frames = mount(&mut engine, index, 1, 130).unwrap();
        assert_eq!(
            transition_owners(&frames, profile, index, 1),
            (Some(server), Some(owner)),
            "{name}"
        );
        assert_eq!(engine.ground_driver_owner(index), None, "{name}");
        assert_eq!(gunner_owner(&engine), Some(player), "{name}");
        assert!(!drives(&mut engine, index, 21, 102., 230), "{name}");

        // Gunner -> driver in place releases the turret and grants driving.
        let frames = mount(&mut engine, index, 0, 240).unwrap();
        assert_eq!(
            transition_owners(&frames, profile, index, 0),
            (Some(owner), Some(unowned)),
            "{name}"
        );
        assert_eq!(engine.ground_driver_owner(index), Some(player), "{name}");
        assert_eq!(gunner_owner(&engine), Some(u16::MAX), "{name}");
        assert!(!engine.ground_turret(index).unwrap().has_grant(), "{name}");
        assert!(drives(&mut engine, index, 22, 102., 340), "{name}");

        // The live Escort cycle: driver -> gunner -> passenger -> driver.
        mount(&mut engine, index, 1, 350).unwrap();
        let frames = mount(&mut engine, index, passenger, 360).unwrap();
        assert_eq!(
            transition_owners(&frames, profile, index, passenger),
            (None, Some(unowned)),
            "{name}"
        );
        assert_eq!(engine.ground_driver_owner(index), None, "{name}");
        assert_eq!(gunner_owner(&engine), Some(u16::MAX), "{name}");
        assert!(
            !engine.is_ground_gunner(engine.active.as_ref().unwrap()),
            "{name}"
        );
        assert!(!drives(&mut engine, index, 23, 103., 460), "{name}");
        let frames = mount(&mut engine, index, 0, 470).unwrap();
        assert_eq!(
            transition_owners(&frames, profile, index, 0),
            (Some(owner), None),
            "{name}"
        );
        assert!(drives(&mut engine, index, 24, 103., 570), "{name}");

        // Driver -> passenger -> driver.
        let frames = mount(&mut engine, index, passenger, 580).unwrap();
        assert_eq!(
            transition_owners(&frames, profile, index, passenger),
            (Some(server), None),
            "{name}"
        );
        assert!(!drives(&mut engine, index, 25, 104., 680), "{name}");
        mount(&mut engine, index, 0, 690).unwrap();
        assert!(drives(&mut engine, index, 26, 104., 790), "{name}");
        assert_eq!(
            engine.active.as_ref().unwrap().ground_seat.unwrap().seat,
            0,
            "{name}"
        );
        // A late joiner's creation row carries the same current owners.
        let creation = engine.current_ground_batch(0, 25, 800).unwrap();
        let (driver, gunner, ..) = read_creation_turret(&creation, profile, index.into());
        assert_eq!((driver, gunner), (owner, unowned), "{name}");
    }
}

#[test]
fn in_place_seat_change_into_a_held_driver_seat_is_refused() {
    for (name, mut engine, index, driver, _) in seat_change_vehicles() {
        let gunner = driver + 1;
        mount(&mut engine, index, 0, 20).unwrap();
        ready_on_foot(&mut engine, gunner, 25);
        assert!(
            !mount(&mut engine, index, 1, 30).unwrap().is_empty(),
            "{name}"
        );

        // The gunner cannot take the held driver seat; nothing changes.
        assert!(
            mount(&mut engine, index, 0, 40).unwrap().is_empty(),
            "{name}"
        );
        let active = engine.active.as_ref().unwrap();
        assert_eq!(active.ground_seat.unwrap().seat, 1, "{name}");
        assert!(engine.is_ground_gunner(active), "{name}");
        assert!(engine.ground_turret(index).unwrap().has_grant(), "{name}");
        assert_eq!(engine.ground_driver_owner(index), Some(driver), "{name}");
        assert!(!drives(&mut engine, index, 20, 101., 140), "{name}");
        focus(&mut engine, driver);
        assert!(drives(&mut engine, index, 20, 101., 150), "{name}");

        // Once the driver moves to a passenger seat, the gunner can drive.
        mount(&mut engine, index, 2, 160).unwrap();
        assert_eq!(engine.ground_driver_owner(index), None, "{name}");
        // The grant waits behind the driver's own move in the gunner's queue.
        focus(&mut engine, gunner);
        assert!(
            mount(&mut engine, index, 0, 170).unwrap().is_empty(),
            "{name}"
        );
        let queued = engine.active.as_ref().unwrap().pending_shared.back();
        let wire = queued.unwrap();
        let mask = crate::replication::ObjectUpdate::decode_with_profile(wire, engine.wire_profile)
            .unwrap()
            .header
            .object_type_mask;
        assert_eq!(mask, (1 << 1) | (1 << 3), "{name}");
        assert_eq!(engine.ground_driver_owner(index), Some(gunner), "{name}");
        assert_eq!(
            engine.ground_turret_snapshot(index).unwrap().turret_owner,
            Some(u16::MAX),
            "{name}"
        );
        assert!(drives(&mut engine, index, 21, 102., 270), "{name}");
    }
}

/// The Domination APC with a 2.12 catalog's seats: gunports 2-4, passengers
/// 5-15. Player 0 stands beside it.
fn v212_apc() -> Engine<Vec<u8>> {
    let mut engine = driver_engine(8);
    opt_in(&mut engine, 8);
    engine
        .ground_vehicles
        .as_mut()
        .unwrap()
        .use_v212_apc_seats();
    ready_on_foot(&mut engine, 0, 10);
    engine
}

fn own_seat(engine: &Engine<Vec<u8>>) -> Option<u8> {
    let seat = engine.active.as_ref().unwrap().ground_seat?;
    Some(seat.seat)
}

/// The last mount request as logged: seat asked for, seat given in its place
/// and the refusal.
fn logged_mount(engine: &Engine<Vec<u8>>) -> (Value, Value, Value) {
    let record = std::str::from_utf8(&engine.writer)
        .unwrap()
        .lines()
        .rev()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|record| record["decoded"]["type"] == "mount_seat")
        .unwrap();
    let decoded = &record["decoded"];
    assert_eq!(
        decoded["transition_sent"],
        json!(record["gameplay_denial"].is_null())
    );
    (
        decoded["seat_id"].clone(),
        decoded["seat_given"].clone(),
        record["gameplay_denial"].clone(),
    )
}

#[test]
fn a_v212_gunport_request_from_the_gun_or_the_wheel_seats_a_passenger() {
    let unowned = u32::from(u16::MAX);
    let server = u32::from(crate::ground_vehicles::SERVER_OWNER);
    for gunport in 2..=4 {
        let mut engine = v212_apc();
        let profile = engine.wire_profile;
        mount(&mut engine, 8, 1, 20).unwrap();
        assert_eq!(logged_mount(&engine), (json!(1), json!(null), json!(null)));
        let frames = mount(&mut engine, 8, gunport, 30).unwrap();
        assert_eq!(
            transition_owners(&frames, profile, 8, 5),
            (None, Some(unowned))
        );
        assert_eq!(own_seat(&engine), Some(5));
        assert!(!engine.ground_turret(8).unwrap().has_grant());
        assert!(!engine.is_ground_gunner(engine.active.as_ref().unwrap()));
        assert_eq!(
            logged_mount(&engine),
            (json!(gunport), json!(5), json!(null))
        );

        // The client's next request from a passenger seat is the free wheel.
        mount(&mut engine, 8, 0, 40).unwrap();
        assert!(drives(&mut engine, 8, 20, 101., 140));
        let frames = mount(&mut engine, 8, gunport, 150).unwrap();
        assert_eq!(
            transition_owners(&frames, profile, 8, 5),
            (Some(server), None)
        );
        assert_eq!(engine.ground_driver_owner(8), None);
        assert!(!drives(&mut engine, 8, 21, 102., 250));
    }
}

#[test]
fn a_v212_gunport_request_on_foot_takes_the_first_free_passenger_seat() {
    let mut engine = v212_apc();
    assert!(!mount(&mut engine, 8, 2, 20).unwrap().is_empty());
    assert_eq!(own_seat(&engine), Some(5));
    ready_on_foot(&mut engine, 1, 25);
    assert!(!mount(&mut engine, 8, 3, 30).unwrap().is_empty());
    assert_eq!(own_seat(&engine), Some(6));

    // The checks of an ordinary mount still apply.
    ready_on_foot(&mut engine, 2, 35);
    engine
        .active
        .as_mut()
        .unwrap()
        .reservation
        .character
        .faction = 2;
    assert!(mount(&mut engine, 8, 2, 40).unwrap().is_empty());
    assert_eq!(
        logged_mount(&engine),
        (
            json!(2),
            json!(null),
            json!("passenger_vehicle_side_mismatch")
        )
    );
    assert_eq!(own_seat(&engine), None);
}

/// The client steps on from the seat it is really in and counts all passenger
/// seats as one step, so from any of them it asks for the wheel (the owning
/// squad) or the gun (anyone else), never for the same gunport again.
#[test]
fn changing_seats_on_a_v212_apc_goes_round_without_sticking() {
    for (squad, cycle) in [("owner", vec![0, 1]), ("other", vec![1])] {
        for (taken, passenger) in [(vec![], 5), (vec![5, 6], 7)] {
            let mut engine = v212_apc();
            for (player, seat) in (1..).zip(taken) {
                ready_on_foot(&mut engine, player, 15);
                mount(&mut engine, 8, seat, 16).unwrap();
            }
            if engine.active.as_ref().unwrap().reservation.player != 0 {
                focus(&mut engine, 0);
            }
            let mut now = 20;
            for round in 0..3 {
                for &seat in &cycle {
                    now += 10;
                    assert!(!mount(&mut engine, 8, seat, now).unwrap().is_empty());
                    assert_eq!(own_seat(&engine), Some(seat), "{squad} {round}");
                }
                now += 10;
                assert!(!mount(&mut engine, 8, 2, now).unwrap().is_empty());
                assert_eq!(own_seat(&engine), Some(passenger), "{squad}");
                assert_eq!(engine.ground_driver_owner(8), None);
                assert!(!engine.ground_turret(8).unwrap().has_grant());
            }
        }
    }
}

#[test]
fn a_v212_passenger_asking_for_a_gunport_stays_put() {
    let mut engine = v212_apc();
    mount(&mut engine, 8, 7, 20).unwrap();
    // Another player holds the gun, so the next seat offered is a gunport.
    ready_on_foot(&mut engine, 1, 25);
    mount(&mut engine, 8, 1, 30).unwrap();
    focus(&mut engine, 0);
    for (now, gunport) in [(40, 2), (50, 2), (60, 3), (70, 4)] {
        assert!(mount(&mut engine, 8, gunport, now).unwrap().is_empty());
        assert_eq!(own_seat(&engine), Some(7));
        // The free wheel is not handed to a player who did not ask for it.
        assert_eq!(engine.ground_driver_owner(8), None);
        assert_eq!(
            logged_mount(&engine),
            (
                json!(gunport),
                json!(null),
                json!("ground_gunport_not_served")
            )
        );
    }
    assert!(engine.ground_turret(8).unwrap().has_grant());
    // Once the gun is free the same player can take it.
    focus(&mut engine, 1);
    mount(&mut engine, 8, 6, 80).unwrap();
    focus(&mut engine, 0);
    assert!(!mount(&mut engine, 8, 1, 90).unwrap().is_empty());
    assert_eq!(own_seat(&engine), Some(1));
}

#[test]
fn a_v212_gunport_request_with_no_free_passenger_seat_keeps_the_gun() {
    let mut engine = v212_apc();
    mount(&mut engine, 8, 1, 20).unwrap();
    for (player, seat) in (1..).zip(5..=15) {
        ready_on_foot(&mut engine, player, 25);
        engine.active.as_mut().unwrap().ground_seat = Some(crate::ground_seats::PassengerSeat {
            vehicle_index: 8,
            seat,
        });
    }
    focus(&mut engine, 0);
    assert!(mount(&mut engine, 8, 2, 30).unwrap().is_empty());
    assert_eq!(own_seat(&engine), Some(1));
    assert!(engine.ground_turret(8).unwrap().has_grant());
    assert_eq!(
        logged_mount(&engine),
        (json!(2), json!(null), json!("ground_gunport_not_served"))
    );
}

pub(crate) fn port_policies(index: u16) -> BTreeMap<u16, Policy> {
    (0..4)
        .map(|block| {
            (
                index + block * 32,
                Policy {
                    local_position_xyz: [f32::from(block) + 1., 2., 3.],
                    ..synthetic_policy(PolicyKind::Apc, if block == 0 { 5 } else { 7 })
                },
            )
        })
        .collect()
}

pub(crate) fn port_engine() -> Engine<Vec<u8>> {
    let mut engine = v212_apc();
    engine.match_started = true;
    let grounds = engine.ground_vehicles.as_mut().unwrap();
    grounds.set_turret_policies(port_policies(8));
    engine
        .ground_runtime
        .as_mut()
        .unwrap()
        .configure_turrets(grounds);
    engine.active.as_mut().unwrap().ground_vehicle_batch = grounds.batch_count();
    engine
}

#[test]
fn gunport_cycle_grants_only_the_requested_mounted_gun() {
    let mut engine = port_engine();
    for (step, seat) in [0, 1, 2, 3, 4, 5, 2, 0, 4, 1].into_iter().enumerate() {
        assert!(
            !mount(&mut engine, 8, seat, 30 + step as u64 * 50)
                .unwrap()
                .is_empty()
        );
        assert_eq!(own_seat(&engine), Some(seat));
        assert_eq!(engine.ground_driver_owner(8), (seat == 0).then_some(0));
        for block in 0..4 {
            let snapshot = engine.ground_turret_snapshot(8 + 32 * block).unwrap();
            assert_eq!(
                snapshot.turret_owner,
                Some(if u16::from(seat) == block + 1 {
                    0
                } else {
                    u16::MAX
                })
            );
            if u16::from(seat) == block + 1 {
                assert_eq!(
                    snapshot.definition.unwrap().items[0],
                    Some(if seat == 1 { 5 } else { 7 })
                );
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
                    100. + f32::from(seat)
                );
            }
        }
    }
}

#[test]
fn gunport_redeploy_clears_only_the_dying_gunners_grant() {
    let mut engine = port_engine();
    mount(&mut engine, 8, 2, 20).unwrap();
    assert!(engine.ground_turret(40).unwrap().has_grant());
    let mut wire = 0x0215u16.to_be_bytes().to_vec();
    wire.extend(0x0380_0000u32.to_be_bytes());
    dispatch(&mut engine, &wire, 1100).unwrap();
    assert!(!engine.active.as_ref().unwrap().life.is_alive());
    assert_eq!(own_seat(&engine), None);
    assert!(!engine.ground_turret(40).unwrap().has_grant());
}

#[test]
fn gunport_reports_stay_with_their_grant_and_leave_together() {
    use crate::hospital_turret_wire::{Fields, Pitch, Yaw};
    let mut engine = port_engine();
    for player in 0..4u16 {
        if player != 0 {
            ready_on_foot(&mut engine, player, 30 + 100 * u64::from(player));
            engine.active.as_mut().unwrap().ground_vehicle_batch = 2;
        }
        let now = 50 + 100 * u64::from(player);
        let seat = player as u8 + 1;
        let key = 8 + 32 * player;
        assert!(!mount(&mut engine, 8, seat, now).unwrap().is_empty());
        let row = TurretUpdate {
            index: key,
            fields: Fields {
                primary: Some(primary(3)),
                yaw: Some(Yaw::new(20 + player).unwrap()),
                pitch: Some(Pitch::new(7).unwrap()),
                ..Default::default()
            },
            ..Default::default()
        };
        report(&mut engine, 20, row, None, now + 10).unwrap();
        assert_eq!(
            engine.ground_turret_snapshot(key).unwrap().fields,
            row.fields
        );
        assert_eq!(
            engine
                .ground_vehicles
                .as_ref()
                .unwrap()
                .seat_occupant_visible(8, seat),
            Some(false)
        );
    }
    assert_eq!(engine.active_ground_gunners().len(), 4);
    // Even with the same equipment version, this port cannot report for any other.
    for (i, key) in [8, 40, 72].into_iter().enumerate() {
        let row = TurretUpdate {
            index: key,
            fields: Fields {
                primary: Some(primary(3)),
                yaw: Some(Yaw::new(80).unwrap()),
                ..Default::default()
            },
            ..Default::default()
        };
        report(&mut engine, 21 + i as u32, row, None, 400 + i as u64).unwrap();
        assert_ne!(
            engine.ground_turret_snapshot(key).unwrap().fields.yaw,
            row.fields.yaw
        );
    }
    assert!(mount(&mut engine, 8, 3, 450).unwrap().is_empty());
    assert_eq!(own_seat(&engine), Some(4));
    let mut bytes = 0x0217u16.to_be_bytes().to_vec();
    for word in [0x0100_0008u32, 4, 0x0380_0003, 90] {
        bytes.extend(word.to_be_bytes());
    }
    assert!(!dispatch(&mut engine, &bytes, 480).unwrap().is_empty());
    assert_eq!(own_seat(&engine), None);
    assert_eq!(engine.active_ground_gunners().len(), 3);
    assert!(!engine.ground_turret(104).unwrap().has_grant());
    assert_eq!(
        engine.ground_turret_snapshot(8).unwrap().turret_owner,
        Some(0)
    );
}

/// A synthetic Interdiction-sized fleet. Seat actors directly to exclude admission.
fn fleet(ports: bool, players: u16, place: impl Fn(u16) -> (u16, u8)) -> Engine<Vec<u8>> {
    use crate::{
        ground_seats::PassengerSeat,
        hospital_turret_wire::{Fields, Pitch, Yaw},
        protocol_v212::{
            OptIn,
            live::{Dialect, LiveConfig},
        },
    };
    let mut engine = driver_engine(0);
    let catalog = engine.ground_vehicles.as_mut().unwrap();
    catalog.use_v212_apc_seats();
    let source = catalog.vehicle(0).unwrap().clone();
    for v in catalog.creations_mut() {
        *v = crate::ground_vehicles::Creation {
            index: v.index,
            spawn_point_index: v.index,
            spawn_point_token: v.spawn_point_token,
            ..source.clone()
        };
    }
    for i in 0..16 {
        catalog.set_spawn_type(i, 3);
    }
    catalog.set_turret_policies(
        (0..16)
            .flat_map(port_policies)
            .filter(|(key, _)| ports || *key < 32)
            .collect(),
    );
    engine.ground_runtime =
        Some(crate::acquisition_ground_runtime::Runtime::from_catalog(catalog).unwrap());
    let batches = catalog.batch_count();
    assert_eq!(batches, if ports { 2 } else { 1 });
    let mut config = LiveConfig::default()
        .with_vehicles(Some("ground,turret"), Some("3"), None)
        .unwrap();
    config.indices = config.indices.with_vehicles(
        config
            .indices
            .vehicles()
            .with_gunports(catalog.gunport_mask())
            .unwrap(),
    );
    engine.v212 = Some(Dialect::new(OptIn::from_value(Some("1")).unwrap(), config));
    for player in 0..players {
        let mut fixture = driver_engine(0);
        ready_on_foot(&mut fixture, 0, 10);
        let mut actor = fixture.active.take().unwrap();
        actor.reservation.id = format!("synthetic-reservation-{player:04}");
        actor.reservation.player = player;
        actor.ground_vehicle_batch = batches;
        let (vehicle_index, seat) = place(player);
        let seat = PassengerSeat {
            vehicle_index,
            seat,
        };
        actor.ground_seat = Some(seat);
        actor.owner_fields.state = Some(seat.character_state());
        if let Some(key) = seat.gun_key() {
            let (gun, _) = engine.ground_turret_seat_change(&actor, key, true).unwrap();
            let (gun, _) = gun
                .report(Fields {
                    primary: Some(InventoryItem {
                        ammo_count: 201,
                        ..primary(3)
                    }),
                    secondary: Some(InventoryItem {
                        gear_slot: 1,
                        ammo_count: 0,
                        ..primary(3)
                    }),
                    yaw: Some(Yaw::new(18).unwrap()),
                    pitch: Some(Pitch::new(7).unwrap()),
                    overheat_info: Some(2),
                })
                .unwrap();
            engine
                .ground_runtime
                .as_mut()
                .unwrap()
                .install_turret(key, gun);
        }
        engine.peers.insert(actor.reservation.id.clone(), actor);
    }
    engine.active = engine.peers.remove("synthetic-reservation-0000");
    engine.enable_world_ticks();
    engine
}

#[test]
fn gunport_full_fleet_snapshots_and_world_ticks() {
    use crate::protocol_v212::live_objects::{BitIn, to_v212};
    let mut engine = fleet(true, 256, |player| (player / 16, (player % 16) as u8));
    let config = engine.v212.unwrap().config();
    assert_eq!(engine.active_ground_gunners().len(), 64);
    let mut slots = BTreeSet::new();
    let start = std::time::Instant::now();
    for batch in 0..2 {
        let packet = engine
            .current_ground_batch(batch, 10 + batch as u32, 12)
            .unwrap();
        let converted = to_v212(&packet, 1, u32::MAX, &config.indices);
        assert_eq!(converted.notes, ["v212_turret_created_first"]);
        let ahead = converted.ahead.unwrap();
        eprintln!(
            "gunport fleet batch {batch} engine={} turrets={} parents={}",
            packet.len(),
            ahead.len(),
            converted.bytes.len()
        );
        assert!(ahead.len() <= 1397 && converted.bytes.len() <= 1397);
        let mut guns = BitIn::new(&ahead);
        let mut vehicles = BitIn::new(&converted.bytes);
        for bits in [&mut guns, &mut vehicles] {
            for width in [64, 64, 23] {
                bits.read(width).unwrap();
            }
        }
        for vehicle in (batch * 8) as u64..(batch * 8 + 8) as u64 {
            assert_eq!(vehicles.read(17), Ok(65536 + vehicle));
            for (field, width) in [
                1, 16, 16, 32, 8, 8, 16, 16, 16, 16, 120, 8, 16, 8, 8, 1, 49, 44, 1, 10, 1,
            ]
            .into_iter()
            .enumerate()
            {
                let present = vehicles.read(1).unwrap() == 1;
                if (6..=9).contains(&field) {
                    assert!(present);
                    let slot = vehicles.read(16).unwrap();
                    assert!(slot < 72 && slots.insert(slot));
                    assert_eq!(guns.read(17), Ok(65536 + slot));
                    assert_eq!(guns.read(2), Ok(3));
                    assert_eq!(guns.read(17), Ok(65536 + 0x105));
                    assert_eq!(guns.read(17), Ok(65536 + vehicle * 16 + field as u64 - 5));
                    assert_eq!(guns.read(12), Ok(2048 + 18));
                    assert_eq!(guns.read(11), Ok(1024 + 7));
                    assert_eq!(guns.read(9), Ok(256 + 3));
                    assert_eq!(guns.read(13), Ok(4096 + if field == 6 { 5 } else { 7 }));
                    assert_eq!(guns.read(2), Ok(0));
                    for w in [24, 24, 8] {
                        assert_eq!(guns.read(1), Ok(1));
                        guns.read(w).unwrap();
                    }
                } else if present {
                    if width > 64 {
                        vehicles.read(width - 64).unwrap();
                    }
                    vehicles.read(width.min(64)).unwrap();
                }
            }
        }
        assert_eq!(vehicles.read(1), Ok(0));
        assert_eq!(guns.read(1), Ok(0));
    }
    eprintln!("gunport fleet checked snapshot {:?}", start.elapsed());
    assert_eq!(slots.len(), 64);

    let mut micros = Vec::new();
    for tick in 1..=100 {
        let start = std::time::Instant::now();
        let result = engine.tick_world(Duration::from_millis(tick * 50), 1, format!("tick-{tick}"));
        assert!(result.ok, "{:?}", result.error);
        micros.push(start.elapsed().as_micros());
    }
    assert_eq!(engine.peers.len(), 255);
    assert_eq!(engine.active_ground_gunners().len(), 64);
    micros.sort_unstable();
    eprintln!(
        "gunport fleet 100 idle ticks us median={} p95={} max={}",
        micros[49], micros[94], micros[99]
    );
}

fn live_ports() -> Engine<Vec<u8>> {
    use crate::protocol_v212::{
        OptIn,
        live::{Dialect, LiveConfig},
    };
    let mut engine = port_engine();
    mount(&mut engine, 8, 0, 15).unwrap();
    assert_eq!(own_seat(&engine), Some(0));
    let mut config = LiveConfig::default()
        .with_vehicles(Some("ground,turret"), Some("3"), None)
        .unwrap();
    config.indices = config
        .indices
        .with_vehicles(config.indices.vehicles().with_gunports(1 << 8).unwrap());
    engine.v212 = Some(Dialect::new(OptIn::from_value(Some("1")).unwrap(), config));
    engine
}

#[test]
fn gunport_before_combat_moves_driver_to_passenger() {
    let mut engine = live_ports();
    engine.match_started = false;
    assert_eq!(own_seat(&engine), Some(0));
    mount(&mut engine, 8, 2, 30).unwrap();
    assert_eq!(logged_mount(&engine), (json!(2), json!(5), Value::Null));
    assert_eq!(own_seat(&engine), Some(5));
    assert_eq!(engine.ground_driver_owner(8), None);
    assert!(!engine.ground_turret(40).unwrap().has_grant());
    engine.match_started = true;
    mount(&mut engine, 8, 2, 40).unwrap();
    assert_eq!(own_seat(&engine), Some(2));
}

#[test]
fn gunport_and_roof_wrap_without_reusing_equipped_state() {
    let mut engine = live_ports();
    for seat in 1..=4 {
        let key = gun_key(8, seat).unwrap();
        for version in (3..=255).chain(1..=3) {
            let (gun, definition) = engine
                .ground_turret_seat_change(engine.active.as_ref().unwrap(), key, true)
                .unwrap();
            assert_eq!(definition.unwrap().version, version);
            assert!(gun.shown().primary.is_none());
            let item = |v| crate::hospital_turret_wire::Fields {
                primary: Some(primary(v)),
                ..Default::default()
            };
            assert!(
                gun.report(item(if version == 1 { 255 } else { version - 1 }))
                    .is_err()
            );
            let (gun, _) = gun.report(item(version)).unwrap();
            engine
                .ground_runtime
                .as_mut()
                .unwrap()
                .install_turret(key, gun);
        }
    }
}

#[test]
fn gunport_slow_observer_cannot_veto_mount_or_aim() {
    use crate::hospital_turret_wire::{Fields, Yaw};
    for aim in [false, true] {
        let mut engine = live_ports();
        if aim {
            mount(&mut engine, 8, 2, 20).unwrap();
        }
        let live = engine.v212.take();
        ready_on_foot(&mut engine, 1, 25);
        ready_on_foot(&mut engine, 2, 30);
        focus(&mut engine, 0);
        engine.v212 = live;
        engine.enable_world_ticks();
        let slow = engine.peers.get_mut("synthetic-reservation-0001").unwrap();
        slow.ready_for_updates = false;
        slow.queue_shared(vec![0]);
        slow.shared_queue_limit = slow.ordinary_shared_len();
        let other = "synthetic-reservation-0002";
        engine.peers.get_mut(other).unwrap().ready_for_updates = false;
        let before = engine.peers[other].pending_shared.len();
        if aim {
            let fields = Fields {
                primary: Some(primary(3)),
                yaw: Some(Yaw::new(19).unwrap()),
                ..Default::default()
            };
            report(
                &mut engine,
                20,
                TurretUpdate {
                    index: 40,
                    fields,
                    ..Default::default()
                },
                None,
                40,
            )
            .unwrap();
            assert_eq!(engine.ground_turret_snapshot(40).unwrap().fields, fields);
        } else {
            let mut bytes = 0x0228u16.to_be_bytes().to_vec();
            for word in [0x0100_0008u32, 2, 0x0380_0000] {
                bytes.extend(word.to_be_bytes());
            }
            let result = engine.handle(client_event(0, 40, &bytes), Duration::from_millis(40), 1);
            assert!(result.ok, "{:?}", result.error);
            assert_eq!(own_seat(&engine), Some(2));
        }
        assert!(engine.peers["synthetic-reservation-0001"].replication_backlogged);
        assert!(!engine.peers[other].replication_backlogged);
        assert!(engine.peers[other].pending_shared.len() > before);
    }
}

fn client_event(player: u16, tick: u32, bytes: &[u8]) -> crate::Request {
    crate::Request::Event {
        v: crate::BRIDGE_VERSION,
        request_id: format!("gun-{tick}-{player}"),
        reservation_id: format!("synthetic-reservation-{player:04}"),
        world_id: 1,
        player_id: player,
        transport: crate::Transport::Udp,
        direction: crate::Direction::ClientToServer,
        rt_type: 0x3d,
        plugin_id: Some(1),
        payload_hex: protocol::encode_hex(bytes),
    }
}

/// Hold fanout at 32 clients. Each gunner fires a round every 100 ms.
/// Include the inbound and outbound 1793 conversions, not client packet construction.
#[test]
fn gunport_firing_tick_cost() {
    use crate::{
        hospital_turret_wire::{Fields, Yaw},
        protocol_v212::live_objects::to_v212,
    };
    use std::time::Instant;
    for ports in [false, true] {
        let mut engine = fleet(ports, 32, |player| {
            (
                player % 16,
                if player < 16 {
                    1
                } else if ports {
                    2
                } else {
                    5
                },
            )
        })
        .with_per_recipient_reply_budget();
        let gunners = if ports { 32 } else { 16 };
        assert_eq!(engine.active_ground_gunners().len(), usize::from(gunners));
        engine.max_log = u64::MAX;
        engine.match_started = true;
        let map = engine.v212.unwrap().config().indices;
        let mut world = Vec::new();
        let mut total = Vec::new();
        let mut relays = 0;
        for tick in 1..=200u32 {
            let now = Duration::from_millis(u64::from(tick) * 50);
            // Measure only the busy frames, with every shot arriving together.
            if tick % 2 == 1 {
                let idle = engine.tick_world(now, 1, format!("tick-{tick}"));
                assert!(idle.ok, "{:?}", idle.error);
                continue;
            }
            let mut elapsed = Duration::ZERO;
            for player in 0..gunners {
                let key = player % 16 + 32 * (player / 16);
                let fields = Fields {
                    primary: Some(InventoryItem {
                        ammo_count: 201 - (tick / 2) as u8,
                        ..primary(3)
                    }),
                    yaw: Some(Yaw::new(tick as u16).unwrap()),
                    ..Default::default()
                };
                let row = TurretUpdate {
                    index: key,
                    fields,
                    ..Default::default()
                };
                let packet = TurretUpdate::encode_gun_rows(
                    tick + 10,
                    tick * 50,
                    &[row],
                    engine.wire_profile,
                    if ports { u16::MAX } else { 0 },
                )
                .unwrap()
                .remove(0);
                let request =
                    client_event(player, tick, &to_v212(&packet, 1, u32::MAX, &map).bytes);
                let start = Instant::now();
                let response = engine.handle(request, now, 1);
                elapsed += start.elapsed();
                assert!(response.ok, "{:?}", response.error);
                relays += response.messages.len();
                assert_eq!(
                    engine.ground_turret(key).unwrap().shown().primary,
                    fields.primary,
                    "tick {tick} player {player}"
                );
            }
            let start = Instant::now();
            let response = engine.tick_world(now, 1, format!("tick-{tick}"));
            let duration = start.elapsed();
            assert!(response.ok, "{:?}", response.error);
            relays += response.messages.len();
            world.push(duration.as_micros());
            total.push((elapsed + duration).as_micros());
        }
        assert_eq!(engine.active_ground_gunners().len(), usize::from(gunners));
        assert!(relays >= usize::from(gunners) * 100 * 31, "{relays}");
        for (label, mut samples) in [("world", world), ("events + world", total)] {
            samples.sort_unstable();
            eprintln!(
                "{gunners} gunners, {relays} messages, {label} us median={} p95={} max={}",
                samples[49], samples[94], samples[99]
            );
        }
    }
}

fn released_gun(
    frame: &crate::OutboundMessage,
    profile: crate::wire_profile::WireProfile,
    key: u16,
) -> (crate::hospital_turret_wire::Fields, Option<u32>) {
    use crate::{hospital_turret_wire::Fields, replication::BitReader};
    let bytes = protocol::decode_hex(&frame.payload_hex);
    let mut bits = BitReader::with_profile(&bytes, profile);
    bits.position = profile.header_bits();
    assert_eq!(bits.read(17), Ok(65536 + u32::from(key)));
    assert_eq!(bits.read(7), Ok(1));
    assert_eq!(bits.read(16), Ok(65535));
    let mut released = Fields::default();
    for field in 7..30 {
        if bits.read(1).unwrap() == 1 {
            assert!(released.read_present(field, &mut bits).unwrap());
        }
    }
    (
        released,
        (bits.read(1).unwrap() == 1).then(|| bits.read(16).unwrap()),
    )
}

fn next_gunner(engine: &mut Engine<Vec<u8>>, now: u64) {
    let live = engine.v212.take();
    ready_on_foot(engine, 1, now);
    engine.v212 = live;
    let actor = engine.active.as_mut().unwrap();
    actor.ground_vehicle_batch = 2;
    actor.tracking.accept_client(
        CharacterPosition {
            x: 100.,
            y: 3.,
            z: 100.,
        },
        actor.latest_owner_sequence,
        now,
    );
}

#[test]
fn v212_gun_release_finishes_the_old_row_and_late_join_before_another_player_fires() {
    use crate::{
        hospital_turret_wire::{Fields, Pitch, Yaw},
        replication::BitReader,
    };
    for (seat, key) in [(3, 72), (1, 8)] {
        let mut engine = live_ports();
        mount(&mut engine, 8, seat, 20).unwrap();
        let fields = Fields {
            primary: Some(primary(3)),
            yaw: Some(Yaw::new(60).unwrap()),
            pitch: Some(Pitch::new(9).unwrap()),
            overheat_info: Some(5),
            ..Default::default()
        };
        let row = |fields| TurretUpdate {
            index: key,
            fields,
            ..Default::default()
        };
        let count = |version, ammo_count| Fields {
            primary: Some(InventoryItem {
                ammo_count,
                ..primary(version)
            }),
            ..Default::default()
        };
        report(&mut engine, 20, row(fields), None, 30).unwrap();
        report(&mut engine, 21, row(count(3, 19)), None, 40).unwrap();
        let expected = Fields {
            primary: count(3, 19).primary,
            ..fields
        };
        let switched = mount(&mut engine, 8, 4, 50).unwrap();
        let (released, next) = released_gun(&switched[0], engine.wire_profile, key);
        assert_eq!(released, expected);
        assert_eq!(next, Some(104));

        // Old reports arrive after the move. They cannot drive an empty gun.
        report(&mut engine, 22, row(count(3, 18)), None, 60).unwrap();
        let empty = engine.ground_turret_snapshot(key).unwrap();
        assert_eq!(empty.turret_owner, Some(u16::MAX));
        assert_eq!(empty.fields, expected);
        let join = engine.current_ground_batch(1, 30, 70).unwrap();
        assert_eq!(
            read_creation_turret(&join, engine.wire_profile, key.into()).2,
            3
        );

        next_gunner(&mut engine, 80);
        mount(&mut engine, 8, seat, 90).unwrap();
        assert_eq!(own_seat(&engine), Some(seat), "{:?}", logged_mount(&engine));
        let actor = engine.active.as_ref().unwrap();
        assert!(
            engine
                .ground_turret(key)
                .unwrap()
                .primary_for(actor)
                .is_none()
        );
        report(&mut engine, 20, row(count(3, 16)), None, 100).unwrap();
        assert!(
            engine
                .ground_turret(key)
                .unwrap()
                .primary_for(engine.active.as_ref().unwrap())
                .is_none()
        );
        for (seq, actual, visible) in [(21, 16, 19), (22, 16, 19), (23, 15, 18), (24, 20, 20)] {
            report(
                &mut engine,
                seq,
                row(count(4, actual)),
                None,
                100 + u64::from(seq),
            )
            .unwrap();
            let gun = engine.ground_turret(key).unwrap();
            assert_eq!(
                gun.primary_for(engine.active.as_ref().unwrap())
                    .unwrap()
                    .1
                    .ammo_count,
                actual
            );
            assert_eq!(
                engine.ground_turret_snapshot(key).unwrap().fields.primary,
                count(4, visible).primary
            );
            let event: Value = serde_json::from_slice(
                engine
                    .writer
                    .split(|&b| b == b'\n')
                    .rev()
                    .find(|s| !s.is_empty())
                    .unwrap(),
            )
            .unwrap();
            let packet = protocol::decode_hex(event["ground_turret_packets"][0].as_str().unwrap());
            let mut bits = BitReader::with_profile(&packet, engine.wire_profile);
            bits.position = engine.wire_profile.header_bits();
            let sent = crate::ground_vehicles::decode_owner_list(&mut bits, true, true).unwrap();
            assert_eq!(sent[0].turret.primary, count(4, visible).primary);
            if seq == 23 && seat == 3 {
                // The observer saw 18. The final accepted count is 15.
                let mut exit = 0x0217u16.to_be_bytes().to_vec();
                for word in [0x0100_0008u32, 3, 0x0380_0001, 90] {
                    exit.extend(word.to_be_bytes());
                }
                let frames = dispatch(&mut engine, &exit, 140).unwrap();
                let (last, next) = released_gun(&frames[0], engine.wire_profile, key);
                assert_eq!(next, None);
                assert_eq!(
                    last,
                    Fields {
                        primary: count(4, 18).primary,
                        ..fields
                    }
                );
                assert_eq!(engine.ground_turret_snapshot(key).unwrap().fields, last);
                break;
            }
        }
    }
}

#[test]
fn v212_gun_release_on_timeout_reaches_the_driver_with_final_state() {
    let mut engine = live_ports();
    next_gunner(&mut engine, 25);
    mount(&mut engine, 8, 3, 30).unwrap();
    assert_eq!(own_seat(&engine), Some(3), "{:?}", logged_mount(&engine));
    let fields = crate::hospital_turret_wire::Fields {
        primary: Some(primary(3)),
        overheat_info: Some(7),
        ..Default::default()
    };
    report(
        &mut engine,
        20,
        TurretUpdate {
            index: 72,
            fields,
            ..Default::default()
        },
        None,
        50,
    )
    .unwrap();
    assert_eq!(engine.ground_turret_snapshot(72).unwrap().fields, fields);
    let now = crate::IDLE_TIMEOUT + Duration::from_secs(1);
    let driver = engine.peers.get_mut("synthetic-reservation-0000").unwrap();
    driver.pending_shared.clear();
    driver.last_event = now;
    engine
        .expire_world_peers_with(now, 1, &Default::default())
        .unwrap();
    let expected = TurretUpdate::encode_gun_rows(
        1,
        now.as_millis() as u32,
        &[TurretUpdate {
            index: 72,
            turret_owner: Some(u16::MAX),
            fields,
            ..Default::default()
        }],
        engine.wire_profile,
        1 << 8,
    )
    .unwrap();
    let driver = engine
        .active
        .iter()
        .chain(engine.peers.values())
        .next()
        .unwrap();
    assert!(driver.pending_shared.contains(&expected[0]));
    assert!(!engine.ground_turret(72).unwrap().has_grant());
}

#[test]
fn v212_gun_release_survives_the_vehicle_lifecycle_delta() {
    use crate::protocol_v212::live_objects::{BitIn, to_v212};
    let mut engine = live_ports();
    mount(&mut engine, 8, 3, 20).unwrap();
    let fields = crate::hospital_turret_wire::Fields {
        primary: Some(primary(3)),
        overheat_info: Some(4),
        ..Default::default()
    };
    report(
        &mut engine,
        20,
        TurretUpdate {
            index: 72,
            fields,
            ..Default::default()
        },
        None,
        30,
    )
    .unwrap();
    // An occupied gun goes critical after a lower first report.
    let actor = engine.active.as_ref().unwrap();
    let (fresh, _) = engine
        .ground_turret(72)
        .unwrap()
        .mount(actor, true)
        .unwrap();
    let (gun, visible) = fresh
        .report(crate::hospital_turret_wire::Fields {
            primary: Some(InventoryItem {
                ammo_count: 15,
                ..primary(4)
            }),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(visible.primary, Some(primary(4)));
    let ground = engine.ground_runtime.as_mut().unwrap();
    ground.install_turret(72, gun);
    let vehicle = ground.get(8).unwrap();
    let key = vehicle.key;
    let hp = vehicle.health_quarter_points;
    ground.apply_damage(key, hp - hp / 10, u32::MAX).unwrap();
    ground.update(key, 0., 50).unwrap();
    assert_eq!(ground.get(8).unwrap().state, 3);
    assert!(!ground.get(8).unwrap().gun(72).unwrap().has_grant());
    let delta = crate::ground_vehicles::encode_runtime_delta(
        engine.ground_vehicles.as_ref().unwrap(),
        ground,
        &[(8, (1 << 5) | (1 << 6))],
        20,
        50,
    )
    .unwrap();
    let done = to_v212(&delta, 1, u32::MAX, &engine.v212.unwrap().config().indices);
    assert!(done.notes.is_empty());
    let mut bits = BitIn::new(&done.bytes);
    for width in [64, 64, 23, 17, 21 + 8 + 1] {
        bits.read(width).unwrap();
    }
    for slot in [40, 48, 49, 50] {
        assert_eq!(bits.read(17), Ok(65536 + slot));
        assert_eq!(bits.read(19), Ok(0x1ffff));
        assert_eq!(bits.read(3), Ok(0));
        if slot == 49 {
            assert_eq!(bits.read(25), Ok((1 << 24) | (4 << 16) | (20 << 1)));
            assert_eq!(bits.read(10), Ok(256 + 4));
        } else {
            assert_eq!(bits.read(3), Ok(0));
        }
    }
    assert_eq!(bits.read(1), Ok(0));
}

fn wreck_armed_apc() -> (
    Engine<Vec<u8>>,
    crate::acquisition_ground_runtime::QualifiedRespawn,
) {
    use crate::acquisition_ground_runtime::{Capabilities, Destruction, QualifiedRespawn};
    let mut engine = live_ports();
    let actor = engine.active.as_ref().unwrap();
    let ground = engine.ground_runtime.as_mut().unwrap();
    for index in [8, 40, 72, 104] {
        let gun = ground.get(8).unwrap().gun(index).unwrap();
        let (gun, _) = gun.mount(actor, true).unwrap();
        let (gun, _) = gun.report(rounds(3, 200)).unwrap();
        let (gun, _) = gun.mount(actor, true).unwrap();
        let (gun, shown) = gun.report(rounds(4, 185)).unwrap();
        assert_eq!(shown, rounds(4, 200));
        ground.install_turret(index, gun);
    }
    let vehicle = ground.get(8).unwrap();
    let key = vehicle.key;
    let spawn = QualifiedRespawn {
        spawn_point_index: vehicle.source_spawn_point_index,
        spawn_point_token: vehicle.source_spawn_point_token,
        pose: vehicle.pose,
        active: true,
    };
    ground
        .configure(
            key,
            Capabilities {
                destruction: Some(Destruction {
                    damage: 0.,
                    full_radius: 0.,
                    half_radius: 0.,
                }),
                ..Default::default()
            },
        )
        .unwrap();
    ground.apply_lethal(key, u32::MAX, true).unwrap();
    ground.update(key, 0., 100).unwrap();
    (engine, spawn)
}

fn rounds(version: u8, ammo_count: u8) -> crate::hospital_turret_wire::Fields {
    crate::hospital_turret_wire::Fields {
        primary: Some(InventoryItem {
            ammo_count,
            ..primary(version)
        }),
        ..Default::default()
    }
}

#[test]
fn v212_gun_replacement_preserves_shown_counts_on_the_roof_and_ports() {
    let (mut engine, spawn) = wreck_armed_apc();
    let actor = engine.active.as_ref().unwrap();
    let ground = engine.ground_runtime.as_mut().unwrap();
    let wreck = ground.get(8).unwrap();
    for index in [8, 40, 72, 104] {
        let gun = wreck.gun(index).unwrap();
        assert!(!gun.has_grant());
        assert_eq!(gun.release_fields(), rounds(4, 200));
    }
    ground.respawn_existing(wreck.key, spawn, false).unwrap();
    for index in [8, 40, 72, 104] {
        let gun = ground.get(8).unwrap().gun(index).unwrap();
        assert_eq!(gun.definition(false).version, 4);
        let (next, def) = gun.mount(actor, true).unwrap();
        assert_eq!(def.version, 5);
        assert_eq!(next.grant_fields(), rounds(5, 200));
        assert!(next.primary_for(actor).is_none());
        let (ready, first) = next.report(rounds(5, 185)).unwrap();
        assert_eq!(first, rounds(5, 200));
        assert_eq!(ready.primary_for(actor).unwrap().1.ammo_count, 185);
        assert_eq!(ready.report(rounds(5, 184)).unwrap().1, rounds(5, 199));
        if index == 8 {
            let (bot, def) = gun.mount_bot(9, 1, true).unwrap();
            assert_eq!(def.version, 5);
            assert!(bot.shown().primary.is_none());
        }
    }
}

#[test]
fn v212_gun_late_join_during_wreck_and_after_respawn_sees_the_same_counts() {
    use crate::protocol_v212::live_objects::{BitIn, to_v212};
    let (mut engine, spawn) = wreck_armed_apc();
    for respawn in [false, true] {
        if respawn {
            let ground = engine.ground_runtime.as_mut().unwrap();
            let key = ground.get(8).unwrap().key;
            ground.respawn_existing(key, spawn, false).unwrap();
        }
        let packet = engine.current_ground_batch(1, 30, 150).unwrap();
        let converted = to_v212(&packet, 1, u32::MAX, &engine.v212.unwrap().config().indices);
        assert_eq!(converted.notes, ["v212_turret_created_first"]);
        let ahead = converted.ahead.unwrap();
        let mut guns = BitIn::new(&ahead);
        for width in [64, 64, 23] {
            guns.read(width).unwrap();
        }
        for slot in [40, 48, 49, 50] {
            assert_eq!(guns.read(17), Ok(65536 + slot));
            assert_eq!(guns.read(2), Ok(3));
            assert_eq!(guns.read(17), Ok(65536 + 0x105));
            assert_eq!(guns.read(17), Ok(65536 + 65535)); // no gunner
            assert_eq!(guns.read(2), Ok(0));
            assert_eq!(guns.read(9), Ok(256 + 4)); // inventory version
            assert_eq!(guns.read(13), Ok(4096 + if slot == 40 { 5 } else { 7 }));
            assert_eq!(guns.read(2), Ok(0));
            assert_eq!(guns.read(25), Ok((1 << 24) | (4 << 16) | (200 << 1)));
            assert_eq!(guns.read(2), Ok(0));
        }
    }
}

#[test]
fn v212_gun_lifecycle_fits_all_sixteen_apcs() {
    use crate::protocol_v212::live_objects::to_v212;
    let mut engine = fleet(true, 64, |player| (player / 4, 1 + (player % 4) as u8));
    let catalog = engine.ground_vehicles.as_mut().unwrap();
    for index in 8..16 {
        catalog.make_truck(index, true);
        catalog.set_spawn_type(index, 3);
    }
    let ground = engine.ground_runtime.as_mut().unwrap();
    for index in 0..16 {
        for block in 0..4 {
            ground.revoke_turret(index + 32 * block);
        }
    }
    let ground = engine.ground_runtime.as_ref().unwrap();
    let now = Duration::from_secs(1);
    let release = (1 << 1) | (1 << 5) | (1 << 6) | (1 << 18);
    // Include the pose as a conservative upper bound for a combined tick.
    for (mask, internal, translated) in [
        (release, 723, 686),
        (release | (1 << 25) | (1 << 26), 816, 779),
    ] {
        let changes = (0..16).map(|i| (i, mask)).collect();
        assert_eq!(
            engine.encode_ground_changes(ground, &changes, now),
            Err("replication_packet_too_long")
        );
        let packets = engine
            .encode_ground_lifecycle(ground, &changes, now)
            .unwrap();
        assert_eq!(packets.len(), 2);
        for (packet, start) in packets.iter().zip([0, 8]) {
            let half = (start..start + 8).map(|i| (i, mask)).collect();
            assert_eq!(
                *packet,
                engine
                    .encode_ground_changes(ground, &half, now)
                    .unwrap()
                    .unwrap()
            );
            let done = to_v212(packet, 1, u32::MAX, &engine.v212.unwrap().config().indices);
            assert!(done.notes.is_empty(), "{:?}", done.notes);
            assert_eq!((packet.len(), done.bytes.len()), (internal, translated));
            assert!(packet.len() <= 1397 && done.bytes.len() <= 1397);
        }
    }
}

// Synthetic 1740 bytes from the parent revision, before lifecycle batching.
#[test]
fn legacy_gun_delta_bytes() {
    let mut engine = driver_engine(8);
    opt_in(&mut engine, 8);
    ready_on_foot(&mut engine, 0, 10);
    equip_synthetic_ground_turret(&mut engine, 8);
    assert!(engine.v212.is_none());
    let packet = engine
        .ground_turret_revocation_packet(8, Duration::from_millis(40))
        .unwrap();
    let ground = engine.ground_runtime.as_mut().unwrap();
    ground.revoke_turret(8);
    let delta = engine
        .encode_ground_lifecycle(
            engine.ground_runtime.as_ref().unwrap(),
            &[(8, (1 << 5) | (1 << 6))].into(),
            Duration::from_millis(40),
        )
        .unwrap();
    assert_eq!(delta.len(), 1);
    assert_eq!(
        packet[0],
        protocol::decode_hex("0008000000010000000000000000200000028800401ffff0000000")
    );
    assert_eq!(
        delta[0],
        protocol::decode_hex("000800000002000000000000000020000002880040205ffff0000000")
    );
}

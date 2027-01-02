//! Synthetic 2.12 vehicle-family transcoding tests (emplacements, turrets,
//! ground vehicles and helos): invented indices and values only.
use super::*;
use crate::replication;
use crate::wire_profile::{WireProfile, WireProfileCatalog};

fn retail() -> WireProfile {
    WireProfileCatalog::embedded().profile(20231).unwrap()
}
/// Reads a 2.12 header and returns the reader positioned at the first list.
fn header_212(bytes: &[u8]) -> (BitIn<'_>, u32, u32) {
    let mut bits = BitIn::new(bytes);
    assert_eq!(bits.read(16).unwrap(), 0x0008);
    let sequence = bits.read(32).unwrap() as u32;
    bits.read(32).unwrap();
    bits.read(16).unwrap();
    let mask = bits.read(V212_TYPE_BITS).unwrap() as u32;
    bits.read(32).unwrap();
    (bits, sequence, mask)
}
fn vehicle_damage() -> replication::VehicleDamage {
    replication::VehicleDamage {
        last_location_and_type: 3,
        health_quarter_points: 4000,
        conditions: 4,
        last_attacker: 0x0380_0002,
        last_source_object: 0x0d80_0001,
        last_user_data: 9,
    }
}
fn emplacement(index: u16, spawn_point_index: u16) -> replication::DefensiveEmplacementCreation {
    replication::DefensiveEmplacementCreation {
        sequence: 20,
        timestamp_ms: 5,
        object_index: index,
        owner_index: 0x105,
        vehicle_type_token: 0x1234_5678,
        faction: 2,
        modifier: 1,
        state: replication::VehicleState::Operational,
        turret_owners: [u16::MAX, u16::MAX],
        damage: vehicle_damage(),
        team: 1,
        spawn_point_index,
    }
}

#[test]
fn switched_on_emplacements_go_out_with_sixteen_fields() {
    let profile = retail();
    let v1 = replication::DefensiveEmplacementCreation::encode_list_with_profile(
        20,
        5,
        &[emplacement(4, 9)],
        profile,
    )
    .unwrap();
    let map = IndexMap::default()
        .with_vehicles(
            super::super::live_vehicles::Vehicles::parse(Some("emplacement"), None).unwrap(),
        )
        .with(IndexKind::Emplacement, "4=11, 1=12")
        .unwrap();
    let done = to_v212(&v1, 1, u32::MAX, &map);
    // The two empty v1.0 turret owners need no 2.12 field.
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    let (mut b, sequence, mask) = header_212(&done.bytes);
    assert_eq!((sequence, mask), (20, 1 << 14));
    assert_eq!(b.read(1).unwrap(), 1);
    assert_eq!(b.read(16).unwrap(), 11, "the mapped index");
    assert_eq!(b.read(1 + 1).unwrap(), 0b11, "active");
    assert_eq!(b.read(1).unwrap(), 1);
    assert_eq!(b.read(16).unwrap(), 0x105, "owner");
    let mut b2 = b;
    assert_eq!(b2.read(1).unwrap(), 0, "update rate");
    assert_eq!(b2.read(1).unwrap(), 1);
    assert_eq!(b2.read(32).unwrap(), 0x1234_5678);
    assert_eq!(b2.read(1).unwrap(), 1);
    assert_eq!(b2.read(8).unwrap(), 1 << 2 | 2);
    assert_eq!(b2.read(1).unwrap(), 1);
    assert_eq!(b2.read(8).unwrap(), 2);
    for turret in 0..4 {
        assert_eq!(b2.read(1).unwrap(), 0, "turret_{turret}");
    }
    assert_eq!(b2.read(1).unwrap(), 1);
    assert_eq!(b2.read(8).unwrap(), 3);
    assert_eq!(b2.read(16).unwrap(), 4000 | 4 << 12);
    assert_eq!(b2.read(32).unwrap(), 0x0380_0002);
    // The damage source is an emplacement: its type and index both move.
    assert_eq!(b2.read(32).unwrap(), 0x0e80_000c);
    assert_eq!(b2.read(32).unwrap(), 9);
    assert_eq!(b2.read(1).unwrap(), 1);
    assert_eq!(b2.read(8).unwrap(), 1, "team");
    assert_eq!(b2.read(1).unwrap(), 1);
    assert_eq!(b2.read(16).unwrap(), 9, "spawn point");
    for _ in 13..16 {
        assert_eq!(b2.read(1).unwrap(), 0);
    }
    assert_eq!(b2.read(1).unwrap(), 0);
    assert!(b2.remaining() < 8);

    // Off by default: the same list is dropped.
    let done = to_v212(&v1, 1, u32::MAX, &IndexMap::default());
    assert_eq!(done.notes, ["v212_vehicle_dropped"]);
    // A client update naming an emplacement is refused even when switched on.
    let mut b = BitOut::new();
    b.write(0x0008, 16).unwrap();
    b.write(1, 32).unwrap();
    b.write(0, 32 + 16).unwrap();
    b.write(1 << 14, V212_TYPE_BITS).unwrap();
    b.write(0, 32).unwrap();
    b.write(1, 1).unwrap();
    b.write(11, 16).unwrap();
    b.write(0, 16).unwrap();
    assert_eq!(
        to_v1(&b.finish(), 1, &map).unwrap_err(),
        "v212_vehicle_schema_changed"
    );
}

fn skip(bits: &mut BitIn<'_>, mut width: usize) {
    while width > 0 {
        let n = width.min(32);
        bits.read(n).unwrap();
        width -= n;
    }
}
fn vehicles(list: &str, slots: Option<&str>) -> IndexMap {
    IndexMap::default()
        .with_vehicles(super::super::live_vehicles::Vehicles::parse(Some(list), slots).unwrap())
        .with(IndexKind::Emplacement, "4=11")
        .unwrap()
}
fn hospital_aim(index: u16) -> Vec<u8> {
    crate::hospital_turret_wire::encode_updates(
        21,
        5,
        &[crate::hospital_turret_wire::ServerUpdate {
            index,
            definition: Some(crate::hospital_turret_wire::InventoryDefinition {
                version: 2,
                items: [Some(1107), Some(1108), None],
            }),
            fields: crate::hospital_turret_wire::Fields {
                yaw: Some(crate::hospital_turret_wire::Yaw::new(0x401).unwrap()),
                pitch: Some(crate::hospital_turret_wire::Pitch::new(0x21).unwrap()),
                primary: None,
                secondary: None,
                overheat_info: Some(7),
            },
        }],
        retail(),
    )
    .unwrap()
    .remove(0)
}

#[test]
fn a_created_emplacement_creates_its_first_turret() {
    let v1 = replication::DefensiveEmplacementCreation::encode_list_with_profile(
        20,
        5,
        &[emplacement(4, 9)],
        retail(),
    )
    .unwrap();
    // In one update (`MAG_GAMEPLAY_V212_TURRET_CREATE_FIRST=0`).
    let map = vehicles("emplacement,turret", None);
    let map = map.with_vehicles(map.vehicles().with_turret_create_first(Some("0")).unwrap());
    let done = to_v212(&v1, 1, u32::MAX, &map);
    assert!(done.ahead.is_none());
    // The unused second block's empty owner is consumed with it.
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    let (mut b, _, mask) = header_212(&done.bytes);
    assert_eq!(mask, 1 << 14 | 1 << 21);
    assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 11);
    // active, owner, (no update rate), token, faction/modifier, state.
    skip(&mut b, 1 + 1 + 1 + 16 + 1 + 1 + 32 + 1 + 8 + 1 + 8);
    assert_eq!(b.read(1).unwrap(), 1, "turret_0");
    assert_eq!(b.read(16).unwrap(), 8, "emplacement 4, block 0");
    assert_eq!(b.read(3).unwrap(), 0, "turret_1..3");
    skip(&mut b, 1 + 120 + 1 + 8 + 1 + 16 + 3);
    assert_eq!(b.read(1).unwrap(), 0, "end of emplacements");
    // Turret slot 8: active, owned by the server, no gunner.
    assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 8);
    assert_eq!(b.read(2).unwrap(), 0b11, "active");
    assert_eq!(
        b.read(1 + 16).unwrap(),
        1 << 16 | 0x105,
        "owner: the server"
    );
    assert_eq!(
        b.read(1 + 16).unwrap(),
        1 << 16 | 0xffff,
        "turret_owner: no gunner"
    );
    assert_eq!(b.read(6).unwrap(), 0);
    assert_eq!(b.read(1).unwrap(), 0, "end of turrets");
    assert!(b.remaining() < 8);

    // Emplacements alone leave the turret blocks out: an aiming turret's
    // fields have nowhere to go.
    let done = to_v212(&v1, 1, u32::MAX, &vehicles("emplacement", None));
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    let (_, _, mask) = header_212(&done.bytes);
    assert_eq!(mask, 1 << 14);
    let done = to_v212(
        &hospital_aim(4),
        1,
        u32::MAX,
        &vehicles("emplacement", None),
    );
    assert_eq!(done.notes, ["v212_field_without_212_slot"]);
}

/// By default (`MAG_GAMEPLAY_V212_TURRET_CREATE_FIRST` unset or `1`), a created emplacement's
/// Turret goes out first in an update of its own, so it exists when the
/// emplacement's `turret_0` names it; the emplacement follows without a
/// Turret list.
#[test]
fn a_created_turret_can_go_out_ahead_of_its_emplacement() {
    use super::super::live::{Dialect, LiveConfig};
    let v1 = replication::DefensiveEmplacementCreation::encode_list_with_profile(
        20,
        5,
        &[emplacement(4, 9)],
        retail(),
    )
    .unwrap();
    // The default with `turret`; `1` asks for it explicitly.
    let map = vehicles("emplacement,turret", None);
    assert!(map.vehicles().turret_create_first());
    let explicit = map.with_vehicles(map.vehicles().with_turret_create_first(Some("1")).unwrap());
    assert_eq!(
        to_v212(&v1, 1, u32::MAX, &explicit).ahead,
        to_v212(&v1, 1, u32::MAX, &map).ahead
    );
    let done = to_v212(&v1, 1, u32::MAX, &map);
    assert_eq!(done.notes, ["v212_turret_created_first"]);
    let ahead = done.ahead.as_deref().expect("the Turret update");
    let (mut b, sequence, mask) = header_212(ahead);
    assert_eq!((sequence, mask), (20, 1 << 21));
    assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 8);
    assert_eq!(b.read(2).unwrap(), 0b11, "active");
    assert_eq!(
        b.read(1 + 16).unwrap(),
        1 << 16 | 0x105,
        "owner: the server"
    );
    assert_eq!(
        b.read(1 + 16).unwrap(),
        1 << 16 | 0xffff,
        "turret_owner: no gunner"
    );
    assert_eq!(b.read(6).unwrap(), 0);
    assert_eq!(b.read(1).unwrap(), 0, "end of turrets");
    assert!(b.remaining() < 8);

    let (mut b, sequence, mask) = header_212(&done.bytes);
    assert_eq!((sequence, mask), (20, 1 << 14), "no Turret list");
    assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 11);
    skip(&mut b, 1 + 1 + 1 + 16 + 1 + 1 + 32 + 1 + 8 + 1 + 8);
    assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 8, "turret_0");

    // The Turret update is the first of two, each numbered by the caller.
    let opt_in = super::super::OptIn::from_value(Some("1")).unwrap();
    let config = LiveConfig::default()
        .with_vehicles(Some("emplacement,turret"), None, Some("4=11"))
        .unwrap()
        .with_turret_create_first(None)
        .unwrap();
    let out = Dialect::new(opt_in, config).outbound(&v1);
    assert_eq!(out.messages, [ahead.to_vec(), done.bytes.clone()]);
    // `0` restores the single update.
    let config = config.with_turret_create_first(Some("0")).unwrap();
    assert_eq!(Dialect::new(opt_in, config).outbound(&v1).messages.len(), 1);
    assert!(
        LiveConfig::default()
            .with_turret_create_first(Some("yes"))
            .is_err()
    );
}

/// A destroyed emplacement goes out with 2.12 state (f5) 4 and the whole
/// five-member DamageModel (f10, 120 bits): u8 location/type, u16 health and
/// condition bits, u32 attacker, u32 source object (a renumbered handle), u32
/// user data.
#[test]
fn a_destroyed_emplacement_carries_state_and_the_whole_damage_model() {
    let mut row = emplacement(4, 9);
    row.state = replication::VehicleState::Destroyed;
    row.damage = replication::VehicleDamage {
        last_location_and_type: 0x5a,
        health_quarter_points: 0,
        conditions: 0b1111,
        last_attacker: 0x0380_0001,
        last_source_object: 0x0d80_0004,
        last_user_data: 0x0102_0304,
    };
    let v1 = replication::DefensiveEmplacementCreation::encode_list_with_profile(
        20,
        5,
        &[row],
        retail(),
    )
    .unwrap();
    let done = to_v212(&v1, 1, u32::MAX, &vehicles("emplacement", None));
    let (mut b, _, mask) = header_212(&done.bytes);
    assert_eq!(mask, 1 << 14);
    assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 11);
    // active, owner, (no update rate), token, faction/modifier.
    skip(&mut b, 1 + 1 + 1 + 16 + 1 + 1 + 32 + 1 + 8);
    assert_eq!(b.read(1 + 8).unwrap(), 1 << 8 | 4, "state: destroyed");
    assert_eq!(b.read(4).unwrap(), 0, "no turret_N");
    assert_eq!(b.read(1).unwrap(), 1, "damage model");
    assert_eq!(b.read(8).unwrap(), 0x5a);
    assert_eq!(b.read(16).unwrap(), 0b1111 << 12, "health 0, conditions");
    assert_eq!(b.read(32).unwrap(), 0x0380_0001);
    assert_eq!(
        b.read(32).unwrap(),
        0x0e80_000b,
        "source object: the 2.12 emplacement handle (type 14, mapped index 11)"
    );
    assert_eq!(b.read(32).unwrap(), 0x0102_0304);
}

#[test]
fn turret_aim_and_inventory_go_to_the_turret_object() {
    let v1 = hospital_aim(4);
    let done = to_v212(&v1, 1, u32::MAX, &vehicles("emplacement,turret", Some("2")));
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    let (mut b, _, mask) = header_212(&done.bytes);
    assert_eq!(mask, 1 << 14 | 1 << 21);
    assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 11);
    // Only the overheat byte (13) stays on the emplacement.
    assert_eq!(b.read(13).unwrap(), 0);
    assert_eq!(b.read(1 + 8).unwrap(), 1 << 8 | 7);
    assert_eq!(b.read(2 + 1).unwrap(), 0);
    assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 8);
    assert_eq!(b.read(3).unwrap(), 0, "active, owner, turret_owner");
    assert_eq!(b.read(1 + 11).unwrap(), 1 << 11 | 0x401, "yaw");
    assert_eq!(b.read(1 + 10).unwrap(), 1 << 10 | 0x21, "pitch");
    assert_eq!(b.read(1 + 8).unwrap(), 1 << 8 | 2, "inventory version");
    assert_eq!(b.read(13).unwrap(), 1 << 12 | 1107);
    assert_eq!(b.read(13).unwrap(), 1 << 12 | 1108);
    assert_eq!(b.read(2).unwrap(), 0, "f6, f7");
    // The overheat byte also goes to the Turret's u8.
    assert_eq!(b.read(1 + 8).unwrap(), 1 << 8 | 7, "f8");
    assert_eq!(b.read(1).unwrap(), 0);
    assert!(b.remaining() < 8);

    // One client slot: the second item has nowhere to go.
    let done = to_v212(&v1, 1, u32::MAX, &vehicles("emplacement,turret", Some("1")));
    assert_eq!(done.notes, ["v212_turret_item_dropped"]);
    // No slot count: no inventory field.
    let done = to_v212(&v1, 1, u32::MAX, &vehicles("emplacement,turret", None));
    assert_eq!(done.notes, ["v212_turret_inventory_dropped"]);
    // The turret field filter applies to the Turret list.
    let fields = FieldFilter::parse("21:3", |name| match name {
        "21" => Ok(1 << 21),
        _ => Err("bad"),
    })
    .unwrap();
    let done = to_v212_with(
        &v1,
        1,
        u32::MAX,
        &vehicles("emplacement,turret", Some("2")),
        &fields,
    );
    assert_eq!(done.notes, ["v212_field_filtered"]);
}

#[test]
fn a_gunner_report_reaches_the_engine_before_its_projectiles() {
    let mut b = BitOut::new();
    b.write(0x0008, 16).unwrap();
    b.write(77, 32).unwrap();
    b.write(0, 32 + 16).unwrap();
    b.write(1 << 3 | 1 << 17 | 1 << 21, V212_TYPE_BITS).unwrap();
    b.write(500, 32).unwrap();
    // Character #5: nothing changed.
    b.write(1, 1).unwrap();
    b.write(5, 16).unwrap();
    b.write(0, 23).unwrap();
    b.write(0, 1).unwrap();
    // Projectile #2: the u8 (3).
    b.write(1, 1).unwrap();
    b.write(2, 16).unwrap();
    b.write(0b0001, 4).unwrap();
    b.write(9, 8).unwrap();
    b.write(0, 4).unwrap();
    b.write(0, 1).unwrap();
    // Turret slot 8 (emplacement 4, block 0): owner (stripped), yaw, pitch.
    b.write(1, 1).unwrap();
    b.write(8, 16).unwrap();
    b.write(0, 1).unwrap();
    b.write(1, 1).unwrap();
    b.write(5, 16).unwrap();
    b.write(0, 1).unwrap();
    b.write(1, 1).unwrap();
    b.write(0x402, 11).unwrap();
    b.write(1, 1).unwrap();
    b.write(0x22, 10).unwrap();
    b.write(0, 4).unwrap();
    b.write(0, 1).unwrap();
    let v212 = b.finish();
    let map = vehicles("emplacement,turret", None);
    let done = to_v1(&v212, 1, &map).unwrap();
    assert_eq!(done.notes, ["v212_turret_server_field_stripped"]);
    let update = replication::ObjectUpdate::decode_with_profile(&done.bytes, retail()).unwrap();
    assert_eq!(update.header.object_type_mask, 1 << 3 | 1 << 13 | 1 << 16);
    let mut bits = replication::BitReader::with_profile(update.wire, retail());
    bits.position = retail().header_bits();
    // Character list.
    assert_eq!(bits.read(1 + 16).unwrap(), 1 << 16 | 5);
    assert_eq!(bits.read(22).unwrap(), 0);
    assert_eq!(bits.read(1).unwrap(), 0);
    // The emplacement list, as the engine's hospital owner decoder reads it.
    let rows = crate::hospital_turret_wire::decode_objects(&mut bits).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].index, 4);
    assert_eq!(rows[0].fields.yaw.map(|y| y.packed()), Some(0x402));
    assert_eq!(rows[0].fields.pitch.map(|p| p.packed()), Some(0x22));
    // Then the projectile list.
    assert_eq!(bits.read(1 + 16).unwrap(), 1 << 16 | 2);
    assert_eq!(bits.read(4).unwrap(), 1);
    assert_eq!(bits.read(8).unwrap(), 9);

    // Off: a client Turret list is refused, as before.
    assert_eq!(
        to_v1(&v212, 1, &vehicles("emplacement", None)).unwrap_err(),
        "v212_object_type_new"
    );
    // A slot outside the fixed emplacement range has no v1.0 turret.
    let mut b = BitOut::new();
    b.write(0x0008, 16).unwrap();
    b.write(78, 32).unwrap();
    b.write(0, 32 + 16).unwrap();
    b.write(1 << 21, V212_TYPE_BITS).unwrap();
    b.write(500, 32).unwrap();
    b.write(1, 1).unwrap();
    b.write(72, 16).unwrap();
    assert_eq!(
        to_v1(&b.finish(), 1, &map).unwrap_err(),
        "v212_turret_slot_without_v1"
    );
}

#[test]
fn switched_on_ground_vehicles_carry_the_driver_and_gunner() {
    let relay = crate::ground_vehicles::OwnerDynamics {
        index: 3,
        position: Some(replication::CharacterPosition {
            x: 100.,
            y: -3.,
            z: 50.,
        }),
        rotation_xyzw: None,
        brake: Some(true),
        throttle: Some(-0.75),
        smoke_screen: None,
    }
    .encode_relay(retail(), 5)
    .unwrap();
    let done = to_v212(&relay, 1, u32::MAX, &vehicles("ground", None));
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    let (mut b, _, mask) = header_212(&done.bytes);
    assert_eq!(mask, 1 << 1);
    assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 3);
    assert_eq!(b.read(16).unwrap(), 0, "shared fields");
    assert_eq!(b.read(1).unwrap(), 1, "position");
    skip(&mut b, 49);
    assert_eq!(b.read(1).unwrap(), 0, "rotation");
    assert_eq!(b.read(2).unwrap(), 0b11, "brake");
    assert_eq!(b.read(1 + 10).unwrap(), 1 << 10 | 1 << 9 | 192, "throttle");
    assert_eq!(b.read(2).unwrap(), 0, "smoke, end");
    assert!(b.remaining() < 8);

    // A gunner row: the driver stays on the vehicle, the gunner and aim go to
    // the vehicle's Turret slot (32 + 3).
    let row = crate::ground_vehicles::TurretUpdate {
        index: 3,
        driver_owner: Some(7),
        turret_owner: Some(9),
        definition: None,
        fields: crate::hospital_turret_wire::Fields {
            yaw: Some(crate::hospital_turret_wire::Yaw::new(5).unwrap()),
            ..Default::default()
        },
    };
    let v1 = crate::ground_vehicles::TurretUpdate::encode_rows(30, 5, &[row], retail())
        .unwrap()
        .remove(0);
    let done = to_v212(&v1, 1, u32::MAX, &vehicles("ground,turret", None));
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    let (mut b, _, mask) = header_212(&done.bytes);
    assert_eq!(mask, 1 << 1 | 1 << 21);
    assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 3);
    assert_eq!(b.read(1).unwrap(), 0);
    assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 7, "driver");
    assert_eq!(b.read(19).unwrap(), 0);
    assert_eq!(b.read(1).unwrap(), 0, "end of ground vehicles");
    assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 35);
    assert_eq!(b.read(2).unwrap(), 0, "active, owner");
    assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 9, "gunner: turret_owner");
    assert_eq!(b.read(1 + 11).unwrap(), 1 << 11 | 5, "yaw");
    assert_eq!(b.read(5 + 1).unwrap(), 0);
    assert!(b.remaining() < 8);
    // Ground off: dropped as before.
    let done = to_v212(&v1, 1, u32::MAX, &vehicles("turret", None));
    assert_eq!(done.notes, ["v212_vehicle_dropped"]);
}

#[test]
fn switched_on_helos_have_eighteen_fields() {
    let v1 = crate::domination_helo::HeloCreation {
        base: emplacement(1, 5),
        flight_state: crate::domination_helo::FlightState::Inbound,
        path_elapsed: 17,
    }
    .encode(retail())
    .unwrap();
    let done = to_v212(&v1, 1, u32::MAX, &vehicles("helo,turret", None));
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    let (mut b, _, mask) = header_212(&done.bytes);
    assert_eq!(mask, 1 << 2, "a helo has no turret slot");
    assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 1);
    skip(&mut b, 2 + 17 + 1 + 33 + 9 + 9 + 4 + 121 + 9 + 17 + 3);
    assert_eq!(b.read(1 + 8).unwrap(), 1 << 8 | 17, "path time");
    assert_eq!(b.read(1 + 8).unwrap(), 1 << 8 | 2, "flight state");
    assert_eq!(b.read(1).unwrap(), 0);
    assert!(b.remaining() < 8);
}

#[test]
fn driver_and_gunner_reports_reach_the_engine_as_one_ground_row() {
    let mut b = BitOut::new();
    b.write(0x0008, 16).unwrap();
    b.write(90, 32).unwrap();
    b.write(0, 32 + 16).unwrap();
    b.write(1 << 1 | 1 << 3 | 1 << 21, V212_TYPE_BITS).unwrap();
    b.write(500, 32).unwrap();
    // Ground #3: a damage field (server-owned) and the throttle.
    b.write(1, 1).unwrap();
    b.write(3, 16).unwrap();
    for field in 0..21 {
        match field {
            10 => {
                b.write(1, 1).unwrap();
                b.write(0, 32).unwrap();
                b.write(0, 32).unwrap();
                b.write(0, 32).unwrap();
                b.write(0, 24).unwrap();
            }
            19 => {
                b.write(1, 1).unwrap();
                b.write(0x40, 10).unwrap();
            }
            _ => b.write(0, 1).unwrap(),
        }
    }
    b.write(0, 1).unwrap();
    // Character #5: nothing changed.
    b.write(1, 1).unwrap();
    b.write(5, 16).unwrap();
    b.write(0, 23).unwrap();
    b.write(0, 1).unwrap();
    // Turret 35 (ground 3, block 0): pitch.
    b.write(1, 1).unwrap();
    b.write(35, 16).unwrap();
    b.write(0, 4).unwrap();
    b.write(1, 1).unwrap();
    b.write(0x11, 10).unwrap();
    b.write(0, 4).unwrap();
    b.write(0, 1).unwrap();
    let done = to_v1(&b.finish(), 1, &vehicles("ground,turret", None)).unwrap();
    assert_eq!(done.notes, ["v212_vehicle_server_field_stripped"]);
    let update = replication::ObjectUpdate::decode_with_profile(&done.bytes, retail()).unwrap();
    assert_eq!(update.header.object_type_mask, 1 << 1 | 1 << 3);
    let mut bits = replication::BitReader::with_profile(update.wire, retail());
    bits.position = retail().header_bits();
    // The engine's own ground owner decoder reads the merged row.
    let rows = crate::ground_vehicles::decode_owner_updates(&mut bits).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].dynamics.index, 3);
    assert_eq!(rows[0].dynamics.throttle, Some(0.25));
    assert_eq!(rows[0].turret.pitch.map(|p| p.packed()), Some(0x11));
    assert_eq!(
        bits.read(1 + 16).unwrap(),
        1 << 16 | 5,
        "then the Character"
    );
}

#[test]
fn one_emplacement_can_be_sent_alone_at_a_chosen_index() {
    let v1 = replication::DefensiveEmplacementCreation::encode_list_with_profile(
        20,
        5,
        &[emplacement(0, 3), emplacement(4, 9)],
        retail(),
    )
    .unwrap();
    let only = |value: &str| -> IndexMap {
        IndexMap::default().with_vehicles(
            super::super::live_vehicles::Vehicles::parse(Some("emplacement"), None)
                .unwrap()
                .with_emplacement_only(Some(value))
                .unwrap(),
        )
    };
    for k in [2u64, 7] {
        let done = to_v212(&v1, 1, u32::MAX, &only(&format!("4:{k}")));
        assert_eq!(done.notes, ["v212_emplacement_filtered"]);
        let (mut b, _, mask) = header_212(&done.bytes);
        assert_eq!(mask, 1 << 14);
        assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | k);
        // Its spawn point (12) goes with it.
        skip(&mut b, 2 + 17 + 1 + 33 + 9 + 9 + 4 + 121 + 9);
        assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 9);
        assert_eq!(b.read(3 + 1).unwrap(), 0);
        assert!(b.remaining() < 8);
    }
    assert!(
        super::super::live_vehicles::Vehicles::NONE
            .with_emplacement_only(Some("4:16"))
            .is_err()
    );
}

/// A character seated in a hospital names the emplacement in its state's
/// user data: the 2.12 client needs the 2.12 type (14) and index.
#[test]
fn a_seated_character_names_the_212_emplacement() {
    let v1 = replication::AlphaSeatTransition {
        sequence: 40,
        timestamp_ms: 5,
        action: replication::AlphaSeatAction::Mount {
            seat: 12,
            client_index: 7,
        },
    }
    .encode_for_bunker_with_profile(4, 7, None, retail())
    .unwrap();
    let map = IndexMap::default()
        .with(IndexKind::Emplacement, "4=11")
        .unwrap();
    let done = to_v212(&v1, 1, u32::MAX, &map);
    assert_eq!(done.notes, ["v212_vehicle_dropped"]);
    let (mut b, _, mask) = header_212(&done.bytes);
    assert_eq!(mask, 1 << 3);
    assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 7);
    assert_eq!(b.read(4).unwrap(), 0);
    assert_eq!(b.read(1).unwrap(), 1, "state");
    // Seated (14), emplacement type 14, 2.12 index 11, seat 12.
    assert_eq!(b.read(32).unwrap(), 0x0e0e_0b0c);

    // The client's own seated state goes back to the engine's numbering.
    let mut out = BitOut::new();
    out.write(0x0008, 16).unwrap();
    out.write(41, 32).unwrap();
    out.write(0, 32 + 16).unwrap();
    out.write(1 << 3, V212_TYPE_BITS).unwrap();
    out.write(500, 32).unwrap();
    out.write(1, 1).unwrap();
    out.write(7, 16).unwrap();
    out.write(0, 4).unwrap();
    out.write(1, 1).unwrap();
    out.write(0x0e0e_0b0c, 32).unwrap();
    out.write(0, 18).unwrap();
    out.write(0, 1).unwrap();
    let back = to_v1(&out.finish(), 1, &map).unwrap();
    let mut b = BitIn::new(&back.bytes);
    skip(&mut b, 16 + 32 + 32 + 16 + V1_TYPE_BITS + 32 + 1 + 16 + 4);
    assert_eq!(b.read(1).unwrap(), 1);
    assert_eq!(b.read(32).unwrap(), 0x0e0d_040c);

    // Other states keep their user data.
    let standing = replication::AlphaSeatTransition {
        sequence: 42,
        timestamp_ms: 5,
        action: replication::AlphaSeatAction::Exit {
            yaw: 3,
            position: replication::CharacterPosition {
                x: 10.,
                y: 2.,
                z: 10.,
            },
        },
    }
    .encode_for_bunker_with_profile(4, 7, None, retail())
    .unwrap();
    let done = to_v212(&standing, 1, u32::MAX, &map);
    let (mut b, _, _) = header_212(&done.bytes);
    b.read(1 + 16 + 4 + 1).unwrap();
    assert_eq!(b.read(32).unwrap(), 0x0100_0000);
}

/// Test aid: a seating update can be followed by a 2.12 MountSeat.
#[test]
fn a_seating_update_can_be_followed_by_a_mount_seat() {
    use super::super::live::{Dialect, LiveConfig};
    let v1 = replication::AlphaSeatTransition {
        sequence: 40,
        timestamp_ms: 5,
        action: replication::AlphaSeatAction::Mount {
            seat: 12,
            client_index: 7,
        },
    }
    .encode_for_bunker_with_profile(4, 7, None, retail())
    .unwrap();
    let opt_in = super::super::OptIn::from_value(Some("1")).unwrap();
    let mut config = LiveConfig::default()
        .with_vehicles(None, None, Some("4=11"))
        .unwrap();
    let off = Dialect::new(opt_in, config).outbound(&v1);
    assert!(off.messages.iter().all(|m| m[..2] == [0x00, 0x08]));
    config = config.with_seat_mount_messages(Some("1")).unwrap();
    let on = Dialect::new(opt_in, config).outbound(&v1);
    let mount = on.messages.last().unwrap();
    assert_eq!(
        mount,
        &[
            0x02, 0x28, 0x0e, 0x80, 0x00, 0x0b, 0, 0, 0, 12, 0x03, 0x80, 0x00, 0x07
        ]
    );
    // `flagless` names the vehicle as the client's own MountSeat does.
    config = config.with_seat_mount_messages(Some("flagless")).unwrap();
    let flagless = Dialect::new(opt_in, config).outbound(&v1);
    assert_eq!(
        flagless.messages.last().unwrap(),
        &[
            0x02, 0x28, 0x0e, 0x00, 0x00, 0x0b, 0, 0, 0, 12, 0x03, 0x80, 0x00, 0x07
        ]
    );
    assert!(
        LiveConfig::default()
            .with_seat_mount_messages(Some("2"))
            .is_err()
    );
}

/// The seat messages name their vehicle as `type << 24 | index` without the
/// handle flag; an emplacement's must reach the engine as type 13.
#[test]
fn seat_messages_name_the_engine_emplacement() {
    use super::super::live::{Dialect, Inbound, LiveConfig};
    let opt_in = super::super::OptIn::from_value(Some("1")).unwrap();
    let config = LiveConfig::default()
        .with_vehicles(None, None, Some("4=11"))
        .unwrap();
    let dialect = Dialect::new(opt_in, config);
    let message = |id: [u8; 2], vehicle: u32, seat: u32, tail: &[u8]| {
        let mut out = id.to_vec();
        out.extend(vehicle.to_be_bytes());
        out.extend(seat.to_be_bytes());
        out.extend(0x0380_0001u32.to_be_bytes());
        out.extend(tail);
        out
    };
    // DisMountSeat 0229 from the hospital at 2.12 index 11, seat 12.
    assert_eq!(
        dialect.inbound(&message([0x02, 0x29], 0x0e00_000b, 12, &[0, 0, 0, 0xcf])),
        Ok(Inbound::Forward(message(
            [0x02, 0x17],
            0x0d00_0004,
            12,
            &[0, 0, 0, 0xcf]
        )))
    );
    // MountSeat 0228 (a seat change to the gunner seat).
    assert_eq!(
        dialect.inbound(&message([0x02, 0x28], 0x0e00_000b, 0, &[])),
        Ok(Inbound::Forward(message([0x02, 0x16], 0x0d00_0004, 0, &[])))
    );
    // Ground vehicles keep their number; flagged handles convert as before.
    assert_eq!(
        dialect.inbound(&message([0x02, 0x28], 0x0100_0003, 2, &[])),
        Ok(Inbound::Forward(message([0x02, 0x16], 0x0100_0003, 2, &[])))
    );
    assert_eq!(
        dialect.inbound(&message([0x02, 0x28], 0x0e80_000b, 2, &[])),
        Ok(Inbound::Forward(message([0x02, 0x16], 0x0d80_0004, 2, &[])))
    );
}

/// 2.12 APCs seat passengers in 5..=15 (behind the driver, the turret and
/// three gunports) at whatever ground slot the census names (below the
/// client's 32). Seat bytes and ground indices pass unchanged both ways: the
/// transcoder holds no v1.0 seat count or APC slot.
#[test]
fn v212_apc_seats_and_census_slots_pass_unchanged() {
    use super::super::live::{Dialect, Inbound, LiveConfig};
    let opt_in = super::super::OptIn::from_value(Some("1")).unwrap();
    let dialect = Dialect::new(opt_in, LiveConfig::default());
    let message = |id: [u8; 2], vehicle: u32, seat: u32| {
        let mut out = id.to_vec();
        out.extend(vehicle.to_be_bytes());
        out.extend(seat.to_be_bytes());
        out.extend(0x0380_0001u32.to_be_bytes());
        out
    };
    for (slot, seat) in [(20u32, 15u32), (31, 5), (9, 11)] {
        assert_eq!(
            dialect.inbound(&message([0x02, 0x28], 0x0100_0000 | slot, seat)),
            Ok(Inbound::Forward(message(
                [0x02, 0x16],
                0x0100_0000 | slot,
                seat
            )))
        );
        // A seated character's state names ground type 1, the slot and seat.
        let state = 0x0e01_0000 | slot << 8 | seat;
        let mut out = BitOut::new();
        out.write(0x0008, 16).unwrap();
        out.write(41, 32).unwrap();
        out.write(0, 32 + 16).unwrap();
        out.write(1 << 3, V212_TYPE_BITS).unwrap();
        out.write(500, 32).unwrap();
        out.write(1, 1).unwrap();
        out.write(7, 16).unwrap();
        out.write(0, 4).unwrap();
        out.write(1, 1).unwrap();
        out.write(state.into(), 32).unwrap();
        out.write(0, 18).unwrap();
        out.write(0, 1).unwrap();
        let back = to_v1(&out.finish(), 1, &IndexMap::default()).unwrap();
        let mut b = BitIn::new(&back.bytes);
        skip(&mut b, 16 + 32 + 32 + 16 + V1_TYPE_BITS + 32 + 1 + 16 + 4);
        assert_eq!(b.read(1).unwrap(), 1);
        assert_eq!(b.read(32).unwrap(), u64::from(state));
    }
    // Every census ground slot has its turret-0 Turret; turret 1 (the 2.12
    // APC gunports, which the worker does not admit) only below slot 8.
    use super::super::live_vehicles::{Parent, turret_slot};
    for slot in 0..32 {
        assert_eq!(turret_slot(Parent::Ground, slot, 0), Some(32 + slot));
    }
    assert_eq!(turret_slot(Parent::Ground, 8, 1), None);
}

/// Objective interactions (03EA) carry flagged handles both ways; the
/// flag-agnostic conversion leaves them exactly as the handle conversion did.
#[test]
fn objective_interaction_handles_are_unchanged() {
    use super::super::live::{Dialect, Inbound, LiveConfig};
    let opt_in = super::super::OptIn::from_value(Some("1")).unwrap();
    let dialect = Dialect::new(opt_in, LiveConfig::default());
    // Live 1793 Domination captures: the client names objective 0x0d80_00NN
    // and the engine receives 0x0c80_00NN (Sabotage uplink 1, Domination 0x27).
    for index in [1u8, 0x27] {
        let client = [0x03, 0xea, 0x0d, 0x80, 0x00, index, 0x02, 0x00, 0x01, 0x00];
        let engine = [0x03, 0xea, 0x0c, 0x80, 0x00, index, 0x02, 0x00, 0x01, 0x00];
        assert_eq!(
            dialect.inbound(&client),
            Ok(Inbound::Forward(engine.to_vec()))
        );
        assert_eq!(dialect.outbound(&engine).messages, vec![client.to_vec()]);
    }
    // Every flagged handle converts as before, both ways.
    let map = IndexMap::default();
    for direction in [Direction::ToV212, Direction::ToV1] {
        let cx = Cx {
            direction,
            map: &map,
            fields: &ALL_FIELDS,
            object: None,
            news: None,
        };
        for t in 0..=22u32 {
            for index in [0u32, 1, 0x27, 0xffff] {
                let handle = t << 24 | 0x0080_0000 | index;
                assert_eq!(cx.object_id(handle), cx.handle(handle), "{handle:#x}");
            }
        }
        assert_eq!(cx.object_id(u32::MAX), Ok(u32::MAX));
    }
}

/// The gunner is the Turret's turret_owner (f2) from the mount until the exit:
/// the 2.12 client gives the Turret's aim and items to that client index. A
/// mount sends turret_owner and the inventory; the parent's turret_N goes with
/// the creation only (re-sending it resets the client's turret kit).
#[test]
fn a_gunner_owns_the_turret_until_it_leaves() {
    let map = vehicles("emplacement,turret", Some("3"));
    let seat = |action| {
        let definition = matches!(action, replication::AlphaSeatAction::Mount { .. }).then_some(
            crate::hospital_turret_wire::InventoryDefinition {
                version: 2,
                items: [Some(3152), Some(3153), None],
            },
        );
        replication::AlphaSeatTransition {
            sequence: 40,
            timestamp_ms: 5,
            action,
        }
        .encode_bunker_with_definition(4, 7, None, definition, retail())
        .unwrap()
    };
    let turret_owner = |v1: &[u8]| {
        let done = to_v212(v1, 1, u32::MAX, &map);
        let (mut reader, _, mask) = header_212(&done.bytes);
        assert_eq!(mask & (1 << 21), 1 << 21, "{:?}", done.notes);
        let mut found = None;
        // Character list.
        assert_eq!(reader.read(1).unwrap(), 1);
        reader.read(16).unwrap();
        for field in 0..23 {
            if reader.read(1).unwrap() == 1 {
                match field {
                    4 => skip(&mut reader, 32),
                    5 => skip(&mut reader, 49),
                    7 => skip(&mut reader, 10),
                    other => panic!("unexpected Character field {other}"),
                }
            }
        }
        assert_eq!(reader.read(1).unwrap(), 0);
        // Emplacement list (2.12 index 11): owner (1) only, no turret_N.
        assert_eq!(reader.read(1 + 16).unwrap(), 1 << 16 | 11);
        for field in 0..16 {
            if reader.read(1).unwrap() == 1 {
                assert_eq!(field, 1, "only the owner");
                reader.read(16).unwrap();
            }
        }
        assert_eq!(reader.read(1).unwrap(), 0);
        // Turret list: slot 8, the gunner as turret_owner (2) and, on a
        // mount, the inventory (5); the owner (1) stays the server's.
        assert_eq!(reader.read(1 + 16).unwrap(), 1 << 16 | 8);
        for field in 0..9 {
            if reader.read(1).unwrap() == 1 {
                match field {
                    2 => found = Some(reader.read(16).unwrap()),
                    5 => {
                        assert_eq!(reader.read(8).unwrap(), 2, "inventory version");
                        for _ in 0..3 {
                            if reader.read(1).unwrap() == 1 {
                                reader.read(12).unwrap();
                            }
                        }
                    }
                    other => panic!("unexpected Turret field {other}"),
                }
            }
        }
        found
    };
    assert_eq!(
        turret_owner(&seat(replication::AlphaSeatAction::Mount {
            seat: 0,
            client_index: 7
        })),
        Some(7)
    );
    assert_eq!(
        turret_owner(&seat(replication::AlphaSeatAction::Exit {
            yaw: 3,
            position: replication::CharacterPosition {
                x: 10.,
                y: 2.,
                z: 10.
            },
        })),
        Some(0xffff)
    );
}

/// Test aid: `MAG_GAMEPLAY_V212_OBJECTIVE_FIELD_OVERRIDE` fixes an objective's
/// f5 (bool) and f9 (s32 sequence index) on every update that carries it.
#[test]
fn objective_fields_can_be_overridden_for_one_objective() {
    let v1 = replication::ObjectiveSequenceDelta::encode_batches(
        &[
            replication::ObjectiveSequenceDelta {
                object_index: 47,
                sequence_index: 3,
                start_time_ms: 9,
            },
            replication::ObjectiveSequenceDelta {
                object_index: 48,
                sequence_index: 0,
                start_time_ms: 9,
            },
        ],
        5,
        retail(),
    )
    .unwrap()
    .remove(0);
    let map = IndexMap::default()
        .with_objective_field_overrides("48:f9=1, 48:f5=1,48:f0=1")
        .unwrap();
    let done = to_v212(&v1, 1, u32::MAX, &map);
    assert_eq!(done.notes, ["v212_objective_field_overridden"]);
    let (mut b, _, mask) = header_212(&done.bytes);
    assert_eq!(mask, 1 << 13);
    // Objective 47 unchanged: only f9 3 and f10.
    assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 47);
    assert_eq!(b.read(9).unwrap(), 0);
    assert_eq!(b.read(1 + 32).unwrap(), 1 << 32 | 3);
    assert_eq!(b.read(1 + 32).unwrap(), 1 << 32 | 9);
    // Objective 48: f0 (active) 1 and f5 1 added, f9 1 instead of 0, f10 kept.
    assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 48);
    assert_eq!(b.read(2).unwrap(), 0b11, "f0 active");
    assert_eq!(b.read(4).unwrap(), 0);
    assert_eq!(b.read(2).unwrap(), 0b11, "f5");
    assert_eq!(b.read(3).unwrap(), 0);
    assert_eq!(b.read(1 + 32).unwrap(), 1 << 32 | 1, "f9");
    assert_eq!(b.read(1 + 32).unwrap(), 1 << 32 | 9);
    assert_eq!(b.read(1).unwrap(), 0);
    for bad in ["48:f2=1", "48:f5=2", "x:f9=1", "48:f9", "48:f9=1,48:f9=2"] {
        assert!(
            IndexMap::default()
                .with_objective_field_overrides(bad)
                .is_err(),
            "{bad}"
        );
    }
    let negative = IndexMap::default()
        .with_objective_field_overrides("3:f9=-1")
        .unwrap();
    assert_eq!(negative.describe_objective_field_overrides(), ["3:f9=-1"]);
}

/// A 2.12 turret wreck can be carried by the Turret object: the engine's
/// emplacement active field without a type token goes to the first Turret's
/// f0 (not to the emplacement), and its overheat byte also to the Turret's f8.
#[test]
fn an_emplacement_update_can_carry_the_turret_active_flag_and_u8() {
    let mut bits = crate::replication::BitWriter::with_profile(retail());
    crate::replication::UpdateHeader {
        sequence: 1,
        nak_sequence: 0,
        client_index: 0,
        object_type_mask: 1 << 13,
        timestamp_ms: 5,
    }
    .encode(&mut bits)
    .unwrap();
    bits.write(1, 1).unwrap();
    bits.write(4, 16).unwrap();
    for field in 0..25 {
        match field {
            0 => {
                bits.write(1, 1).unwrap();
                bits.write(0, 1).unwrap();
            }
            21 => {
                bits.write(1, 1).unwrap();
                bits.write(3, 8).unwrap();
            }
            _ => bits.write(0, 1).unwrap(),
        }
    }
    bits.write(0, 1).unwrap();
    let v1 = bits.finish();
    let done = to_v212(&v1, 1, u32::MAX, &vehicles("emplacement,turret", None));
    let (mut b, _, mask) = header_212(&done.bytes);
    assert_eq!(mask, 1 << 14 | 1 << 21);
    // Emplacement 11: no active field, only the overheat byte (f13).
    assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 11);
    assert_eq!(b.read(13).unwrap(), 0, "no f0..f12");
    assert_eq!(b.read(1 + 8).unwrap(), 1 << 8 | 3, "f13 overheat");
    assert_eq!(b.read(2 + 1).unwrap(), 0);
    // Turret 8: active 0 and u8 3, nothing else (no binding resent).
    assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 8);
    assert_eq!(b.read(2).unwrap(), 0b10, "f0 active = 0");
    assert_eq!(b.read(7).unwrap(), 0, "f1..f7");
    assert_eq!(b.read(1 + 8).unwrap(), 1 << 8 | 3, "f8");
    assert_eq!(b.read(1).unwrap(), 0);
}

/// The 2.12 GroundVehicle tail has the v1.0 widths (client-confirmed): the
/// driver fields are relayed as they are.
#[test]
fn ground_tail_widths_match_the_engine() {
    use super::super::live_vehicles::GROUND_THROTTLE_BITS;
    assert_eq!(GROUND_THROTTLE_BITS, 10);
    let v1 = super::super::live_objects::v1_vehicle_codecs(1).unwrap();
    assert_eq!(v1.len(), 30);
    assert_eq!(
        v1[25..].to_vec(),
        [49, 44, 1, GROUND_THROTTLE_BITS as u16, 1]
            .map(super::super::live_objects::Codec::Bits)
            .to_vec()
    );
}

fn relay(index: u16) -> Vec<u8> {
    crate::ground_vehicles::OwnerDynamics {
        index,
        position: Some(replication::CharacterPosition {
            x: 100.,
            y: -3.,
            z: 50.,
        }),
        rotation_xyzw: None,
        brake: Some(true),
        throttle: Some(-0.75),
        smoke_screen: None,
    }
    .encode_relay(retail(), 5)
    .unwrap()
}

/// Test aid: `MAG_GAMEPLAY_V212_GROUND_ONLY` sends one ground vehicle.
#[test]
fn one_ground_vehicle_can_be_sent_alone() {
    let only = |value: &str| {
        IndexMap::default().with_vehicles(
            super::super::live_vehicles::Vehicles::parse(Some("ground"), None)
                .unwrap()
                .with_ground_only(Some(value))
                .unwrap(),
        )
    };
    let done = to_v212(&relay(3), 1, u32::MAX, &only("3"));
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    let (mut b, _, _) = header_212(&done.bytes);
    assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 3);

    let done = to_v212(&relay(3), 1, u32::MAX, &only("5"));
    assert_eq!(done.notes, ["v212_ground_filtered"]);
    let (mut b, _, mask) = header_212(&done.bytes);
    assert_eq!(mask, 1 << 1);
    assert_eq!(b.read(1).unwrap(), 0, "an empty ground list");
    let vehicles = only("5").vehicles();
    assert!(vehicles.ground_sent(5) && !vehicles.ground_sent(3));
    assert!(
        super::super::live_vehicles::Vehicles::NONE
            .with_ground_only(Some("32"))
            .is_err()
    );
}

/// Fallback: `MAG_GAMEPLAY_V212_GROUND_THROTTLE=0` strips the throttle both
/// ways and keeps the other driver fields.
#[test]
fn the_ground_throttle_can_be_stripped_both_ways() {
    let map = IndexMap::default().with_vehicles(
        super::super::live_vehicles::Vehicles::parse(Some("ground"), None)
            .unwrap()
            .with_ground_throttle(Some("0"))
            .unwrap(),
    );
    assert!(!map.vehicles().ground_throttle());
    let done = to_v212(&relay(3), 1, u32::MAX, &map);
    assert_eq!(done.notes, ["v212_ground_throttle_stripped"]);
    let (mut b, _, _) = header_212(&done.bytes);
    assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | 3);
    assert_eq!(b.read(16).unwrap(), 0, "shared fields");
    assert_eq!(b.read(1).unwrap(), 1, "position");
    skip(&mut b, 49);
    assert_eq!(b.read(1).unwrap(), 0, "rotation");
    assert_eq!(b.read(2).unwrap(), 0b11, "f18");
    assert_eq!(b.read(1).unwrap(), 0, "no throttle");
    assert_eq!(b.read(2).unwrap(), 0, "smoke, end");

    // A driver report with position and throttle: only the position goes on.
    let mut b = BitOut::new();
    b.write(0x0008, 16).unwrap();
    b.write(90, 32).unwrap();
    b.write(0, 32 + 16).unwrap();
    b.write(1 << 1, V212_TYPE_BITS).unwrap();
    b.write(500, 32).unwrap();
    b.write(1, 1).unwrap();
    b.write(3, 16).unwrap();
    for field in 0..21 {
        match field {
            16 => {
                b.write(1, 1).unwrap();
                b.write(0, 49).unwrap();
            }
            19 => {
                b.write(1, 1).unwrap();
                b.write(0x40, 10).unwrap();
            }
            _ => b.write(0, 1).unwrap(),
        }
    }
    b.write(0, 1).unwrap();
    let done = to_v1(&b.finish(), 1, &map).unwrap();
    assert_eq!(done.notes, ["v212_ground_throttle_stripped"]);
    let update = replication::ObjectUpdate::decode_with_profile(&done.bytes, retail()).unwrap();
    let mut bits = replication::BitReader::with_profile(update.wire, retail());
    bits.position = retail().header_bits();
    let rows = crate::ground_vehicles::decode_owner_updates(&mut bits).unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].dynamics.position.is_some());
    assert_eq!(rows[0].dynamics.throttle, None);
}

fn ground_creation() -> Vec<u8> {
    let vehicle = crate::ground_vehicles::Creation {
        index: 4,
        spawn_point_index: 9,
        spawn_point_token: 1000,
        vehicle_type_token: 0x1234_5678,
        faction: 0,
        team: 1,
        modifier: 0,
        position: replication::CharacterPosition {
            x: 100.25,
            y: 2.5,
            z: 300.75,
        },
        rotation: [0., 0., 0., 1.],
        health_quarter_points: 600,
        initial_state: 2,
        passenger_exit_candidates: Vec::new(),
        passenger_seats: Vec::new(),
        maximum_occupancy: None,
        maximum_mount_distance_m: None,
        maximum_mount_position_age_ms: None,
    };
    crate::ground_vehicles::encode(9, 123, &[vehicle]).unwrap()
}
/// The 2.12 GroundVehicle fields of the first object in `bytes`.
fn ground_fields(bytes: &[u8]) -> (u16, Vec<Option<u64>>) {
    const WIDTHS: [usize; 21] = [
        1, 16, 16, 32, 8, 8, 16, 16, 16, 16, 120, 8, 16, 8, 8, 1, 49, 44, 1, 10, 1,
    ];
    let (mut b, _, mask) = header_212(bytes);
    assert_eq!(mask, 1 << 1);
    assert_eq!(b.read(1).unwrap(), 1);
    let index = b.read(16).unwrap() as u16;
    let fields = WIDTHS
        .into_iter()
        .map(|width| {
            (b.read(1).unwrap() == 1).then(|| {
                if width > 64 {
                    skip(&mut b, width);
                    u64::MAX
                } else {
                    b.read(width).unwrap()
                }
            })
        })
        .collect();
    (index, fields)
}
fn ground_map(fills: Option<&str>, rotation: Option<&str>) -> IndexMap {
    IndexMap::default().with_vehicles(
        super::super::live_vehicles::Vehicles::parse(Some("ground"), None)
            .unwrap()
            .with_ground_create_fields(fills)
            .unwrap()
            .with_ground_rotation(rotation)
            .unwrap(),
    )
}

#[test]
fn a_ground_creation_carries_the_engine_base_fields() {
    let done = to_v212(&ground_creation(), 1, u32::MAX, &ground_map(None, None));
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    let (index, f) = ground_fields(&done.bytes);
    assert_eq!(index, 4);
    let present: Vec<usize> = (0..21).filter(|i| f[*i].is_some()).collect();
    assert_eq!(present, [0, 1, 3, 4, 5, 10, 11, 12, 16, 17]);
    assert_eq!(
        (f[1], f[3], f[5], f[11], f[12]),
        (Some(0x105), Some(0x1234_5678), Some(2), Some(1), Some(9))
    );
}

#[test]
fn ground_create_fields_fill_what_the_engine_leaves_out() {
    let map = ground_map(Some("f2=100, f7=0xffff,f13=0,f14=0,f15=0,f12=77"), None);
    let done = to_v212(&ground_creation(), 1, u32::MAX, &map);
    assert!(done.notes.is_empty(), "{:?}", done.notes);
    let (_, f) = ground_fields(&done.bytes);
    assert_eq!(f[2], Some(100));
    assert_eq!(f[7], Some(0xffff));
    assert_eq!((f[13], f[14], f[15]), (Some(0), Some(0), Some(0)));
    assert_eq!(f[12], Some(9), "a field the engine sends keeps its value");
    assert_eq!(f[10], Some(u64::MAX), "the damage model is untouched");

    // An update that is no creation gets no fill.
    let relay = crate::ground_vehicles::OwnerDynamics {
        index: 4,
        position: None,
        rotation_xyzw: None,
        brake: Some(true),
        throttle: None,
        smoke_screen: None,
    }
    .encode_relay(retail(), 5)
    .unwrap();
    let done = to_v212(&relay, 1, u32::MAX, &map);
    let (_, f) = ground_fields(&done.bytes);
    assert_eq!((f[2], f[7], f[13]), (None, None, None));
}

#[test]
fn ground_create_fields_are_checked() {
    let parse = |v| {
        super::super::live_vehicles::Vehicles::parse(Some("ground"), None)
            .unwrap()
            .with_ground_create_fields(Some(v))
    };
    assert_eq!(parse("").unwrap().ground_create_fields(), []);
    assert_eq!(
        parse("f15=1,f2=0x10").unwrap().ground_create_fields(),
        [(2, 16), (15, 1)]
    );
    for bad in [
        "f10=0",
        "f16=1",
        "f3=1",
        "f15=2",
        "f13=256",
        "f6=72",
        "f9=0xfffe",
        "f12=128",
        "f2",
        "2=1",
        "f2=x",
        "f2=1,f2=2",
    ] {
        assert_eq!(
            parse(bad).unwrap_err(),
            "invalid_v212_ground_create_fields",
            "{bad}"
        );
    }
}

#[test]
fn the_ground_rotation_can_be_left_out() {
    let done = to_v212(
        &ground_creation(),
        1,
        u32::MAX,
        &ground_map(None, Some("0")),
    );
    assert_eq!(done.notes, ["v212_ground_rotation_stripped"]);
    let (_, f) = ground_fields(&done.bytes);
    assert!(f[16].is_some() && f[17].is_none());
    let vehicles = super::super::live_vehicles::Vehicles::parse(Some("ground"), None).unwrap();
    assert!(vehicles.ground_rotation());
    assert_eq!(
        vehicles.with_ground_rotation(Some("2")).unwrap_err(),
        "invalid_v212_ground_rotation"
    );
}

#[test]
fn vehicle_wave_deadlines_reach_the_212_game_state() {
    for (team, field) in [(0u8, 6usize), (1, 8)] {
        let v1 = replication::TeamVehicleSpawnDeadline {
            timestamp_ms: 5,
            object_index: 0,
            team,
            deadline_ms: 277_950,
        }
        .encode_with_profile(retail())
        .unwrap();
        let done = to_v212(&v1, 1, u32::MAX, &IndexMap::default());
        assert!(done.notes.is_empty(), "{:?}", done.notes);
        let (mut b, _, mask) = header_212(&done.bytes);
        assert_eq!(mask, 1 << 8, "GameState is 2.12 type 8");
        assert_eq!(b.read(1 + 16).unwrap(), 1 << 16);
        let widths = [1, 16, 8, 128, 16, 32, 32, 32, 32, 32, 32, 8];
        for (i, width) in widths.into_iter().enumerate() {
            let present = b.read(1).unwrap() == 1;
            assert_eq!(present, i == field, "field {i}");
            if present {
                assert_eq!(b.read(width).unwrap(), 277_950);
            }
        }
        assert_eq!(b.read(1).unwrap(), 0);
    }
    let bad = replication::TeamVehicleSpawnDeadline {
        timestamp_ms: 5,
        object_index: 0,
        team: 2,
        deadline_ms: 1,
    };
    assert!(bad.encode_with_profile(retail()).is_err());
}

/// A v1.0 update whose one list names `index` and sets no field.
fn bare_vehicle(v1_type: u8, index: u16) -> Vec<u8> {
    let mut b = BitOut::new();
    b.write(0x0008, 16).unwrap();
    b.write(9, 32).unwrap();
    b.write(0, 32 + 16).unwrap();
    b.write(1 << v1_type, V1_TYPE_BITS).unwrap();
    b.write(500, 32).unwrap();
    b.write(1, 1).unwrap();
    b.write(index.into(), 16).unwrap();
    b.write(0, v1_vehicle_codecs(v1_type).unwrap().len())
        .unwrap();
    b.write(0, 1).unwrap();
    b.finish()
}

#[test]
fn a_vehicle_outside_the_client_pool_is_never_sent() {
    let map = IndexMap::default().with_vehicles(
        super::super::live_vehicles::Vehicles::parse(
            Some("emplacement,turret,ground,helo"),
            Some("3"),
        )
        .unwrap(),
    );
    for (v1_type, v212_type, pool) in [(1, 1, 32), (2, 2, 8), (13, 14, 16)] {
        let list = |index| to_v212(&bare_vehicle(v1_type, index), 1, u32::MAX, &map);
        for index in [0, pool - 1] {
            let done = list(index);
            assert!(done.notes.is_empty(), "{:?}", done.notes);
            let (mut b, _, mask) = header_212(&done.bytes);
            assert_eq!(mask, 1 << v212_type);
            assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | u64::from(index));
        }
        for index in [pool, pool + 1, 0x7fff, 0xffff] {
            let done = list(index);
            assert_eq!(done.notes, ["v212_vehicle_index_out_of_pool"]);
            let (mut b, _, _) = header_212(&done.bytes);
            assert_eq!(b.read(1).unwrap(), 0, "an empty list");
        }
        // The same bound on a handle and on a seated character's vehicle.
        let cx = Cx {
            direction: Direction::ToV212,
            map: &map,
            fields: &ALL_FIELDS,
            object: None,
            news: None,
        };
        for flag in [0, 0x0080_0000] {
            let handle = u32::from(v1_type) << 24 | flag;
            assert!(cx.handle(handle | u32::from(pool - 1)).is_ok());
            for index in [u32::from(pool), 0x007f_ffff] {
                assert_eq!(
                    cx.handle(handle | index),
                    Err("v212_vehicle_handle_out_of_pool")
                );
            }
        }
        for (index, ok) in [(pool - 1, true), (pool, false)] {
            let mut seat = BitOut::new();
            seat.write(14, 8).unwrap();
            seat.write(v1_type.into(), 8).unwrap();
            seat.write(index.into(), 8).unwrap();
            seat.write(0, 8).unwrap();
            let done = transcode_payload(
                Codec::CharacterState,
                &mut seat.reader(),
                &mut BitOut::new(),
                cx,
            );
            assert_eq!(done.is_ok(), ok, "{v1_type} {index}");
        }
    }
}

/// Any numbering of the pools gives each turret its own slot within the
/// client's 72, or none.
#[test]
fn turret_slots_stay_in_the_client_pool_for_every_vehicle_index() {
    use super::super::live_vehicles::{Parent, turret_parent, turret_slot};
    let mut slots = std::collections::BTreeSet::new();
    for index in 0..=u16::from(u8::MAX) {
        for block in 0..4 {
            for (parent, pool) in [(Parent::Emplacement, 16), (Parent::Ground, 32)] {
                let slot = turret_slot(parent, index, block);
                let expected = index < pool
                    && match parent {
                        Parent::Emplacement => block < 2,
                        Parent::Ground => block == 0 || (block == 1 && index < 8),
                    };
                assert_eq!(slot.is_some(), expected, "{parent:?} {index} {block}");
                if let Some(slot) = slot {
                    assert!(slot < 72 && slots.insert(slot));
                    assert_eq!(turret_parent(slot), Some((parent, index, block)));
                }
            }
        }
    }
    assert_eq!(slots.len(), 72);
}

/// A ground vehicle numbered past 7 has no second turret slot: the vehicle and
/// its first turret go out, the second block is named in a note.
#[test]
fn a_second_ground_turret_without_a_slot_is_named_and_not_sent() {
    let map = vehicles("ground,turret", None);
    for (index, notes) in [(7, vec![]), (8, vec!["v212_turret_without_slot"])] {
        let mut b = BitOut::new();
        b.write(0x0008, 16).unwrap();
        b.write(9, 32).unwrap();
        b.write(0, 32 + 16).unwrap();
        b.write(1 << 1, V1_TYPE_BITS).unwrap();
        b.write(500, 32).unwrap();
        b.write(1, 1).unwrap();
        b.write(index, 16).unwrap();
        for field in 0..30 {
            // The second block's owner (7) and yaw (13).
            let width = match field {
                7 => 16,
                13 => 11,
                _ => 0,
            };
            b.write(u64::from(width > 0), 1).unwrap();
            if width > 0 {
                b.write(5, width).unwrap();
            }
        }
        b.write(0, 1).unwrap();
        let done = to_v212(&b.finish(), 1, u32::MAX, &map);
        let turret_mask = if notes.is_empty() { 1 << 21 } else { 0 };
        let (mut b, _, mask) = header_212(&done.bytes);
        assert_eq!(mask, 1 << 1 | turret_mask);
        assert_eq!(b.read(1 + 16).unwrap(), 1 << 16 | index);
        let expected: Vec<_> = notes.into_iter().collect();
        assert_eq!(
            done.notes
                .iter()
                .copied()
                .filter(|note| *note == "v212_turret_without_slot")
                .collect::<Vec<_>>(),
            expected
        );
    }
}

#[test]
fn the_emplacement_index_map_stays_in_the_pool_and_never_doubles_an_index() {
    let with = |list| IndexMap::default().with(IndexKind::Emplacement, list);
    assert!(with("0=15,15=0").is_ok());
    for list in ["4=16", "16=4", "3=65534"] {
        assert_eq!(with(list), Err("invalid_v212_index_map"), "{list}");
    }
    // Objective and squad maps keep their own ranges.
    assert!(
        IndexMap::default()
            .with(IndexKind::Objective, "4=16")
            .is_ok()
    );
    // 4=11 alone leaves emplacement 11 without an index of its own.
    let map = vehicles("emplacement", None);
    assert!(
        to_v212(&bare_vehicle(13, 4), 1, u32::MAX, &map)
            .notes
            .is_empty()
    );
    assert_eq!(
        to_v212(&bare_vehicle(13, 11), 1, u32::MAX, &map).notes,
        ["v212_vehicle_index_taken"]
    );
}

#[test]
fn gunport_pool_and_owner_reports_round_trip_without_aliasing_other_guns() {
    use super::super::live_vehicles::Vehicles;
    let both = Vehicles::parse(Some("ground,emplacement,turret"), Some("3")).unwrap();
    assert_eq!(
        both.with_gunports(u16::MAX),
        Err("gunports_exceed_turret_pool")
    );
    assert!(
        Vehicles::parse(Some("ground,turret"), None)
            .unwrap()
            .with_gunports(1)
            .is_err()
    );
    for mask in [0x00ffu16, 0xff00, 0x0f00, 0x00f0, u16::MAX] {
        let interdiction = mask == u16::MAX;
        let vehicles = if interdiction {
            Vehicles::parse(Some("ground,turret"), Some("3")).unwrap()
        } else {
            both
        };
        let map = IndexMap::default().with_vehicles(vehicles.with_gunports(mask).unwrap());
        let mut slots = std::collections::BTreeSet::from_iter(32..48u16);
        if !interdiction {
            slots.extend(0..32);
        }
        let mut n = 0;
        for index in 0..16u16 {
            if mask & (1 << index) == 0 {
                continue;
            }
            for block in 1..=3 {
                let slot = (48 + n) % 72;
                n += 1;
                assert!(slots.insert(slot));
                assert_eq!(
                    map.vehicles().parent_id(0x1580_0000 | u32::from(slot)),
                    Some(0x0100_0000 | u32::from(index))
                );
                let key = index + 32 * block;
                let row = crate::ground_vehicles::TurretUpdate {
                    index: key,
                    fields: crate::hospital_turret_wire::Fields {
                        yaw: Some(crate::hospital_turret_wire::Yaw::new(77).unwrap()),
                        primary: Some(replication::InventoryItem {
                            inventory_update_id: 3,
                            gear_slot: 0,
                            ammo_pool: 0,
                            ammo_count: 19,
                            reloading: false,
                        }),
                        ..Default::default()
                    },
                    ..Default::default()
                };
                assert!(
                    crate::ground_vehicles::TurretUpdate::encode_rows(7, 30, &[row], retail())
                        .is_err()
                );
                let engine = crate::ground_vehicles::TurretUpdate::encode_gun_rows(
                    7,
                    30,
                    &[row],
                    retail(),
                    mask,
                )
                .unwrap()
                .remove(0);
                let out = to_v212(&engine, 1, u32::MAX, &map);
                assert!(out.notes.is_empty(), "{:?}", out.notes);
                let (mut b, _, mask) = header_212(&out.bytes);
                assert_eq!(mask, (1 << 1) | (1 << 21));
                assert_eq!(b.read(1), Ok(0));
                assert_eq!(b.read(17), Ok(65536 + u64::from(slot)));
                // The same aim/item fields in the reverse direction.
                let back = to_v1(&out.bytes, 1, &map).unwrap();
                assert_eq!(back.bytes, engine);
            }
        }
        assert_eq!(n, mask.count_ones() as u16 * 3);
    }
}

#[test]
fn gunport_releases_before_roof_grant_on_wire() {
    use super::super::live_vehicles::Vehicles;
    use crate::{
        ground_seats::{PassengerSeat, transition_guns},
        ground_vehicles::TurretUpdate,
    };
    let vehicles = Vehicles::parse(Some("ground,turret"), Some("3"))
        .unwrap()
        .with_gunports(1)
        .unwrap();
    let map = IndexMap::default().with_vehicles(vehicles);
    let seat = PassengerSeat {
        vehicle_index: 0,
        seat: 1,
    };
    let grant = TurretUpdate {
        index: 0,
        turret_owner: Some(9),
        ..Default::default()
    };
    let update = transition_guns(
        20,
        5,
        9,
        seat.character_state(),
        None,
        (
            None,
            Some(grant),
            Some(TurretUpdate {
                index: 32,
                turret_owner: Some(u16::MAX),
                ..Default::default()
            }),
        ),
        retail(),
    )
    .unwrap();
    let done = to_v212(&update, 1, u32::MAX, &map);
    let (mut b, _, mask) = header_212(&done.bytes);
    assert_eq!(mask, 1 << 1 | 1 << 3 | 1 << 21);
    assert_eq!(b.read(17), Ok(65536));
    assert_eq!(b.read(22), Ok(0));
    skip(&mut b, 17 + 23 + 32 + 1);
    for (slot, owner) in [(48, 65535), (32, 9)] {
        assert_eq!(b.read(17), Ok(65536 + slot));
        assert_eq!(b.read(3), Ok(1));
        assert_eq!(b.read(16), Ok(owner));
        assert_eq!(b.read(6), Ok(0));
    }
    assert_eq!(b.read(1), Ok(0));
}

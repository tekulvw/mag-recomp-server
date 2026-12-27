use super::*;
use crate::{spawn_progression::dispatch, structures::domination_bunker_seat_tests::fixture, *};

pub(crate) fn enable_synthetic_hospital_turrets<W: Write>(engine: &mut Engine<W>) {
    engine.bunker_world.as_mut().unwrap().hospital_turrets =
        BTreeMap::from([(5, Runtime::new(4, Some(5))), (6, Runtime::new(4, Some(5)))]);
}

pub(crate) fn equip_synthetic_hospital_turret<W: Write>(engine: &mut Engine<W>, index: u16) {
    let actor = engine.active.as_mut().unwrap();
    actor.mounted_bunker = Some(index);
    actor.mounted_seat = Some(0);
    let runtime = &mut engine.bunker_world.as_mut().unwrap().hospital_turrets;
    let (fresh, definition) = runtime[&index].mount(actor).unwrap();
    let (equipped, _) = fresh
        .report(Fields {
            primary: Some(primary(definition.version)),
            ..Fields::default()
        })
        .unwrap();
    runtime.insert(index, equipped);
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

fn mount(
    engine: &mut Engine<Vec<u8>>,
    index: u16,
    now: u64,
) -> Result<Vec<OutboundMessage>, &'static str> {
    let mut wire = 0x0216u16.to_be_bytes().to_vec();
    wire.extend((0x0d00_0000 | u32::from(index)).to_be_bytes());
    wire.extend(0u32.to_be_bytes());
    wire.extend(
        (0x0380_0000 | u32::from(engine.active.as_ref().unwrap().reservation.player)).to_be_bytes(),
    );
    dispatch(engine, &wire, now)
}

fn report(
    engine: &mut Engine<Vec<u8>>,
    index: u16,
    sequence: u32,
    fields: Fields,
    transport: Transport,
) -> Result<Vec<OutboundMessage>, &'static str> {
    report_at(engine, index, sequence, fields, transport, 1020)
}

fn report_at(
    engine: &mut Engine<Vec<u8>>,
    index: u16,
    sequence: u32,
    fields: Fields,
    transport: Transport,
    now_ms: u32,
) -> Result<Vec<OutboundMessage>, &'static str> {
    let bytes = wire::encode_updates(
        sequence,
        now_ms,
        &[ServerUpdate {
            index,
            definition: None,
            fields,
        }],
        engine.wire_profile,
    )
    .unwrap()
    .remove(0);
    let actor = engine.active.as_ref().unwrap();
    let event = events::EventInput {
        reservation_id: actor.reservation.id.clone(),
        world_id: actor.reservation.world,
        player_id: actor.reservation.player,
        transport,
        direction: Direction::ClientToServer,
        rt_type: 0x3d,
        plugin_id: Some(1),
        payload_hex: protocol::encode_hex(&bytes),
    };
    let decoded = DecodedEvent::with_hospital_ownership(
        &bytes,
        event.player_id,
        engine.wire_profile,
        false,
        true,
    );
    engine.handle_event(event, &decoded, Duration::from_millis(now_ms.into()), 1)
}

fn turret<W: Write>(engine: &Engine<W>, index: u16) -> &Runtime {
    &engine.bunker_world.as_ref().unwrap().hospital_turrets[&index]
}

#[test]
fn indexed_hospital_gunner_mount_requires_opt_in_and_replays_committed_grant() {
    let mut engine = fixture();
    assert!(mount(&mut engine, 5, 1000).unwrap().is_empty());
    enable_synthetic_hospital_turrets(&mut engine);
    assert_eq!(turret(&engine, 5).definition(false).version, 2);
    let mounted = mount(&mut engine, 5, 1000).unwrap();
    assert!(!mounted.is_empty());
    let replay = mount(&mut engine, 5, 1001).unwrap();
    assert_eq!(mounted[0].payload_hex, replay[0].payload_hex);
    assert_eq!(turret(&engine, 5).version, 3);
    assert!(turret(&engine, 5).grant.as_ref().unwrap().primary.is_none());
}

#[test]
fn indexed_hospital_owner_report_requires_exact_route_index_version_and_readiness() {
    let mut engine = fixture();
    enable_synthetic_hospital_turrets(&mut engine);
    mount(&mut engine, 5, 1000).unwrap();
    let first = wire::Yaw::new(128).unwrap();
    let aim = Fields {
        yaw: Some(first),
        ..Fields::default()
    };
    report(&mut engine, 5, 10, aim, Transport::Udp).unwrap();
    assert!(turret(&engine, 5).yaw().is_none());
    let full = Fields {
        primary: Some(primary(3)),
        ..aim
    };
    report(&mut engine, 6, 11, full, Transport::Udp).unwrap();
    report(&mut engine, 5, 12, full, Transport::Tcp).unwrap();
    report(
        &mut engine,
        5,
        13,
        Fields {
            primary: Some(primary(2)),
            ..aim
        },
        Transport::Udp,
    )
    .unwrap();
    assert!(turret(&engine, 5).yaw().is_none());
    assert!(turret(&engine, 6).yaw().is_none());
    report(&mut engine, 5, 20, full, Transport::Udp).unwrap();
    assert_eq!(turret(&engine, 5).yaw(), Some(first.radians()));
    report(
        &mut engine,
        5,
        19,
        Fields {
            yaw: Some(wire::Yaw::new(256).unwrap()),
            ..Fields::default()
        },
        Transport::Udp,
    )
    .unwrap();
    assert_eq!(turret(&engine, 5).yaw(), Some(first.radians()));
    let switched = InventoryItem {
        gear_slot: 1,
        ..primary(3)
    };
    report(
        &mut engine,
        5,
        21,
        Fields {
            primary: Some(switched),
            ..Fields::default()
        },
        Transport::Udp,
    )
    .unwrap();
    let active = engine.active.as_ref().unwrap();
    let (turret, grant) = engine.hospital_authority(active, 5).unwrap();
    assert!(!turret.can_fire(grant.primary.unwrap()));
}

#[test]
fn indexed_hospital_grants_never_reuse_versions_across_rebuild() {
    let mut engine = fixture();
    enable_synthetic_hospital_turrets(&mut engine);
    equip_synthetic_hospital_turret(&mut engine, 5);
    let world = engine.bunker_world.as_mut().unwrap();
    world.apply_hospital_cycle(1, false, u32::MAX).unwrap();
    world.apply_hospital_cycle(1, true, u32::MAX).unwrap();
    assert!(world.hospital_turrets[&5].grant.is_none());
    let actor = engine.active.as_ref().unwrap();
    for version in 4..=u8::MAX {
        let (next, definition) = world.hospital_turrets[&5].mount(actor).unwrap();
        assert_eq!(definition.version, version);
        assert!(next.grant.as_ref().unwrap().primary.is_none());
        world.hospital_turrets.insert(5, next);
    }
    assert_eq!(
        world.hospital_turrets[&5].mount(actor).unwrap_err(),
        "hospital_turret_grants_exhausted"
    );
    assert_eq!(world.hospital_turrets[&5].version, u8::MAX);
}

#[test]
fn indexed_hospital_turrets_isolate_owners_and_late_join_snapshots() {
    let mut engine = fixture();
    enable_synthetic_hospital_turrets(&mut engine);
    mount(&mut engine, 5, 1000).unwrap();
    let yaw5 = wire::Yaw::new(128).unwrap();
    let yaw6 = wire::Yaw::new(256).unwrap();
    let updates = |yaw| Fields {
        yaw: Some(yaw),
        primary: Some(primary(3)),
        ..Fields::default()
    };
    report(&mut engine, 5, 10, updates(yaw5), Transport::Udp).unwrap();
    let first = engine.active.take().unwrap();
    let first_id = first.reservation.id.clone();
    engine.peers.insert(first_id.clone(), first);

    let mut second = fixture().active.take().unwrap();
    second.reservation.id = "synthetic-second-hospital-owner".into();
    second.reservation.player = 1;
    engine.active = Some(second);
    mount(&mut engine, 6, 1000).unwrap();
    report(&mut engine, 6, 10, updates(yaw6), Transport::Udp).unwrap();
    report(&mut engine, 5, 11, updates(yaw6), Transport::Udp).unwrap();
    assert_eq!(turret(&engine, 5).yaw(), Some(yaw5.radians()));
    assert_eq!(turret(&engine, 6).yaw(), Some(yaw6.radians()));

    let snapshots = engine
        .hospital_turret_late_join(Duration::from_millis(1030))
        .unwrap();
    let expected = [5, 6].map(|index| ServerUpdate {
        index,
        fields: updates(if index == 5 { yaw5 } else { yaw6 }),
        definition: Some(InventoryDefinition {
            version: 3,
            items: [Some(4), Some(5), None],
        }),
    });
    assert_eq!(snapshots.len(), 3);
    assert_eq!(
        snapshots[0],
        wire::encode_updates(1, 1030, &expected, engine.wire_profile).unwrap()[0]
    );
    assert!(!engine.peers[&first_id].pending_shared.is_empty());

    engine.active.as_mut().unwrap().life = CharacterLife::AwaitingRespawn { generation: 1 };
    engine.revoke_inactive_hospital_turrets();
    assert!(turret(&engine, 6).grant.is_none());
    assert_eq!(turret(&engine, 6).yaw(), Some(yaw6.radians()));
    assert_eq!(
        engine
            .hospital_turret_late_join(Duration::from_millis(1040))
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn indexed_hospital_budget_and_recorder_failure_leave_aim_and_grants_uncommitted() {
    let mut engine = fixture();
    enable_synthetic_hospital_turrets(&mut engine);
    mount(&mut engine, 5, 1000).unwrap();
    let mut peer = fixture().active.take().unwrap();
    peer.reservation.id = "synthetic-hospital-backlogged".into();
    peer.reservation.player = 1;
    let id = peer.reservation.id.clone();
    peer.pending_shared
        .resize(crate::multiplayer::MAX_SHARED_QUEUE, vec![0]);
    engine.peers.insert(id.clone(), peer);
    let fields = Fields {
        yaw: Some(wire::Yaw::new(256).unwrap()),
        primary: Some(primary(3)),
        ..Fields::default()
    };
    report(&mut engine, 5, 10, fields, Transport::Udp).unwrap();
    assert!(turret(&engine, 5).grant.as_ref().unwrap().primary.is_none());
    assert!(turret(&engine, 5).yaw().is_none());

    engine.peers.get_mut(&id).unwrap().pending_shared.clear();
    engine.max_log = engine.written;
    assert!(report(&mut engine, 5, 11, fields, Transport::Udp).is_err());
    assert!(turret(&engine, 5).grant.as_ref().unwrap().primary.is_none());
    assert!(turret(&engine, 5).yaw().is_none());
    assert!(engine.peers[&id].pending_shared.is_empty());

    let mut engine = fixture();
    enable_synthetic_hospital_turrets(&mut engine);
    engine
        .bunker_world
        .as_mut()
        .unwrap()
        .hospital_turrets
        .get_mut(&5)
        .unwrap()
        .version = u8::MAX;
    assert!(mount(&mut engine, 5, 1000).unwrap().is_empty());
    assert!(engine.active.as_ref().unwrap().mounted_seat.is_none());
    assert!(turret(&engine, 5).grant.is_none());
}

#[test]
fn indexed_hospital_aim_reserves_space_for_same_update_grenade_damage() {
    use crate::spawn_progression::tests::dynamic_bodies::acquisition_gameplay_tests::ground_grenade_fixture_for_map;

    let mut hospital = fixture();
    let mut engine = ground_grenade_fixture_for_map(false, 100.0, hospital.map_name());
    let mut gunner = hospital.active.take().unwrap();
    // Keep the grenade already launched and reported by the living on-foot
    // actor. Its terminal becomes due on the first report after mounting.
    gunner.projectiles = engine.active.take().unwrap().projectiles;
    engine.active = Some(gunner);
    engine.peers.clear();
    engine.bunker_world = hospital.bunker_world;
    engine.spawn_catalog = hospital.spawn_catalog;
    enable_synthetic_hospital_turrets(&mut engine);
    assert!(!mount(&mut engine, 5, 3350).unwrap().is_empty());

    let mut peer = fixture().active.take().unwrap();
    peer.reservation.id = "synthetic-hospital-grenade-subscriber".into();
    peer.reservation.player = 1;
    peer.pending_shared
        .resize(crate::multiplayer::MAX_SHARED_QUEUE - 1, vec![0]);
    let id = peer.reservation.id.clone();
    engine.peers.insert(id.clone(), peer);

    report_at(
        &mut engine,
        5,
        10,
        Fields {
            yaw: Some(wire::Yaw::new(256).unwrap()),
            primary: Some(primary(3)),
            ..Fields::default()
        },
        Transport::Udp,
        3400,
    )
    .unwrap();
    assert_eq!(
        engine
            .ground_runtime
            .as_ref()
            .unwrap()
            .get(4)
            .unwrap()
            .health_quarter_points,
        300
    );
    assert_eq!(
        engine.peers[&id].pending_shared.len(),
        crate::multiplayer::MAX_SHARED_QUEUE
    );
    assert!(!engine.peers[&id].replication_backlogged);
    assert!(turret(&engine, 5).yaw().is_none());
    assert!(turret(&engine, 5).grant.as_ref().unwrap().primary.is_none());
}

#[test]
fn indexed_hospital_aim_waits_for_emplacement_creation() {
    let mut engine = fixture();
    enable_synthetic_hospital_turrets(&mut engine);
    let mounted = mount(&mut engine, 5, 1000).unwrap();
    let mut loading = fixture().active.take().unwrap();
    loading.reservation.id = "synthetic-hospital-loading".into();
    loading.reservation.player = 1;
    loading.emplacement_creation = None;
    // The ordinary history relay can queue this real Character3 + family13
    // grant frame before the recipient has created its emplacements.
    loading.queue_shared(protocol::decode_hex(&mounted[0].payload_hex));
    let id = loading.reservation.id.clone();
    engine.peers.insert(id.clone(), loading);
    let fields = Fields {
        yaw: Some(wire::Yaw::new(256).unwrap()),
        primary: Some(primary(3)),
        ..Fields::default()
    };
    report(&mut engine, 5, 10, fields, Transport::Udp).unwrap();
    assert_eq!(engine.peers[&id].pending_shared.len(), 2);
    let loading = engine.peers.get_mut(&id).unwrap();
    let queued = loading.pending_shared.back().unwrap().clone();
    let capacity = crate::multiplayer::MAX_SHARED_QUEUE;
    loading.pending_shared.resize(capacity, queued);
    assert!(engine.drain_shared(Vec::new(), 1).unwrap().is_empty());
    assert_eq!(turret(&engine, 5).yaw(), fields.yaw.map(wire::Yaw::radians));
    let gunner = engine.active.take().unwrap();
    engine.peers.insert(gunner.reservation.id.clone(), gunner);
    engine.active = Some(engine.peers.remove(&id).unwrap());
    let creation = first_emplacement_reply(&mut engine).unwrap();
    let loading = engine.active.as_ref().unwrap();
    assert!(loading.emplacement_creation.is_some());
    assert_eq!(loading.ordinary_shared_len(), capacity);
    assert_eq!(loading.hospital_bootstrap, capacity..capacity + 2);
    let mut deliveries = engine.drain_shared(creation, 1).unwrap();
    loop {
        let batch = engine.drain_shared(Vec::new(), 1).unwrap();
        if batch.is_empty() {
            break;
        }
        deliveries.extend(batch);
    }
    let masks = deliveries
        .iter()
        .map(|message| {
            let wire = protocol::decode_hex(&message.payload_hex);
            replication::ObjectUpdate::decode_with_profile(&wire, engine.wire_profile)
                .unwrap()
                .header
                .object_type_mask
        })
        .collect::<Vec<_>>();
    assert_eq!(masks[0], (1 << 3) | (1 << 7) | (1 << 8) | (1 << 13));
    assert_eq!(masks[1], (1 << 3) | (1 << 13));
    assert_eq!(masks[2..], vec![1 << 13; capacity + 1]);
    let expected = wire::encode_updates(
        (capacity + 6) as u32,
        1021,
        &[
            ServerUpdate {
                index: 5,
                fields,
                definition: Some(turret(&engine, 5).definition(true)),
            },
            ServerUpdate {
                index: 6,
                fields: Fields::default(),
                definition: Some(turret(&engine, 6).definition(false)),
            },
        ],
        engine.wire_profile,
    )
    .unwrap();
    assert_eq!(
        deliveries[capacity + 1].payload_hex,
        protocol::encode_hex(&expected[0])
    );
    let loading = engine.active.as_ref().unwrap();
    assert_eq!(loading.hospital_bootstrap, 0..0);
    assert_eq!(loading.ordinary_shared_len(), 0);
}

fn first_emplacement_reply(
    engine: &mut Engine<Vec<u8>>,
) -> Result<Vec<OutboundMessage>, &'static str> {
    let bytes = replication::ObjectUpdate {
        header: replication::UpdateHeader {
            sequence: 10,
            nak_sequence: 0,
            client_index: 0,
            object_type_mask: 0,
            timestamp_ms: 1021,
        },
        wire: &[],
    }
    .encode_empty_with_profile(engine.wire_profile)
    .unwrap();
    dispatch(engine, &bytes, 1021)
}

#[test]
fn indexed_hospital_bootstrap_preserves_the_ordinary_queue_limit() {
    let mut actor = fixture().active.take().unwrap();
    let ordinary_limit = crate::multiplayer::MAX_SHARED_QUEUE;
    let total_limit = ordinary_limit + MAX_LATE_JOIN_PACKETS;
    actor.pending_shared.resize(ordinary_limit - 1, vec![1]);
    actor.queue_hospital_bootstrap(vec![vec![2]; MAX_LATE_JOIN_PACKETS]);
    actor.queue_shared(vec![3]);
    assert_eq!(actor.ordinary_shared_len(), ordinary_limit);
    assert_eq!(actor.pending_shared.len(), total_limit);
    assert_eq!(actor.pending_shared.back(), Some(&vec![3]));
    actor.queue_shared(vec![4]);
    assert!(actor.replication_backlogged);
    assert_eq!(actor.pending_shared.len(), total_limit);
}

#[test]
fn indexed_hospital_failed_creation_record_keeps_bootstrap_out_of_the_fifo() {
    let mut engine = fixture();
    enable_synthetic_hospital_turrets(&mut engine);
    let loading = engine.active.as_mut().unwrap();
    loading.emplacement_creation = None;
    loading.queue_shared(vec![1]);
    engine.max_log = engine.written;
    assert!(matches!(
        first_emplacement_reply(&mut engine),
        Err("log_limit_reached")
    ));
    let loading = engine.active.as_ref().unwrap();
    assert!(loading.emplacement_creation.is_none());
    assert_eq!(loading.hospital_bootstrap, 0..0);
    assert_eq!(loading.pending_shared, [vec![1]]);
}

#[test]
fn indexed_hospital_release_revokes_readiness_and_preserves_grant_version() {
    let mut engine = fixture();
    enable_synthetic_hospital_turrets(&mut engine);
    equip_synthetic_hospital_turret(&mut engine, 5);
    let reservation_id = engine.active.as_ref().unwrap().reservation.id.clone();
    let reply = engine.handle(
        Request::Release {
            v: BRIDGE_VERSION,
            request_id: "synthetic-hospital-release".into(),
            reservation_id,
        },
        Duration::from_millis(1030),
        1,
    );
    assert!(reply.ok, "{:?}", reply.error);
    assert!(turret(&engine, 5).grant.is_none());
    assert_eq!(turret(&engine, 5).version, 3);
}

#[test]
fn indexed_hospital_failed_mount_record_does_not_consume_version() {
    let mut engine = fixture();
    enable_synthetic_hospital_turrets(&mut engine);
    engine.max_log = engine.written;
    assert!(mount(&mut engine, 5, 1000).is_err());
    assert!(engine.active.as_ref().unwrap().mounted_seat.is_none());
    assert_eq!(turret(&engine, 5).version, 2);
    assert!(turret(&engine, 5).grant.is_none());
}

#[test]
fn indexed_hospital_rule_source_matches_attested_archive_and_exact_vehicle_type() {
    let source = Source {
        structure_sha256: "1".repeat(64),
        item_catalog_sha256: "2".repeat(64),
        retail_elf_sha256: "3".repeat(64),
        retail_archive_sha256: "4".repeat(64),
        vehicle_type_token: 17,
        seat_pose_sha256: "5".repeat(64),
        wire_proof_sha256: "6".repeat(64),
    };
    let mut provenance = json!({
        "catalog_sha256": source.item_catalog_sha256,
        "source_archive_sha256": source.retail_archive_sha256,
    });
    let matches = |token, provenance: &serde_json::Value| {
        source.matches(
            Some(&source.structure_sha256),
            &source.retail_elf_sha256,
            token,
            provenance,
        )
    };
    assert!(matches(17, &provenance));
    assert!(!matches(18, &provenance));
    assert!(!matches(0, &provenance));
    provenance["source_archive_sha256"] = json!("7".repeat(64));
    assert!(!matches(17, &provenance));
    provenance
        .as_object_mut()
        .unwrap()
        .remove("source_archive_sha256");
    assert!(!matches(17, &provenance));
}

#[test]
fn indexed_hospital_rejects_equipment_for_unpopulated_slot() {
    let mut engine = fixture();
    enable_synthetic_hospital_turrets(&mut engine);
    equip_synthetic_hospital_turret(&mut engine, 5);
    let turret = turret(&engine, 5);
    let undefined = InventoryItem {
        gear_slot: 2,
        ..primary(3)
    };
    for fields in [
        Fields {
            primary: Some(undefined),
            ..Fields::default()
        },
        Fields {
            secondary: Some(undefined),
            ..Fields::default()
        },
    ] {
        assert!(turret.report(fields).is_err());
    }
}

/// Ask for `seat` of a hospital. The v1.0 client changes seats with this same
/// request, without leaving its seat first.
fn ask_seat(engine: &mut Engine<Vec<u8>>, index: u16, seat: u32, now: u64) -> Vec<OutboundMessage> {
    let player = engine.active.as_ref().unwrap().reservation.player;
    let mut wire = 0x0216u16.to_be_bytes().to_vec();
    for word in [
        0x0d00_0000 | u32::from(index),
        seat,
        0x0380_0000 | u32::from(player),
    ] {
        wire.extend(word.to_be_bytes());
    }
    dispatch(engine, &wire, now).unwrap()
}

/// The same request through the bridge, which also delivers what it sends to the
/// other players. Returns player 0's and player 1's update.
fn ask_seat_relayed(engine: &mut Engine<Vec<u8>>, seat: u32, now: u64) -> [Vec<Vec<u8>>; 2] {
    let reservation = &engine.active.as_ref().unwrap().reservation;
    let mut wire = 0x0216u16.to_be_bytes().to_vec();
    for word in [0x0d00_0005, seat, 0x0380_0000] {
        wire.extend(word.to_be_bytes());
    }
    let request = Request::Event {
        v: BRIDGE_VERSION,
        request_id: format!("synthetic-seat-change-{now}"),
        reservation_id: reservation.id.clone(),
        world_id: reservation.world,
        player_id: reservation.player,
        transport: Transport::Udp,
        direction: Direction::ClientToServer,
        rt_type: 0x3d,
        plugin_id: Some(1),
        payload_hex: protocol::encode_hex(&wire),
    };
    let reply = engine.handle(request, Duration::from_millis(now), 1);
    assert!(reply.ok, "{:?}", reply.error);
    [0, 1].map(|player| {
        let own = reply.messages.iter().filter(|m| m.player_id == player);
        own.map(|m| protocol::decode_hex(&m.payload_hex)).collect()
    })
}

fn seat_of(engine: &Engine<Vec<u8>>) -> (Option<u16>, Option<u8>) {
    let actor = engine.active.as_ref().unwrap();
    (actor.mounted_bunker, actor.mounted_seat)
}

/// The last recorded player event.
fn last_event(engine: &Engine<Vec<u8>>) -> serde_json::Value {
    let log = std::str::from_utf8(&engine.writer).unwrap();
    let mut rows = log.lines().rev().map(|line| {
        let row: serde_json::Value = serde_json::from_str(line).unwrap();
        row
    });
    rows.find(|row| row["op"] == "event").unwrap()
}

/// Player 1, ready for updates, in `seat` of hospital 5.
fn other_occupant(engine: &mut Engine<Vec<u8>>, seat: u8) -> String {
    let mut other = fixture().active.take().unwrap();
    other.reservation.id = "synthetic-hospital-occupant".into();
    other.reservation.player = 1;
    other.mounted_bunker = Some(5);
    other.mounted_seat = Some(seat);
    let id = other.reservation.id.clone();
    engine.peers.insert(id.clone(), other);
    id
}

/// The one update a seat change of player 0 in hospital 5 sends to everyone:
/// the new seat, who owns the hospital and its gun, and the gun's equipment
/// when the player takes it.
fn seat_update(
    engine: &Engine<Vec<u8>>,
    seat: u8,
    (owner, turret_owner): (u16, u16),
    grant: Option<u8>,
    now: u32,
) -> Vec<u8> {
    crate::replication::AlphaSeatTransition {
        sequence: engine.active.as_ref().unwrap().outbound_sequence,
        timestamp_ms: now,
        action: crate::replication::AlphaSeatAction::Mount {
            seat,
            client_index: 0,
        },
    }
    .encode_bunker_with_definition(
        5,
        0,
        Some(crate::replication::AlphaVehicleOwnership {
            owner,
            turret_owner,
        }),
        grant.map(|version| InventoryDefinition {
            version,
            items: [Some(4), Some(5), None],
        }),
        engine.wire_profile,
    )
    .unwrap()
}

/// An update without its header, which differs per recipient.
fn body(wire: &[u8], engine: &Engine<Vec<u8>>) -> Vec<u8> {
    wire[engine.wire_profile.header_bits().div_ceil(8)..].to_vec()
}

#[test]
fn a_seated_player_changes_to_the_gun_and_back_inside() {
    let mut engine = fixture();
    enable_synthetic_hospital_turrets(&mut engine);
    let other = other_occupant(&mut engine, 3);
    assert!(!ask_seat(&mut engine, 5, 12, 1000).is_empty());
    // A client inside reports no position near the mount point.
    let actor = engine.active.as_mut().unwrap();
    actor.tracking.server_position(
        crate::replication::CharacterPosition {
            x: 99.,
            y: 0.,
            z: 0.,
        },
        crate::player_tracking::PositionOrigin::ServerMount,
        1001,
    );
    engine.peers.get_mut(&other).unwrap().pending_shared.clear();

    let check = |engine: &Engine<Vec<u8>>, [own, relayed]: [Vec<Vec<u8>>; 2], expected: Vec<u8>| {
        assert_eq!((own.len(), relayed.len()), (1, 1));
        assert_eq!(own[0], expected);
        assert_eq!(body(&relayed[0], engine), body(&expected, engine));
        let event = last_event(engine);
        assert_eq!(event["gameplay_denial"], serde_json::Value::Null);
        assert_eq!(event["decoded"]["seat_change"], true);
    };

    // To the gun: the answer is that of boarding at the gun.
    let sent = ask_seat_relayed(&mut engine, 0, 1010);
    assert_eq!(seat_of(&engine), (Some(5), Some(0)));
    let expected = seat_update(&engine, 0, (0, 0), Some(3), 1010);
    check(&engine, sent, expected);
    let equip = Fields {
        yaw: Some(wire::Yaw::new(256).unwrap()),
        primary: Some(primary(3)),
        ..Fields::default()
    };
    report(&mut engine, 5, 10, equip, Transport::Udp).unwrap();
    let gunner = engine.active.as_ref().unwrap();
    assert!(turret(&engine, 5).primary_for(gunner).is_some());
    engine.peers.get_mut(&other).unwrap().pending_shared.clear();

    // The other occupant's seat is taken; the player keeps the gun.
    assert!(ask_seat(&mut engine, 5, 3, 1030).is_empty());
    assert_eq!(
        last_event(&engine)["gameplay_denial"],
        "bunker_seat_occupied"
    );
    assert_eq!(seat_of(&engine), (Some(5), Some(0)));
    let gunner = engine.active.as_ref().unwrap();
    assert!(turret(&engine, 5).primary_for(gunner).is_some());

    // Back inside: the gun is released and keeps its direction.
    let sent = ask_seat_relayed(&mut engine, 4, 1040);
    assert_eq!(seat_of(&engine), (Some(5), Some(4)));
    let expected = seat_update(&engine, 4, (0, u16::MAX), None, 1040);
    check(&engine, sent, expected);
    assert!(!turret(&engine, 5).has_grant());
    assert_eq!(turret(&engine, 5).yaw(), equip.yaw.map(wire::Yaw::radians));
    report_at(&mut engine, 5, 11, equip, Transport::Udp, 1045).unwrap();
    assert_eq!(
        last_event(&engine)["gameplay_denial"],
        "hospital_turret_requires_living_exclusive_owner"
    );

    // From one inside seat to another.
    let sent = ask_seat_relayed(&mut engine, 12, 1050);
    assert_eq!(seat_of(&engine), (Some(5), Some(12)));
    let expected = seat_update(&engine, 12, (0, u16::MAX), None, 1050);
    check(&engine, sent, expected);

    // The other occupant can take the free gun now, and is given it anew.
    let first = engine.active.take().unwrap();
    engine.active = engine.peers.remove(&other);
    engine.peers.insert(first.reservation.id.clone(), first);
    assert!(!ask_seat(&mut engine, 5, 0, 1060).is_empty());
    assert_eq!(turret(&engine, 5).version, 4);
    let ownership = engine.bunker_ownership_after(5, u16::MAX, None);
    assert_eq!((ownership.owner, ownership.turret_owner), (1, 1));
}

#[test]
fn a_refused_seat_change_leaves_the_player_seated() {
    for (case, index, seat, reason) in [
        ("gunner", 5, 0, "bunker_seat_occupied"),
        ("no gun", 5, 0, "bunker_turret_authority_unavailable"),
        ("wreck", 5, 0, "bunker_not_operational"),
        ("wreck", 5, 4, "bunker_not_operational"),
        ("dead", 5, 4, "bunker_mount_requires_ready_living_actor"),
        ("", 5, 13, "invalid_bunker_seat"),
        // Another bunker is left and boarded on foot.
        ("", 6, 0, "must_exit_current_seat"),
        ("", 6, 12, "must_exit_current_seat"),
    ] {
        let mut engine = fixture();
        enable_synthetic_hospital_turrets(&mut engine);
        assert!(!ask_seat(&mut engine, 5, 12, 1000).is_empty());
        match case {
            "gunner" => {
                other_occupant(&mut engine, 0);
            }
            "no gun" => {
                let world = engine.bunker_world.as_mut().unwrap();
                world.hospital_turrets.clear();
            }
            "wreck" => crate::structures::domination_bunker_seat_tests::wreck(&mut engine, 5),
            "dead" => {
                engine.active.as_mut().unwrap().life =
                    CharacterLife::AwaitingRespawn { generation: 1 }
            }
            _ => (),
        }
        assert!(
            ask_seat(&mut engine, index, seat, 1010).is_empty(),
            "{case} {seat}"
        );
        assert_eq!(last_event(&engine)["gameplay_denial"], reason);
        assert_eq!(seat_of(&engine), (Some(5), Some(12)), "{case} {seat}");
        let turrets = &engine.bunker_world.as_ref().unwrap().hospital_turrets;
        assert!(turrets.values().all(|turret| !turret.has_grant()));
    }
}

#[test]
fn seats_change_in_a_full_bunker() {
    let mut engine = fixture();
    enable_synthetic_hospital_turrets(&mut engine);
    assert!(!ask_seat(&mut engine, 5, 12, 1000).is_empty());
    // Eleven others take the seats 1 to 11: twelve is the most it holds.
    for seat in 1..12 {
        let id = other_occupant(&mut engine, seat);
        let mut other = engine.peers.remove(&id).unwrap();
        other.reservation.id = format!("{id}-{seat}");
        other.reservation.player = seat.into();
        engine.peers.insert(other.reservation.id.clone(), other);
    }
    assert!(!ask_seat(&mut engine, 5, 0, 1010).is_empty());
    assert_eq!(seat_of(&engine), (Some(5), Some(0)));
    assert!(!ask_seat(&mut engine, 5, 12, 1020).is_empty());
    assert_eq!(seat_of(&engine), (Some(5), Some(12)));
}

#[test]
fn only_a_change_to_the_gun_waits_for_room_in_every_queue() {
    let mut engine = fixture();
    enable_synthetic_hospital_turrets(&mut engine);
    let other = other_occupant(&mut engine, 3);
    let fill = |engine: &mut Engine<Vec<u8>>, depth| {
        let queue = &mut engine.peers.get_mut(&other).unwrap().pending_shared;
        queue.clear();
        queue.resize(depth, vec![0]);
    };
    assert!(!ask_seat(&mut engine, 5, 12, 1000).is_empty());
    fill(&mut engine, crate::multiplayer::MAX_SHARED_QUEUE);
    assert!(ask_seat(&mut engine, 5, 0, 1010).is_empty());
    assert_eq!(seat_of(&engine), (Some(5), Some(12)));
    assert!(!turret(&engine, 5).has_grant());

    fill(&mut engine, 0);
    assert!(!ask_seat(&mut engine, 5, 0, 1020).is_empty());
    fill(&mut engine, crate::multiplayer::MAX_SHARED_QUEUE);
    assert!(!ask_seat(&mut engine, 5, 12, 1030).is_empty());
    assert!(!turret(&engine, 5).has_grant());
}

#[test]
fn a_seat_change_that_cannot_be_recorded_changes_nothing() {
    let mut engine = fixture();
    enable_synthetic_hospital_turrets(&mut engine);
    assert!(!mount(&mut engine, 5, 1000).unwrap().is_empty());
    engine.max_log = engine.written;
    let mut wire = 0x0216u16.to_be_bytes().to_vec();
    for word in [0x0d00_0005u32, 12, 0x0380_0000] {
        wire.extend(word.to_be_bytes());
    }
    assert!(dispatch(&mut engine, &wire, 1010).is_err());
    assert_eq!(seat_of(&engine), (Some(5), Some(0)));
    assert!(turret(&engine, 5).has_grant());
}

/// SYNTHETIC: invented emplacement rules bound to the two-hospital fixture
/// under a profile's game type, with three faction variants and six profiles.
mod profile_binding {
    use super::*;
    use crate::structures::domination_bunker_seat_tests::fixture_for_mode;
    use serde_json::{Map, Value};

    const ELF: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const GAME: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
    const STRUCTURES: &str = "1111111111111111111111111111111111111111111111111111111111111111";
    const ITEMS: &str = "2222222222222222222222222222222222222222222222222222222222222222";
    const TOKEN: u32 = 0x00c0_ffee;

    /// Faction list `faction + 1`, local ordinals 22 (primary) and 23 (secondary).
    fn item_ids(faction: u16) -> (u16, u16) {
        let base = ((faction + 1) << 10) + 50;
        (base + 22, base + 23)
    }

    fn items() -> ItemCatalog {
        let mut authored = Map::new();
        let mut weapons = Map::new();
        let mut bullets = Map::new();
        for faction in 0..3_u16 {
            let namespace = format!("FactionItemList{}", faction + 1);
            for (ordinal, kind) in [(22, "primary"), (23, "secondary")] {
                let reference = format!("{namespace}:{ordinal}");
                let name = format!("invented_{kind}_{faction}");
                authored.insert(
                    reference.clone(),
                    json!({"name":name,"authored_ref":reference,"faction_list":namespace,
                        "local_ordinal":ordinal,"wire_item_id":null,"item_type":"kWeapon",
                        "definition":{"group":"weapons","name":name}}),
                );
                weapons.insert(name.clone(), json!({"parameters":{"id":name}}));
            }
            let (primary, _) = item_ids(faction);
            let mut bullet = crate::retail_combat::hospital_primary_tests::combat_catalog_bullet();
            bullet["authored_ref"] = json!(format!("{namespace}:22"));
            bullet["usage"] = json!("hospital_primary");
            bullets.insert(primary.to_string(), bullet);
        }
        let combat = json!({"schema_version":2,"application_id":20231,"status":"synthetic",
            "authority":{"bullet_damage":true,"armor_reduction":true,"body_damage":true,
                "grenade_damage":false,"grenade_physics":false,"healing_schedule":false,
                "ammo_tokens":false},
            "provenance":{"catalog_sha256":ITEMS,"source_archive_sha256":GAME},
            "bullets":bullets,"armor":{},"grenades":{},"healing":{},"unsupported":{},
            "body":(0..16).map(|location| json!({"location":location,"armor_area":0,
                "multiplier":1.0,"incapacitated_multiplier":1.0,"source":{}}))
                .collect::<Vec<_>>(),"limitations":[]});
        let blast = crate::blast_rules::CharacterBlastRules {
            armor_rating_reduction: 0.0,
            armor_prevention_reduction: 0.0,
            hit_location: 0,
            damage_type: 10,
        };
        ItemCatalog::from_value_for_application(
            json!({"schema_version":2,"application_id":20231,
                "build":{"source_archive_sha256":GAME},"items":authored,
                "definitions":{"weapons":weapons}}),
            blast,
            20231,
        )
        .unwrap()
        .with_retail_combat(
            crate::retail_combat::RetailCombatCatalog::from_json(&combat.to_string()).unwrap(),
        )
    }

    fn rules(schema: &str, engine: &Engine<Vec<u8>>) -> Value {
        let world = engine.bunker_world.as_ref().unwrap();
        let spawns = engine.spawn_catalog.as_ref().unwrap();
        let hospital = world.hospital(5).unwrap();
        let variants: Vec<_> = (0..3_u16)
            .map(|faction| {
                let (primary, secondary) = item_ids(faction);
                let source = if u16::from(hospital.faction) == faction {
                    hospital.properties_source.to_string()
                } else {
                    format!("vehicle/invented_{faction}.zpr")
                };
                json!({"faction":faction,"primary_item_id":primary,
                    "secondary_item_id":secondary,"properties_source":source,
                    "seat_node":"gunner_seat","seat_index":0,"turret_index":0,
                    "seat_pose_scope":"retail_root0_identity_fallback","occupant_visible":false})
            })
            .collect();
        let placements: Vec<_> = [5, 6]
            .map(|index| {
                let row = world.hospital(index).unwrap();
                json!({"object_index":index,"spawn_index":row.spawn_index,
                    "spawn_token":spawns.point(row.spawn_index).unwrap().token,
                    "faction":row.faction})
            })
            .into();
        let active = json!({"map_name":spawns.map_name(),
            "spawn_catalog_sha256":spawns.source_sha256().unwrap(),
            "placements":placements});
        let mut profiles = vec![active];
        profiles.extend((0..5).map(|other| {
            json!({"map_name":format!("invented_map_{other}"),
                "spawn_catalog_sha256":format!("{other}").repeat(64),
                "placements":[{"object_index":0,"spawn_index":3,"spawn_token":9,"faction":0}]})
        }));
        json!({"schema":schema,
            "source":{"structure_sha256":STRUCTURES,"item_catalog_sha256":ITEMS,
                "retail_elf_sha256":ELF,"retail_archive_sha256":GAME,"vehicle_type_token":TOKEN,
                "seat_pose_sha256":"3".repeat(64),"wire_proof_sha256":"4".repeat(64)},
            "variants":variants,"profiles":profiles})
    }

    fn engine(game_type: u8) -> Engine<Vec<u8>> {
        let mut engine = fixture_for_mode(game_type);
        engine
            .bunker_world
            .as_mut()
            .unwrap()
            .set_synthetic_hospital_source(STRUCTURES, TOKEN);
        engine.item_catalog = std::sync::Arc::new(items());
        engine
    }

    fn bind(engine: &Engine<Vec<u8>>, rules: &Value) -> std::io::Result<BTreeMap<u16, Runtime>> {
        qualify(
            &serde_json::to_vec(rules).unwrap(),
            engine.bunker_world.as_ref().unwrap(),
            engine.spawn_catalog.as_ref().unwrap(),
            &engine.item_catalog,
            ELF,
        )
    }

    #[test]
    fn each_mode_binds_only_its_own_hospital_turret_schema() {
        for (game_type, own, other) in [
            (
                1,
                "mag_acquisition_hospital_turrets_v1",
                "mag_domination_hospital_turrets_v1",
            ),
            (
                2,
                "mag_domination_hospital_turrets_v1",
                "mag_acquisition_hospital_turrets_v1",
            ),
        ] {
            let engine = engine(game_type);
            let bound = bind(&engine, &rules(own, &engine)).unwrap();
            assert_eq!(bound.keys().copied().collect::<Vec<_>>(), [5, 6]);
            let (primary, secondary) = item_ids(0);
            assert_eq!(bound[&5], Runtime::new(primary, Some(secondary)));
            assert!(bind(&engine, &rules(other, &engine)).is_err(), "{own}");
        }
    }

    #[test]
    fn acquisition_rules_must_cover_every_field_hospital_and_its_spawn() {
        let engine = engine(1);
        let mut partial = rules("mag_acquisition_hospital_turrets_v1", &engine);
        partial["profiles"][0]["placements"]
            .as_array_mut()
            .unwrap()
            .pop();
        assert!(bind(&engine, &partial).is_err());
        let mut moved = rules("mag_acquisition_hospital_turrets_v1", &engine);
        moved["profiles"][0]["placements"][0]["spawn_token"] = json!(999);
        assert!(bind(&engine, &moved).is_err());
        let mut absent = rules("mag_acquisition_hospital_turrets_v1", &engine);
        absent["profiles"][0]["spawn_catalog_sha256"] = json!("9".repeat(64));
        assert!(bind(&engine, &absent).is_err());
    }

    /// A qualified Acquisition field hospital grants seat 0 with the
    /// projected primary and secondary definition, as Domination does.
    #[test]
    fn a_bound_acquisition_field_hospital_turret_grants_its_seat() {
        let mut engine = engine(1);
        assert!(mount(&mut engine, 5, 1000).unwrap().is_empty());
        let record = String::from_utf8_lossy(&engine.writer).to_string();
        assert!(record.contains("bunker_turret_authority_unavailable"));
        let bound = bind(
            &engine,
            &rules("mag_acquisition_hospital_turrets_v1", &engine),
        )
        .unwrap();
        engine.bunker_world.as_mut().unwrap().hospital_turrets = bound;
        assert!(!mount(&mut engine, 5, 1001).unwrap().is_empty());
        let actor = engine.active.as_ref().unwrap();
        assert_eq!(
            (actor.mounted_bunker, actor.mounted_seat),
            (Some(5), Some(0))
        );
        assert_eq!(turret(&engine, 5).version, 3);
        assert!(turret(&engine, 5).grant_matches(actor));
    }
}

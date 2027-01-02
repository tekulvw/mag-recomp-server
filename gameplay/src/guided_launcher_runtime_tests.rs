//! Native-wire interoperability checks over the existing typed projectile world.
use super::*;
use crate::spawn_progression::dispatch;
pub(crate) fn synthetic_variants() -> [crate::guided_launchers::Variant; 3] {
    let stock = infantry_rockets::tests::synthetic_catalog();
    std::array::from_fn(|f| {
        let base = stock.variants()[f];
        crate::guided_launchers::Variant {
            faction: base.faction,
            item_id: base.item_id + 10,
            stock_sight_item_id: base.stock_sight_item_id + 10,
            ammo_token: base.ammo_token,
            weapon: infantry_rockets::Weapon {
                initial_magazine_count: 3,
                ..base.weapon
            },
            flight: infantry_rockets::Flight {
                radius_m: 0.05,
                capsule_spine_local_xyz: [0., 0., 0.05],
                speed_mps: 60.,
                armed_time_seconds: 0.1,
                auto_explode_distance_m: 150.,
                lifetime_seconds: 10.,
                age_grace_seconds: 2.,
            },
            blast: base.blast,
            steering: crate::guided_launcher_motion::Steering {
                guided_decision_min_seconds: 0.01,
                guided_decision_max_seconds: 0.1,
                guided_max_direction_change: 0.07,
                dumb_decision_min_seconds: 0.01,
                dumb_decision_max_seconds: 0.01,
                dumb_direction_change_min: 0.005,
                dumb_direction_change_max: 0.005,
                dumb_cruise_range_m: 2.,
                dumb_max_range_m: 150.,
            },
        }
    })
}

fn fixture() -> Engine<Vec<u8>> {
    let mut engine = super::tests::fixture();
    let variants = synthetic_variants();
    let actor = engine.active.as_mut().unwrap();
    let v = variants[usize::from(actor.reservation.character.faction)];
    let kit = actor.spawned_loadout.as_mut().unwrap();
    kit.inventories[usize::from(kit.handle.inventory_index)].slots[3] = Some(v.item_id);
    kit.inventories[usize::from(kit.handle.inventory_index)].slots[21] =
        Some(v.stock_sight_item_id);
    actor.reservation.character.skills = Some([1 << 25, 0, 0, 0, 0]);
    engine.guided_launchers = Some(Arc::new(crate::guided_launchers::Catalog::synthetic(
        variants,
    )));
    engine
}

#[test]
fn rocket_death_guided_and_dumb_keep_the_guided_launch_item() {
    for target in [u32::MAX, 0x0180_0000] {
        let mut engine = fixture();
        tests::lethal_target(&mut engine);
        let request = wire(&engine, 3, target);
        assert!(!dispatch(&mut engine, &request, 1000).unwrap().is_empty());
        let flight = engine.active.as_ref().unwrap().infantry_rocket_state.slots[3]
            .as_ref()
            .unwrap()
            .flight
            .clone();
        assert_eq!(flight.source.item, 1099);
        engine
            .finish_infantry_rocket(
                &flight,
                [1.25, 2.5, 1.25],
                "contact",
                None,
                Duration::from_millis(1500),
                1,
            )
            .unwrap();
        tests::assert_rocket_death(&engine, &[1, 255, 0, 0, 0, 1, 2, 0, 0, 4, 75, 0]);
    }
}
fn wire(engine: &Engine<Vec<u8>>, slot: u16, target: u32) -> Vec<u8> {
    let player = engine.active.as_ref().unwrap().reservation.player;
    let mut bits = replication::BitWriter::with_profile(engine.wire_profile);
    bits.write(0x0210, 16).unwrap();
    for v in [1.25_f32, 2.5, 0.125, 0., 0., 0., 1., 0., 0., 0.] {
        bits.write(v.to_bits(), 32).unwrap();
    }
    for (v, n) in [
        (3, 8),
        (511, 10),
        (target, 32),
        (0x0380_0000 | u32::from(player), 32),
        (u32::from(player), 16),
        (u32::from(slot), 16),
        (0, 6),
    ] {
        bits.write(v, n).unwrap();
    }
    bits.finish()
}
fn aim(
    engine: &mut Engine<Vec<u8>>,
    target: u32,
    state: u8,
    now: u64,
) -> Result<Vec<OutboundMessage>, &'static str> {
    let mut bytes = vec![2, 0x29];
    bytes.extend(target.to_be_bytes());
    bytes.push(state);
    dispatch(engine, &bytes, now)
}
fn count_24(engine: &Engine<Vec<u8>>) -> usize {
    engine
        .active
        .as_ref()
        .unwrap()
        .pending_shared
        .iter()
        .filter(|wire| {
            replication::ObjectUpdate::decode_with_profile(wire, engine.wire_profile)
                .is_ok_and(|u| u.header.object_type_mask == 2)
        })
        .count()
}
#[test]
fn guided_unlocked_sentinel_uses_dumb_and_finite_refire_budget_without_lock_gate() {
    let mut e = fixture();
    for (slot, now) in [(0, 1000), (1, 1550), (2, 2100)] {
        let w = wire(&e, slot, u32::MAX);
        dispatch(&mut e, &w, now).unwrap();
        let f = &e.active.as_ref().unwrap().infantry_rocket_state.slots[usize::from(slot)]
            .as_ref()
            .unwrap()
            .flight;
        assert!(matches!(f.motion, FlightMotion::Guided(_)));
        assert!(f.guided_target.is_none());
    }
    assert_eq!(
        e.active
            .as_ref()
            .unwrap()
            .infantry_rocket_state
            .guided_budget
            .unwrap()
            .rounds
            .remaining(),
        0
    );
    // A spent budget still admits the shot, since the client may have
    // refilled unseen; it stays at zero.
    let fourth = wire(&e, 3, u32::MAX);
    dispatch(&mut e, &fourth, 2650).unwrap();
    let state = &e.active.as_ref().unwrap().infantry_rocket_state;
    assert!(state.occupies(3));
    assert_eq!(state.guided_budget.unwrap().rounds.remaining(), 0);
    let actor = e.active.as_ref().unwrap();
    let candidate = State::refill_for(actor, e.equipped_launcher(actor).unwrap()).unwrap();
    assert_eq!(candidate.guided_budget.unwrap().rounds.remaining(), 3);
}
#[test]
fn guided_target_is_captured_independently_of_aim_and_warning_counts_do_not_duplicate() {
    let mut e = fixture();
    let target = 0x0100_0000;
    aim(&mut e, target, 1, 900).unwrap();
    let before = count_24(&e);
    assert!(before > 0);
    aim(&mut e, target, 1, 901).unwrap();
    assert_eq!(count_24(&e), before);
    let w = wire(&e, 0, target);
    dispatch(&mut e, &w, 1000).unwrap();
    assert!(
        e.active.as_ref().unwrap().infantry_rocket_state.slots[0]
            .as_ref()
            .unwrap()
            .flight
            .guided_target
            .is_some()
    );
    let raised = count_24(&e);
    assert!(raised > before);
    aim(&mut e, target, 0, 1001).unwrap();
    assert_eq!(
        count_24(&e),
        raised,
        "in-flight state2 remains after aim clear"
    );
    let f = e.active.as_ref().unwrap().infantry_rocket_state.slots[0]
        .as_ref()
        .unwrap()
        .flight
        .clone();
    e.retire_infantry_rocket(&f, "synthetic_terminal", Duration::from_millis(1100), 1)
        .unwrap();
    e.tick_guided_warnings(Duration::from_millis(1100), 1)
        .unwrap();
    assert!(count_24(&e) > raised);
}
#[test]
fn guided_foreign_world_stale_allocation_and_zero_health_are_fenced() {
    let mut e = fixture();
    let target = e.guided_target(1, 0x0100_0000).unwrap();
    assert_eq!(
        e.guided_target(99, 0x0100_0000).unwrap_err(),
        "guided_target_world_mismatch"
    );
    assert!(e.guided_target(1, 0x0112_0000).is_err());
    e.ground_runtime.as_mut().unwrap().reset().unwrap();
    assert!(e.guided_anchor(&target).is_none());
    e.active.as_mut().unwrap().life = CharacterLife::Alive {
        generation: 4,
        health_quarter_points: 0,
    };
    aim(&mut e, 0x0100_0000, 2, 900).unwrap();
    assert_eq!(count_24(&e), 0);
}
#[test]
fn guided_record_failure_preserves_launch_budget_slot_and_aim_warning_state() {
    let mut e = fixture();
    let w = wire(&e, 0, 0x0100_0000);
    e.max_log = e.written;
    assert_eq!(dispatch(&mut e, &w, 1000).unwrap_err(), "log_limit_reached");
    let state = &e.active.as_ref().unwrap().infantry_rocket_state;
    assert!(state.guided_budget.is_none());
    assert!(!state.occupies(0));
    assert_eq!(count_24(&e), 0);
    let mut e = fixture();
    e.max_log = e.written;
    assert_eq!(
        aim(&mut e, 0x0100_0000, 2, 900).unwrap_err(),
        "log_limit_reached"
    );
    assert_eq!(e.guided_warnings, Default::default());
    assert_eq!(count_24(&e), 0);
}

#[test]
fn guided_all_factions_require_owned_skill_and_matching_sight_without_stock_rules() {
    for faction in 0..3 {
        let mut e = fixture();
        let item = (u16::from(faction) + 1) * 1024 + 75;
        let v = *e
            .guided_launchers
            .as_ref()
            .unwrap()
            .variant(faction, item)
            .unwrap();
        let actor = e.active.as_mut().unwrap();
        actor.reservation.character.faction = faction;
        let kit = actor.spawned_loadout.as_mut().unwrap();
        let inv = usize::from(kit.handle.inventory_index);
        kit.inventories[inv].slots[3] = Some(v.item_id);
        kit.inventories[inv].slots[21] = Some(v.stock_sight_item_id);
        actor.reservation.character.skills = Some([0; 5]);
        e.infantry_rockets = None;
        let w = wire(&e, 0, u32::MAX);
        dispatch(&mut e, &w, 1000).unwrap();
        assert!(!e.active.as_ref().unwrap().infantry_rocket_state.occupies(0));
        let actor = e.active.as_mut().unwrap();
        actor.reservation.character.skills = Some([1 << 25, 0, 0, 0, 0]);
        actor.spawned_loadout.as_mut().unwrap().inventories[inv].slots[21] = None;
        dispatch(&mut e, &w, 1001).unwrap();
        assert!(!e.active.as_ref().unwrap().infantry_rocket_state.occupies(0));
        // The refused launch handed slot 0 back; deliver that before reuse.
        e.drain_shared(Vec::new(), 1).unwrap();
        e.active
            .as_mut()
            .unwrap()
            .spawned_loadout
            .as_mut()
            .unwrap()
            .inventories[inv]
            .slots[21] = Some(v.stock_sight_item_id);
        dispatch(&mut e, &w, 1002).unwrap();
        assert!(e.active.as_ref().unwrap().infantry_rocket_state.occupies(0));
    }
}
#[test]
fn guided_depot_rules_without_1793_still_require_the_matching_sight() {
    for faction in 0..3 {
        let mut e = fixture();
        let item = (u16::from(faction) + 1) * 1024 + 75;
        let catalog = e.guided_launchers.take().unwrap();
        let v = *catalog.variant(faction, item).unwrap();
        let variants = std::array::from_fn(|f| {
            *catalog
                .variant(f as u8, (f as u16 + 1) * 1024 + 75)
                .unwrap()
        });
        e.guided_launchers = Some(Arc::new(crate::guided_launchers::Catalog::synthetic_v212(
            variants,
        )));
        let actor = e.active.as_mut().unwrap();
        actor.reservation.character.faction = faction;
        // 2.12 Skill 25 is a modifier: owning it or not changes nothing here.
        actor.reservation.character.skills = Some([0; 5]);
        let kit = actor.spawned_loadout.as_mut().unwrap();
        let inv = usize::from(kit.handle.inventory_index);
        kit.inventories[inv].slots[3] = Some(v.item_id);
        kit.inventories[inv].slots[21] = None;
        e.infantry_rockets = None;
        let w = wire(&e, 0, u32::MAX);
        dispatch(&mut e, &w, 1000).unwrap();
        assert!(!e.active.as_ref().unwrap().infantry_rocket_state.occupies(0));
        e.drain_shared(Vec::new(), 1).unwrap();
        e.active
            .as_mut()
            .unwrap()
            .spawned_loadout
            .as_mut()
            .unwrap()
            .inventories[inv]
            .slots[21] = Some(v.stock_sight_item_id);
        dispatch(&mut e, &w, 1001).unwrap();
        assert!(e.active.as_ref().unwrap().infantry_rocket_state.occupies(0));
        assert!(matches!(
            e.equipped_launcher(e.active.as_ref().unwrap()),
            Ok(EquippedLauncher::Guided(_))
        ));
    }
}
#[test]
fn guided_unsupported_target_does_not_silently_select_dumb_or_consume_ammo() {
    let mut e = fixture();
    for target in [0x2100_0000, 0x0380_0001, 0x0100_ffff] {
        let w = wire(&e, 0, target);
        dispatch(&mut e, &w, 1000).unwrap();
        let state = &e.active.as_ref().unwrap().infantry_rocket_state;
        assert!(!state.occupies(0));
        assert!(state.guided_budget.is_none());
    }
}
#[test]
fn guided_refused_terminal_or_retire_keeps_independent_flight_warning() {
    for retire in [false, true] {
        let mut e = fixture();
        let w = wire(&e, 0, 0x0100_0000);
        dispatch(&mut e, &w, 1000).unwrap();
        let f = e.active.as_ref().unwrap().infantry_rocket_state.slots[0]
            .as_ref()
            .unwrap()
            .flight
            .clone();
        let ledger = e.guided_warnings.clone();
        let published = count_24(&e);
        e.max_log = e.written;
        let result = if retire {
            e.retire_infantry_rocket(&f, "synthetic_retire", Duration::from_millis(1100), 1)
        } else {
            e.finish_infantry_rocket(
                &f,
                [1.25, 2.5, 2.5],
                "synthetic_contact",
                None,
                Duration::from_millis(1100),
                1,
            )
            .map(|_| ())
        };
        assert_eq!(result.unwrap_err(), "log_limit_reached");
        assert_eq!(e.guided_warnings, ledger);
        let actor = e.active.as_ref().unwrap();
        assert_eq!(
            actor
                .infantry_rocket_state
                .guided_targets(actor, e.round_number)
                .count(),
            1
        );
        assert_eq!(count_24(&e), published);
        assert!(
            actor.infantry_rocket_state.slots[0]
                .as_ref()
                .unwrap()
                .cleanup
                .is_none()
        );
    }
}

#[test]
fn guided_warning_budget_refusal_is_before_record_and_launch_commit() {
    let mut e = fixture();
    for _ in 0..crate::multiplayer::MAX_SHARED_QUEUE {
        e.active.as_mut().unwrap().queue_shared(vec![0]);
    }
    let written = e.written;
    let ledger = e.guided_warnings.clone();
    assert_eq!(
        aim(&mut e, 0x0100_0000, 2, 900).unwrap_err(),
        "guided_warning_publication_budget_exceeded"
    );
    assert_eq!(e.written, written);
    assert_eq!(e.guided_warnings, ledger);
    assert!(!e.failed);
    let w = wire(&e, 0, 0x0100_0000);
    assert_eq!(
        dispatch(&mut e, &w, 1000).unwrap_err(),
        "guided_warning_publication_budget_exceeded"
    );
    assert_eq!(e.written, written);
    let state = &e.active.as_ref().unwrap().infantry_rocket_state;
    assert!(!state.occupies(0));
    assert!(state.guided_budget.is_none());
}
#[test]
fn guided_aim_cleanup_late_observer_and_reused_target_do_not_transfer_warning() {
    let mut e = fixture();
    let batches = e.active.as_ref().unwrap().ground_vehicle_batch;
    e.active.as_mut().unwrap().ground_vehicle_batch = 0;
    aim(&mut e, 0x0100_0000, 2, 900).unwrap();
    assert_eq!(count_24(&e), 0);
    e.active.as_mut().unwrap().ground_vehicle_batch = batches;
    e.tick_guided_warnings(Duration::from_millis(950), 1)
        .unwrap();
    let count = count_24(&e);
    assert!(count > 0);
    e.tick_guided_warnings(Duration::from_millis(1000), 1)
        .unwrap();
    assert_eq!(count_24(&e), count);
    let ledger = e.guided_warnings.clone();
    e.ground_runtime.as_mut().unwrap().reset().unwrap();
    e.tick_guided_warnings(Duration::from_millis(1050), 1)
        .unwrap();
    assert_ne!(e.guided_warnings, ledger);
    assert_eq!(
        count_24(&e),
        count,
        "old allocation must not clear or warn the fresh allocation"
    );
    aim(&mut e, 0x0100_0000, 1, 1100).unwrap();
    let count = count_24(&e);
    assert!(count > 0);
    e.active.as_mut().unwrap().life = CharacterLife::AwaitingRespawn { generation: 4 };
    e.tick_guided_warnings(Duration::from_millis(1150), 1)
        .unwrap();
    assert!(count_24(&e) > count);
}
#[test]
fn guided_steering_loss_preserves_flight_warning_and_aim_cannot_retarget_it() {
    let mut e = fixture();
    let w = wire(&e, 0, 0x0100_0000);
    dispatch(&mut e, &w, 1000).unwrap();
    let count = count_24(&e);
    let slot = e.active.as_mut().unwrap().infantry_rocket_state.slots[0]
        .as_mut()
        .unwrap();
    let original = slot.flight.guided_target.clone();
    let FlightMotion::Guided(motion) = &slot.flight.motion else {
        panic!()
    };
    let crate::guided_launcher_motion::Advance::Flying(lost) = motion
        .advance(
            1100,
            || None,
            |_, _, _, _| Ok(None::<Contact<OwnedContact>>),
        )
        .unwrap()
    else {
        panic!()
    };
    assert!(lost.lost());
    slot.flight.motion = FlightMotion::Guided(lost);
    aim(&mut e, 0x0100_0000, 1, 1101).unwrap();
    assert_eq!(count_24(&e), count);
    assert_eq!(
        e.active.as_ref().unwrap().infantry_rocket_state.slots[0]
            .as_ref()
            .unwrap()
            .flight
            .guided_target,
        original
    );
    e.tick_guided_warnings(Duration::from_millis(1150), 1)
        .unwrap();
    assert_eq!(count_24(&e), count);
}

#[test]
fn guided_constructor_anchors_and_static_target_identity_follow_current_roots() {
    let mut e = fixture();
    let ground = e.guided_target(1, 0x0100_0000).unwrap();
    let gy = e
        .ground_runtime
        .as_ref()
        .unwrap()
        .get(0)
        .unwrap()
        .pose
        .position
        .y;
    assert!(
        (e.guided_anchor(&ground).unwrap()[1] - f64::from(gy) - f64::from(0.8_f32)).abs() < 1e-9
    );
    let hospital = e.guided_target(1, 0x0d00_0005).unwrap();
    let y = e
        .bunker_world
        .as_ref()
        .unwrap()
        .hospital(5)
        .unwrap()
        .position
        .y;
    assert_eq!(e.guided_anchor(&hospital).unwrap()[1], f64::from(y) + 1.);
    crate::domination_structural_world::hospital_rocket_helo_damage::tests::install_helo_fixture(
        &mut e,
        CharacterPosition {
            x: 10.,
            y: 10.,
            z: 10.,
        },
    );
    let helo = e.guided_target(1, 0x0200_0000).unwrap();
    assert_eq!(e.guided_anchor(&helo).unwrap(), [10., 8., 10.]);
    e.domination_gameplay
        .as_mut()
        .unwrap()
        .state
        .helo
        .as_mut()
        .unwrap()
        .carriers[0]
        .current_pose
        .as_mut()
        .unwrap()
        .position
        .x = 12.;
    assert_eq!(e.guided_target(1, 0x0200_0000).unwrap(), helo);
    assert_eq!(e.guided_anchor(&helo).unwrap(), [12., 8., 10.]);
    let spawn = e
        .bunker_world
        .as_ref()
        .unwrap()
        .hospital(5)
        .unwrap()
        .spawn_index;
    e.bunker_world
        .as_mut()
        .unwrap()
        .apply_hospital_cycle(spawn, false, 0)
        .unwrap();
    e.bunker_world
        .as_mut()
        .unwrap()
        .apply_hospital_cycle(spawn, true, 0)
        .unwrap();
    assert_eq!(e.guided_target(1, 0x0d00_0005).unwrap(), hospital);
}
#[test]
fn guided_capsule_and_snapshot_rotation_use_current_heading() {
    let mut e = fixture();
    let w = wire(&e, 0, 0x0100_0000);
    dispatch(&mut e, &w, 1000).unwrap();
    let flight = e.active.as_ref().unwrap().infantry_rocket_state.slots[0]
        .as_ref()
        .unwrap()
        .flight
        .clone();
    let step = flight
        .step(1100, None, Some([20., 2.5, 30.]), |shape, _| {
            let forward = [
                shape.rotation[0][2],
                shape.rotation[1][2],
                shape.rotation[2][2],
            ];
            assert!((forward.iter().map(|v| v * v).sum::<f64>() - 1.).abs() < 1e-6);
            Ok(None)
        })
        .unwrap();
    let Step::Move(FlightMotion::Guided(motion)) = step else {
        panic!()
    };
    assert!(motion.heading()[0] > 0.);
    let slot = e.active.as_mut().unwrap().infantry_rocket_state.slots[0]
        .as_mut()
        .unwrap();
    slot.flight.motion = FlightMotion::Guided(motion.clone());
    let snapshot = e
        .active
        .as_ref()
        .unwrap()
        .infantry_rocket_state
        .snapshot_packets(1100, e.wire_profile)
        .unwrap();
    replication::ObjectUpdate::decode_with_profile(&snapshot[0], e.wire_profile).unwrap();
    let mut bits = replication::BitReader::with_profile(&snapshot[0], e.wire_profile);
    bits.position = e.wire_profile.header_bits();
    assert_eq!(bits.read(1).unwrap(), 1);
    bits.read(16).unwrap();
    let mut q = [0_f32; 4];
    for field in 0..=6 {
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
            4 => {
                bits.read(32).unwrap();
            }
            5 => {
                bits.read(16).unwrap();
                bits.read(17).unwrap();
                bits.read(16).unwrap();
            }
            6 => {
                for v in &mut q {
                    let sign = if bits.read(1).unwrap() == 0 { 1. } else { -1. };
                    *v =
                        sign * (bits.read(2).unwrap() as f32 + bits.read(8).unwrap() as f32 / 256.);
                }
            }
            _ => panic!("unexpected field"),
        }
    }
    let norm = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    let rotation = rigid_rotation(q.map(|v| v / norm)).unwrap();
    for (value, expected) in [rotation[0][2], rotation[1][2], rotation[2][2]]
        .into_iter()
        .zip(motion.heading())
    {
        assert!((value - expected).abs() < 0.01);
    }
}

fn turret_fixture(families: &str, friendly: bool) -> Engine<Vec<u8>> {
    let mut e = fixture();
    e.v212 = Some(protocol_v212::live::Dialect::new(
        protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        protocol_v212::live::LiveConfig::default()
            .with_vehicles(Some(families), None, Some("5=11"))
            .unwrap(),
    ));
    e.guided_launchers = Some(Arc::new(crate::guided_launchers::Catalog::synthetic_v212(
        synthetic_variants(),
    )));
    let hospital = e.bunker_world.as_ref().unwrap().hospital(5).unwrap();
    let team = hospital.team ^ u8::from(!friendly);
    e.active.as_mut().unwrap().squad_catalog = Arc::new(
        e.spawn_catalog
            .as_ref()
            .unwrap()
            .for_squad(u16::from(team) * 16)
            .unwrap(),
    );
    assert_eq!(e.active.as_ref().unwrap().team(), team);
    e
}

fn inbound_1793(e: &mut Engine<Vec<u8>>, wire: &[u8]) -> Vec<u8> {
    let actor = e.active.as_ref().unwrap();
    let request = Request::Event {
        v: BRIDGE_VERSION,
        request_id: "synthetic-lock".into(),
        reservation_id: actor.reservation.id.clone(),
        world_id: actor.reservation.world,
        player_id: actor.reservation.player,
        transport: Transport::Udp,
        direction: Direction::ClientToServer,
        rt_type: 0x3d,
        plugin_id: Some(1),
        payload_hex: protocol::encode_hex(wire),
    };
    let Ok(Request::Event { payload_hex, .. }) =
        e.v212_inbound(e.v212.unwrap(), request, Duration::from_millis(900), 1)
    else {
        panic!("event lost at bridge")
    };
    protocol::decode_hex(&payload_hex)
}

fn fire_1793(e: &mut Engine<Vec<u8>>, target: u32) -> Flight {
    let mut w = wire(e, 0, target);
    w[..2].copy_from_slice(&0x0222u16.to_be_bytes());
    let bytes = inbound_1793(e, &w);
    dispatch(e, &bytes, 1000).unwrap();
    let slot = &e.active.as_ref().unwrap().infantry_rocket_state.slots[0];
    assert!(slot.is_some(), "{}", String::from_utf8_lossy(&e.writer));
    slot.as_ref().unwrap().flight.clone()
}

fn assert_emplacement_warning(e: &mut Engine<Vec<u8>>, expected: u64) {
    use crate::protocol_v212::live_objects::{BitIn, V212_TYPE_BITS};
    let observer = e.peers.values_mut().next().unwrap();
    let wire = observer
        .pending_shared
        .iter()
        .find(|wire| {
            replication::ObjectUpdate::decode_with_profile(wire, e.wire_profile)
                .is_ok_and(|u| u.header.object_type_mask == 1 << 13)
        })
        .unwrap();
    let packet = e.v212.unwrap().outbound(wire);
    observer.pending_shared.clear();
    assert_eq!(packet.messages.len(), 1);
    let mut reader = BitIn::new(&packet.messages[0]);
    assert_eq!(reader.read(16).unwrap(), 8);
    reader.read(64).unwrap();
    reader.read(16).unwrap();
    assert_eq!(reader.read(V212_TYPE_BITS).unwrap(), 1 << 14);
    reader.read(32).unwrap();
    assert_eq!(reader.read(17).unwrap(), (1 << 16) | 11);
    assert_eq!(reader.read(15).unwrap(), 1);
    assert_eq!(reader.read(8).unwrap(), expected);
    assert_eq!(reader.read(2).unwrap(), 0);
}

#[test]
fn guided_1793_emplacement_uses_same_mapped_parent_for_aim_and_launch() {
    for flag in [0, 0x0080_0000] {
        let mut e = turret_fixture("emplacement,turret", false);
        let observer = e.peers.values_mut().next().unwrap();
        observer.emplacement_creation = Some(vec![]);
        observer.pending_shared.clear();
        let id = 0x0e00_000b_u32 | flag;
        let mut w = vec![2, 0x3d];
        w.extend(id.to_be_bytes());
        w.push(1);
        let bytes = inbound_1793(&mut e, &w);
        let report = crate::guided_launcher_warnings::LockReport::decode(&bytes).unwrap();
        let warning = e
            .plan_guided_lock(
                e.active.as_ref().unwrap(),
                report,
                Duration::from_millis(900),
            )
            .unwrap();
        e.commit_guided_warnings(warning);
        assert_emplacement_warning(&mut e, 1);
        let target = e.guided_target(1, report.target).unwrap();
        assert_eq!((target.family, target.index), (13, 5));
        let flight = fire_1793(&mut e, id);
        assert_emplacement_warning(&mut e, 2);
        assert_eq!(flight.guided_target.as_ref(), Some(&target));
        let b = e.bunker_world.as_ref().unwrap().hospital(5).unwrap();
        assert_eq!(
            e.guided_anchor(&target),
            Some([
                f64::from(b.position.x),
                f64::from(b.position.y) + 1.,
                f64::from(b.position.z)
            ])
        );
        let spawn = b.spawn_index;
        e.bunker_world
            .as_mut()
            .unwrap()
            .apply_hospital_cycle(spawn, false, 0)
            .unwrap();
        assert_eq!(e.guided_anchor(&target), None);
        e.tick_guided_warnings(Duration::from_millis(1100), 1)
            .unwrap();
        assert_emplacement_warning(&mut e, 0);
        e.bunker_world
            .as_mut()
            .unwrap()
            .apply_hospital_cycle(spawn, true, 0)
            .unwrap();
        assert_ne!(e.guided_target(1, report.target).unwrap(), target);
    }
}

#[test]
fn guided_1793_unrepresented_shots_use_dumb_with_reason_and_no_flight_warning() {
    let mut unlocked = turret_fixture("emplacement,turret", false);
    let dumb = fire_1793(&mut unlocked, u32::MAX);
    assert!(!String::from_utf8_lossy(&unlocked.writer).contains("guided_fallback"));
    for target in [
        0x1580_000a,
        0x1680_0002,
        0x2100_0001,
        0x2580_0001,
        0x0780_0000,
        0x0e80_000f,
        0x0d00_0005,
        0x0e80_0005,
        0x0e91_000b,
    ] {
        let mut e = turret_fixture("emplacement,turret", false);
        let f = fire_1793(&mut e, target);
        assert!(f.guided_target.is_none(), "{target:x}");
        assert_eq!(f.motion, dumb.motion);
        let log = String::from_utf8_lossy(&e.writer);
        assert!(log.contains("guided_fallback"), "{log}");
    }
}

#[test]
fn guided_1793_own_hidden_or_destroyed_guns_do_not_warn_or_steer() {
    for (families, friendly, wreck) in [
        ("emplacement,turret", true, false),
        ("ground", false, false),
        ("emplacement,turret", false, true),
    ] {
        let mut e = turret_fixture(families, friendly);
        if wreck {
            let world = e.bunker_world.as_mut().unwrap();
            world
                .apply_hospital_cycle(world.hospital(5).unwrap().spawn_index, false, 0)
                .unwrap();
        }
        let report = crate::guided_launcher_warnings::LockReport {
            target: 0x0d80_0005,
            state: 2,
        };
        assert!(
            e.plan_guided_lock(e.active.as_ref().unwrap(), report, Duration::ZERO)
                .is_err()
        );
        assert!(fire_1793(&mut e, 0x0e80_000b).guided_target.is_none());
    }
}

#[test]
fn guided_1793_vehicle_dose_wrecks_only_acquisition_gun_and_kills_its_gunner() {
    use crate::domination_structural_world::domination_hospital_blast::tests::install_hospital_fixture;
    use crate::structures::domination_bunker_seat_tests::{fixture_for_mode, occupant_fixture};
    let mut e = turret_fixture("emplacement,turret", false);
    e.bunker_world = fixture_for_mode(1).bunker_world;
    install_hospital_fixture(&mut e, true);
    e.bunker_world
        .as_mut()
        .unwrap()
        .damage_catalog_mut()
        .truncate_body_rows(crate::vehicle_hit_areas::V212_ROWS);
    let mut variants = synthetic_variants();
    for v in &mut variants {
        v.blast.vehicle_hp = 1300.;
    }
    e.guided_launchers = Some(Arc::new(crate::guided_launchers::Catalog::synthetic_v212(
        variants,
    )));
    let f = fire_1793(&mut e, 0x0e80_000b);
    assert!(f.guided_target.is_some());
    let state = &mut e.domination_gameplay.as_mut().unwrap().state;
    let assets = crate::guided_emplacements::Assets {
        bodies: state.hospital_hulks.take().unwrap(),
        areas: Arc::new(crate::hospital_blast_areas::Catalog::synthetic_v212()),
    };
    let mut acq = crate::acquisition_structural::connected_tests::fixture()
        .acquisition_gameplay
        .unwrap();
    Arc::get_mut(&mut acq.setup).unwrap().guided_emplacements = Some(Arc::new(assets));
    e.acquisition_gameplay = Some(acq);
    let dom = e.domination_gameplay.take().unwrap();
    let now = Duration::from_secs(2);
    let collision = dom.frag_blast_collision();
    let overlays = e
        .guided_hospital_scene(collision.sequences)
        .unwrap()
        .unwrap();
    let candidate = e
        .prepare_equipment_hospital_blast(
            &f.source,
            [2.5, 2.5, 1.],
            f.variant.vehicle_damage(),
            f.variant.blast(),
            BlastCollision {
                sequences: &overlays,
                ..collision
            },
            now,
        )
        .unwrap();
    assert_eq!(
        candidate.audit[0]["health_after_quarter_points"], 0,
        "{:?}",
        candidate.audit
    );
    assert!(
        e.bunker_world
            .as_ref()
            .unwrap()
            .hospital(5)
            .unwrap()
            .turret_operational
    );
    candidate.patch.install(e.bunker_world.as_mut().unwrap());
    let (mut seats, mut native) = occupant_fixture();
    seats.bunker_world = e.bunker_world.take();
    seats.v212 = e.v212;
    let gunner = seats.peers.values_mut().next().unwrap();
    gunner.mounted_bunker = Some(5);
    gunner.mounted_seat = Some(0);
    let mut hospitals = None;
    let mut packets = Vec::new();
    let (audit, _) = seats
        .stage_guided_turret_wrecks(&mut hospitals, &mut packets, &mut native, now)
        .unwrap();
    assert!(!packets.is_empty());
    let world = hospitals.unwrap();
    let b = world.hospital(5).unwrap();
    assert!(b.operational && !b.turret_operational);
    assert!(seats.active.as_ref().unwrap().life.is_alive());
    assert!(!seats.peers.values().next().unwrap().life.is_alive());
    assert!(
        audit
            .iter()
            .any(|row| row["op"] == "hospital_occupant_damage" && row["seat"] == 0)
    );
}

#[test]
fn guided_1793_release_ignores_the_reported_target() {
    for stale in [u32::MAX, 0x0e80_0005, 0x1580_0009] {
        let mut e = turret_fixture("emplacement,turret", false);
        let observer = e.peers.values_mut().next().unwrap();
        observer.emplacement_creation = Some(vec![]);
        observer.pending_shared.clear();
        for (id, state) in [(0x0e80_000bu32, 1), (stale, 0)] {
            let mut w = vec![2, 0x3d];
            w.extend(id.to_be_bytes());
            w.push(state);
            let bytes = inbound_1793(&mut e, &w);
            dispatch(&mut e, &bytes, 1000 + u64::from(1 - state)).unwrap();
            assert_emplacement_warning(&mut e, state.into());
        }
    }
}

// SYNTHETIC: the guided rocket travels along +Z for 11 m before meeting
// the operational face. No injection of a terminal or an occupant effect.
fn acquisition_contact(vehicle_hp: f32, expected_quarters: u16) -> Engine<Vec<u8>> {
    use crate::domination_structural_world::domination_hospital_blast::tests::hospital_assets;
    use crate::domination_projectile_collision::{ContactBindings, acquisition_tests};
    use crate::structures::domination_bunker_seat_tests::{enable_critical_loss, fixture_for_mode};
    use crate::spawn_progression::tests::dynamic_bodies::acquisition_gameplay_tests::frag_ground_damage::ground_blast_fixture;
    let mut e = ground_blast_fixture(false);
    let donor = turret_fixture("ground,emplacement,turret", false);
    e.bunker_world = fixture_for_mode(1).bunker_world;
    crate::hospital_turrets::tests::enable_synthetic_hospital_turrets(&mut e);
    enable_critical_loss(&mut e, 5);
    let bunkers = e.bunker_world.as_mut().unwrap();
    bunkers
        .damage_catalog_mut()
        .truncate_body_rows(crate::vehicle_hit_areas::V212_ROWS);
    let q = std::f32::consts::FRAC_1_SQRT_2;
    bunkers.set_synthetic_hospital_transform(
        5,
        crate::vehicle_exit::BunkerTransform {
            position: replication::CharacterPosition {
                x: 1.25,
                y: 1.5,
                z: 12.,
            },
            rotation_xyzw: [0., q, 0., q],
        },
    );
    let bodies = Arc::new(hospital_assets(true));
    let mut raw = acquisition_tests::acquisition();
    raw["map_name"] = json!(e.map_name());
    raw["static_world_sha256"] = json!(e.collision_world.as_ref().unwrap().source_sha256());
    raw["dynamic_catalog_sha256"] = json!(
        e.dynamic_body_resources
            .as_ref()
            .unwrap()
            .catalog
            .fingerprint()
    );
    let mut contacts =
        ContactBindings::from_acquisition_json(&serde_json::to_vec(&raw).unwrap()).unwrap();
    contacts.bind_guided_emplacements(bodies.projectile_bindings());
    let contacts = Arc::new(contacts);
    let setup = Arc::get_mut(&mut e.acquisition_gameplay.as_mut().unwrap().setup).unwrap();
    setup.filter_rows[23] = raw["filter_row23"].as_u64().unwrap() as u32;
    setup.projectile_contacts = Some(contacts.clone());
    setup.guided_emplacements = Some(Arc::new(crate::guided_emplacements::Assets {
        bodies,
        areas: Arc::new(crate::hospital_blast_areas::Catalog::synthetic_v212()),
    }));
    e.projectile_contacts = Some(contacts);
    e.v212 = donor.v212;
    let spawns = e.spawn_catalog.as_ref().unwrap();
    let rules = character_damage_rules::Rules::from_json(&json!({
        "schema_version":1,"application_id":20231,"map_name":spawns.map_name(),"game_type":1,
        "friendly_fire_multiplier":0.25,"provenance":{"spawn_catalog_sha256":spawns.source_sha256(),"source":"synthetic"}
    }).to_string()).unwrap();
    e = e.with_character_damage_rules(rules).unwrap();
    e.active = donor.active;
    e.active.as_mut().unwrap().reservation.world = 1;
    e.active.as_mut().unwrap().reservation.account = 3;
    e.active.as_mut().unwrap().squad_catalog =
        Arc::new(e.spawn_catalog.as_ref().unwrap().for_squad(0).unwrap());
    e.peers = donor.peers;
    let gunner = e.peers.values_mut().next().unwrap();
    gunner.reservation.world = 1;
    gunner.reservation.account = 2;
    gunner.mounted_bunker = Some(5);
    gunner.mounted_seat = Some(0);
    gunner.squad_catalog = Arc::new(e.spawn_catalog.as_ref().unwrap().for_squad(16).unwrap());
    gunner.spawned_loadout.as_mut().unwrap().inventories[0].slots[12] = None;
    let mut variants = synthetic_variants();
    for v in &mut variants {
        v.blast.vehicle_hp = vehicle_hp;
    }
    e.guided_launchers = Some(Arc::new(crate::guided_launchers::Catalog::synthetic_v212(
        variants,
    )));
    let mut w = wire(&e, 0, 0x0e80_000b);
    w[..2].copy_from_slice(&0x0222u16.to_be_bytes());
    let bytes = inbound_1793(&mut e, &w);
    dispatch(&mut e, &bytes, 3300).unwrap();
    assert!(e.active.as_ref().unwrap().infantry_rocket_state.occupies(0));
    let flight = &e.active.as_ref().unwrap().infantry_rocket_state.slots[0]
        .as_ref()
        .unwrap()
        .flight;
    assert!(
        flight.guided_target.is_some(),
        "{:?}",
        tests::audit(&e, "infantry_rocket_launch")
    );
    for ms in (3350..=3550).step_by(50) {
        e.tick_infantry_rockets(Duration::from_millis(ms), 4)
            .unwrap();
    }
    let terminal = tests::audit(&e, "infantry_rocket_terminal");
    assert_eq!(
        terminal.len(),
        1,
        "retirements {:?}",
        tests::audit(&e, "infantry_rocket_retired")
    );
    let row = &terminal[0];
    assert_eq!(row["terminal"], "contact", "{row}");
    assert!(
        row["contact"]["obstacle"]
            .as_str()
            .unwrap()
            .contains("hospital-5"),
        "{row}"
    );
    assert_eq!(row["hospital_effects"][0]["vehicle_index"], 5, "{row}");
    assert_eq!(
        row["hospital_effects"][0]["health_after_quarter_points"], expected_quarters,
        "{row}"
    );
    assert!(e.peers.values().next().unwrap().life.is_alive());
    e
}

#[test]
fn guided_1793_acquisition_contact_commits_unarmored_gunner_death_once() {
    let mut e = acquisition_contact(500., 0);
    e.max_log = e.written;
    let now = Duration::from_millis(3750);
    assert_eq!(
        e.tick_acquisition_objectives(now, 5).unwrap_err(),
        "log_limit_reached"
    );
    assert!(e.peers.values().next().unwrap().life.is_alive());
    assert_eq!(e.peers.values().next().unwrap().mounted_seat, Some(0));
    let mut e = acquisition_contact(500., 0);
    for step in 0..3 {
        e.tick_acquisition_objectives(now + Duration::from_millis(step * 50), 5 + step)
            .unwrap();
        let gunner = e.peers.values().next().unwrap();
        assert!(!gunner.life.is_alive());
        assert_eq!(gunner.mounted_seat, None);
        assert_eq!(gunner.last_damage.last_attacker, 0x0380_0000);
        let b = e.bunker_world.as_ref().unwrap().hospital(5).unwrap();
        assert!(b.operational && !b.turret_operational);
    }
    let ticks = tests::audit(&e, "acquisition_objective_tick");
    assert_eq!(
        ticks
            .iter()
            .flat_map(|t| t["effects"].as_array().unwrap())
            .filter(|r| r["op"] == "hospital_occupant_damage")
            .count(),
        1
    );
}

#[test]
fn guided_1793_acquisition_critical_gun_does_not_credit_reused_index() {
    for reuse in [true, false] {
        // (386 - 6) × 0.5 leaves 10 HP. The gun loses 6 HP per second.
        let mut e = acquisition_contact(386., 40);
        e.tick_acquisition_objectives(Duration::from_millis(3800), 5)
            .unwrap();
        assert!(e.peers.values().next().unwrap().life.is_alive());
        if reuse {
            let shooter = e.active.as_ref().unwrap();
            let allocation = shooter.allocation_sequence;
            let released = e.handle(
                Request::Release {
                    v: BRIDGE_VERSION,
                    request_id: "synthetic-shooter-leaves".into(),
                    reservation_id: shooter.reservation.id.clone(),
                },
                Duration::from_millis(3900),
                6,
            );
            assert!(released.ok, "{:?}", released.error);
            let join = crate::spawn_progression::tests::reserve_identity(
                &mut e,
                0,
                1,
                "synthetic-replacement-0000",
            );
            assert!(join.ok, "{:?}", join.error);
            let replacement = e.active.as_mut().unwrap();
            assert_eq!(replacement.reservation.player, 0);
            assert_ne!(replacement.allocation_sequence, allocation);
            crate::spawn_progression::ready(replacement);
        }
        e.tick_acquisition_objectives(Duration::from_millis(5700), 6)
            .unwrap();
        let gunner = e.peers.values().next().unwrap();
        assert!(!gunner.life.is_alive());
        if reuse {
            assert!(
                !e.active
                    .as_ref()
                    .unwrap()
                    .reward_statistics
                    .contains_key(&10)
            );
        }
        assert_eq!(
            gunner.last_damage.last_attacker,
            if reuse { 0x0380_0001 } else { 0x0380_0000 }
        );
    }
}

fn sight_kit(e: &mut Engine<Vec<u8>>, faction: u8, gear: u16, sight: Option<u16>) {
    let actor = e.active.as_mut().unwrap();
    actor.reservation.character.faction = faction;
    actor.reservation.character.skills = Some([0; 5]);
    let kit = actor.spawned_loadout.as_mut().unwrap();
    let slots = &mut kit.inventories[usize::from(kit.handle.inventory_index)].slots;
    slots[3] = Some(gear);
    slots[21] = sight;
}

#[test]
fn launcher_sight_1793_weapon_selects_motion_with_either_sight_or_none() {
    let stock = infantry_rockets::tests::synthetic_catalog();
    for (guided, dumb) in synthetic_variants().into_iter().zip(stock.variants()) {
        for sight in [
            Some(dumb.stock_sight_item_id),
            Some(guided.stock_sight_item_id),
            None,
        ] {
            for gear in [guided.item_id, dumb.item_id] {
                let mut e = turret_fixture("emplacement,turret", false);
                sight_kit(&mut e, guided.faction, gear, sight);
                let tracking = gear == guided.item_id;
                let flight = fire_1793(&mut e, if tracking { 0x0e80_000b } else { u32::MAX });
                assert_eq!(flight.source.item, gear);
                assert_eq!(flight.guided_target.is_some(), tracking);
                assert_eq!(matches!(flight.motion, FlightMotion::Guided(_)), tracking);
                let state = &e.active.as_ref().unwrap().infantry_rocket_state;
                assert_eq!(state.guided_budget.is_some(), tracking);
                assert_eq!(state.budget.is_some(), !tracking);
                let actor = e.active.as_ref().unwrap();
                let refill = State::refill_for(actor, e.equipped_launcher(actor).unwrap()).unwrap();
                let budget = refill.guided_budget.or(refill.budget).unwrap();
                assert_eq!(budget.item, gear);
                assert_eq!(budget.rounds.remaining(), if tracking { 3 } else { 4 });
            }
        }
    }
}

#[test]
fn launcher_sight_1793_denial_names_both_items_and_spends_nothing() {
    let stock = infantry_rockets::tests::synthetic_catalog();
    let guided = synthetic_variants();
    for gear in [stock.variants()[0].item_id, guided[0].item_id] {
        for sight in [
            stock.variants()[1].stock_sight_item_id,
            guided[2].stock_sight_item_id,
            gear,
        ] {
            let mut e = turret_fixture("emplacement,turret", false);
            sight_kit(&mut e, 0, gear, Some(sight));
            let mut w = wire(&e, 0, u32::MAX);
            w[..2].copy_from_slice(&0x0222u16.to_be_bytes());
            let bytes = inbound_1793(&mut e, &w);
            dispatch(&mut e, &bytes, 1000).unwrap();
            let row = tests::audit(&e, "event").pop().unwrap();
            assert_eq!(row["gameplay_denial"], "infantry_rocket_sight_unqualified");
            assert_eq!(row["decoded"]["reason"], row["gameplay_denial"]);
            assert_eq!(row["decoded"]["gear"], gear);
            assert_eq!(row["decoded"]["sight"], sight);
            assert_eq!(row["decoded"]["released_projectile_slot"], 0);
            let state = &e.active.as_ref().unwrap().infantry_rocket_state;
            assert!(!state.occupies(0));
            assert!(state.budget.is_none() && state.guided_budget.is_none());
        }
    }
}

#[test]
fn launcher_sight_keeps_1740_rules_and_does_not_grant_an_unconfigured_weapon() {
    let stock = infantry_rockets::tests::synthetic_catalog().variants()[0];
    let guided = synthetic_variants()[0];
    let mut e = fixture();
    sight_kit(&mut e, 0, guided.item_id, Some(stock.stock_sight_item_id));
    e.active.as_mut().unwrap().reservation.character.skills = Some([1 << 25, 0, 0, 0, 0]);
    let w = wire(&e, 0, u32::MAX);
    dispatch(&mut e, &w, 1000).unwrap();
    assert!(!e.active.as_ref().unwrap().infantry_rocket_state.occupies(0));
    sight_kit(&mut e, 0, stock.item_id, Some(123));
    tests::launch(&mut e, 1, 64, 1100);

    let mut e = turret_fixture("emplacement,turret", false);
    e.guided_launchers = None;
    sight_kit(&mut e, 0, guided.item_id, Some(stock.stock_sight_item_id));
    let w = wire(&e, 0, u32::MAX);
    dispatch(&mut e, &w, 1000).unwrap();
    assert!(!e.active.as_ref().unwrap().infantry_rocket_state.occupies(0));
    // Stock-only profiles retain the previous gear-only admission rule.
    sight_kit(&mut e, 0, stock.item_id, Some(guided.stock_sight_item_id));
    tests::launch(&mut e, 1, 64, 1100);
}

#[test]
fn unlocked_1793_turns_once_per_local_frame_across_world_ticks() {
    let mut engine = turret_fixture("emplacement,turret", false);
    let flight = fire_1793(&mut engine, u32::MAX);
    let sample = |flight: &Flight, elapsed: u64| {
        let mut turns = Vec::new();
        let mut previous = match &flight.motion {
            FlightMotion::Guided(m) => m.heading(),
            _ => panic!("expected guided launcher"),
        };
        let Step::Move(FlightMotion::Guided(motion)) = flight
            .step(1000 + elapsed, None, None, |shape, _| {
                let heading = shape.rotation.map(|row| row[2]);
                if previous
                    .iter()
                    .zip(heading)
                    .any(|(a, b)| (a - b).abs() > 1e-8)
                {
                    let cosine = previous
                        .iter()
                        .zip(heading)
                        .map(|(a, b)| a * b)
                        .sum::<f64>();
                    assert!((cosine - 1. / 1.00005_f64.sqrt()).abs() < 1e-9);
                    turns.push(heading);
                }
                previous = heading;
                Ok(None)
            })
            .unwrap()
        else {
            panic!("unexpected terminal")
        };
        (motion, turns)
    };
    // At 60 m/s the first two frame starts are still in the 2 m cruise.
    let (single, turns) = sample(&flight, 550);
    assert_eq!(turns.len(), 15);
    let mut split = flight;
    let mut split_turns = Vec::new();
    for elapsed in [7, 33, 38, 50, 67, 68, 100, 213, 295, 501, 550] {
        let (motion, changes) = sample(&split, elapsed);
        split.motion = FlightMotion::Guided(motion);
        split_turns.extend(changes);
    }
    assert_eq!(split_turns, turns);
    for (a, b) in single.position().into_iter().zip(split.motion.position()) {
        assert!((a - b).abs() < 1e-10);
    }
    let mut legacy = fixture();
    let w = wire(&legacy, 0, u32::MAX);
    dispatch(&mut legacy, &w, 1000).unwrap();
    let slot = &legacy.active.as_ref().unwrap().infantry_rocket_state.slots[0];
    assert_eq!(sample(&slot.as_ref().unwrap().flight, 550).1.len(), 51);
}

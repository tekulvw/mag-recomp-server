//! SYNTHETIC replication ring checks: every frame is built in memory.
use super::*;
use crate::domination_helo::{FlightState, HeloUpdate};
use crate::ground_vehicles::OwnerDynamics;
use crate::hospital_turret_wire::{Fields, Pitch, ServerUpdate, Yaw};
use crate::player_tracking::ClientCharacterFields;
use crate::replication::multiplayer::{CharacterOwnerDelta, CharacterRemoval};
use crate::replication::{CharacterDamage, CharacterState, InventoryItem};
use crate::spawn_progression::tests::{engine, ready, reserve};
use crate::wire_profile::WireProfileCatalog;

fn retail() -> WireProfile {
    WireProfileCatalog::embedded().profile(20231).unwrap()
}

fn at(x: f32) -> CharacterPosition {
    CharacterPosition { x, y: 3., z: 100. }
}

fn delta(player: u16, timestamp_ms: u32, fields: &ClientCharacterFields) -> Vec<u8> {
    CharacterOwnerDelta {
        sequence: 2,
        timestamp_ms,
        player,
        fields,
    }
    .encode_with_profile(retail())
    .unwrap()
}

fn moved(player: u16, timestamp_ms: u32, x: f32, yaw: Option<u16>) -> Vec<u8> {
    delta(
        player,
        timestamp_ms,
        &ClientCharacterFields {
            position: Some(at(x)),
            yaw,
            ..Default::default()
        },
    )
}

const MS: u64 = 1_000;

#[test]
fn rings_split_at_150_and_250_metres_and_default_to_near() {
    let me = Some(at(100.));
    assert_eq!(Ring::between(me, Some(at(250.))), Ring::R1);
    assert_eq!(Ring::between(me, Some(at(250.5))), Ring::R2);
    assert_eq!(Ring::between(me, Some(at(350.))), Ring::R2);
    assert_eq!(Ring::between(me, Some(at(350.5))), Ring::R3);
    // Height counts: 3D distance.
    let above = CharacterPosition {
        x: 100.,
        y: 3. + 200.,
        z: 100.,
    };
    assert_eq!(Ring::between(me, Some(above)), Ring::R2);
    // Without a viewpoint or a source position nothing is held.
    assert_eq!(Ring::between(None, Some(at(1900.))), Ring::R1);
    assert_eq!(Ring::between(me, None), Ring::R1);
}

#[test]
fn caps_follow_the_ring_and_the_source() {
    assert_eq!(Source::Bot.interval_us(Ring::R1), 0);
    assert_eq!(Source::Vehicle.interval_us(Ring::R1), 0);
    assert_eq!(Source::Human.interval_us(Ring::R1), 8_334);
    for source in [Source::Bot, Source::Human, Source::Vehicle] {
        assert_eq!(source.interval_us(Ring::R2), 200_000);
        assert_eq!(source.interval_us(Ring::R3), 300_000);
    }
    assert!(1_000_000.0 / HUMAN_R1_INTERVAL_US as f64 <= 120.0);
}

#[test]
fn measures_movement_only_deltas_and_reencodes_them_exactly() {
    let full = delta(
        7,
        1234,
        &ClientCharacterFields {
            position: Some(at(321.25)),
            pitch: Some(17),
            yaw: Some(513),
            ..Default::default()
        },
    );
    for wire in [full, moved(7, 50, 10.5, None), moved(7, 50, 10.5, Some(3))] {
        let movement = Pose::measure(&wire, retail()).expect("a movement delta");
        assert_eq!(movement.key(), (CHARACTER_MASK, 7));
        assert_eq!(movement.encode(retail()).unwrap(), wire);
        // What the coalescing drain joins.
        assert!(crate::character_coalescing::CharacterRow::measure(&wire, retail()).is_some());
    }
}

#[test]
fn leaves_every_other_shape_alone() {
    let state = ClientCharacterFields {
        position: Some(at(1.)),
        state: Some(CharacterState {
            state: 7,
            stance: 0,
            user_data: [0; 3],
        }),
        ..Default::default()
    };
    let item = ClientCharacterFields {
        yaw: Some(1),
        primary: Some(InventoryItem {
            inventory_update_id: 3,
            gear_slot: 17,
            ammo_pool: 2,
            ammo_count: 29,
            reloading: false,
        }),
        ..Default::default()
    };
    let landing = CharacterOwnerDelta {
        sequence: 2,
        timestamp_ms: 1,
        player: 7,
        fields: &ClientCharacterFields {
            position: Some(at(1.)),
            ..Default::default()
        },
    }
    .encode_with_damage(
        retail(),
        Some(CharacterDamage {
            last_location_and_type: 5 << 4,
            health_quarter_points: 10,
            conditions: 0,
            last_attacker: 0,
            last_source_object: u32::MAX,
            last_user_data: 0,
        }),
    )
    .unwrap();
    let removal = CharacterRemoval {
        sequence: 1,
        timestamp_ms: 1,
        player: 7,
    }
    .encode_with_profile(retail())
    .unwrap();
    for wire in [
        delta(7, 1, &state),
        delta(7, 1, &item),
        landing,
        removal.clone(),
    ] {
        assert_eq!(Pose::measure(&wire, retail()), None);
    }
    // A removal's row is not one this measures, so it orders behind every
    // held Character.
    assert_eq!(touches(&removal, retail()), Touches::Types(CHARACTER_MASK));
}

#[test]
fn a_newer_delta_merges_over_a_held_one_field_by_field() {
    let older = Pose::measure(&moved(7, 100, 10., Some(40)), retail()).unwrap();
    let newer = Pose::measure(&moved(7, 350, 20., None), retail()).unwrap();
    let merged = older.merge(newer).encode(retail()).unwrap();
    // The newer position and header, the held yaw.
    assert_eq!(merged, moved(7, 350, 20., Some(40)));
}

/// Offer one source's deltas every `period_ms` for `seconds` in `ring`; the
/// number of frames sent.
fn sent_over(source: Source, ring: Ring, period_us: u64, seconds: u64) -> usize {
    let mut pacing = Pacing::default();
    let mut stats = Stats::default();
    let mut sent = 0;
    let mut t = 0;
    while t < seconds * 1_000_000 {
        let wire = moved(9, (t / MS) as u32, (t / MS) as f32 / 1000., None);
        let pose = Pose::measure(&wire, retail()).unwrap();
        if let Offer::Send(_) = pacing
            .offer(&wire, pose, source, ring, false, t, retail(), &mut stats)
            .unwrap()
        {
            sent += 1;
        }
        t += period_us;
    }
    sent
}

#[test]
fn near_bots_go_at_their_own_rate_and_far_ones_are_capped() {
    // A bot steps every 250 ms (4 Hz).
    assert_eq!(sent_over(Source::Bot, Ring::R1, 250 * MS, 60), 240);
    // 5 Hz is above 4 Hz: nothing held.
    assert_eq!(sent_over(Source::Bot, Ring::R2, 250 * MS, 60), 240);
    // At most 3.33 Hz, and not halved to 2 Hz by the 250 ms step.
    let far = sent_over(Source::Bot, Ring::R3, 250 * MS, 60);
    assert!((180..=200).contains(&far), "{far}");
}

#[test]
fn humans_are_capped_at_120_hz_near_and_by_ring_far() {
    // A 125 Hz client keeps close to the cap rather than halving.
    let near = sent_over(Source::Human, Ring::R1, 8 * MS, 10);
    assert!((1_100..=1_200).contains(&near), "{near}");
    // Below the cap nothing is held.
    assert_eq!(sent_over(Source::Human, Ring::R1, 10 * MS, 10), 1_000);
    let r2 = sent_over(Source::Human, Ring::R2, 33_333, 30);
    assert!((140..=150).contains(&r2), "{r2}");
    let r3 = sent_over(Source::Human, Ring::R3, 33_333, 30);
    assert!((90..=100).contains(&r3), "{r3}");
}

#[test]
fn an_unheld_delta_goes_out_byte_for_byte() {
    let mut pacing = Pacing::default();
    let mut stats = Stats::default();
    let wire = moved(9, 0, 1., Some(5));
    let pose = Pose::measure(&wire, retail()).unwrap();
    let offer = pacing
        .offer(
            &wire,
            pose,
            Source::Bot,
            Ring::R3,
            false,
            0,
            retail(),
            &mut stats,
        )
        .unwrap();
    assert_eq!(offer, Offer::Send(wire));
}

const FIRST: &str = "synthetic-reservation-0000";
const SECOND: &str = "synthetic-reservation-0001";

fn two_humans() -> Engine<Vec<u8>> {
    let mut engine = engine().with_replication_rings();
    engine.enable_world_ticks();
    reserve(&mut engine, 0);
    reserve(&mut engine, 1);
    for actor in engine.peers.values_mut().chain(engine.active.iter_mut()) {
        ready(actor);
        actor.life = CharacterLife::Alive {
            generation: 1,
            health_quarter_points: 400,
        };
        actor.pending_shared.clear();
    }
    engine
}

fn actor<'a>(engine: &'a mut Engine<Vec<u8>>, id: &str) -> &'a mut Active {
    engine
        .active
        .iter_mut()
        .chain(engine.peers.values_mut())
        .find(|a| a.reservation.id == id)
        .unwrap()
}

/// Offer `wire` (from a source at `x`) to recipient `id` at `now_ms`.
fn offer(
    engine: &mut Engine<Vec<u8>>,
    id: &str,
    wire: Vec<u8>,
    source: Source,
    x: f32,
    now_ms: u64,
) {
    let mut stats = std::mem::take(&mut engine.ring_stats);
    let recipient = actor(engine, id);
    let ring = Ring::between(recipient.ring_viewpoint(), Some(at(x)));
    recipient.queue_paced(
        wire,
        source,
        ring,
        Duration::from_millis(now_ms),
        &mut stats,
    );
    engine.ring_stats = stats;
}

fn queue(engine: &mut Engine<Vec<u8>>, id: &str) -> Vec<Vec<u8>> {
    actor(engine, id).pending_shared.iter().cloned().collect()
}

#[test]
fn a_frame_naming_a_held_character_queues_behind_its_pose() {
    let mut engine = two_humans();
    // The recipient stands at x = 100; the source 400 m away is in R3.
    offer(
        &mut engine,
        FIRST,
        moved(40, 0, 500., Some(9)),
        Source::Human,
        500.,
        0,
    );
    offer(
        &mut engine,
        FIRST,
        moved(40, 50, 501., None),
        Source::Human,
        501.,
        50,
    );
    assert_eq!(queue(&mut engine, FIRST), vec![moved(40, 0, 500., Some(9))]);
    assert_eq!(actor(&mut engine, FIRST).ring_pacing.holds(), 1);
    // An unrelated frame does not release it.
    actor(&mut engine, FIRST).queue_shared(moved(41, 60, 1., None));
    assert_eq!(actor(&mut engine, FIRST).ring_pacing.holds(), 1);
    let removal = CharacterRemoval {
        sequence: 1,
        timestamp_ms: 70,
        player: 40,
    }
    .encode_with_profile(retail())
    .unwrap();
    actor(&mut engine, FIRST).queue_shared(removal.clone());
    assert_eq!(
        queue(&mut engine, FIRST),
        vec![
            moved(40, 0, 500., Some(9)),
            moved(41, 60, 1., None),
            // The held pose (the yaw already went with the first frame), on
            // the removal's wire time.
            moved(40, 70, 501., None),
            removal,
        ]
    );
    assert_eq!(actor(&mut engine, FIRST).ring_pacing.holds(), 0);
}

#[test]
fn the_world_tick_releases_a_pose_whose_source_stopped() {
    let mut engine = two_humans();
    offer(
        &mut engine,
        FIRST,
        moved(40, 0, 500., None),
        Source::Human,
        500.,
        0,
    );
    offer(
        &mut engine,
        FIRST,
        moved(40, 100, 502., None),
        Source::Human,
        502.,
        100,
    );
    engine
        .tick_replication_rings(Duration::from_millis(350), 1)
        .unwrap();
    assert_eq!(
        queue(&mut engine, FIRST).len(),
        1,
        "not yet a full interval"
    );
    engine
        .tick_replication_rings(Duration::from_millis(400), 1)
        .unwrap();
    assert_eq!(
        queue(&mut engine, FIRST),
        // Released on the tick's time, so the coalescing drain can join it.
        vec![moved(40, 0, 500., None), moved(40, 400, 502., None)]
    );
    assert_eq!(engine.ring_stats.expired, 1);
}

#[test]
fn a_held_bot_pose_is_dropped_once_the_recipient_no_longer_holds_the_bot() {
    let mut engine = two_humans();
    offer(
        &mut engine,
        FIRST,
        moved(90, 0, 500., None),
        Source::Bot,
        500.,
        0,
    );
    offer(
        &mut engine,
        FIRST,
        moved(90, 250, 501., None),
        Source::Bot,
        501.,
        250,
    );
    assert_eq!(actor(&mut engine, FIRST).ring_pacing.holds(), 1);
    // The recipient never received bot 90's snapshot (or lost it).
    engine
        .tick_replication_rings(Duration::from_millis(300), 1)
        .unwrap();
    assert_eq!(actor(&mut engine, FIRST).ring_pacing.holds(), 0);
    assert_eq!(queue(&mut engine, FIRST), vec![moved(90, 0, 500., None)]);
    assert_eq!(engine.ring_stats.discarded, 1);
}

#[test]
fn recipients_without_a_viewpoint_get_every_frame() {
    let mut engine = two_humans();
    actor(&mut engine, SECOND).life = CharacterLife::AwaitingRespawn { generation: 1 };
    assert_eq!(actor(&mut engine, SECOND).ring_viewpoint(), None);
    for (t, x) in [(0, 900.), (50, 901.), (100, 902.)] {
        offer(
            &mut engine,
            SECOND,
            moved(40, t, x, None),
            Source::Human,
            x,
            t.into(),
        );
    }
    assert_eq!(queue(&mut engine, SECOND).len(), 3);
}

#[test]
fn bot_state_fanout_is_unchanged_without_the_flag() {
    let mut engine = engine();
    reserve(&mut engine, 0);
    for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
        ready(actor);
        actor.pending_shared.clear();
    }
    engine.bot_registry.known_for_test(FIRST).insert(90);
    for t in [0, 50, 100] {
        engine.broadcast_bot_state_packet(90, moved(90, t, 1900., None));
    }
    assert_eq!(queue(&mut engine, FIRST).len(), 3);
    assert_eq!(engine.ring_stats.offered, [0; 3]);
}

fn driven(index: u16, timestamp_ms: u32, x: f32, throttle: Option<f32>) -> Vec<u8> {
    OwnerDynamics {
        index,
        position: Some(at(x)),
        rotation_xyzw: Some([0., 0.5, 0., -0.5]),
        brake: Some(false),
        throttle,
        smoke_screen: None,
    }
    .encode_relay(retail(), timestamp_ms)
    .unwrap()
}

#[test]
fn vehicle_poses_measure_and_reencode_exactly() {
    let helo = |elapsed: Option<u8>, state: Option<FlightState>| {
        HeloUpdate {
            object_index: 3,
            path_elapsed: elapsed,
            flight_state: state,
        }
        .encode(2, 500, retail())
        .unwrap()
    };
    let aim = |primary| {
        crate::hospital_turret_wire::encode_updates(
            1,
            500,
            &[ServerUpdate {
                index: 4,
                definition: None,
                fields: Fields {
                    yaw: Some(Yaw::new(1500).unwrap()),
                    pitch: Some(Pitch::new(700).unwrap()),
                    primary,
                    ..Default::default()
                },
            }],
            retail(),
        )
        .unwrap()
        .remove(0)
    };
    for (wire, key) in [
        (driven(2, 500, 640.5, Some(-0.75)), (GROUND_MASK, 2)),
        (driven(2, 500, 640.5, None), (GROUND_MASK, 2)),
        (helo(Some(128), None), (HELO_MASK, 3)),
        (aim(None), (HOSPITAL_MASK, 4)),
    ] {
        let pose = Pose::measure(&wire, retail()).expect("a vehicle pose");
        assert_eq!(pose.key(), key);
        assert_eq!(pose.encode(retail()).unwrap(), wire);
    }
    // A flight state change and turret ammunition always go at once.
    assert_eq!(
        Pose::measure(&helo(Some(9), Some(FlightState::Hover)), retail()),
        None
    );
    let item = InventoryItem {
        inventory_update_id: 1,
        gear_slot: 0,
        ammo_pool: 1,
        ammo_count: 9,
        reloading: false,
    };
    assert_eq!(Pose::measure(&aim(Some(item)), retail()), None);
    // Vehicle shapes are retail 2.12 only.
    let prototype = WireProfile::prototype();
    assert_eq!(shape(GROUND_MASK, prototype).map(|s| s.mask), None);
    assert_eq!(
        shape(CHARACTER_MASK, prototype).map(|s| s.mask),
        Some(CHARACTER_MASK)
    );
}

#[test]
fn a_held_driver_pose_keeps_its_rotation_under_a_newer_throttle() {
    let older = Pose::measure(&driven(2, 0, 600., None), retail()).unwrap();
    let mut newer_wire = OwnerDynamics {
        index: 2,
        position: None,
        rotation_xyzw: None,
        brake: None,
        throttle: Some(0.5),
        smoke_screen: None,
    }
    .encode_relay(retail(), 100)
    .unwrap();
    let newer = Pose::measure(&newer_wire, retail()).unwrap();
    newer_wire = older.merge(newer).encode(retail()).unwrap();
    let decoded = OwnerDynamics::decode(
        &crate::replication::ObjectUpdate::decode_with_profile(&newer_wire, retail()).unwrap(),
        retail(),
    )
    .unwrap();
    assert_eq!(decoded[0].position, Some(at(600.)));
    assert_eq!(decoded[0].rotation_xyzw, Some([0., 0.5, 0., -0.5]));
    assert_eq!(decoded[0].brake, Some(false));
    assert_eq!(decoded[0].throttle, Some(0.5));
}

#[test]
fn an_unattributable_vehicle_frame_releases_only_vehicle_holds() {
    let mut engine = two_humans();
    for (t, x) in [(0, 600.), (50, 601.)] {
        offer(
            &mut engine,
            FIRST,
            driven(2, t, x, None),
            Source::Vehicle,
            x,
            t.into(),
        );
        offer(
            &mut engine,
            FIRST,
            moved(40, t, x, None),
            Source::Human,
            x,
            t.into(),
        );
    }
    assert_eq!(actor(&mut engine, FIRST).ring_pacing.holds(), 2);
    // A server ownership change of vehicle 2 (not a pose).
    let owner = crate::ground_vehicles::encode_owner_field(retail(), 60, 2, 0x105).unwrap();
    assert_eq!(touches(&owner, retail()), Touches::Types(GROUND_MASK));
    actor(&mut engine, FIRST).queue_shared(owner.clone());
    let queued = queue(&mut engine, FIRST);
    assert_eq!(queued[queued.len() - 2], driven(2, 60, 601., None));
    assert_eq!(queued[queued.len() - 1], owner);
    let held = actor(&mut engine, FIRST).ring_pacing.held_keys();
    assert_eq!(held, vec![((CHARACTER_MASK, 40), Source::Human)]);
}

#[test]
fn a_mounted_recipient_measures_from_its_vehicle() {
    let mut engine = two_humans();
    let recipient = actor(&mut engine, FIRST);
    recipient.helo_seat = None;
    recipient.ring_mount_viewpoint = Some(at(900.));
    recipient.mounted_bunker = Some(1);
    recipient.mounted_seat = Some(1);
    assert_eq!(recipient.ring_viewpoint(), Some(at(900.)));
    recipient.ring_mount_viewpoint = None;
    assert_eq!(recipient.ring_viewpoint(), None);
}

#[test]
fn bot_poses_are_paced_only_while_the_world_clock_runs() {
    let setup = |ticks: bool| {
        let mut engine = engine().with_replication_rings();
        if ticks {
            engine.enable_world_ticks();
        }
        reserve(&mut engine, 0);
        for actor in engine.active.iter_mut().chain(engine.peers.values_mut()) {
            ready(actor);
            actor.life = CharacterLife::Alive {
                generation: 1,
                health_quarter_points: 400,
            };
            actor.pending_shared.clear();
        }
        engine.bot_registry.known_for_test(FIRST).insert(90);
        for t in [0, 50, 100] {
            engine.broadcast_bot_state_packet(90, moved(90, t, 1900., None));
        }
        engine
    };
    // Bot 90 has no registry position, so it counts as near: offered, sent.
    let mut engine = setup(true);
    assert_eq!(engine.ring_stats.offered, [3, 0, 0]);
    assert_eq!(queue(&mut engine, FIRST).len(), 3);
    // Before the world clock runs nothing is paced at all.
    let mut engine = setup(false);
    assert_eq!(engine.ring_stats.offered, [0; 3]);
    assert_eq!(queue(&mut engine, FIRST).len(), 3);
}

#[test]
fn the_bot_step_experiment_accepts_only_whole_ticks_up_to_the_default() {
    // Only rejected values: an accepted one would change every other test's bots.
    for ms in [0, 40, 75, 260, 1000] {
        assert_eq!(crate::set_bot_step_ms(ms), Err("invalid_bot_step_ms"));
    }
}

/// Offer recipient `id` a far human pose aligned to world ticks.
fn offer_aligned(engine: &mut Engine<Vec<u8>>, id: &str, wire: Vec<u8>, x: f32, now_ms: u64) {
    let mut stats = std::mem::take(&mut engine.ring_stats);
    let recipient = actor(engine, id);
    let ring = Ring::between(recipient.ring_viewpoint(), Some(at(x)));
    let pose = Pose::measure(&wire, retail());
    recipient.queue_measured(
        wire,
        pose,
        Source::Human,
        ring,
        ring != Ring::R1,
        Duration::from_millis(now_ms),
        &mut stats,
    );
    engine.ring_stats = stats;
}

#[test]
fn far_humans_go_out_only_with_world_ticks_on_the_tick_time() {
    let mut engine = two_humans();
    let mut releases = Vec::new();
    // A far (R3) human reporting at 30 Hz for 3 s, ticks every 50 ms.
    for ms in (0..3_000_u64).step_by(10) {
        if ms % 33 == 0 {
            offer_aligned(
                &mut engine,
                FIRST,
                moved(40, ms as u32, 600. + ms as f32 / 100., None),
                600.,
                ms,
            );
            assert!(
                queue(&mut engine, FIRST).len() == releases.len(),
                "never sent off the tick"
            );
        }
        if ms % 50 == 0 {
            engine
                .tick_replication_rings(Duration::from_millis(ms), 1)
                .unwrap();
            let queued = queue(&mut engine, FIRST);
            if queued.len() > releases.len() {
                let pose = Pose::measure(queued.last().unwrap(), retail()).unwrap();
                assert_eq!(
                    u64::from(pose.timestamp_ms),
                    ms,
                    "on the releasing tick's time"
                );
                releases.push(ms);
            }
        }
    }
    // At most ~3.3 Hz, and not starved by the tick grid.
    assert!((9..=11).contains(&releases.len()), "{releases:?}");
    // A released row joins a bot row of the same tick into one update.
    let last = *releases.last().unwrap() as u32;
    let human = queue(&mut engine, FIRST).pop().unwrap();
    let bot = moved(90, last, 1., Some(3));
    let rows: Vec<_> = [&human, &bot]
        .iter()
        .map(|wire| crate::character_coalescing::CharacterRow::measure(wire, retail()).unwrap())
        .collect();
    assert!(crate::character_coalescing::join(&[&human, &bot], &rows, 5, retail()).is_ok());
}

#[test]
fn near_humans_are_never_aligned() {
    let mut engine = two_humans();
    // The recipient stands at x = 100: x = 150 is R1.
    offer_aligned(&mut engine, FIRST, moved(40, 0, 150., None), 150., 0);
    offer_aligned(&mut engine, FIRST, moved(40, 20, 151., None), 151., 20);
    assert_eq!(queue(&mut engine, FIRST).len(), 2);
}

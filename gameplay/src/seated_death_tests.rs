//! SYNTHETIC seated-death checks; see docs/seated-death-dismount.md.
use crate::replication::{BitReader, CharacterPosition, CharacterState, ObjectUpdate};
use crate::*;

/// The fields of one terminal Character update, as a client would read them.
#[derive(Debug, Default)]
pub(crate) struct Terminal {
    pub character: u16,
    pub state: Option<CharacterState>,
    pub position: Option<CharacterPosition>,
    pub yaw: Option<u16>,
    pub health: Option<u16>,
    pub ground_owner: Option<(u16, u16)>,
    pub bunker: Option<(u16, u16, u16)>,
}

/// Decode a Character damage update that may carry a seat exit, a Ground
/// owner record and a family13 ownership record. None for anything else.
pub(crate) fn decode(wire: &[u8], profile: wire_profile::WireProfile) -> Option<Terminal> {
    let update = ObjectUpdate::decode_with_profile(wire, profile).ok()?;
    let mask = update.header.object_type_mask;
    if mask & (1 << 3) == 0 || mask & !((1 << 1) | (1 << 3) | (1 << 13)) != 0 {
        return None;
    }
    let mut bits = BitReader::with_profile(wire, profile);
    bits.position = profile.header_bits();
    let mut out = Terminal::default();
    if mask & (1 << 1) != 0 {
        if bits.read(1).ok()? != 1 {
            return None;
        }
        let index = bits.read(16).ok()? as u16;
        if bits.read(2).ok()? != 1 {
            return None;
        }
        out.ground_owner = Some((index, bits.read(16).ok()? as u16));
        if bits.read(29).ok()? != 0 {
            return None;
        }
    }
    if bits.read(1).ok()? != 1 {
        return None;
    }
    out.character = bits.read(16).ok()? as u16;
    for field in 0..22 {
        if bits.read(1).ok()? == 0 {
            continue;
        }
        match field {
            4 => {
                let packed = bits.read(8).ok()? as u8;
                out.state = Some(CharacterState {
                    state: packed & 63,
                    stance: packed >> 6,
                    user_data: [
                        bits.read(8).ok()? as u8,
                        bits.read(8).ok()? as u8,
                        bits.read(8).ok()? as u8,
                    ],
                });
            }
            5 => {
                let x = bits.read(16).ok()? as f32 / 32.0;
                let negative = bits.read(1).ok()? != 0;
                let y = bits.read(16).ok()? as f32 / 32.0;
                let z = bits.read(16).ok()? as f32 / 32.0;
                out.position = Some(CharacterPosition {
                    x,
                    y: if negative { -y } else { y },
                    z,
                });
            }
            7 => out.yaw = Some(bits.read(10).ok()? as u16),
            8 => {
                bits.read(8).ok()?;
                out.health = Some((bits.read(16).ok()? & 0xfff) as u16);
                bits.read(32).ok()?;
                bits.read(32).ok()?;
                bits.read(32).ok()?;
            }
            _ => return None,
        }
    }
    if bits.read(1).ok()? != 0 {
        return None;
    }
    if mask & (1 << 13) != 0 {
        if bits.read(1).ok()? != 1 {
            return None;
        }
        let index = bits.read(16).ok()? as u16;
        let (mut owner, mut turret) = (None, None);
        for field in 0..25 {
            if bits.read(1).ok()? == 0 {
                continue;
            }
            match field {
                1 => owner = Some(bits.read(16).ok()? as u16),
                6 => turret = Some(bits.read(16).ok()? as u16),
                _ => return None,
            }
        }
        if bits.read(1).ok()? != 0 {
            return None;
        }
        out.bunker = Some((index, owner?, turret?));
    }
    Some(out)
}

/// The one terminal update for `player` among the frames or queued packets.
pub(crate) fn terminal_for<'a>(
    wires: impl IntoIterator<Item = &'a [u8]>,
    player: u16,
    profile: wire_profile::WireProfile,
) -> Terminal {
    let found: Vec<_> = wires
        .into_iter()
        .filter_map(|wire| decode(wire, profile))
        .filter(|t| t.character == player && t.state.is_some_and(|s| s.state == 7))
        .collect();
    assert_eq!(found.len(), 1, "one terminal update: {found:?}");
    found.into_iter().next().unwrap()
}

pub(crate) fn frame_wires(frames: &[OutboundMessage]) -> Vec<Vec<u8>> {
    frames
        .iter()
        .map(|frame| protocol::decode_hex(&frame.payload_hex))
        .collect()
}

/// A terminal update that left a seat: state 7, the exit pose and HP0.
pub(crate) fn assert_seated_exit(terminal: &Terminal) {
    assert_eq!(terminal.state.unwrap().state, 7, "{terminal:?}");
    assert!(terminal.position.is_some(), "exit position: {terminal:?}");
    assert!(terminal.yaw.is_some(), "exit facing: {terminal:?}");
    assert_eq!(terminal.health, Some(0), "{terminal:?}");
}

mod hospital {
    use super::*;
    use crate::spawn_progression::dispatch;
    use crate::structures::domination_bunker_seat_tests::{fixture_for_mode, occupant_fixture};

    fn request(
        engine: &mut Engine<Vec<u8>>,
        kind: u16,
        seat: u32,
        now: u64,
    ) -> Vec<OutboundMessage> {
        let mut wire = kind.to_be_bytes().to_vec();
        if kind != 0x0215 {
            wire.extend(0x0d00_0005u32.to_be_bytes());
            wire.extend(seat.to_be_bytes());
        }
        wire.extend(0x0380_0000u32.to_be_bytes());
        if kind == 0x0217 {
            wire.extend(90u32.to_be_bytes());
        }
        dispatch(engine, &wire, now).unwrap()
    }

    fn seated(game_type: u8) -> Engine<Vec<u8>> {
        let mut engine = fixture_for_mode(game_type);
        engine.item_catalog = human_kill_reward_tests::bot_firearm_items();
        request(&mut engine, 0x0216, 12, 1000);
        let actor = engine.active.as_ref().unwrap();
        assert_eq!(
            (actor.mounted_bunker, actor.mounted_seat),
            (Some(5), Some(12))
        );
        engine
    }

    /// The fixture's one authored exit stands 2 m along +x of the body.
    const EXIT: CharacterPosition = CharacterPosition {
        x: 2.,
        y: 0.,
        z: 0.,
    };

    #[test]
    fn a_seated_hospital_kill_self_leaves_the_seat_in_one_terminal_update() {
        for game_type in [1, 2] {
            let mut engine = seated(game_type);
            let frames = request(&mut engine, 0x0215, 0, 1100);
            let terminal = terminal_for(
                frame_wires(&frames).iter().map(Vec::as_slice),
                0,
                engine.wire_profile,
            );
            assert_seated_exit(&terminal);
            assert_eq!(terminal.position, Some(EXIT));
            // The seat release and the emplacement's new ownership share the packet.
            assert_eq!(terminal.bunker, Some((5, 0x105, u16::MAX)));
            let actor = engine.active.as_ref().unwrap();
            assert!(!actor.life.is_alive());
            assert_eq!((actor.mounted_bunker, actor.mounted_seat), (None, None));
            assert_eq!(actor.tracking.sample.unwrap().position, EXIT);
            assert_eq!(
                actor.terminal_seat,
                Some(seated_death::SeatIdentity::Bunker {
                    index: Some(5),
                    seat: 12
                })
            );
        }
    }

    #[test]
    fn a_dead_occupant_asking_to_dismount_gets_the_terminal_exit_again() {
        let mut engine = seated(1);
        request(&mut engine, 0x0215, 0, 1100);
        let mut sequences = Vec::new();
        for now in [1200, 1300] {
            let frames = request(&mut engine, 0x0217, 12, now);
            let wires = frame_wires(&frames);
            let terminal = terminal_for(wires.iter().map(Vec::as_slice), 0, engine.wire_profile);
            assert_seated_exit(&terminal);
            assert_eq!(terminal.position, Some(EXIT));
            assert_eq!(terminal.bunker, Some((5, 0x105, u16::MAX)));
            sequences.push(
                ObjectUpdate::decode_with_profile(&wires[0], engine.wire_profile)
                    .unwrap()
                    .header
                    .sequence,
            );
        }
        assert!(
            sequences[1] > sequences[0],
            "freshly sequenced: {sequences:?}"
        );
        let record = String::from_utf8_lossy(&engine.writer);
        assert!(!record.contains("bunker_seat_not_owned"));
        assert!(record.contains("\"terminal_exit_replayed\":true"));
        // A client that shows another seat of that hospital is still seated
        // and asks the same way; it gets the same exit.
        let frames = request(&mut engine, 0x0217, 11, 1400);
        let wires = frame_wires(&frames);
        let terminal = terminal_for(wires.iter().map(Vec::as_slice), 0, engine.wire_profile);
        assert_seated_exit(&terminal);
        // Another hospital was never this life's vehicle.
        let mut wire = 0x0217u16.to_be_bytes().to_vec();
        for word in [0x0d00_0006u32, 12, 0x0380_0000, 90] {
            wire.extend(word.to_be_bytes());
        }
        assert!(dispatch(&mut engine, &wire, 1500).unwrap().is_empty());
        assert!(String::from_utf8_lossy(&engine.writer).contains("bunker_seat_not_owned"));
    }

    /// See `death_wire_tests`: a world without weapon scavenging keeps this.
    #[test]
    fn what_clients_are_sent_at_a_seated_death_stays_as_it_is() {
        let mut engine = seated(1);
        let mut log = crate::death_wire_tests::Transcript::default();
        for (kind, now) in [(0x0215, 1100), (0x0217, 1200)] {
            for message in request(&mut engine, kind, 12, now) {
                log.add(
                    message.player_id,
                    &protocol::decode_hex(&message.payload_hex),
                );
            }
        }
        assert_eq!(log.finish(), "3:818b7b1e8617e6d0");
    }

    #[test]
    fn peers_see_a_seated_death_as_final_when_it_happens_and_when_it_is_replayed() {
        let mut engine = seated(1);
        engine.weapon_scavenge = weapon_scavenge::WeaponScavenge::Prompt;
        for (kind, now) in [(0x0215, 1100), (0x0217, 1200)] {
            let frames = frame_wires(&request(&mut engine, kind, 12, now));
            let profile = engine.wire_profile;
            let own = terminal_for(frames.iter().map(Vec::as_slice), 0, profile);
            assert_eq!(own.state.unwrap().user_data, [0; 3]);
            let split = engine.split_update.as_ref().unwrap();
            let peer = decode(split.for_player(1), profile).unwrap();
            assert_eq!(peer.state.unwrap().user_data, [3, 0, 0]);
            for terminal in [own, peer] {
                assert_eq!(terminal.position, Some(EXIT));
                assert_eq!(terminal.bunker, Some((5, 0x105, u16::MAX)));
            }
        }
    }

    fn owner_tick(engine: &mut Engine<Vec<u8>>, timestamp_ms: u32) -> Vec<OutboundMessage> {
        let header = replication::UpdateHeader {
            sequence: engine.active.as_ref().unwrap().latest_owner_sequence + 1,
            nak_sequence: 0,
            client_index: 0,
            object_type_mask: 0,
            timestamp_ms,
        };
        let packet = replication::ObjectUpdate { header, wire: &[] }
            .encode_empty_with_profile(engine.wire_profile)
            .unwrap();
        dispatch(engine, &packet, u64::from(timestamp_ms)).unwrap()
    }

    #[test]
    fn the_next_wave_after_a_seated_death_seats_the_player_with_the_full_loadout() {
        let mut engine = seated(1);
        request(&mut engine, 0x0215, 0, 1100);
        // Sticky rejoin: the stored selection respawns at the next wave.
        let actor = engine.active.as_mut().unwrap();
        actor.squad_spawn = 1;
        actor.selected_spawn = Some(protocol::CharacterSpawnSelection {
            spawn_point_index: 1,
        });
        actor.pending_spawn_deadline = Some(Duration::from_millis(1150));
        actor.round_scores = Some([111, 222]);
        for tick in 1200..1210 {
            owner_tick(&mut engine, tick);
            if engine.active.as_ref().unwrap().life.is_alive() {
                break;
            }
        }
        let actor = engine.active.as_ref().unwrap();
        assert!(actor.life.is_alive(), "{:?}", actor.life);
        assert_eq!(
            (actor.mounted_bunker, actor.mounted_seat),
            (Some(5), Some(12))
        );
        assert_eq!(actor.owner_fields.state.unwrap().user_data, [13, 5, 12]);
        assert_eq!(actor.terminal_seat, None);
        assert_eq!(actor.last_damage.health_quarter_points, 400);
        // The whole selected kit is issued again, full magazine included.
        let handle = actor.current_inventory_handle.unwrap();
        let full = actor
            .reservation
            .character
            .replication_loadout(
                &engine.item_catalog,
                handle.inventory_index,
                actor.wire_profile,
            )
            .unwrap();
        assert_eq!(
            format!("{:?}", actor.spawned_loadout),
            format!("{:?}", Some(full))
        );
    }

    #[test]
    fn a_respawn_into_a_hospital_follows_what_is_queued() {
        let mut engine = seated(1);
        engine.maximum_players = 2;
        let profile = engine.wire_profile;
        // The emplacement's new ownership waits behind this player's death.
        request(&mut engine, 0x0215, 0, 1100);
        let actor = engine.active.as_mut().unwrap();
        let mut queued = actor.pending_shared.clone();
        assert!(!queued.is_empty());
        actor.squad_spawn = 1;
        actor.selected_spawn = Some(protocol::CharacterSpawnSelection {
            spawn_point_index: 1,
        });
        actor.pending_spawn_deadline = Some(Duration::from_millis(1150));
        for tick in 1200..1210 {
            let sent = owner_tick(&mut engine, tick);
            if engine.active.as_ref().unwrap().life.is_alive() {
                assert!(sent.is_empty(), "{sent:?}");
                break;
            }
        }
        let actor = engine.active.as_ref().unwrap();
        assert_eq!(actor.mounted_seat, Some(12));
        let respawn = actor.spawn_delta.as_ref().unwrap();
        queued.push_back(respawn.clone());
        assert_eq!(actor.pending_shared, queued);
        // Character and bunker, and the kit.
        let update = ObjectUpdate::decode_with_profile(respawn, profile).unwrap();
        assert_eq!(update.header.object_type_mask & (1 << 13), 1 << 13);
        assert!(actor.seat_update_waiting());
    }

    #[test]
    fn occupants_killed_with_their_emplacement_leave_its_seats() {
        let (mut engine, mut native) = occupant_fixture();
        let candidate = engine
            .prepare_hospital_occupants(5, u32::MAX, &native, Duration::from_secs(1))
            .unwrap();
        engine
            .record_acquisition_character_effects(candidate, &mut native, 1)
            .unwrap();
        let active = engine.active.as_ref().unwrap();
        let player = active.reservation.player;
        let terminal = terminal_for(
            active.pending_shared.iter().map(Vec::as_slice),
            player,
            engine.wire_profile,
        );
        assert_seated_exit(&terminal);
        assert_eq!(terminal.bunker, Some((5, 0x105, u16::MAX)));
        assert_eq!(active.mounted_seat, None);
        // The other hospital's occupant is untouched.
        let other = engine.peers.values().next().unwrap();
        assert_eq!(other.mounted_bunker, Some(6));
    }

    #[test]
    fn an_occupant_who_reports_not_ready_dies_with_its_emplacement() {
        let (mut engine, mut native) = occupant_fixture();
        crate::spawn_progression::tests::report_ready(&mut engine, false, 900);
        let candidate = engine
            .prepare_hospital_occupants(5, u32::MAX, &native, Duration::from_secs(1))
            .unwrap();
        engine
            .record_acquisition_character_effects(candidate, &mut native, 1)
            .unwrap();
        let active = engine.active.as_ref().unwrap();
        assert!(!active.life.is_alive());
        assert_eq!((active.mounted_bunker, active.mounted_seat), (None, None));
    }
}

#[test]
fn only_a_downed_seated_human_update_carries_an_exit() {
    let mut engine = structures::domination_bunker_seat_tests::fixture();
    let damage = replication::CharacterDamage {
        last_location_and_type: 0,
        health_quarter_points: 0,
        conditions: 0,
        last_attacker: 0,
        last_source_object: 0,
        last_user_data: 0,
    };
    // On foot: the death update is unchanged.
    assert!(
        engine
            .character_damage_update(5, 1, 0, damage, true)
            .seated_exit
            .is_none()
    );
    let actor = engine.active.as_mut().unwrap();
    actor.mounted_bunker = Some(5);
    actor.mounted_seat = Some(3);
    assert!(
        engine
            .character_damage_update(5, 1, 0, damage, true)
            .seated_exit
            .is_some()
    );
    // Non-lethal damage does not move a seated character.
    assert!(
        engine
            .character_damage_update(5, 1, 0, damage, false)
            .seated_exit
            .is_none()
    );
    // No reserved human holds this Character index.
    assert!(
        engine
            .character_damage_update(5, 1, 200, damage, true)
            .seated_exit
            .is_none()
    );
}

/// A client on its deploy screen while a player dies in a seat and another
/// takes it. It is judged by the packets it reads when it is back, in order.
mod deploy_screen {
    use super::*;
    use crate::{
        acquisition_character_effects::{NativeState, Request, Target},
        human_kill_reward_tests::combat_items_for_ground_test,
        spawn_progression::tests::ground_vehicle_runtime::{
            domination_ground_driver::ready_on_foot, escort_driver_engine,
        },
        structures::domination_bunker_seat_tests::occupant_fixture,
    };
    use std::collections::BTreeMap;

    /// The state's user data of someone in a seat: family, vehicle, seat.
    type Seat = [u8; 3];

    fn actor(engine: &Engine<Vec<u8>>, player: u16) -> &Active {
        engine
            .active
            .iter()
            .chain(engine.peers.values())
            .find(|a| a.reservation.player == player)
            .unwrap()
    }

    fn actor_mut(engine: &mut Engine<Vec<u8>>, player: u16) -> &mut Active {
        engine
            .active
            .iter_mut()
            .chain(engine.peers.values_mut())
            .find(|a| a.reservation.player == player)
            .unwrap()
    }

    /// Players 0 to 2, alive on foot with nothing waiting for them.
    fn humans() -> Engine<Vec<u8>> {
        let mut engine = crate::human_kill_reward_tests::fixture();
        spawn_progression::reserve(&mut engine, 2);
        let onlooker = engine.active.as_mut().unwrap();
        spawn_progression::ready(onlooker);
        onlooker.life = CharacterLife::Alive {
            generation: 1,
            health_quarter_points: 400,
        };
        for player in 0..3 {
            actor_mut(&mut engine, player).pending_shared.clear();
        }
        engine
    }

    /// Read what `player` was `sent` and what waits for it. Its client showed
    /// `seats` before.
    fn read(
        engine: &Engine<Vec<u8>>,
        sent: &[OutboundMessage],
        player: u16,
        mut seats: BTreeMap<u16, Seat>,
    ) -> Vec<String> {
        let mut wrong = Vec::new();
        let client = actor(engine, player);
        assert!(!client.replication_backlogged);
        let sent = sent.iter().filter(|frame| frame.player_id == player);
        for update in sent
            .map(|frame| protocol::decode_hex(&frame.payload_hex))
            .chain(client.pending_shared.iter().cloned())
            .filter_map(|wire| decode(&wire, engine.wire_profile))
        {
            let Some(state) = update.state else { continue };
            if state.state != 14 {
                seats.remove(&update.character);
                continue;
            }
            let there = seats.values().any(|seat| *seat == state.user_data);
            seats.insert(update.character, state.user_data);
            if there {
                wrong.push(format!("two in one seat: {seats:?}"));
            }
        }
        wrong.push(format!("{seats:?}"));
        wrong
    }

    /// The world deals `player` a lethal volume.
    fn dies(engine: &mut Engine<Vec<u8>>, player: u16) {
        let character_id = 0x0380_0000 | u32::from(player);
        let CharacterLife::Alive { generation, .. } = actor_mut(engine, player).life else {
            panic!("not alive");
        };
        let state = NativeState {
            invulnerability: Some(0),
            associated_vehicle: Some(protocol::VictimWasMounted::AssociatedVehicle),
        };
        let mut native = BTreeMap::from([(character_id, state)]);
        let target = Target {
            character_id,
            generation,
            world: 1,
        };
        let lethal = Request::VolumeLethal {
            victim_vector: [0., 1., 0.],
        };
        let candidate = engine
            .prepare_acquisition_character_effects(
                &[(target, lethal)],
                &native,
                Duration::from_millis(400),
            )
            .unwrap();
        engine
            .install_acquisition_character_effects(candidate, &mut native)
            .unwrap();
        assert!(!actor_mut(engine, player).life.is_alive());
    }

    /// `player` asks for the seat, relayed to everyone as the engine does.
    /// Returns what everyone was sent.
    fn board(
        engine: &mut Engine<Vec<u8>>,
        player: u16,
        vehicle: u32,
        seat: u32,
    ) -> Vec<OutboundMessage> {
        let mut wire = 0x0216u16.to_be_bytes().to_vec();
        for word in [vehicle, seat, 0x0380_0000 | u32::from(player)] {
            wire.extend(word.to_be_bytes());
        }
        let event = crate::Request::Event {
            v: BRIDGE_VERSION,
            request_id: "synthetic-seat-event".into(),
            reservation_id: actor(engine, player).reservation.id.clone(),
            world_id: 1,
            player_id: player,
            transport: Transport::Udp,
            direction: Direction::ClientToServer,
            rt_type: 0x3d,
            plugin_id: Some(1),
            payload_hex: protocol::encode_hex(&wire),
        };
        let response = engine.handle(event, Duration::from_millis(500), 1);
        assert!(response.ok, "{:?}", response.error);
        assert!(actor_mut(engine, player).is_mounted());
        response.messages
    }

    const VICTIM: u16 = 3;
    const SECOND: u16 = 4;
    const NEXT: u16 = 9;
    const AWAY: u16 = 10;
    const READY: u16 = 11;

    /// Vehicle 4 with `crew` (player, seat), NEXT and READY on foot, and AWAY
    /// on its deploy screen.
    fn crewed_vehicle(crew: &[(u16, u8)]) -> Engine<Vec<u8>> {
        let mut engine = escort_driver_engine();
        for player in [SECOND, NEXT, AWAY, READY] {
            ready_on_foot(&mut engine, player, u64::from(player) + 2);
        }
        engine.item_catalog = combat_items_for_ground_test(0.);
        let items = engine.item_catalog.clone();
        for &(player, seat) in crew {
            // Dressed so that it can be hurt.
            let member = actor_mut(&mut engine, player);
            let character = &member.reservation.character;
            let mut kit = character
                .replication_loadout(&items, 0, member.wire_profile)
                .unwrap();
            kit.inventories[0].slots[12] = Some(3);
            member.spawned_loadout = Some(kit);
            member.current_inventory_handle = Some(replication::InventoryHandle {
                update_id: 1,
                inventory_index: 0,
            });
            member.ground_seat = Some(ground_seats::PassengerSeat {
                vehicle_index: 4,
                seat,
            });
        }
        for player in [AWAY, READY] {
            actor_mut(&mut engine, player).pending_shared.clear();
        }
        actor_mut(&mut engine, AWAY).ready_for_updates = false;
        engine
    }

    #[test]
    fn a_vehicle_seat_is_never_shown_with_the_dead_and_the_next_in_it() {
        let mut engine = crewed_vehicle(&[(VICTIM, 2)]);
        dies(&mut engine, VICTIM);
        let sent = board(&mut engine, NEXT, 0x0100_0004, 2);
        let before = BTreeMap::from([(VICTIM, [1, 4, 2])]);
        for player in [READY, AWAY] {
            assert_eq!(
                read(&engine, &sent, player, before.clone()),
                ["{9: [1, 4, 2]}"],
                "{player}"
            );
        }
    }

    /// The client gets it all, in order, when it is back. Two deaths of one tick
    /// may be joined into one update.
    #[test]
    fn a_returning_client_is_sent_the_deaths_and_then_the_next_in_the_seat() {
        for coalesce in [false, true] {
            let mut engine = crewed_vehicle(&[(VICTIM, 2), (SECOND, 3)]);
            engine.coalesce_character_replication = coalesce;
            dies(&mut engine, VICTIM);
            dies(&mut engine, SECOND);
            board(&mut engine, NEXT, 0x0100_0004, 2);
            assert_eq!(actor(&engine, AWAY).state_frames.len(), 2);
            actor_mut(&mut engine, AWAY).ready_for_updates = true;
            let sent = engine.drain_shared(Vec::new(), 1).unwrap();
            let sent = frame_wires(
                &sent
                    .into_iter()
                    .filter(|frame| frame.player_id == AWAY)
                    .collect::<Vec<_>>(),
            );
            let characters: Vec<_> = sent
                .iter()
                .map(|wire| character_coalescing::objects(wire, engine.wire_profile).unwrap())
                .collect();
            let expected = if coalesce {
                vec![vec![VICTIM, SECOND], vec![NEXT]]
            } else {
                vec![vec![VICTIM], vec![SECOND], vec![NEXT]]
            };
            assert_eq!(characters, expected);
            let last = decode(sent.last().unwrap(), engine.wire_profile).unwrap();
            assert_eq!(last.state.unwrap().user_data, [1, 4, 2]);
            let client = actor(&engine, AWAY);
            assert!(client.pending_shared.is_empty() && client.state_frames.is_empty());
            assert!(!client.replication_backlogged);
        }
    }

    /// Someone in seat 12 of bunker 5, player 2 of its side right beside it,
    /// and players 3 and 4. Returns the occupant.
    fn crewed_bunker() -> (Engine<Vec<u8>>, u16) {
        const BESIDE: u16 = 2;
        let (mut engine, _) = occupant_fixture();
        let victim = engine.active.as_ref().unwrap().reservation.player;
        for player in [BESIDE, 3, 4] {
            spawn_progression::reserve(&mut engine, player);
            let actor = actor_mut(&mut engine, player);
            spawn_progression::ready(actor);
            actor.pending_shared.clear();
        }
        let bunker = engine.bunker_world.as_ref().unwrap().hospital(5).unwrap();
        let (team, faction) = (bunker.team, bunker.faction);
        let spawns = engine.spawn_catalog.as_ref().unwrap();
        let side = std::sync::Arc::new(spawns.for_squad(16 * u16::from(team)).unwrap());
        let next = actor_mut(&mut engine, BESIDE);
        let beside = replication::CharacterPosition {
            x: 1.,
            y: 0.,
            z: 0.,
        };
        next.tracking.client_stands_at(beside, 0);
        next.life = CharacterLife::Alive {
            generation: 1,
            health_quarter_points: 400,
        };
        next.outbound_sequence = 4;
        next.squad_catalog = side;
        next.reservation.character.faction = faction;
        assert_eq!(next.team(), team);
        (engine, victim)
    }

    #[test]
    fn a_bunker_seat_is_never_shown_with_the_dead_and_the_next_in_it() {
        const NEXT: u16 = 2;
        const AWAY: u16 = 3;
        const READY: u16 = 4;
        let (mut engine, victim) = crewed_bunker();
        actor_mut(&mut engine, AWAY).ready_for_updates = false;
        dies(&mut engine, victim);
        let sent = board(&mut engine, NEXT, 0x0d00_0005, 12);
        let before = BTreeMap::from([(victim, [13, 5, 12])]);
        for player in [READY, AWAY] {
            assert_eq!(
                read(&engine, &sent, player, before.clone()),
                ["{2: [13, 5, 12]}"],
                "{player}"
            );
        }
    }

    /// The bunker's owner as `player`'s client has it after all that it was
    /// `sent` and that waits for it.
    fn last_owner(engine: &Engine<Vec<u8>>, sent: &[OutboundMessage], player: u16) -> u16 {
        sent.iter()
            .filter(|frame| frame.player_id == player)
            .map(|frame| protocol::decode_hex(&frame.payload_hex))
            .chain(actor(engine, player).pending_shared.iter().cloned())
            .filter_map(|wire| decode(&wire, engine.wire_profile)?.bunker)
            .next_back()
            .unwrap()
            .1
    }

    /// A client that is back takes the seat while the death of the one before it
    /// still waits in its queue.
    #[test]
    fn a_returning_client_that_boards_is_first_told_that_the_seat_is_free() {
        const NEXT: u16 = 2;
        const READY: u16 = 4;
        let (mut engine, victim) = crewed_bunker();
        actor_mut(&mut engine, NEXT).ready_for_updates = false;
        dies(&mut engine, victim);
        actor_mut(&mut engine, NEXT).ready_for_updates = true;
        assert_eq!(actor(&engine, NEXT).pending_shared.len(), 1);
        let sent = board(&mut engine, NEXT, 0x0d00_0005, 12);
        let before = BTreeMap::from([(victim, [13, 5, 12])]);
        for player in [READY, NEXT] {
            assert_eq!(
                read(&engine, &sent, player, before.clone()),
                ["{2: [13, 5, 12]}"],
                "{player}"
            );
            assert_eq!(last_owner(&engine, &sent, player), NEXT, "{player}");
        }
        // The answer to its request is in the reply to it.
        assert!(actor(&engine, NEXT).pending_shared.is_empty());
    }

    /// What it does not need to know is still not queued for it.
    #[test]
    fn a_death_on_foot_is_not_queued_for_a_client_that_is_away() {
        const AWAY: u16 = 2;
        let mut engine = humans();
        actor_mut(&mut engine, AWAY).ready_for_updates = false;
        dies(&mut engine, 0);
        assert!(actor_mut(&mut engine, AWAY).pending_shared.is_empty());
        assert_eq!(actor_mut(&mut engine, 1).pending_shared.len(), 1);
    }

    /// Player 0 in a bunker seat, and player 2 on its deploy screen.
    fn one_away() -> Engine<Vec<u8>> {
        let mut engine = humans();
        engine.bunker_world = occupant_fixture().0.bunker_world.take();
        let victim = actor_mut(&mut engine, 0);
        (victim.mounted_bunker, victim.mounted_seat) = (Some(5), Some(12));
        actor_mut(&mut engine, 2).ready_for_updates = false;
        engine
    }

    /// With weapon scavenging on, it also learns that the death is final, and
    /// the dead player's own client is still not told.
    #[test]
    fn a_client_that_is_away_learns_that_a_seated_death_is_final() {
        let mut engine = one_away();
        engine.weapon_scavenge = weapon_scavenge::WeaponScavenge::Prompt;
        dies(&mut engine, 0);
        for (player, stage) in [(0, 0), (1, 3), (2, 3)] {
            let queue = &actor(&engine, player).pending_shared;
            assert_eq!(queue.len(), 1, "{player}");
            let state = decode(&queue[0], engine.wire_profile).unwrap().state;
            assert_eq!(state.unwrap().user_data, [stage, 0, 0], "{player}");
        }
    }

    /// Nor does it disconnect one whose bounded queue is full, or keep a rocket
    /// from being told to everyone.
    #[test]
    fn a_seated_death_does_not_fill_the_queue_of_a_client_that_is_away() {
        let mut engine = one_away();
        let away = actor_mut(&mut engine, 2);
        while away.ordinary_shared_len() < away.shared_queue_limit - 1 {
            away.queue_shared(vec![0]);
        }
        dies(&mut engine, 0);
        let away = actor_mut(&mut engine, 2);
        assert!(!away.replication_backlogged);
        assert_eq!(away.pending_shared.len(), away.shared_queue_limit);
        assert_eq!(away.ordinary_shared_len(), away.shared_queue_limit - 1);
        let nothing = engine
            .prepare_acquisition_character_effects(
                &[],
                &BTreeMap::new(),
                Duration::from_millis(500),
            )
            .unwrap();
        assert_eq!(nothing.check_extra_shared(&engine, 1, 1), Ok(()));
        assert!(nothing.check_extra_shared(&engine, 1, 2).is_err());
    }

    /// A death in work that is then dropped leaves nothing in its queue.
    #[test]
    fn a_seated_death_that_is_rolled_back_is_not_queued() {
        let mut engine = one_away();
        let before = engine.character_effect_savepoint();
        dies(&mut engine, 0);
        assert_eq!(actor_mut(&mut engine, 2).pending_shared.len(), 1);
        engine.restore_character_effect_savepoint(before).unwrap();
        assert!(actor_mut(&mut engine, 0).is_mounted());
        let away = actor_mut(&mut engine, 2);
        assert!(away.pending_shared.is_empty() && away.state_frames.is_empty());
    }
}

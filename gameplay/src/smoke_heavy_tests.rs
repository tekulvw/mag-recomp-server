//! Heavy equipment uses the ordinary 1793 hand-throw event.
use super::*;

fn heavy_smoke() -> Engine<Vec<u8>> {
    let mut e = fixture();
    e.v212 = Some(protocol_v212::live::Dialect::new(
        protocol_v212::OptIn::from_value(Some("1")).unwrap(),
        protocol_v212::live::LiveConfig::default(),
    ));
    e.infantry_rockets = Some(Arc::new(infantry_rockets::tests::synthetic_catalog()));
    equip_heavy_smoke(&mut e);
    let actor = e.active.as_mut().unwrap();
    let slots = &mut actor.spawned_loadout.as_mut().unwrap().inventories[MARKSMAN].slots;
    slots[4] = None;
    e
}

fn heavy_launch(e: &Engine<Vec<u8>>, slot: u16) -> Vec<u8> {
    let mut wire = rocket_fixture::launch_wire(e, slot, 3);
    wire[..2].copy_from_slice(&0x0222u16.to_be_bytes());
    let protocol_v212::live::Inbound::Forward(request) =
        e.v212.as_ref().unwrap().inbound(&wire).unwrap()
    else {
        panic!("launch dropped")
    };
    request
}

#[test]
fn heavy_smoke_uses_its_own_stock_and_logs_a_third_throw_over_budget() {
    let mut e = heavy_smoke();
    for (slot, remaining) in [(0, 1), (0, 1), (3, 0)] {
        let launch = heavy_launch(&e, slot);
        dispatch(&mut e, &launch, 1000 + slot as u64).unwrap();
        let actor = e.active.as_ref().unwrap();
        assert_eq!(
            actor.projectiles.get(slot as u8).map(|f| f.item_id),
            Some(SMOKE_ITEM)
        );
        assert_eq!(actor.grenade_count(3), remaining);
        assert_eq!(actor.grenade_count(4), 2);
        assert!(last_event(&e)["decoded"]["ammo_over_budget"].is_null());
    }
    throw_over_budget(&mut e, 1, 1100);
    assert_eq!(e.active.as_ref().unwrap().grenade_count(4), 2);
}

pub(crate) fn throw_over_budget(e: &mut Engine<Vec<u8>>, slot: u8, now: u64) {
    let launch = heavy_launch(e, u16::from(slot));
    dispatch(e, &launch, now).unwrap();
    let record = last_event(e);
    assert_eq!(record["gameplay_denial"], Value::Null);
    let decoded = &record["decoded"];
    assert_eq!(decoded["projectile_created"], true);
    assert_eq!(decoded["ammo_over_budget"], true);
    assert_eq!(decoded["ammo_remaining"], 0);
    assert!(decoded["released_projectile_slot"].is_null());
    let actor = e.active.as_ref().unwrap();
    assert_eq!(actor.grenade_count(3), 0);
    assert_eq!(actor.projectiles.get(slot).unwrap().item_id, SMOKE_ITEM);
}

fn equip_heavy_smoke(e: &mut Engine<Vec<u8>>) {
    let actor = e.active.as_mut().unwrap();
    let mut variants = smoke_variants(actor.reservation.character.faction);
    for v in &mut variants {
        v.fuse_ms = 5000;
        v.volume_duration_ms = 30000;
    }
    e.smoke_grenades = Some(Arc::new(smoke_grenades::Catalog::depot(variants, 8.)));
    let index = actor.current_inventory_handle.unwrap().inventory_index as usize;
    actor.spawned_loadout.as_mut().unwrap().inventories[index].slots[3] = Some(SMOKE_ITEM);
    actor.set_grenade_count(3, 2);
}

pub(crate) fn spend_both_heavy_smokes(e: &mut Engine<Vec<u8>>) {
    equip_heavy_smoke(e);
    for (slot, now) in [(0, 1000), (1, 2000)] {
        let launch = heavy_launch(e, slot);
        dispatch(e, &launch, now).unwrap();
    }
    assert_eq!(e.active.as_ref().unwrap().grenade_count(3), 0);
}

#[test]
fn heavy_smoke_after_a_refill_the_server_never_saw_still_creates_a_cloud() {
    let mut e = human_kill_reward_tests::fixture();
    e.v212 = weapon_scavenge::tests::dialect(None);
    let (catalog, supply) =
        human_static_resupply::tests::sabotage_supply_at([ORIGIN.x, ORIGIN.y, ORIGIN.z]);
    e.profile_static_resupply = Some(catalog);
    e.active.as_mut().unwrap().tracking.server_position(
        ORIGIN,
        player_tracking::PositionOrigin::ServerSpawn,
        0,
    );
    spend_both_heavy_smokes(&mut e);
    // The client leaves with more smoke before the worker's first pulse.
    dispatch(&mut e, &supply(0), 3000).unwrap();
    assert_eq!(e.active.as_ref().unwrap().static_resupply.len(), 1);
    dispatch(&mut e, &supply(1), 3600).unwrap();
    assert!(e.active.as_ref().unwrap().static_resupply.is_empty());
    e.tick_human_static_resupply(Duration::from_millis(4000), 1)
        .unwrap();
    assert_eq!(e.active.as_ref().unwrap().grenade_count(3), 0);
    throw_over_budget(&mut e, 2, 4100);
    report(&mut e, 2, 9100, 4);
    assert_eq!(e.active.as_ref().unwrap().smoke_volumes.volumes().len(), 1);
}

fn last_event(e: &Engine<Vec<u8>>) -> Value {
    e.writer
        .split(|b| *b == b'\n')
        .rev()
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .find(|r| r["op"] == "event")
        .unwrap()
}

#[test]
fn heavy_rocket_still_uses_the_launcher_budget_with_depot_rules() {
    let mut e = infantry_rocket_runtime::tests::fixture();
    let depot = heavy_smoke();
    e.v212 = depot.v212;
    e.smoke_grenades = depot.smoke_grenades;
    let launch = heavy_launch(&e, 1);
    dispatch(&mut e, &launch, 1000).unwrap();
    let owner = e.active.as_ref().unwrap();
    assert!(owner.infantry_rocket_state.occupies(1));
    assert!(owner.projectiles.get(1).is_none());
    assert_eq!(infantry_rocket_runtime::tests::rounds(&e), 3);
}

#[test]
fn heavy_denials_only_return_the_free_projectile_slot_to_its_owner() {
    for case in ["foreign", "unknown", "unconfigured", "legacy", "dead"] {
        let mut e = heavy_smoke();
        let launch = heavy_launch(&e, 2);
        let actor = e.active.as_mut().unwrap();
        let slot = &mut actor.spawned_loadout.as_mut().unwrap().inventories[MARKSMAN].slots[3];
        match case {
            "foreign" => {
                *slot = Some(
                    e.smoke_grenades
                        .as_ref()
                        .unwrap()
                        .variants()
                        .iter()
                        .find(|v| v.faction != actor.reservation.character.faction)
                        .unwrap()
                        .item_id,
                )
            }
            "unknown" => *slot = Some(999),
            "unconfigured" => e.smoke_grenades = None,
            "legacy" => e.v212 = None,
            _ => actor.life = CharacterLife::AwaitingRespawn { generation: 4 },
        }
        let player = actor.reservation.player;
        dispatch(&mut e, &launch, 1000).unwrap();
        let owner = e.active.as_ref().unwrap();
        assert!(owner.projectiles.get(2).is_none(), "{case}");
        assert!(!owner.infantry_rocket_state.occupies(2));
        assert_eq!(owner.grenade_count(3), 2);
        assert_eq!(
            last_event(&e)["decoded"]["released_projectile_slot"],
            2,
            "{case}"
        );
        let removal = |packet: &Vec<u8>| is_removal(packet, &e, player, 2);
        assert!(owner.pending_shared.iter().any(removal), "{case}");
        assert!(!e.peers[OBSERVER].pending_shared.iter().any(removal));
    }
}

fn is_removal(packet: &[u8], e: &Engine<Vec<u8>>, player: u16, slot: u8) -> bool {
    let Ok(update) = ObjectUpdate::decode_with_profile(packet, e.wire_profile) else {
        return false;
    };
    projectile_replication::ProjectileRemoval {
        slot,
        object_index: player,
    }
    .encode_with_profile(
        update.header.sequence,
        update.header.timestamp_ms,
        e.wire_profile,
    )
    .is_ok_and(|wire| wire == packet)
}

fn report(e: &mut Engine<Vec<u8>>, slot: u8, sequence: u32, state: u8) {
    let delta = ProjectileOwnerDelta {
        header: UpdateHeader {
            sequence,
            nak_sequence: 0,
            client_index: 0,
            object_type_mask: 1 << (16 + slot),
            timestamp_ms: sequence,
        },
        update: &ProjectileOwnerUpdate {
            slot,
            object_index: e.active.as_ref().unwrap().reservation.player,
            fields: ProjectileOwnerFields {
                state: Some(state),
                position: Some(ORIGIN),
                rotation_xyzw: None,
            },
        },
    }
    .encode_with_profile(e.wire_profile)
    .unwrap();
    let dialect = e.v212.as_ref().unwrap();
    let wire = dialect.outbound(&delta);
    let protocol_v212::live::Inbound::Forward(update) = dialect.inbound(&wire.messages[0]).unwrap()
    else {
        panic!("report dropped")
    };
    dispatch(e, &update, u64::from(sequence)).unwrap();
}

#[test]
fn heavy_pair_replicates_flight_detonation_late_join_sight_and_separate_expiry() {
    let mut e = heavy_smoke();
    for slot in [0, 3] {
        let mut wire = rocket_fixture::launch_wire(&e, slot, 3);
        wire[..2].copy_from_slice(&0x0222u16.to_be_bytes());
        let owner = e.active.as_ref().unwrap();
        let reply = e.handle(
            Request::Event {
                v: BRIDGE_VERSION,
                request_id: format!("heavy-{slot}"),
                reservation_id: owner.reservation.id.clone(),
                world_id: owner.reservation.world,
                player_id: owner.reservation.player,
                transport: Transport::Tcp,
                direction: Direction::ClientToServer,
                rt_type: 0x3d,
                plugin_id: Some(1),
                payload_hex: protocol::encode_hex(&wire),
            },
            Duration::from_millis(1000 + u64::from(slot)),
            1,
        );
        assert!(reply.ok, "{:?}", reply.error);
        assert!(
            reply.messages.iter().any(|m| {
                let packet = protocol::decode_hex(&m.payload_hex);
                let mut bits = replication::BitReader::with_profile(&packet, e.wire_profile);
                bits.position = 96;
                m.reservation_id == OBSERVER && bits.read(23) == Ok(1 << (17 + slot))
            }),
            "{:?}",
            reply.messages
        );
    }
    drain_shared(&mut e, 1010);
    report(&mut e, 0, 1100, 1);
    assert_eq!(
        e.active
            .as_ref()
            .unwrap()
            .projectiles
            .get(0)
            .unwrap()
            .last_position,
        Some(ORIGIN)
    );
    report(&mut e, 0, 5999, 4);
    assert!(
        e.active
            .as_ref()
            .unwrap()
            .smoke_volumes
            .volumes()
            .is_empty()
    );
    report(&mut e, 0, 6000, 4);
    report(&mut e, 3, 6200, 2);
    e.queue_projectile_publications(Duration::from_millis(6200))
        .unwrap();
    let owner = e.active.as_ref().unwrap();
    let state = &owner.smoke_volumes;
    assert_eq!(state.volumes().len(), 2);
    assert_ne!(
        state.volumes()[0].object_index,
        state.volumes()[1].object_index
    );
    let now = Duration::from_secs(7);
    assert_eq!(
        state
            .snapshot_packets(7000, now, e.wire_profile)
            .unwrap()
            .len(),
        6
    );
    let terminals = |actor: &Active| {
        actor
            .pending_shared
            .iter()
            .filter_map(|packet| ObjectUpdate::decode_with_profile(packet, e.wire_profile).ok())
            .filter_map(|update| {
                projectile::decode_projectile_updates_with_profile(&update, e.wire_profile).ok()
            })
            .flatten()
            .filter(|r| r.fields.state == Some(2))
            .map(|r| r.slot)
            .collect::<Vec<_>>()
    };
    assert_eq!(terminals(&e.peers[OBSERVER]), [0, 3]);
    assert!(terminals(owner).is_empty());
    let player = owner.reservation.player;
    drain_shared(&mut e, 7000);
    for (ms, remaining, slot) in [(36000, 1, 0), (36200, 0, 3)] {
        let now = Duration::from_millis(ms);
        e.queue_projectile_publications(now).unwrap();
        let actor = e.active.as_ref().unwrap();
        assert_eq!(actor.smoke_volumes.volumes().len(), remaining);
        assert_eq!(
            e.smoke_screens(now)
                .blocks([-10., 2.5, 2.5], [10., 2.5, 2.5]),
            remaining > 0
        );
        for recipient in [actor, &e.peers[OBSERVER]] {
            assert!(
                recipient
                    .pending_shared
                    .iter()
                    .any(|p| is_removal(p, &e, player, slot))
            );
            assert!(
                recipient
                    .pending_shared
                    .iter()
                    .any(|p| smoke_volume_replication::is_removal(p, e.wire_profile).is_some())
            );
        }
        drain_shared(&mut e, ms);
    }
}

#[test]
fn heavy_smoke_in_flight_is_removed_on_death_or_release_without_guessing_a_terminal() {
    for leave in [false, true] {
        let mut e = heavy_smoke();
        let launch = heavy_launch(&e, 0);
        dispatch(&mut e, &launch, 1000).unwrap();
        report(&mut e, 0, 1100, 1);
        drain_shared(&mut e, 1100);
        let actor = e.active.as_mut().unwrap();
        let player = actor.reservation.player;
        let reservation_id = actor.reservation.id.clone();
        let now = Duration::from_millis(1200);
        let mut removed = false;
        if leave {
            let reply = e.handle(
                Request::Release {
                    v: BRIDGE_VERSION,
                    request_id: "leave-heavy".into(),
                    reservation_id,
                },
                now,
                1,
            );
            assert!(reply.ok, "{:?}", reply.error);
            removed = reply.messages.iter().any(|m| {
                let packet = protocol::decode_hex(&m.payload_hex);
                let mut bits = replication::BitReader::with_profile(&packet, e.wire_profile);
                bits.position = 96;
                m.reservation_id == OBSERVER && bits.read(23) == Ok(1 << 17)
            });
        } else {
            actor
                .apply_peer_damage(
                    4,
                    replication::CharacterDamage {
                        health_quarter_points: 0,
                        ..actor.last_damage
                    },
                    now,
                )
                .unwrap();
            report(&mut e, 0, 6100, 4);
            assert!(e.active.as_ref().unwrap().projectiles.get(0).is_none());
        }
        e.queue_projectile_publications(Duration::from_secs(7))
            .unwrap();
        let peer = e.reservation_actor(OBSERVER).unwrap();
        assert!(
            removed
                || peer
                    .pending_shared
                    .iter()
                    .any(|p| is_removal(p, &e, player, 0))
        );
        assert!(
            !e.smoke_screens(Duration::from_secs(7))
                .blocks([-10., 2.5, 2.5], [10., 2.5, 2.5])
        );
    }
}

#[test]
fn heavy_flash_and_gas_use_their_own_terminal_effects() {
    for gas in [false, true] {
        let mut e = if gas {
            gas_engine(true)
        } else {
            flash_runtime_tests::fixture()
        };
        let depot = heavy_smoke();
        e.v212 = depot.v212;
        e.infantry_rockets = depot.infantry_rockets;
        if !gas {
            let mut variants: [smoke_grenades::Variant; 3] =
                depot.smoke_grenades.unwrap().variants().try_into().unwrap();
            for v in &mut variants {
                v.item_id += 10;
            }
            e.smoke_grenades = Some(Arc::new(smoke_grenades::Catalog::depot(variants, 8.)));
        }
        let actor = e.active.as_mut().unwrap();
        actor.spawned_loadout.as_mut().unwrap().inventories[MARKSMAN]
            .slots
            .swap(3, 4);
        actor.set_grenade_count(3, 2);
        let launch = heavy_launch(&e, 3);
        dispatch(&mut e, &launch, 1000).unwrap();
        assert_eq!(e.active.as_ref().unwrap().grenade_count(3), 1);
        report(&mut e, 3, 1100, 4);
        let owner = e.active.as_ref().unwrap();
        assert!(owner.projectiles.get(3).unwrap().completed);
        if gas {
            assert!(owner.smoke_volumes.volumes()[0].poison.is_some());
        } else {
            assert!(owner.smoke_volumes.volumes().is_empty());
            assert!(
                !last_event(&e)["decoded"]["flash_terminals"]
                    .as_array()
                    .unwrap()
                    .is_empty()
            );
        }
    }
}

#[test]
fn heavy_frag_needs_a_faction_offer_as_well_as_blast_metadata() {
    for offered in [true, false] {
        let mut e = heavy_smoke();
        let actor = e.active.as_mut().unwrap();
        let faction = actor.reservation.character.faction;
        let offer = if offered { faction } else { (faction + 1) % 3 };
        e.item_catalog = frag_items(offer);
        actor.spawned_loadout.as_mut().unwrap().inventories[MARKSMAN].slots[3] = Some(4);
        actor.set_grenade_count(3, 1);
        let launch = heavy_launch(&e, 3);
        dispatch(&mut e, &launch, 1000).unwrap();
        if offered {
            report(&mut e, 3, 1100, 4);
            let actor = e.active.as_ref().unwrap();
            assert!(actor.projectiles.get(3).unwrap().completed);
            assert_eq!(actor.grenade_count(3), 0);
            assert!(actor.smoke_volumes.volumes().is_empty());
        } else {
            assert!(e.active.as_ref().unwrap().projectiles.get(3).is_none());
            assert_eq!(last_event(&e)["decoded"]["released_projectile_slot"], 3);
        }
    }
}

fn frag_items(offer: u8) -> Arc<item_catalog::ItemCatalog> {
    let (mut raw, combat) =
        human_kill_reward_tests::combat_fixture_documents(true, 0., 0., Some(1.25), false, false);
    raw["items"]["FactionItemList0:4"] = json!({"authored_ref":"FactionItemList0:4","faction_list":"FactionItemList0",
        "local_ordinal":4,"wire_item_id":null,"name":"synthetic_frag","item_type":"kWeapon",
        "definition":{"group":"weapons","name":"synthetic_frag"}});
    raw["definitions"]["weapons"]["synthetic_frag"] = json!({"parameters":{"magazine_capacity":1}});
    let items = item_catalog::ItemCatalog::from_value_for_application(
        raw,
        human_kill_reward_tests::synthetic_blast_rules(),
        20231,
    )
    .unwrap();
    let armory = retail_armory::RetailArmory::from_json(&json!({
        "schema_version":1,"application_id":20231,"source_sha256":{"synthetic":"a".repeat(64)},
        "items":[{"wire_id":2,"name":"synthetic_rifle","authored_ref":"FactionItemList0:2",
            "available_bit":2,"factions":[0,1,2],"primary_ammo":9},
            {"wire_id":4,"name":"synthetic_frag","authored_ref":"FactionItemList0:4",
            "available_bit":4,"factions":[offer],"primary_ammo":null}],
        "factions":(0..3).map(|f| json!({"faction":f,"available_item_bits":[],"skill_ids":[],
            "loadouts":(0..5).map(|_|json!({"update_id":1,"items":vec![None::<u16>;22]})).collect::<Vec<_>>()
        })).collect::<Vec<_>>()
    }).to_string()).unwrap();
    Arc::new(items.with_retail_armory(armory).with_retail_combat(
        retail_combat::RetailCombatCatalog::from_json(&combat.to_string()).unwrap(),
    ))
}

#[test]
fn heavy_stock_follows_the_spawned_kit_and_waits_for_the_next_life_to_change() {
    let mut e = loadout_selection_tests::fixture();
    let depot = heavy_smoke();
    e.v212 = depot.v212;
    e.smoke_grenades = depot.smoke_grenades;
    let actor = e.active.as_mut().unwrap();
    e.item_catalog = frag_items(actor.reservation.character.faction);
    actor
        .reservation
        .character
        .loadouts
        .as_mut()
        .unwrap()
        .inventories[1][3] = Some(4);
    for (index, now, stock) in [(1, 1000, 1), (0, 3000, 0)] {
        dispatch(&mut e, &[0x02, 0x52, index], now).unwrap();
        let actor = e.active.as_mut().unwrap();
        actor.life = CharacterLife::AwaitingRespawn { generation: 4 };
        actor.objective_assigned = true;
        actor.objective_needs_clear = false;
        dispatch(&mut e, &0x0211u16.to_be_bytes(), now + 100).unwrap();
        let update = ObjectUpdate {
            header: UpdateHeader {
                sequence: now as u32,
                nak_sequence: 0,
                client_index: 0,
                object_type_mask: 0,
                timestamp_ms: now as u32,
            },
            wire: &[],
        }
        .encode_empty_with_profile(e.wire_profile)
        .unwrap();
        dispatch(&mut e, &update, now + 200).unwrap();
        let actor = e.active.as_ref().unwrap();
        assert!(actor.life.is_alive());
        assert_eq!(
            actor.current_inventory_handle.unwrap().inventory_index,
            index
        );
        assert_eq!(actor.grenade_count(3), stock);
        if index == 1 {
            dispatch(&mut e, &[0x02, 0x52, 0], now + 300).unwrap();
            let launch = heavy_launch(&e, 0);
            dispatch(&mut e, &launch, now + 400).unwrap();
            assert!(e.active.as_ref().unwrap().projectiles.get(0).is_some());
            assert_eq!(e.active.as_ref().unwrap().grenade_count(3), 0);
        }
    }
}

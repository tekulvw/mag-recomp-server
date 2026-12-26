//! SYNTHETIC checks of the weapon exchange with a dead character. Invented
//! players, kits, weapons, positions and timings; no game files. What clients
//! get is read from the wire.
use super::*;
use crate::death_wire_tests::{at, claimed, kill_self, side_faction};
use crate::human_kill_reward_tests as combat;
use crate::replication::{BitReader, CharacterInventory, InventoryHandle, InventoryItem};
use crate::spawn_progression::reserve;
use crate::weapon_scavenge::tests::{
    actor, actor_mut, down, event, humans, name, records, request, setting,
};

const SWAP: Option<&str> = Some("swap");

/// The inventory fields of one update of a single character.
#[derive(Clone, Debug, Default, PartialEq)]
struct Seen {
    character: u16,
    /// Every field the update carries, by its v1.0 number.
    fields: Vec<u8>,
    state: Option<(u8, u8)>,
    item: Option<InventoryItem>,
    secondary: Option<InventoryItem>,
    primary_equipped: Option<bool>,
    loadouts: Vec<(u8, [Option<u16>; 22])>,
    single: Option<(u8, [Option<u16>; 22])>,
    handle: Option<InventoryHandle>,
}
fn inventory(b: &mut BitReader<'_>) -> (u8, [Option<u16>; 22]) {
    let id = b.read(8).unwrap() as u8;
    let slots = [(); 22].map(|()| (b.read(1).unwrap() == 1).then(|| b.read(12).unwrap() as u16));
    (id, slots)
}
fn item(b: &mut BitReader<'_>) -> InventoryItem {
    InventoryItem {
        inventory_update_id: b.read(8).unwrap() as u8,
        gear_slot: b.read(5).unwrap() as u8,
        ammo_pool: b.read(2).unwrap() as u8,
        ammo_count: b.read(8).unwrap() as u8,
        reloading: b.read(1).unwrap() == 1,
    }
}
/// Reads an update of one Character and nothing else.
fn read_wire(wire: &[u8]) -> Option<Seen> {
    let profile = wire_profile::WireProfileCatalog::embedded()
        .profile(20231)
        .unwrap();
    let mut b = BitReader::with_profile(wire, profile);
    // Retail's object update.
    if b.read(16).ok()? != 8 {
        return None;
    }
    b.read(32).ok()?;
    b.read(32).ok()?;
    b.read(16).ok()?;
    let mask = b.read(20).ok()?;
    b.read(32).ok()?;
    if mask != 1 << 3 || b.read(1).ok()? != 1 {
        return None;
    }
    let mut seen = Seen {
        character: b.read(16).ok()? as u16,
        ..Default::default()
    };
    for field in 0..=21 {
        if b.read(1).unwrap() == 0 {
            continue;
        }
        seen.fields.push(field);
        let mut skip = |mut bits: usize| {
            while bits > 0 {
                let part = bits.min(32);
                b.read(part).unwrap();
                bits -= part;
            }
        };
        match field {
            0 => skip(1),
            1 => skip(16),
            3 => {
                skip(1 + 8 + 8);
                let name = b.read(16).unwrap() as usize;
                for _ in 0..name + 8 + 36 {
                    b.read(8).unwrap();
                }
            }
            4 => {
                let packed = b.read(8).unwrap() as u8;
                seen.state = Some((packed & 63, packed >> 6));
                b.read(24).unwrap();
            }
            5 => skip(49),
            6 => skip(8),
            7 => skip(10),
            8 => skip(120),
            9 => {}
            11 => seen.item = Some(item(&mut b)),
            12 => seen.secondary = Some(item(&mut b)),
            13 => seen.primary_equipped = Some(b.read(1).unwrap() == 1),
            15 => seen.loadouts = (0..5).map(|_| inventory(&mut b)).collect(),
            16 => seen.single = Some(inventory(&mut b)),
            17 => {
                seen.handle = Some(InventoryHandle {
                    update_id: b.read(8).unwrap() as u8,
                    inventory_index: b.read(8).unwrap() as u8,
                });
            }
            18 => skip(64),
            other => panic!("field {other}"),
        }
    }
    assert_eq!(b.read(1), Ok(0), "one character");
    Some(seen)
}
fn slots(items: &[(usize, u16)]) -> [Option<u16>; 22] {
    let mut slots = [None; 22];
    for &(slot, item) in items {
        slots[slot] = Some(item);
    }
    slots
}
/// A kit whose current inventory is the single one.
fn single_kit(kit: &replication::CharacterLoadout) -> replication::CharacterLoadout {
    let mut kit = kit.clone();
    kit.handle = InventoryHandle {
        update_id: 9,
        inventory_index: 5,
    };
    kit.primary.inventory_update_id = 9;
    kit.single = Some(CharacterInventory {
        update_id: 9,
        slots: slots(&[(0, 700), (3, 41), (14, 701), (17, 702), (21, 42)]),
    });
    kit
}
fn fixture_kit() -> replication::CharacterLoadout {
    crate::human_kill_reward_tests::fixture()
        .active
        .unwrap()
        .equipped_loadout()
        .unwrap()
}

#[test]
fn a_single_inventory_and_its_handle_travel_in_one_update() {
    let engine = crate::human_kill_reward_tests::fixture();
    let kit = single_kit(&fixture_kit());
    let packet = replication::multiplayer::CharacterSingleInventory {
        timestamp_ms: 77,
        object_index: 5,
        loadout: &kit,
    }
    .encode_with_profile(engine.wire_profile)
    .unwrap();
    assert_eq!(
        read_wire(&packet).unwrap(),
        Seen {
            character: 5,
            fields: vec![16, 17],
            single: Some((9, kit.single.as_ref().unwrap().slots)),
            handle: Some(kit.handle),
            ..Default::default()
        }
    );
    // An ordinary kit has nothing to say here.
    let ordinary = replication::multiplayer::CharacterSingleInventory {
        timestamp_ms: 77,
        object_index: 5,
        loadout: &fixture_kit(),
    };
    assert!(ordinary.encode_with_profile(engine.wire_profile).is_err());
}

#[test]
fn a_joining_clients_snapshot_carries_the_single_inventory_only_when_there_is_one() {
    let engine = crate::human_kill_reward_tests::fixture();
    let ordinary = fixture_kit();
    let swapped = single_kit(&ordinary);
    let snapshot = |kit: &replication::CharacterLoadout| {
        let packet = dummy::character_snapshot(
            6,
            1,
            77,
            kit,
            1,
            engine.wire_profile,
            "Synthetic",
            replication::SquadAddress::from_index(0).unwrap(),
            Some(&replication::CharacterRespawn::at_position(
                77,
                replication::CharacterPosition {
                    x: 1.,
                    y: 2.,
                    z: 3.,
                },
            )),
            Default::default(),
        )
        .unwrap();
        read_wire(&packet).unwrap()
    };
    let before = snapshot(&ordinary);
    assert_eq!((&before.single, before.loadouts.len()), (&None, 5));
    let after = snapshot(&swapped);
    assert_eq!(after.loadouts, before.loadouts, "the five loadouts stay");
    assert_eq!(after.single, Some((9, swapped.single.unwrap().slots)));
    assert_eq!(after.handle, Some(swapped.handle));
    assert_eq!(after.item, Some(swapped.primary));
}

#[test]
fn a_handle_that_selects_a_missing_single_inventory_is_never_sent() {
    let mut kit = single_kit(&fixture_kit());
    kit.single = None;
    assert!(kit.current_inventory().is_none());
    let engine = crate::human_kill_reward_tests::fixture();
    let respawn = dummy::respawn_for(
        6,
        2,
        77,
        replication::CharacterPosition {
            x: 1.,
            y: 2.,
            z: 3.,
        },
        &kit,
        engine.wire_profile,
    );
    assert_eq!(respawn, Err("unsupported_inventory_index"));
}

/// The looter's own rifle: 40 HP, nine rounds.
const RIFLE: u16 = 2;
const ARMOR: u16 = 3;
/// The enemies' gun, from another faction's items: 60 HP, thirty rounds.
const FOREIGN: u16 = 3127;
/// A weapon the server has no damage rules for.
const UNRULED: u16 = 6;
const BOT: u16 = 9;
const LOOTER: u16 = 1;

fn weapons() -> std::sync::Arc<item_catalog::ItemCatalog> {
    let (mut raw, mut metadata) =
        combat::combat_fixture_documents(false, 0., 0., None, true, false);
    for (list, ordinal, name, magazine) in [
        (3, 5, "synthetic_foreign", 30),
        (0, 6, "synthetic_unruled", 5),
    ] {
        let reference = format!("FactionItemList{list}:{ordinal}");
        raw["items"][&reference] = json!({"authored_ref":reference,
            "faction_list":format!("FactionItemList{list}"),"local_ordinal":ordinal,
            "wire_item_id":null,"name":name,"item_type":"kWeapon",
            "definition":{"group":"weapons","name":name}});
        let mut weapon = raw["definitions"]["weapons"]["synthetic_rifle"].clone();
        weapon["parameters"]["magazine_capacity"] = json!(magazine);
        raw["definitions"]["weapons"][name] = weapon;
    }
    let mut bullet = metadata["bullets"]["2"].clone();
    bullet["authored_ref"] = json!("FactionItemList3:5");
    bullet["name"] = json!("synthetic_foreign");
    bullet["damage"]["character"] = json!(60.);
    bullet["magazine_capacity"] = json!(30);
    bullet["initial_magazine_count"] = json!(3);
    metadata["bullets"][FOREIGN.to_string()] = bullet;
    let rules = blast_rules::CharacterBlastRules {
        armor_rating_reduction: 0.,
        armor_prevention_reduction: 0.,
        hit_location: 3,
        damage_type: 10,
    };
    let items = item_catalog::ItemCatalog::from_value_for_application(raw, rules, 20231).unwrap();
    combat::finish_combat_fixture(items, &metadata)
}
fn place(engine: &mut Engine<Vec<u8>>, player: u16, x: f32, y: f32, z: f32) {
    actor_mut(engine, player).tracking.server_position(
        replication::CharacterPosition { x, y, z },
        player_tracking::PositionOrigin::ServerSpawn,
        0,
    );
}
/// A looter (player 1, team 1, rifle), a living human enemy (0) and a dead
/// enemy bot (9) with the foreign gun two metres away, and an onlooker (2) of
/// the enemies' team. Everybody holds everybody's snapshot.
fn world(value: Option<&str>) -> Engine<Vec<u8>> {
    let (range, id) = crate::bot_incapacitation::tests::shooting_range();
    let mut bot = range.bot_registry.bots[&id].clone();
    let mut engine = humans(value);
    engine.item_catalog = weapons();
    let looter = actor(&engine, LOOTER).equipped_loadout().unwrap();
    let onlooker = actor_mut(&mut engine, 2);
    onlooker.current_inventory_handle = Some(looter.handle);
    onlooker.spawned_loadout = Some(looter.clone());
    onlooker.observed_primary = Some(looter.primary);
    onlooker.primary_equipped = true;
    let team = actor(&engine, 0).squad_catalog.clone();
    actor_mut(&mut engine, 2).squad_catalog = team;
    let victim = actor_mut(&mut engine, 0);
    victim.spawned_loadout.as_mut().unwrap().inventories[0].slots[0] = Some(FOREIGN);
    victim.observed_primary.as_mut().unwrap().ammo_count = 30;
    bot.target.object_index = BOT;
    bot.target.loadout = looter;
    bot.target.loadout.inventories[0].slots = slots(&[(0, FOREIGN), (12, ARMOR)]);
    bot.target.loadout.inventories[0].update_id = 7;
    bot.target.loadout.handle.update_id = 7;
    bot.target.loadout.primary.inventory_update_id = 7;
    bot.target.loadout.primary.ammo_count = 30;
    bot.target.squad = replication::SquadAddress::from_index(0).unwrap();
    bot.health = 0;
    bot.damage.health_quarter_points = 0;
    let runtime = bot.target.runtime.as_mut().unwrap();
    runtime.since = at(500);
    runtime.physics_motion = None;
    runtime.position = replication::CharacterPosition {
        x: 102.,
        y: 3.,
        z: 100.,
    };
    engine.bot_registry.bots.insert(BOT, bot);
    for player in 0..3 {
        engine
            .bot_registry
            .known_for_test(&name(player))
            .insert(BOT);
        place(&mut engine, player, 100., 3., 100.);
        let side = actor(&engine, player).team();
        let faction = side_faction(&engine, side);
        actor_mut(&mut engine, player).reservation.character.faction = faction;
        actor_mut(&mut engine, player).pending_shared.clear();
    }
    engine
}
/// The request for a weapon, as the v1.0 client sends it.
fn ask(engine: &mut Engine<Vec<u8>>, player: u16, body: u16, ms: u64) {
    let mut payload = vec![0x02, 0x1e];
    payload.extend(body.to_be_bytes());
    let response = engine.handle(request(player, &payload), at(ms), 1);
    assert!(response.ok, "{:?}", response.error);
    assert!(response.messages.is_empty(), "a request has no answer");
}
/// Character updates and the player each went to.
type Mail = Vec<(u16, Seen)>;
/// An owner update, as its client sends it.
fn report(
    engine: &mut Engine<Vec<u8>>,
    player: u16,
    fields: &player_tracking::ClientCharacterFields,
    ms: u64,
) -> Mail {
    let wire = replication::multiplayer::CharacterOwnerDelta {
        sequence: actor(engine, player).latest_owner_sequence + 1,
        timestamp_ms: ms as u32,
        player,
        fields,
    }
    .encode_with_profile(engine.wire_profile)
    .unwrap();
    let response = engine.handle(request(player, &wire), at(ms), 1);
    assert!(response.ok, "{:?}", response.error);
    response
        .messages
        .iter()
        .filter_map(|m| {
            Some((
                m.player_id,
                read_wire(&protocol::decode_hex(&m.payload_hex))?,
            ))
        })
        .collect()
}
/// Everybody's next update; returns what each client gets then.
fn deliver(engine: &mut Engine<Vec<u8>>, ms: u64) -> Mail {
    (0..3)
        .flat_map(|player| report(engine, player, &Default::default(), ms))
        .collect()
}
/// `player`'s updates that touch a character's inventory or weapon.
fn weapons_for(player: u16, mail: &Mail) -> Vec<Seen> {
    mail.iter()
        .filter(|(to, seen)| *to == player && seen.fields.iter().any(|f| (11..=17).contains(f)))
        .map(|(_, seen)| seen.clone())
        .collect()
}
fn single_update(character: u16, update_id: u8, items: &[(usize, u16)]) -> Seen {
    Seen {
        character,
        fields: vec![16, 17],
        single: Some((update_id, slots(items))),
        handle: Some(InventoryHandle {
            update_id,
            inventory_index: 5,
        }),
        ..Default::default()
    }
}
fn swapped(engine: &Engine<Vec<u8>>) -> Vec<Value> {
    records(engine, "weapon_scavenged")
}
fn refusals(engine: &Engine<Vec<u8>>) -> Vec<Value> {
    records(engine, "weapon_scavenge_requested")
        .iter()
        .map(|row| row["refused"].clone())
        .collect()
}
fn kit_of(engine: &Engine<Vec<u8>>, player: u16) -> replication::CharacterLoadout {
    actor(engine, player).equipped_loadout().unwrap()
}
fn bot_kit(engine: &Engine<Vec<u8>>) -> &replication::CharacterLoadout {
    &engine.bot_registry.bots[&BOT].target.loadout
}
fn carried(kit: &replication::CharacterLoadout) -> (u8, u8, Option<u16>) {
    let current = kit.current_inventory().unwrap();
    (
        kit.handle.inventory_index,
        kit.handle.update_id,
        current.slots[0],
    )
}
fn full(update_id: u8, ammo_count: u8) -> InventoryItem {
    InventoryItem {
        inventory_update_id: update_id,
        gear_slot: 0,
        ammo_pool: 0,
        ammo_count,
        reloading: false,
    }
}
/// Kills player 0 for good, two metres from the looter.
fn kill_enemy(engine: &mut Engine<Vec<u8>>, ms: u64) {
    place(engine, 0, 102., 3., 100.);
    event(engine, 0, &kill_self(0), ms);
    assert!(matches!(
        actor(engine, 0).life,
        CharacterLife::AwaitingRespawn { .. }
    ));
    deliver(engine, ms);
}

#[test]
fn only_the_primary_and_its_attachments_change_hands() {
    let mut looter = fixture_kit();
    let mut body = fixture_kit();
    let kit = |base: u16| std::array::from_fn(|slot| Some(base + slot as u16));
    looter.inventories[0].slots = kit(100);
    body.inventories[2].slots = kit(200);
    // A gun without a sight or a grip.
    body.inventories[2].slots[14] = None;
    body.inventories[2].slots[17] = None;
    looter.handle.update_id = 255;
    body.handle = InventoryHandle {
        update_id: 40,
        inventory_index: 2,
    };
    let (chosen_looter, chosen_body) = (looter.inventories.clone(), body.inventories.clone());
    exchange(&mut looter, &mut body, [30, 9]);
    for (kit, update_id, own, other, magazine) in
        [(&looter, 1, 100, 200, 30), (&body, 41, 200, 100, 9)]
    {
        assert_eq!(
            kit.handle,
            InventoryHandle {
                update_id,
                inventory_index: 5
            },
            "0 is skipped"
        );
        let current = kit.current_inventory().unwrap();
        assert_eq!(current.update_id, update_id);
        for slot in 0..22 {
            let from = if [0, 14, 15, 16, 17].contains(&slot) {
                other
            } else {
                own
            };
            let missing = from == 200 && [14, 17].contains(&slot);
            let expected = (!missing).then_some(from + slot as u16);
            assert_eq!(current.slots[slot], expected, "slot {slot}");
        }
        assert_eq!(kit.primary, full(update_id, magazine));
        assert!(kit.primary_equipped);
    }
    let same = |a: &[CharacterInventory; 5], b: &[CharacterInventory; 5]| {
        a.iter()
            .zip(b)
            .all(|(a, b)| (a.update_id, a.slots) == (b.update_id, b.slots))
    };
    assert!(same(&looter.inventories, &chosen_looter));
    assert!(same(&body.inventories, &chosen_body));
    // Swapping back starts from the single inventories.
    exchange(&mut looter, &mut body, [9, 30]);
    assert_eq!(looter.current_inventory().unwrap().slots, kit(100));
    assert_eq!((looter.handle.update_id, body.handle.update_id), (2, 42));
    assert_eq!(looter.handle.inventory_index, 5);
}

#[test]
fn every_client_gets_both_single_inventories_and_the_looter_no_held_weapon() {
    let mut engine = world(SWAP);
    ask(&mut engine, LOOTER, BOT, 1000);
    let expected = [
        single_update(LOOTER, 2, &[(0, FOREIGN), (12, ARMOR)]),
        single_update(BOT, 8, &[(0, RIFLE), (12, ARMOR)]),
    ];
    let mail = deliver(&mut engine, 1010);
    let later = deliver(&mut engine, 1020);
    for player in 0..3 {
        assert_eq!(weapons_for(player, &mail), expected, "player {player}");
        assert!(weapons_for(player, &later).is_empty(), "sent once");
    }
    let looter = actor(&engine, LOOTER);
    assert_eq!(carried(&kit_of(&engine, LOOTER)), (5, 2, Some(FOREIGN)));
    assert_eq!(looter.observed_primary, Some(full(2, 30)));
    assert!(looter.primary_equipped);
    assert_eq!(carried(bot_kit(&engine)), (5, 8, Some(RIFLE)));
    assert_eq!(bot_kit(&engine).primary, full(8, 9));
    let rows = swapped(&engine);
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0],
        json!({"op":"weapon_scavenged","timestamp_ms":1000,"reservation_id":name(LOOTER),
            "player_id":LOOTER,"corpse_index":BOT,"corpse_kind":"bot",
            "taken_item":FOREIGN,"left_item":RIFLE,
            "looter_update_id":2,"corpse_update_id":8,
            "distance_m":2.0,"height_difference_m":0.0,
            "sequence":rows[0]["sequence"],"unix_seconds":1})
    );
    assert!(refusals(&engine).is_empty());
}

#[test]
fn a_client_without_the_bot_waits_for_its_snapshot() {
    let mut engine = world(SWAP);
    let known = engine.bot_registry.known_for_test(&name(2));
    known.remove(&BOT);
    ask(&mut engine, LOOTER, BOT, 1000);
    let mail = deliver(&mut engine, 1010);
    let about = |player| -> Vec<u16> {
        let seen = weapons_for(player, &mail);
        seen.iter().map(|s| s.character).collect()
    };
    assert_eq!(about(0), [LOOTER, BOT]);
    assert_eq!(about(2), [LOOTER]);
}

#[test]
fn a_human_body_and_its_own_client_get_the_same() {
    let mut engine = world(SWAP);
    kill_enemy(&mut engine, 1000);
    // The dead player's client may be on its deploy screen already.
    actor_mut(&mut engine, 0).ready_for_updates = false;
    ask(&mut engine, LOOTER, 0, 1500);
    let expected = [
        single_update(LOOTER, 2, &[(0, FOREIGN), (12, ARMOR)]),
        single_update(0, 2, &[(0, RIFLE), (12, ARMOR)]),
    ];
    let queued: Mail = actor(&engine, 0)
        .pending_shared
        .iter()
        .filter_map(|packet| Some((0, read_wire(packet)?)))
        .collect();
    assert_eq!(weapons_for(0, &queued), expected);
    let mail = deliver(&mut engine, 1510);
    for player in [1, 2] {
        assert_eq!(weapons_for(player, &mail), expected, "player {player}");
    }
    assert_eq!(carried(&kit_of(&engine, 0)), (5, 2, Some(RIFLE)));
    assert_eq!(swapped(&engine)[0]["corpse_kind"], "human");
}

#[test]
fn a_joining_client_gets_the_single_inventory_of_everyone_who_has_one() {
    let mut engine = world(SWAP);
    ask(&mut engine, LOOTER, BOT, 1000);
    kill_enemy(&mut engine, 1100);
    ask(&mut engine, 2, BOT, 1200);
    assert_eq!(refusals(&engine), ["same_team"], "the onlooker has its own");
    reserve(&mut engine, 3);
    for player in 0..4 {
        let joined = actor_mut(&mut engine, player);
        joined.claimed = Some(claimed(player));
        joined.spawn_delta = (player < 3).then(Vec::new);
    }
    let sent = event(&mut engine, 3, &[0, 6, 0x80], 1300).messages;
    let bot = engine.bot_registry.bots[&BOT]
        .snapshot(at(1300), engine.wire_profile, true)
        .unwrap();
    let mut seen: Vec<_> = actor(&engine, 3)
        .pending_shared
        .iter()
        .cloned()
        .chain(sent.iter().map(|m| protocol::decode_hex(&m.payload_hex)))
        .filter_map(|packet| read_wire(&packet))
        .collect();
    seen.push(read_wire(&bot).unwrap());
    let handed = |character: u16| {
        let row = seen
            .iter()
            .find(|s| s.character == character && !s.loadouts.is_empty())
            .unwrap_or_else(|| panic!("character {character}"));
        (
            row.single.map(|(id, slots)| (id, slots[0])),
            row.handle.unwrap().inventory_index,
            row.item.unwrap(),
        )
    };
    assert_eq!(handed(LOOTER), (Some((2, Some(FOREIGN))), 5, full(2, 30)));
    assert_eq!(handed(BOT), (Some((8, Some(RIFLE))), 5, full(8, 9)));
    assert_eq!((handed(0).0, handed(0).1), (None, 0));
    assert_eq!((handed(2).0, handed(2).1), (None, 0));
}

/// Everything a swap could touch, and what is queued for whom.
fn untouched(engine: &Engine<Vec<u8>>) -> Vec<String> {
    let mut state: Vec<_> = (0..3)
        .map(|player| {
            let a = actor(engine, player);
            format!(
                "{:?} {:?} {:?} {:?} {:?} {:?}",
                a.life,
                a.spawned_loadout,
                a.current_inventory_handle,
                a.observed_primary,
                a.primary_equipped,
                a.pending_shared
            )
        })
        .collect();
    if let Some(bot) = engine.bot_registry.bots.get(&BOT) {
        state.push(format!("{} {:?}", bot.health, bot.target.loadout));
    }
    state
}

#[test]
fn a_refused_request_changes_nothing_and_names_its_reason() {
    type Setup = fn(&mut Engine<Vec<u8>>);
    let cases: [(&str, u16, Setup); 18] = [
        ("no_such_character", 77, |_| ()),
        ("no_such_character", BOT, |e| {
            e.bot_registry.bots.remove(&BOT);
        }),
        ("body_not_finally_dead", 0, |_| ()),
        ("body_not_finally_dead", LOOTER, |_| ()),
        ("body_not_finally_dead", 0, |e| {
            place(e, 0, 102., 3., 100.);
            down(e);
        }),
        ("body_not_finally_dead", BOT, |e| {
            e.bot_registry.bots.get_mut(&BOT).unwrap().health = 400;
        }),
        ("same_team", BOT, |e| {
            e.bot_registry.bots.get_mut(&BOT).unwrap().target.squad =
                replication::SquadAddress::from_index(16).unwrap();
        }),
        ("body_without_primary", BOT, |e| {
            let bot = e.bot_registry.bots.get_mut(&BOT).unwrap();
            bot.target.loadout.inventories[0].slots[0] = None;
        }),
        ("looter_not_alive", BOT, |e| {
            actor_mut(e, LOOTER).life = CharacterLife::AwaitingRespawn { generation: 4 };
        }),
        ("looter_not_alive", BOT, |e| {
            down(e);
            let downed = actor(e, 0).life;
            actor_mut(e, LOOTER).life = downed;
        }),
        ("looter_mounted", BOT, |e| {
            actor_mut(e, LOOTER).mounted_seat = Some(0);
        }),
        ("looter_without_primary", BOT, |e| {
            let kit = actor_mut(e, LOOTER).spawned_loadout.as_mut().unwrap();
            kit.inventories[0].slots[0] = None;
        }),
        ("too_far", BOT, |e| place(e, LOOTER, 96.9, 3., 100.)),
        ("too_far", BOT, |e| place(e, LOOTER, 102., 6.1, 100.)),
        ("position_unknown", BOT, |e| {
            actor_mut(e, LOOTER).tracking.sample = None;
        }),
        ("no_weapon_rules", BOT, |e| {
            let bot = e.bot_registry.bots.get_mut(&BOT).unwrap();
            bot.target.loadout.inventories[0].slots[0] = Some(UNRULED);
        }),
        ("match_not_running", BOT, |e| e.match_started = false),
        // The match is over, but its players have not left yet.
        ("match_not_running", BOT, |e| {
            e.match_terminal = Some(match_flow::MatchTerminal {
                world_id: 1,
                match_id: "synthetic-finished".into(),
                reason: "synthetic".into(),
                reservation_ids: (0..3).map(name).collect(),
            });
        }),
    ];
    for (index, (reason, body, setup)) in cases.into_iter().enumerate() {
        let mut engine = world(SWAP);
        setup(&mut engine);
        let before = untouched(&engine);
        ask(&mut engine, LOOTER, body, 2000);
        assert_eq!(refusals(&engine), [reason], "case {index}");
        assert_eq!(untouched(&engine), before, "case {index} {reason}");
        assert!(swapped(&engine).is_empty());
    }
    // Just inside both limits.
    for (x, y) in [(97.1, 3.), (102., 5.9), (102., 0.1)] {
        let mut engine = world(SWAP);
        place(&mut engine, LOOTER, x, y, 100.);
        ask(&mut engine, LOOTER, BOT, 2000);
        assert_eq!(swapped(&engine).len(), 1, "{x} {y}");
    }
    let mut engine = world(SWAP);
    let bot = engine.bot_registry.bots.get_mut(&BOT).unwrap();
    bot.target.loadout.inventories[0].slots[0] = Some(UNRULED);
    ask(&mut engine, LOOTER, BOT, 2000);
    assert_eq!(
        records(&engine, "weapon_scavenge_requested")[0]["weapon_rules"],
        "unsupported_retail_bullet_weapon"
    );
}

#[test]
fn refusals_share_the_records_limit_and_prompt_refuses_nothing() {
    let mut engine = world(SWAP);
    place(&mut engine, LOOTER, 50., 3., 100.);
    for ms in (2000..3000).step_by(10) {
        ask(&mut engine, LOOTER, BOT, ms);
    }
    assert_eq!(refusals(&engine), ["too_far", "too_far"]);
    let mut engine = world(Some("prompt"));
    let before = untouched(&engine);
    ask(&mut engine, LOOTER, BOT, 2000);
    let rows = records(&engine, "weapon_scavenge_requested");
    assert_eq!(rows.len(), 1);
    assert!(rows[0].get("refused").is_none());
    assert!(rows[0].get("weapon_rules").is_none());
    assert_eq!(untouched(&engine), before);
}

#[test]
fn the_same_body_can_be_used_again_by_its_looter_and_by_others() {
    let mut engine = world(SWAP);
    ask(&mut engine, LOOTER, BOT, 1000);
    ask(&mut engine, LOOTER, BOT, 1799);
    assert_eq!(refusals(&engine), ["too_soon"]);
    assert_eq!(swapped(&engine).len(), 1);
    ask(&mut engine, LOOTER, BOT, 1800);
    assert_eq!(swapped(&engine).len(), 2);
    assert_eq!(carried(&kit_of(&engine, LOOTER)), (5, 3, Some(RIFLE)));
    assert_eq!(carried(bot_kit(&engine)), (5, 9, Some(FOREIGN)));
    assert_eq!(
        actor(&engine, LOOTER).observed_primary,
        Some(full(3, 9)),
        "every swap gives a full gun"
    );
    // A teammate of the looter takes what lies there now, in the same tick as
    // another swap: each has a wait of its own.
    let team = actor(&engine, LOOTER).squad_catalog.clone();
    actor_mut(&mut engine, 2).squad_catalog = team;
    ask(&mut engine, LOOTER, BOT, 6000);
    ask(&mut engine, 2, BOT, 6000);
    assert_eq!(swapped(&engine).len(), 4);
    assert_eq!(carried(&kit_of(&engine, LOOTER)), (5, 4, Some(FOREIGN)));
    assert_eq!(carried(&kit_of(&engine, 2)), (5, 2, Some(RIFLE)));
    assert_eq!(carried(bot_kit(&engine)), (5, 11, Some(RIFLE)));
    let mail = deliver(&mut engine, 6010);
    let last = |player: u16, character: u16| {
        weapons_for(player, &mail)
            .into_iter()
            .rfind(|s| s.character == character)
            .unwrap()
            .handle
            .unwrap()
            .update_id
    };
    for player in 0..3 {
        assert_eq!(
            [LOOTER, 2, BOT].map(|character| last(player, character)),
            [4, 2, 11],
            "player {player}"
        );
    }
}

#[test]
fn update_ids_skip_zero_on_the_wire_too() {
    let mut engine = world(SWAP);
    let looter = actor_mut(&mut engine, LOOTER);
    looter.current_inventory_handle.as_mut().unwrap().update_id = 255;
    looter
        .observed_primary
        .as_mut()
        .unwrap()
        .inventory_update_id = 255;
    ask(&mut engine, LOOTER, BOT, 1000);
    let seen = weapons_for(2, &deliver(&mut engine, 1010));
    assert_eq!(seen[0].handle.unwrap().update_id, 1);
    assert_eq!(seen[0].single.unwrap().0, 1);
    assert_eq!(actor(&engine, LOOTER).observed_primary, Some(full(1, 30)));
}

fn state(state: u8, user_data: [u8; 3]) -> Option<replication::CharacterState> {
    Some(replication::CharacterState {
        state,
        stance: 0,
        user_data,
    })
}
fn standing(x: f32) -> Option<replication::CharacterPosition> {
    Some(replication::CharacterPosition { x, y: 3., z: 100. })
}

#[test]
fn the_looters_reports_are_taken_and_passed_on_but_not_for_the_replaced_weapon() {
    use player_tracking::ClientCharacterFields as Fields;
    let mut engine = world(SWAP);
    actor_mut(&mut engine, LOOTER).observed_secondary = Some(InventoryItem {
        gear_slot: 1,
        ..full(1, 6)
    });
    report(
        &mut engine,
        LOOTER,
        &Fields {
            position: standing(100.),
            ..Default::default()
        },
        900,
    );
    deliver(&mut engine, 910);
    ask(&mut engine, LOOTER, BOT, 1000);
    // Sent before the client had the swap: old weapons, a shot fired, and a
    // step.
    let late = Fields {
        state: state(1, [0; 3]),
        position: standing(100.25),
        primary: Some(full(1, 8)),
        secondary: Some(InventoryItem {
            gear_slot: 1,
            ..full(1, 6)
        }),
        primary_equipped: Some(false),
        ..Default::default()
    };
    let mut mail = report(&mut engine, LOOTER, &late, 1050);
    mail.extend(deliver(&mut engine, 1060));
    let looter = actor(&engine, LOOTER);
    assert_eq!(looter.observed_primary, Some(full(2, 30)), "still full");
    assert_eq!(looter.observed_secondary.unwrap().inventory_update_id, 2);
    assert!(looter.primary_equipped);
    assert_eq!(looter.tracking.sample.unwrap().position.x, 100.25);
    let of_looter = |player, mail: &Mail| -> Vec<Seen> {
        mail.iter()
            .filter(|(to, seen)| *to == player && seen.character == LOOTER)
            .map(|(_, seen)| seen.clone())
            .collect()
    };
    for player in [0, 2] {
        let seen = of_looter(player, &mail);
        assert!(
            seen.iter().any(|s| s.state == Some((1, 0))),
            "its movement is passed on"
        );
        assert!(
            seen.iter()
                .all(|s| (s.item, s.secondary, s.primary_equipped) == (None, None, None)),
            "{seen:?}"
        );
    }
    // The pick-up, a step during it, then the new gun in hand.
    for (ms, x, code, primary) in [
        (1100, 100.5, 0x21, None),
        (1200, 100.75, 0x21, Some(full(2, 30))),
        (1700, 101., 1, None),
        (1800, 101., 0x12, Some(full(2, 28))),
    ] {
        let fields = Fields {
            state: state(code, [0; 3]),
            position: standing(x),
            primary,
            primary_equipped: primary.map(|_| true),
            ..Default::default()
        };
        let mut mail = report(&mut engine, LOOTER, &fields, ms);
        mail.extend(deliver(&mut engine, ms + 10));
        let looter = actor(&engine, LOOTER);
        assert_eq!(looter.tracking.sample.unwrap().position.x, x, "{ms}");
        assert!(!looter.tracking.correction_pending());
        assert!(
            of_looter(LOOTER, &mail)
                .iter()
                .all(|s| !s.fields.contains(&5)),
            "no correction"
        );
        for player in [0, 2] {
            let seen = of_looter(player, &mail);
            assert!(
                seen.iter().any(|s| s.state == Some((code, 0))
                    && s.fields.contains(&5)
                    && s.item == primary),
                "{ms} {player} {seen:?}"
            );
        }
    }
    assert_eq!(
        actor(&engine, LOOTER).observed_primary,
        Some(full(2, 28)),
        "the new gun's own reports count"
    );
    // Each weapon is judged by itself.
    let mixed = Fields {
        primary: Some(full(2, 27)),
        ..late
    };
    report(&mut engine, LOOTER, &mixed, 1900);
    let looter = actor(&engine, LOOTER);
    assert_eq!(looter.observed_primary, Some(full(2, 27)));
    assert_eq!(looter.observed_secondary.unwrap().inventory_update_id, 2);
}

#[test]
fn without_a_swap_reports_with_another_update_id_are_handled_as_before() {
    let run = |value| {
        let mut engine = world(value);
        let fields = player_tracking::ClientCharacterFields {
            primary: Some(full(77, 5)),
            primary_equipped: Some(true),
            ..Default::default()
        };
        let mut mail = report(&mut engine, LOOTER, &fields, 1000);
        mail.extend(deliver(&mut engine, 1010));
        (actor(&engine, LOOTER).observed_primary, mail)
    };
    let (observed, mail) = run(SWAP);
    assert_eq!(observed, Some(full(77, 5)));
    assert_eq!((observed, mail), run(None));
}

/// A real bot population: one enemy bot with the foreign gun, dead at the
/// feet of the only player.
fn bots(value: Option<&str>) -> (Engine<Vec<u8>>, u16) {
    let (mut engine, target) = crate::bot_incapacitation::tests::shooting_range();
    engine.weapon_scavenge = setting(value);
    engine.item_catalog = weapons();
    engine.match_started = true;
    let player = engine.active.as_mut().unwrap();
    crate::spawn_progression::ready(player);
    let (id, position) = (
        player.reservation.id.clone(),
        player.tracking.sample.unwrap().position,
    );
    engine.bot_registry.known_for_test(&id).insert(target);
    let bot = engine.bot_registry.bots.get_mut(&target).unwrap();
    bot.target.loadout.inventories[0].slots[0] = Some(FOREIGN);
    bot.target.loadout.primary.ammo_count = 30;
    bot.target.runtime.as_mut().unwrap().position = position;
    bot.target.runtime.as_mut().unwrap().physics_motion = None;
    let (generation, damage) = (
        bot.target.runtime.unwrap().generation,
        replication::CharacterDamage {
            health_quarter_points: 0,
            conditions: 0,
            ..bot.damage
        },
    );
    engine
        .apply_bot_damage(target, generation, damage, at(1000))
        .unwrap();
    engine.active.as_mut().unwrap().pending_shared.clear();
    (engine, target)
}

#[test]
fn a_bot_has_its_own_kit_again_in_its_next_lives() {
    let (mut engine, target) = bots(SWAP);
    let kit = |engine: &Engine<Vec<u8>>| engine.bot_registry.bots[&target].target.loadout.clone();
    let own = kit(&engine);
    let id = engine.active.as_ref().unwrap().reservation.id.clone();
    let mut now = 1500;
    // Two swaps with one body, then one in the next life.
    let mut expected = own.handle.update_id;
    for swaps in [2, 1] {
        for _ in 0..swaps {
            assert!(
                engine
                    .request_weapon_scavenge(&id, 1, 0, target, at(now), 1)
                    .unwrap()
            );
            now += 800;
            expected += 1;
            assert_eq!(kit(&engine).handle.update_id, expected);
        }
        engine.active.as_mut().unwrap().pending_shared.clear();
        let mut respawned = None;
        for _ in 0..400 {
            now += 250;
            engine.tick_bots(at(now), 1).unwrap();
            let sent = std::mem::take(&mut engine.active.as_mut().unwrap().pending_shared);
            respawned = sent
                .iter()
                .filter_map(|p| read_wire(p))
                .find(|s| s.character == target && !s.loadouts.is_empty());
            if respawned.is_some() {
                break;
            }
        }
        let respawned = respawned.expect("the bot respawned");
        expected += 1;
        assert_eq!(
            respawned.handle,
            Some(InventoryHandle {
                update_id: expected,
                inventory_index: 0
            })
        );
        assert_eq!(respawned.single, None);
        assert_eq!(respawned.item, Some(full(expected, 30)));
        assert_eq!(respawned.loadouts[0].1, own.inventories[0].slots);
        let life = kit(&engine);
        assert_eq!(carried(&life), (0, expected, Some(FOREIGN)));
        assert!(life.single.is_none());
        let bot = engine.bot_registry.bots.get_mut(&target).unwrap();
        assert_eq!(
            crate::bot_firearms::current_equipment_key(bot).unwrap().4,
            FOREIGN
        );
        // It dies again at the player's feet, with its own gun.
        let generation = bot.target.runtime.unwrap().generation;
        let position = engine
            .active
            .as_ref()
            .unwrap()
            .tracking
            .sample
            .unwrap()
            .position;
        let bot = engine.bot_registry.bots.get_mut(&target).unwrap();
        bot.descent = None;
        let damage = replication::CharacterDamage {
            health_quarter_points: 0,
            conditions: 0,
            ..bot.damage
        };
        engine
            .apply_bot_damage(target, generation, damage, at(now))
            .unwrap();
        let runtime = engine.bot_registry.bots.get_mut(&target).unwrap();
        let runtime = runtime.target.runtime.as_mut().unwrap();
        runtime.position = position;
        runtime.physics_motion = None;
        now += 500;
    }
    let rows = swapped(&engine);
    let items: Vec<_> = rows.iter().map(|r| r["taken_item"].clone()).collect();
    assert_eq!(items, [FOREIGN, RIFLE, FOREIGN]);
}

/// The next waves take the dead players back into the game.
fn respawn(engine: &mut Engine<Vec<u8>>, player: u16, ms: u64) -> Mail {
    event(engine, player, &0x0211u16.to_be_bytes(), ms);
    let mut mail = Vec::new();
    for ms in (ms + 100..ms + 1000).step_by(100) {
        mail.extend(deliver(engine, ms));
    }
    assert!(actor(engine, player).life.is_alive(), "respawned");
    mail
}

#[test]
fn a_new_life_has_the_chosen_loadout_and_nothing_is_saved() {
    let mut engine = world(SWAP);
    let saved = |engine: &Engine<Vec<u8>>| {
        [0, LOOTER].map(|player| {
            let a = actor(engine, player);
            format!(
                "{:?} {:?}",
                a.reservation.character.loadouts, a.selected_loadout
            )
        })
    };
    let before = saved(&engine);
    kill_enemy(&mut engine, 1000);
    ask(&mut engine, LOOTER, 0, 1500);
    deliver(&mut engine, 1510);
    event(&mut engine, LOOTER, &kill_self(LOOTER), 2000);
    assert_eq!(
        carried(&kit_of(&engine, LOOTER)),
        (5, 2, Some(FOREIGN)),
        "the gun lies with its last owner"
    );
    let mail = respawn(&mut engine, LOOTER, 10_000);
    assert!(actor(&engine, 0).life.is_alive(), "queued by itself");
    for player in [LOOTER, 0] {
        assert_eq!(carried(&kit_of(&engine, player)), (0, 3, Some(RIFLE)));
        assert!(kit_of(&engine, player).single.is_none());
        for client in 0..3 {
            let seen = weapons_for(client, &mail);
            let life = seen
                .iter()
                .find(|s| s.character == player && !s.loadouts.is_empty())
                .unwrap_or_else(|| panic!("{client} {player}"));
            assert_eq!(
                life.handle,
                Some(InventoryHandle {
                    update_id: 3,
                    inventory_index: 0
                })
            );
            assert_eq!(life.single, None);
        }
        // A report from the life before is not taken for this one.
        let late = player_tracking::ClientCharacterFields {
            primary: Some(full(2, 4)),
            ..Default::default()
        };
        report(&mut engine, player, &late, 12_000);
        assert_eq!(actor(&engine, player).observed_primary, Some(full(3, 9)));
    }
    assert_eq!(saved(&engine), before);
}

#[test]
fn a_body_whose_player_left_is_gone() {
    let mut engine = world(SWAP);
    kill_enemy(&mut engine, 1000);
    let response = engine.handle(
        Request::Release {
            v: BRIDGE_VERSION,
            request_id: "synthetic-leave".into(),
            reservation_id: name(0),
        },
        at(1200),
        1,
    );
    assert!(response.ok, "{:?}", response.error);
    ask(&mut engine, LOOTER, 0, 1500);
    assert_eq!(refusals(&engine), ["no_such_character"]);
}

fn hit(engine: &mut Engine<Vec<u8>>, player: u16, target: u16, ms: u64) {
    let wire = combat::native_hit(0x0380_0000 | u32::from(target), ms as u32);
    event(engine, player, &wire, ms);
}
fn health(engine: &Engine<Vec<u8>>, player: u16) -> u16 {
    actor(engine, player).life.damage_health().unwrap().1
}

#[test]
fn a_shot_right_after_the_swap_uses_the_new_weapon() {
    let mut engine = world(SWAP);
    actor_mut(&mut engine, 2).life = CharacterLife::Alive {
        generation: 1,
        health_quarter_points: 400,
    };
    // The client puts the new gun into the player's hands, whatever was there.
    actor_mut(&mut engine, LOOTER).primary_equipped = false;
    ask(&mut engine, LOOTER, BOT, 1000);
    hit(&mut engine, LOOTER, 2, 1000);
    assert_eq!(health(&engine, 2), 400 - 240, "60 HP");
}

#[test]
fn a_taken_weapon_is_a_full_member_of_the_kit_until_the_next_life() {
    use player_tracking::ClientCharacterFields as Fields;
    let mut engine = world(SWAP);
    let gun = |primary: InventoryItem| Fields {
        state: state(1, [0; 3]),
        primary: Some(primary),
        primary_equipped: Some(true),
        ..Default::default()
    };
    let refill = |engine: &mut Engine<Vec<u8>>| {
        actor_mut(engine, 2).life = CharacterLife::Alive {
            generation: 1,
            health_quarter_points: 400,
        };
    };
    hit(&mut engine, LOOTER, 2, 900);
    assert_eq!(health(&engine, 2), 400 - 160, "its own rifle: 40 HP");
    refill(&mut engine);
    // Swap, shoot, reload, shoot.
    ask(&mut engine, LOOTER, BOT, 1000);
    report(&mut engine, LOOTER, &gun(full(2, 29)), 1700);
    hit(&mut engine, LOOTER, 2, 1710);
    assert_eq!(health(&engine, 2), 400 - 240, "the new one: 60 HP");
    for (count, reloading, ms) in [(29, true, 1800), (30, false, 2900)] {
        let item = InventoryItem {
            reloading,
            ..full(2, count)
        };
        report(&mut engine, LOOTER, &gun(item), ms);
        assert_eq!(actor(&engine, LOOTER).observed_primary, Some(item));
    }
    hit(&mut engine, LOOTER, 2, 3000);
    assert!(!actor(&engine, 2).life.is_alive(), "120 of 100 HP");
    let notices = records(&engine, "event").pop().unwrap()["death_notifications"].clone();
    assert_eq!(notices[0]["weapon_item"], FOREIGN, "the kill notice");
    // Its armor still counts when it is hit itself.
    refill(&mut engine);
    actor_mut(&mut engine, LOOTER).life = CharacterLife::Alive {
        generation: 4,
        health_quarter_points: 400,
    };
    hit(&mut engine, 2, LOOTER, 3100);
    assert_eq!(health(&engine, LOOTER), 400 - 160);
    // Back to the rifle, and dead with it.
    refill(&mut engine);
    ask(&mut engine, LOOTER, BOT, 3500);
    assert_eq!(carried(&kit_of(&engine, LOOTER)), (5, 3, Some(RIFLE)));
    report(&mut engine, LOOTER, &gun(full(3, 9)), 4200);
    hit(&mut engine, LOOTER, 2, 4300);
    assert_eq!(health(&engine, 2), 400 - 160);
    event(&mut engine, LOOTER, &kill_self(LOOTER), 5000);
    respawn(&mut engine, LOOTER, 10_000);
    refill(&mut engine);
    hit(&mut engine, LOOTER, 2, 12_000);
    assert_eq!(health(&engine, 2), 400 - 160);
    assert!(
        records(&engine, "event")
            .iter()
            .all(|row| row["gameplay_denial"].is_null()),
        "nothing was refused"
    );
}

#[test]
fn attachments_come_along_and_must_be_covered_by_the_weapon_rules() {
    use combat::PrimaryAttachment;
    for (attachment, refused) in [
        (PrimaryAttachment::Compatible, false),
        (PrimaryAttachment::WrongType, true),
    ] {
        // Player 1 has the suppressed rifle and dies; player 0 takes it.
        let mut engine = combat::attachment_hit_fixture(
            &[(16, "kAttachTypeSuppressor")],
            attachment,
            "kWepCategoryAssaultRifle",
        );
        engine.weapon_scavenge = setting(SWAP);
        engine.incapacitation_rules = None;
        event(&mut engine, 1, &kill_self(1), 1000);
        ask(&mut engine, 0, 1, 1500);
        if refused {
            let rows = records(&engine, "weapon_scavenge_requested");
            assert_eq!(rows[0]["refused"], "no_weapon_rules");
            assert!(rows[0]["weapon_rules"].is_string());
            assert!(swapped(&engine).is_empty());
            continue;
        }
        let [looter, body] = [0, 1].map(|player| {
            let kit = kit_of(&engine, player);
            kit.current_inventory().unwrap().slots[16]
        });
        assert_eq!((looter, body), (Some(7), None));
    }
}

#[path = "weapon_swap_order_tests.rs"]
mod order;

/// Coalescing joins the updates around a swap, but never one of its own: the
/// client takes the handle only together with the inventory.
#[test]
fn coalesced_updates_leave_each_swap_update_whole() {
    let mut engine = world(SWAP).with_character_replication_coalescing();
    let moved = |engine: &mut Engine<Vec<u8>>, characters: &[u16]| {
        for &character in characters {
            let packet = replication::multiplayer::CharacterOwnerDelta {
                sequence: 1,
                timestamp_ms: 2000,
                player: character,
                fields: &player_tracking::ClientCharacterFields {
                    position: standing(100.),
                    ..Default::default()
                },
            }
            .encode_with_profile(engine.wire_profile)
            .unwrap();
            for player in 0..3 {
                actor_mut(engine, player).queue_shared(packet.clone());
            }
        }
    };
    // All of one tick, about bystanders and about the body itself.
    moved(&mut engine, &[20, BOT]);
    ask(&mut engine, LOOTER, BOT, 2000);
    moved(&mut engine, &[BOT, 21]);
    let mut mail = Vec::new();
    for player in 0..3 {
        let wire = replication::multiplayer::CharacterOwnerDelta {
            sequence: actor(&engine, player).latest_owner_sequence + 1,
            timestamp_ms: 2000,
            player,
            fields: &Default::default(),
        }
        .encode_with_profile(engine.wire_profile)
        .unwrap();
        mail.extend(event(&mut engine, player, &wire, 2000).messages);
    }
    for player in 0..3 {
        let sent: Vec<_> = mail
            .iter()
            .filter(|m| m.player_id == player)
            .map(|m| protocol::decode_hex(&m.payload_hex))
            .filter(|wire| {
                replication::ObjectUpdate::decode_with_profile(wire, engine.wire_profile)
                    .is_ok_and(|update| update.header.object_type_mask == 1 << 3)
            })
            .collect();
        let joined = |wire: &[u8]| crate::character_coalescing::objects(wire, engine.wire_profile);
        assert_eq!(sent.len(), 4, "client {player}");
        assert_eq!(joined(&sent[0]), Some(vec![20, BOT]), "client {player}");
        assert_eq!(
            read_wire(&sent[1]),
            Some(single_update(LOOTER, 2, &[(0, FOREIGN), (12, ARMOR)])),
            "client {player}"
        );
        assert_eq!(
            read_wire(&sent[2]),
            Some(single_update(BOT, 8, &[(0, RIFLE), (12, ARMOR)])),
            "client {player}"
        );
        assert_eq!(joined(&sent[3]), Some(vec![BOT, 21]), "client {player}");
    }
}

/// Boarding right after a swap and leaving the seat again keep the taken
/// weapon, and tell the client nothing else about its inventory.
#[test]
fn a_taken_weapon_stays_through_a_seat() {
    use crate::spawn_progression::tests::ground_vehicle_runtime::{
        apc_engine, ground_seat_event, reports_its_place, spawn_apc,
    };
    const VEHICLE: u32 = 0x0100_0000;
    let source = world(SWAP);
    let mut engine = apc_engine(1, true);
    engine.weapon_scavenge = setting(SWAP);
    spawn_apc(&mut engine, 0, 1, 0, 100);
    ground_seat_event(&mut engine, false, VEHICLE, 9, 0, 103);
    engine.item_catalog = weapons();
    let mut body = source.bot_registry.bots[&BOT].clone();
    let enemies = actor(&source, LOOTER).squad_catalog.squad_index();
    body.target.squad = replication::SquadAddress::from_index(enemies).unwrap();
    engine.bot_registry.bots.insert(BOT, body);
    engine.bot_registry.known_for_test(&name(0)).insert(BOT);
    actor_mut(&mut engine, 0).pending_shared.clear();
    let update_id = kit_of(&engine, 0).handle.update_id;
    let taken = (5, update_id + 1, Some(FOREIGN));

    ask(&mut engine, 0, BOT, 110);
    assert_eq!(swapped(&engine).len(), 1, "{:?}", refusals(&engine));
    reports_its_place(&mut engine, 115);
    let mut sent = ground_seat_event(&mut engine, true, VEHICLE, 8, 0, 120);
    assert!(actor(&engine, 0).is_mounted());
    assert_eq!(carried(&kit_of(&engine, 0)), taken);
    ask(&mut engine, 0, BOT, 125);
    assert_eq!(refusals(&engine), ["looter_mounted"]);
    sent.extend(ground_seat_event(&mut engine, false, VEHICLE, 8, 0, 130));
    assert!(!actor(&engine, 0).is_mounted());
    assert_eq!(carried(&kit_of(&engine, 0)), taken);
    // The seat replies name no inventory, and the swap's own updates are still
    // there for the client.
    let read = |wires: Vec<Vec<u8>>| -> Vec<_> {
        let mail = wires.iter().filter_map(|w| Some((0, read_wire(w)?)));
        weapons_for(0, &mail.collect())
    };
    let replies = sent.iter().map(|m| protocol::decode_hex(&m.payload_hex));
    assert_eq!(read(replies.collect()), []);
    let queue = actor(&engine, 0).pending_shared.iter().cloned().collect();
    let handles: Vec<_> = read(queue)
        .into_iter()
        .map(|seen| (seen.character, seen.handle.unwrap()))
        .collect();
    let handle = |update_id| InventoryHandle {
        update_id,
        inventory_index: 5,
    };
    assert_eq!(handles, [(0, handle(update_id + 1)), (BOT, handle(8))]);
}

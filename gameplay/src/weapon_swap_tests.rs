//! SYNTHETIC checks of the weapon exchange with a dead character. Invented
//! players, kits, weapons, positions and timings; no game files. What clients
//! get is read from its 2.12 wire form.
use super::*;
use crate::protocol_v212::{OptIn, live::Dialect, live::LiveConfig, live_objects::BitIn};
use crate::replication::{CharacterInventory, InventoryHandle, InventoryItem};

fn dialect() -> Dialect {
    Dialect::new(OptIn::from_value(Some("1")).unwrap(), LiveConfig::default())
}

/// The inventory fields of one 2.12 update of a single character.
#[derive(Clone, Debug, Default, PartialEq)]
struct Seen {
    character: u16,
    /// Every field the update carries, by its 2.12 number.
    fields: Vec<u8>,
    state: Option<(u8, u8)>,
    item: Option<InventoryItem>,
    secondary: Option<InventoryItem>,
    primary_equipped: Option<bool>,
    loadouts: Vec<(u8, [Option<u16>; 22])>,
    single: Option<(u8, [Option<u16>; 22])>,
    handle: Option<InventoryHandle>,
}
fn inventory(b: &mut BitIn<'_>) -> (u8, [Option<u16>; 22]) {
    let id = b.read(8).unwrap() as u8;
    let slots = [(); 22].map(|()| (b.read(1).unwrap() == 1).then(|| b.read(12).unwrap() as u16));
    (id, slots)
}
fn item(b: &mut BitIn<'_>) -> InventoryItem {
    InventoryItem {
        inventory_update_id: b.read(8).unwrap() as u8,
        gear_slot: b.read(5).unwrap() as u8,
        ammo_pool: b.read(2).unwrap() as u8,
        ammo_count: b.read(8).unwrap() as u8,
        reloading: b.read(1).unwrap() == 1,
    }
}
/// Reads an update of one Character and nothing else, up to its handle.
fn read_212(wire: &[u8]) -> Option<Seen> {
    let mut b = BitIn::new(wire);
    if b.read(16).ok()? != 8 {
        return None;
    }
    b.read(32).ok()?;
    b.read(48).ok()?;
    let mask = b.read(23).ok()?;
    b.read(32).ok()?;
    if mask != 1 << 3 || b.read(1).ok()? != 1 {
        return None;
    }
    let mut seen = Seen {
        character: b.read(16).ok()? as u16,
        ..Default::default()
    };
    for field in 0..=18 {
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
                skip(2 + 8 + 8);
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
            16 => seen.loadouts = (0..5).map(|_| inventory(&mut b)).collect(),
            17 => seen.single = Some(inventory(&mut b)),
            18 => {
                seen.handle = Some(InventoryHandle {
                    update_id: b.read(8).unwrap() as u8,
                    inventory_index: b.read(8).unwrap() as u8,
                });
            }
            other => panic!("field {other}"),
        }
    }
    Some(seen)
}
/// An engine packet as a 2.12 client reads it.
fn on_212(packet: &[u8]) -> Option<Seen> {
    let out = dialect().outbound(packet);
    assert!(out.notes.is_empty(), "{:?}", out.notes);
    assert_eq!(out.messages.len(), 1);
    read_212(&out.messages[0])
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
        on_212(&packet).unwrap()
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

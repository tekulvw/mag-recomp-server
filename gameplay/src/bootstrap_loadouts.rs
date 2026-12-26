//! Optional retail bootstrap equipment. These IDs are never combat authority.

use crate::replication::{CharacterInventory, CharacterLoadout, InventoryHandle, InventoryItem};
use serde::Deserialize;
use serde_json::Value;
use std::{collections::BTreeMap, io, path::Path};

/// Provenance basis of a MAG 2.12 bootstrap file: wire IDs from the 2.12
/// ItemList bank order rather than a native item snapshot.
const V212_STATIC_BASIS: &str = "retail_v212_static_itemlist";
/// The 2.12 ItemList holds 696 positions (banks 23/228/215/230).
const V212_ITEM_POSITIONS: u64 = 696;
/// The MAG 2.12 retail engine the static ItemList order was read against.
const V212_ENGINE_SHA256: &str = "705a6ec6a25458b2401b869e75e2904597304e2c06d9534a171a1dcd54aca2b3";

#[derive(Debug)]
pub struct BootstrapLoadouts {
    factions: BTreeMap<u8, Faction>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    schema_version: u8,
    application_id: u32,
    provenance: Value,
    factions: Vec<Faction>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Faction {
    faction: u8,
    class_ref: String,
    loadouts: [Loadout; 5],
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Loadout {
    update_id: u8,
    items: [Option<u16>; 22],
    primary_ammo: u8,
}

impl BootstrapLoadouts {
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::from_json(&std::fs::read_to_string(path)?)
    }
    pub fn from_json(json: &str) -> io::Result<Self> {
        let invalid = || {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid_retail_bootstrap_loadouts",
            )
        };
        let file: File = serde_json::from_str(json).map_err(|_| invalid())?;
        if file.schema_version != 1
            || file.application_id != 20231
            || file.factions.is_empty()
            || file.factions.len() > 3
        {
            return Err(invalid());
        }
        let proof = &file.provenance["verified_binding"];
        let hashes: &[&str] = if file.provenance["basis"].as_str() == Some(V212_STATIC_BASIS) {
            // MAG 2.12: IDs come from the 2.12 ItemList bank order (the lobby
            // Armory), not from a native snapshot. Bound to the 2.12 engine.
            if proof["validated"].as_bool() != Some(true)
                || proof["basis"].as_str() != Some(V212_STATIC_BASIS)
                || proof["positions_compared"].as_u64() != Some(V212_ITEM_POSITIONS)
                || proof["native_snapshot"].as_bool() != Some(false)
                || file.provenance["engine_sha256"].as_str() != Some(V212_ENGINE_SHA256)
            {
                return Err(invalid());
            }
            &["engine_sha256", "catalog_sha256", "armory_sha256"]
        } else {
            if proof["validated"].as_bool() != Some(true)
                || proof["positions_compared"].as_u64() != Some(667)
                || proof["blank_positions_compared"].as_u64() != Some(25)
                || proof["blank_zero_empirically_verified"].as_bool() != Some(true)
            {
                return Err(invalid());
            }
            &[
                "original_retail_elf_sha256",
                "snapshot_sha256",
                "catalog_sha256",
                "rules_sha256",
                "owner_attestation_sha256",
                "gear_slots_sha256",
                "comparator_sha256",
            ]
        };
        for name in hashes {
            if !file.provenance[*name].as_str().is_some_and(|value| {
                value.len() == 64
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            }) {
                return Err(invalid());
            }
        }
        let mut factions = BTreeMap::new();
        for faction in file.factions {
            if faction.faction > 2
                || !faction
                    .class_ref
                    .strip_prefix("CharacterClassInfo")
                    .is_some_and(|value| {
                        !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit())
                    })
            {
                return Err(invalid());
            }
            for (index, row) in faction.loadouts.iter().enumerate() {
                if row.update_id == 0 || row.items.iter().flatten().any(|&id| id >= 4096) {
                    return Err(invalid());
                }
                if index < 3 {
                    if row.primary_ammo == 0 || row.items[..3].iter().any(Option::is_none) {
                        return Err(invalid());
                    }
                } else if row.primary_ammo != 0 || row.items.iter().any(Option::is_some) {
                    return Err(invalid());
                }
            }
            if factions.insert(faction.faction, faction).is_some() {
                return Err(invalid());
            }
        }
        Ok(Self { factions })
    }
    pub fn default_inventory_index(&self, faction: u8) -> Option<u8> {
        self.factions.contains_key(&faction).then_some(0)
    }
    /// Replication only: never resolve these IDs through the prototype authority tables.
    pub fn loadout(&self, faction: u8, index: u8) -> Option<CharacterLoadout> {
        let rows = &self.factions.get(&faction)?.loadouts;
        let selected = rows.get(usize::from(index))?;
        selected.items[0]?;
        Some(CharacterLoadout {
            inventories: std::array::from_fn(|i| CharacterInventory {
                update_id: rows[i].update_id,
                slots: rows[i].items,
            }),
            handle: InventoryHandle {
                update_id: selected.update_id,
                inventory_index: index,
            },
            primary: InventoryItem {
                inventory_update_id: selected.update_id,
                gear_slot: 0,
                ammo_pool: 0,
                ammo_count: selected.primary_ammo,
                reloading: false,
            },
            primary_equipped: true,
            single: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn file(provenance: Value) -> String {
        let kit = |primary: u16| {
            json!({"update_id":1,"primary_ammo":30,
                "items":[primary,1074,1077,null,null,null,null,null,null,null,null,
                         null,null,null,null,null,null,null,null,null,null,null]})
        };
        let empty = json!({"update_id":1,"primary_ammo":0,"items":vec![Value::Null; 22]});
        json!({"schema_version":1,"application_id":20231,"provenance":provenance,
            "factions":[{"faction":0,"class_ref":"CharacterClassInfo0",
                "loadouts":[kit(1079),kit(1082),kit(1085),empty,empty]}]})
        .to_string()
    }
    fn v212(positions: u64, engine: &str) -> Value {
        json!({"basis":V212_STATIC_BASIS,"engine_sha256":engine,
            "catalog_sha256":"a".repeat(64),"armory_sha256":"b".repeat(64),
            "verified_binding":{"validated":true,"basis":V212_STATIC_BASIS,
                "positions_compared":positions,"native_snapshot":false}})
    }

    #[test]
    fn accepts_the_v212_static_itemlist_basis_only_for_its_engine_and_size() {
        let loaded = BootstrapLoadouts::from_json(&file(v212(696, V212_ENGINE_SHA256))).unwrap();
        assert_eq!(loaded.default_inventory_index(0), Some(0));
        assert_eq!(loaded.loadout(0, 0).unwrap().primary.ammo_count, 30);
        assert!(BootstrapLoadouts::from_json(&file(v212(667, V212_ENGINE_SHA256))).is_err());
        assert!(BootstrapLoadouts::from_json(&file(v212(696, &"c".repeat(64)))).is_err());
        let mut missing = v212(696, V212_ENGINE_SHA256);
        missing.as_object_mut().unwrap().remove("armory_sha256");
        assert!(BootstrapLoadouts::from_json(&file(missing)).is_err());
        let mut snapshot = v212(696, V212_ENGINE_SHA256);
        snapshot["verified_binding"]["native_snapshot"] = json!(true);
        assert!(BootstrapLoadouts::from_json(&file(snapshot)).is_err());
    }

    #[test]
    fn the_v1_native_proof_still_needs_every_v1_hash() {
        let mut proof = json!({"verified_binding":{"validated":true,"positions_compared":667,
            "blank_positions_compared":25,"blank_zero_empirically_verified":true}});
        for name in [
            "original_retail_elf_sha256",
            "snapshot_sha256",
            "catalog_sha256",
            "rules_sha256",
            "owner_attestation_sha256",
            "gear_slots_sha256",
            "comparator_sha256",
        ] {
            proof[name] = json!("d".repeat(64));
        }
        assert!(BootstrapLoadouts::from_json(&file(proof.clone())).is_ok());
        // A v1 proof cannot borrow the 2.12 positions count.
        proof["verified_binding"]["positions_compared"] = json!(696);
        assert!(BootstrapLoadouts::from_json(&file(proof)).is_err());
    }
}

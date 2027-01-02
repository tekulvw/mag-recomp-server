//! Opt-in protocol 1793 stationary explosives. See docs/deployable-explosives.md.
use crate::{
    Active, CharacterLife, Engine, OutboundMessage, acquisition_character_effects as character,
    acquisition_volume_damage::TargetKey,
    collision,
    domination_structural_world::{CharacterBlastShape, OnFootBlastPose},
    hospital_rocket_runtime::LaunchSource,
    hospital_rockets::{Blast, ammo_crc32},
    item_catalog::{ItemCatalog, TargetDamageParameters},
    protocol,
    replication::{BitWriter, CharacterPosition, UpdateHeader},
    wire_profile::WireProfile,
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, io::Write, time::Duration};

mod actions;
#[cfg(test)]
mod tests;
mod tick;

type Result<T> = std::result::Result<T, &'static str>;
type Point = [f32; 3];
const ITEMS: &str = "2ab9706c8a74ade3af109cec40f40fc27ee08d366f92478952ba6e99de8529d5";
const CAP: u16 = 256;
const CHECK: Duration = Duration::from_millis(300);
const REMOTE: u16 = 13;
const DETECTOR: u16 = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Personnel,
    Vehicle,
    Remote,
}

#[derive(Clone, Copy, Debug)]
struct Rule {
    kind: Kind,
    token: u32,
    count: u8,
    threshold: f32,
    shoot_radius: f32,
    radius: f32,
    speed: f32,
    height: f32,
    trigger_cos: f32,
    blast_cos: f32,
    close: f32,
    blast: Blast,
}

impl Rule {
    fn parse(kind: Kind, weapon: &Value, ammo: &Value) -> Result<Self> {
        let name = weapon["ammo_name"].as_str().ok_or("mine_ammo_missing")?;
        let (trigger, persistence) = match kind {
            Kind::Personnel => ("kWepTriggerTypeCharacter", "kWepPersistanceMines"),
            Kind::Vehicle => ("kWepTriggerTypeVehicle", "kWepPersistanceMines"),
            Kind::Remote => ("kWepTriggerTypePlayer", "kWepPersistanceMinesRemote"),
        };
        if ammo["id"] != name
            || ammo["m_eTriggerType"] != trigger
            || ammo["m_eAmmoPersistance"] != persistence
            || ammo["explosion_strategy"] != "kWepExplosionStrategyDebris"
            || ammo["detonation_strategy"] != "kWepDetonationStrategyTrigger"
            || weapon["magazine_capacity"] != 1
            || weapon["infinite_ammo"] != false
        {
            return Err("mine_ammo_mismatch");
        }
        let number = |v: &Value| {
            v.as_f64()
                .filter(|x| (0.0..=10000.).contains(x))
                .map(|x| x as f32)
                .ok_or("mine_parameter_invalid")
        };
        let get = |key: &str| number(&ammo[key]);
        let cone = |key: &str| {
            if kind == Kind::Personnel {
                Ok(get(key)?.to_radians().cos())
            } else {
                Ok(-1.)
            }
        };
        let damage = &ammo["damage"];
        Ok(Self {
            kind,
            token: ammo_crc32(name).ok_or("mine_token_invalid")?,
            count: weapon["initial_magazine_count"]
                .as_u64()
                .filter(|n| (1..=8).contains(n))
                .ok_or("mine_count_invalid")? as u8,
            threshold: get("mine_damage_threshold")?,
            shoot_radius: get("shoot_at_radius")?,
            radius: get("m_fTriggerRadius")?,
            speed: get("m_fTriggerVel")?,
            height: if kind == Kind::Personnel {
                get("m_fTriggerHeight")?
            } else {
                f32::INFINITY
            },
            trigger_cos: cone("m_fTriggerArc")?,
            blast_cos: cone("m_fExplosionArc")?,
            close: if kind == Kind::Personnel {
                get("m_fConeCheckDistThreshold")?
            } else {
                0.
            },
            blast: Blast {
                half_radius_m: get("half_damage_radius")?,
                outer_radius_m: get("full_damage_radius")?,
                material_penetration: get("MaterialPenetration")?,
                character_hp: number(&damage["character"])?,
                vehicle_hp: number(&damage["vehicle"])?,
                objective_hp: number(&damage["objective"])?,
            },
        })
    }
}

#[derive(Debug, Default)]
pub struct Catalog(BTreeMap<(u8, u16), Rule>);

impl Catalog {
    pub fn load(
        setting: Option<&str>,
        items: &ItemCatalog,
        protocol_1793: bool,
    ) -> Result<Option<Self>> {
        let remote = match setting {
            None | Some("0") => return Ok(None),
            Some("1") => false,
            Some("mines+c4") => true,
            _ => return Err("invalid_MAG_GAMEPLAY_V212_DEPLOYABLES"),
        };
        if !protocol_1793
            || items.application_id() != 20231
            || !items.retail_combat_describes_items()
            || items.retail_combat()?.provenance()["catalog_sha256"] != ITEMS
        {
            return Err("deployables_require_1793_and_verified_v212_items");
        }
        let armory = items.retail_armory().ok_or("deployables_require_armory")?;
        let data = items.raw();
        let defs = &data["definitions"];
        if items.retail_authored_ref(DETECTOR) != Some("FactionItemList0:7")
            || data["items"]["FactionItemList0:7"]["name"] != "explosive_detector"
            || defs["passive_items"]["explosive_detector"]["parameters"]["passiveitem_type"]
                != "kPassiveItemExplosiveDetector"
            || !(0..3).all(|f| armory.offers(f, DETECTOR))
        {
            return Err("mine_detector_binding_mismatch");
        }
        let mut rows = Self::default();
        for (faction, personnel, vehicle) in [(0, 1100, 1101), (1, 2124, 2123), (2, 3150, 3149)] {
            for (item, kind) in [
                (personnel, Kind::Personnel),
                (vehicle, Kind::Vehicle),
                (REMOTE, Kind::Remote),
            ] {
                if kind == Kind::Remote && !remote {
                    continue;
                }
                if !armory.offers(faction, item) {
                    return Err("mine_armory_mismatch");
                }
                let binding = items
                    .retail_authored_ref(item)
                    .ok_or("mine_binding_missing")?;
                let key = if kind == Kind::Remote {
                    "remote_detonated_charge"
                } else {
                    data["items"][binding]["name"]
                        .as_str()
                        .ok_or("mine_weapon_missing")?
                };
                let weapon = &defs["weapons"][key]["parameters"];
                let ammo = weapon["ammo_name"].as_str().ok_or("mine_ammo_missing")?;
                rows.0.insert(
                    (faction, item),
                    Rule::parse(kind, weapon, &defs["projectile_ammo"][ammo]["parameters"])?,
                );
            }
        }
        Ok(Some(rows))
    }
}

#[derive(Clone, Debug)]
struct Mine {
    source: LaunchSource,
    spawn_index: Option<u8>,
    rule: Rule,
    origin: Point,
    rotation: [f32; 4],
    forward: Point,
    placed: Duration,
    serial: u64,
    vehicle_trigger: Option<(TargetKey, Point)>,
    damage: f32,
    fired: bool,
    exploded: Option<Duration>,
}

fn point(p: CharacterPosition) -> Point {
    [p.x, p.y, p.z]
}
fn delta(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}
fn length(p: Point) -> f32 {
    p.iter().map(|x| x * x).sum::<f32>().sqrt()
}

impl Mine {
    fn index(&self) -> u16 {
        self.source.projectile_id as u16
    }
    fn current(&self, a: &Active, round: u64) -> bool {
        let s = &self.source;
        s.round == round
            && a.reservation.id == s.reservation
            && a.reservation.world == s.world
            && a.reservation.player == s.player
            && a.allocation_sequence == s.allocation_sequence
            && a.team() == s.team
            && a.spawn_inventory_index == self.spawn_index
    }
    fn cone(&self, offset: Point, cos: f32) -> bool {
        let horizontal = offset[0].hypot(offset[2]);
        cos <= -1.
            || horizontal <= self.rule.close
            || self.forward[0] * offset[0] + self.forward[2] * offset[2] >= horizontal * cos
    }
    fn armed(&self, now: Duration) -> bool {
        now.saturating_sub(self.placed) >= CHECK
    }
    fn packet(&self, state: u32, now: Duration, profile: WireProfile) -> Result<Vec<u8>> {
        let mut bits = BitWriter::with_profile(profile);
        UpdateHeader {
            sequence: 1,
            nak_sequence: 0,
            client_index: 0,
            object_type_mask: 1 << 4,
            timestamp_ms: now.as_millis() as u32,
        }
        .encode(&mut bits)?;
        bits.write(1, 1)?;
        bits.write(self.index().into(), 16)?;
        let [x, y, z] = self.origin;
        for field in 0..8 {
            bits.write(u32::from(field != 2), 1)?;
            match field {
                0 => bits.write(1, 1)?,
                1 => bits.write(self.source.player.into(), 16)?,
                3 => bits.write(state, 8)?,
                4 => bits.write(self.rule.token, 32)?,
                5 => crate::projectile::position_encode(CharacterPosition { x, y, z }, &mut bits)?,
                6 => crate::projectile::rotation_encode(self.rotation, &mut bits)?,
                7 => bits.write(0x0380_0000 | u32::from(self.source.player), 32)?,
                _ => {}
            }
        }
        bits.write(0, 1)?;
        Ok(bits.finish())
    }
}

#[derive(Default)]
pub(crate) struct State {
    catalog: Catalog,
    live: BTreeMap<u16, Mine>,
    cursor: u16,
    // Distinguish placements even within one clock tick and across slot reuse.
    last_serial: u64,
    scan_start: u16,
    // Allocation, life and item. A spent charge stays spent after detonation.
    spent: BTreeMap<(u64, u32, u16), u8>,
    last: BTreeMap<u64, Duration>,
    // One timestamp per authenticated player index, independent of request fields.
    last_placement_denial: BTreeMap<u16, Duration>,
    // Last sampled position, keyed by family, index and incarnation.
    previous: BTreeMap<(u32, u32), Point>,
    sampled: Option<Duration>,
    recipients: BTreeMap<u64, Replica>,
    dirty: bool,
    pending: BTreeMap<u64, String>,
}

#[derive(Default)]
struct Replica {
    known: BTreeMap<u16, (u64, bool)>,
}

impl<W: Write> Engine<W> {
    /// Only the protocol 1793 event and world-tick paths consult this state.
    pub fn enable_deployables(&mut self, catalog: Catalog) {
        self.deployables = Some(State {
            catalog,
            ..State::default()
        });
    }
    fn mine_visible(&self, from: Point, to: Point) -> Result<bool> {
        if length(delta(from, to)) < 0.001 {
            return Ok(true);
        }
        let world = self.collision_world.as_ref().ok_or("mine_world_required")?;
        let mut work = 50_000;
        let (from, to) = (from.map(f64::from), to.map(f64::from));
        let hit = world
            .raycast_row_bounded(
                from,
                to,
                world.query_row(collision::BLAST_QUERY_LAYER),
                &mut work,
            )
            .map_err(|_| "mine_visibility_query_failed")?;
        if hit.nearest.is_some_and(|h| h.fraction < 0.995) {
            return Ok(false);
        }
        // Borrow the live structure set and projectile filter used for shots.
        // Static terrain and placed structures share one ray budget.
        if let Some(structures) = self.bot_sight_structures() {
            return structures
                .blocks(from, to, &mut work)
                .map(|blocked| !blocked);
        }
        Ok(true)
    }
}

impl State {
    pub(crate) fn supply_items(&self, actor: &Active) -> Vec<u16> {
        let Some(kit) = actor.equipped_loadout() else {
            return Vec::new();
        };
        let Some(inventory) = kit.current_inventory() else {
            return Vec::new();
        };
        crate::GRENADE_GEARS
            .into_iter()
            .filter_map(|gear| inventory.slots[usize::from(gear)])
            .filter(|item| {
                self.catalog
                    .0
                    .get(&(actor.reservation.character.faction, *item))
                    .is_some_and(|r| r.kind != Kind::Remote)
            })
            .collect()
    }

    pub(crate) fn refill(&mut self, allocation: u64, generation: u32, items: &[u16]) {
        for &item in items {
            self.spent.remove(&(allocation, generation, item));
        }
    }
}

impl<W: Write> Engine<W> {
    pub(crate) fn mine_supply_items(&self, actor: &Active) -> Vec<u16> {
        self.deployables
            .as_ref()
            .filter(|_| self.v212.is_some())
            .map_or_else(Vec::new, |state| state.supply_items(actor))
    }
}

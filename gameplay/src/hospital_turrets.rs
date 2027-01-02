//! Source-qualified indexed hospital turret authority.
//!
//! Domination hospitals and Acquisition field hospitals carry the same
//! faction emplacement variants, so one authority serves both modes. Each
//! mode's rules name its own six profiles under its own schema.

use crate::{
    Active, CharacterLife, Engine, Write, bullet_hit,
    character_seats::Count,
    hospital_turret_wire::{self as wire, ClientUpdate, Fields, InventoryDefinition, ServerUpdate},
    item_catalog::ItemCatalog,
    replication::InventoryItem,
    seated_death::SeatIdentity,
    spawn_catalog::SpawnCatalog,
    structures::BunkerWorld,
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rules {
    schema: String,
    source: Source,
    variants: Vec<Variant>,
    profiles: Vec<Profile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    structure_sha256: String,
    item_catalog_sha256: String,
    retail_elf_sha256: String,
    retail_archive_sha256: String,
    vehicle_type_token: u32,
    seat_pose_sha256: String,
    wire_proof_sha256: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Variant {
    faction: u8,
    primary_item_id: u16,
    secondary_item_id: u16,
    properties_source: String,
    seat_node: String,
    seat_index: u8,
    turret_index: u8,
    seat_pose_scope: String,
    occupant_visible: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    map_name: String,
    spawn_catalog_sha256: String,
    placements: Vec<Placement>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Placement {
    object_index: u16,
    spawn_index: u16,
    spawn_token: u32,
    faction: u8,
}

pub(crate) fn qualify(
    bytes: &[u8],
    bunkers: &BunkerWorld,
    spawns: &SpawnCatalog,
    items: &ItemCatalog,
    native_elf: &str,
) -> std::io::Result<BTreeMap<u16, Runtime>> {
    let rules: Rules = serde_json::from_slice(bytes).map_err(std::io::Error::other)?;
    rules
        .bind(bunkers, spawns, items, native_elf)
        .map_err(std::io::Error::other)
}

/// The rules schema for a profile's game type: Domination (2) hospitals or
/// Acquisition (1) field hospitals.
fn schema_for(game_type: i8) -> Option<&'static str> {
    match game_type {
        1 => Some("mag_acquisition_hospital_turrets_v1"),
        2 => Some("mag_domination_hospital_turrets_v1"),
        _ => None,
    }
}

fn valid_hash(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

impl Source {
    fn matches(
        &self,
        structure_hash: Option<&str>,
        native_elf: &str,
        vehicle_type_token: u32,
        provenance: &serde_json::Value,
    ) -> bool {
        [
            &self.structure_sha256,
            &self.item_catalog_sha256,
            &self.retail_elf_sha256,
            &self.retail_archive_sha256,
            &self.seat_pose_sha256,
            &self.wire_proof_sha256,
        ]
        .into_iter()
        .all(|digest| valid_hash(digest))
            && structure_hash == Some(self.structure_sha256.as_str())
            && native_elf == self.retail_elf_sha256
            && self.vehicle_type_token != 0
            && vehicle_type_token == self.vehicle_type_token
            && provenance["source_archive_sha256"].as_str()
                == Some(self.retail_archive_sha256.as_str())
            && provenance["catalog_sha256"].as_str() == Some(self.item_catalog_sha256.as_str())
    }
}

impl Rules {
    fn bind(
        &self,
        bunkers: &BunkerWorld,
        spawns: &SpawnCatalog,
        items: &ItemCatalog,
        native_elf: &str,
    ) -> Result<BTreeMap<u16, Runtime>, &'static str> {
        let combat = items.retail_combat()?;
        if Some(self.schema.as_str()) != schema_for(spawns.match_profile().game_type)
            || !self.source.matches(
                bunkers.hospital_structure_sha256(),
                native_elf,
                bunkers.vehicle_type_token(),
                combat.provenance(),
            )
        {
            return Err("hospital_turret_source_mismatch");
        }
        let mut variants = BTreeMap::new();
        for row in &self.variants {
            let namespace = format!("FactionItemList{}:", u16::from(row.faction) + 1);
            let primary = combat
                .hospital_primary_for_damage(row.primary_item_id)
                .map_err(|_| "hospital_turret_primary_missing")?;
            if row.faction >= 3
                || row.properties_source.is_empty()
                || row.seat_node != "gunner_seat"
                || row.seat_index != 0
                || row.turret_index != 0
                || row.seat_pose_scope != "retail_root0_identity_fallback"
                || row.occupant_visible
                || row.primary_item_id == row.secondary_item_id
                || [row.primary_item_id, row.secondary_item_id]
                    .into_iter()
                    .any(|id| id == 0 || id >= 4096)
                || !primary.authored_ref.starts_with(&namespace)
                || items.retail_authored_ref(row.primary_item_id)
                    != Some(primary.authored_ref.as_str())
                || !items
                    .retail_authored_ref(row.secondary_item_id)
                    .is_some_and(|id| id.starts_with(&namespace))
                || variants.insert(row.faction, row).is_some()
            {
                return Err("invalid_hospital_turret_variant");
            }
        }
        if variants.len() != 3 {
            return Err("invalid_hospital_turret_variant");
        }
        let mut profiles = BTreeSet::new();
        let mut active = None;
        for profile in &self.profiles {
            let mut indices = BTreeSet::new();
            let mut spawn_indices = BTreeSet::new();
            if profile.map_name.is_empty()
                || !valid_hash(&profile.spawn_catalog_sha256)
                || !profiles.insert(&profile.spawn_catalog_sha256)
                || profile.placements.is_empty()
                || profile.placements.iter().any(|row| {
                    row.object_index >= 16
                        || row.spawn_index >= 128
                        || row.spawn_token == 0
                        || row.faction >= 3
                        || !indices.insert(row.object_index)
                        || !spawn_indices.insert(row.spawn_index)
                })
            {
                return Err("invalid_hospital_turret_profile");
            }
            if spawns.source_sha256() == Some(profile.spawn_catalog_sha256.as_str())
                && spawns.map_name() == profile.map_name
            {
                active = Some(profile);
            }
        }
        if profiles.len() != 6 {
            return Err("invalid_hospital_turret_profile");
        }
        let active = active.ok_or("hospital_turret_profile_required")?;
        if active.placements.len() != bunkers.active_count() {
            return Err("hospital_turret_placement_mismatch");
        }
        active
            .placements
            .iter()
            .map(|row| {
                let bunker = bunkers
                    .hospital(row.object_index)
                    .ok_or("hospital_turret_placement_mismatch")?;
                let variant = variants[&row.faction];
                if (bunker.faction, bunker.spawn_index) != (row.faction, row.spawn_index)
                    || bunker.properties_source != variant.properties_source
                    || !spawns
                        .point(row.spawn_index)
                        .is_some_and(|point| point.token == row.spawn_token)
                {
                    return Err("hospital_turret_placement_mismatch");
                }
                Ok((
                    row.object_index,
                    Runtime::new(variant.primary_item_id, Some(variant.secondary_item_id)),
                ))
            })
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Runtime {
    items: [Option<u16>; 3],
    version: u8,
    // Accepted pose and, for 1793 players only, selected items. Survives
    // revocation, unlike the grant that authorizes damage.
    aim: Fields,
    observer_counts: Option<[u8; 2]>,
    grant: Option<Grant>,
    pub(crate) rocket_magazine: Option<crate::hospital_rocket_runtime::Magazine>,
}

/// On 1740, the version from which a turret is granted to players only. Each grant takes
/// the next one, a `u8` that only `Runtime::reset` puts back, and at its end
/// nobody can be granted the gun. Bots that keep changing seats must not use
/// up the players' share of a round.
const PLAYERS_ONLY_FROM_VERSION: u8 = 200;

/// Whom a turret is granted to, in one life.
#[derive(Clone, Debug, PartialEq)]
enum Gunner {
    Player {
        reservation: String,
        player: u16,
        generation: u32,
    },
    Bot {
        index: u16,
        generation: u32,
    },
}

#[derive(Clone, Debug, PartialEq)]
struct Grant {
    gunner: Gunner,
    primary: Option<InventoryItem>,
    secondary: Option<InventoryItem>,
}

/// The turrets granted to bots, by hospital and by ground vehicle.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BotTurrets {
    hospitals: BTreeMap<u16, Runtime>,
    vehicles: BTreeMap<u16, Runtime>,
}

impl Runtime {
    pub(crate) fn new(primary: u16, secondary: Option<u16>) -> Self {
        Self {
            items: [Some(primary), secondary, None],
            version: 2,
            aim: Fields::default(),
            observer_counts: None,
            grant: None,
            rocket_magazine: None,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.version = 2;
        self.aim = Fields::default();
        self.observer_counts = None;
        self.grant = None;
        self.rocket_magazine = None;
    }

    pub(crate) fn revoke(&mut self) {
        self.grant = None;
    }

    /// Lose the weapons with the wreck. Keep the pose for hulk placement
    /// and the grant counter so a pre-wreck report cannot equip a new gun.
    pub(crate) fn destroy(&mut self) {
        self.revoke();
        if self.observer_counts.take().is_some() {
            self.aim.primary = None;
            self.aim.secondary = None;
            self.aim.overheat_info = None;
        }
    }

    pub(crate) fn primary_item(&self) -> Option<u16> {
        self.items[0]
    }

    pub(crate) fn secondary_item(&self) -> Option<u16> {
        self.items[1]
    }

    pub(crate) fn version(&self) -> u8 {
        self.version
    }

    /// Where the gun points and what its gunner has loaded, as clients were
    /// told last.
    pub(crate) fn shown(&self) -> Fields {
        Fields {
            primary: self.grant.as_ref().and_then(|grant| grant.primary),
            ..self.aim
        }
    }

    #[cfg(test)]
    pub(crate) fn heat_for_test(&mut self, info: Option<u8>) {
        self.aim.overheat_info = info;
    }

    pub(crate) fn yaw(&self) -> Option<f32> {
        self.aim.yaw.map(|yaw| yaw.radians())
    }

    pub(crate) fn mount(
        &self,
        actor: &Active,
        v212: bool,
    ) -> Result<(Self, InventoryDefinition), &'static str> {
        let CharacterLife::Alive { generation, .. } = actor.life else {
            return Err("hospital_turret_requires_living_owner");
        };
        self.grant_to(
            Gunner::Player {
                reservation: actor.reservation.id.clone(),
                player: actor.reservation.player,
                generation,
            },
            v212,
        )
    }

    /// As [`Self::mount`], for bot `index` in life `generation`, while there
    /// are grants to spare.
    pub(crate) fn mount_bot(
        &self,
        index: u16,
        generation: u32,
        v212: bool,
    ) -> Result<(Self, InventoryDefinition), &'static str> {
        if self.bot_grants_exhausted(v212) {
            return Err("hospital_turret_bot_grants_exhausted");
        }
        let (mut next, definition) = self.grant_to(Gunner::Bot { index, generation }, v212)?;
        // A bot reports no heat, and the last player's is not its gun's.
        next.aim.overheat_info = None;
        Ok((next, definition))
    }

    /// Whether bots are refused the turret until its next [`Self::reset`].
    pub(crate) fn bot_grants_exhausted(&self, v212: bool) -> bool {
        !v212 && self.version >= PLAYERS_ONLY_FROM_VERSION
    }

    fn grant_to(
        &self,
        gunner: Gunner,
        v212: bool,
    ) -> Result<(Self, InventoryDefinition), &'static str> {
        let mut next = self.clone();
        // The 2.12 item reports echo this byte and compare for equality.
        // The native turret inventory advances 255 to 1, reserving zero.
        next.version = match self.version.checked_add(1) {
            Some(version) => version,
            None if v212 => 1,
            None => return Err("hospital_turret_grants_exhausted"),
        };
        if v212 && matches!(gunner, Gunner::Player { .. }) {
            next.observer_counts.get_or_insert([0; 2]);
            for item in [&mut next.aim.primary, &mut next.aim.secondary]
                .into_iter()
                .flatten()
            {
                item.inventory_update_id = next.version;
            }
        } else {
            next.observer_counts = None;
            next.aim.primary = None;
            next.aim.secondary = None;
        }
        next.grant = Some(Grant {
            gunner,
            primary: None,
            secondary: None,
        });
        let definition = next.definition(true);
        Ok((next, definition))
    }

    pub(crate) fn definition(&self, granted: bool) -> InventoryDefinition {
        InventoryDefinition {
            version: if granted || self.aim.primary.is_some() {
                self.version
            } else {
                2
            },
            items: self.items,
        }
    }

    fn grant_for(&self, actor: &Active) -> Option<&Grant> {
        let grant = self.grant.as_ref()?;
        let CharacterLife::Alive { generation, .. } = actor.life else {
            return None;
        };
        matches!(&grant.gunner, Gunner::Player { reservation, player, generation: life }
            if *life == generation
                && *player == actor.reservation.player
                && *reservation == actor.reservation.id)
        .then_some(grant)
    }

    /// Whether the turret is granted to bot `index` in life `generation`.
    pub(crate) fn bot_grant(&self, index: u16, generation: u32) -> bool {
        self.grant
            .as_ref()
            .is_some_and(|grant| grant.gunner == Gunner::Bot { index, generation })
    }

    pub(crate) fn held_by_bot(&self) -> bool {
        self.grant
            .as_ref()
            .is_some_and(|grant| matches!(grant.gunner, Gunner::Bot { .. }))
    }

    pub(crate) fn accepted_actor(&self, actor: &Active, index: u16) -> bool {
        self.grant.is_none()
            || (actor.mounted_bunker == Some(index)
                && actor.mounted_seat == Some(0)
                && self.grant_for(actor).is_some())
    }

    pub(crate) fn has_grant(&self) -> bool {
        self.grant.is_some()
    }

    pub(crate) fn grant_matches(&self, actor: &Active) -> bool {
        self.grant_for(actor).is_some()
    }

    pub(crate) fn primary_for(&self, actor: &Active) -> Option<(u16, InventoryItem, u8)> {
        let equipped = self
            .grant_for(actor)?
            .primary
            .filter(|item| self.can_fire(*item))?;
        Some((self.items[0]?, equipped, self.version))
    }

    pub(crate) fn snapshot(&self, actor: Option<&Active>, operational: bool) -> Fields {
        self.join_fields(actor.and_then(|actor| self.grant_for(actor)), operational)
    }

    /// Only a 1793 player leaves a count behind. Bots have a separate refill
    /// policy, and 1740 ownership changes never carry item or aim fields.
    pub(crate) fn release_fields(&self) -> Fields {
        let mut fields = self.aim;
        if let Some([primary, secondary]) = self.observer_counts {
            if let Some(item) = &mut fields.primary {
                item.ammo_count = primary;
            }
            if let Some(item) = &mut fields.secondary {
                item.ammo_count = secondary;
            }
            fields
        } else {
            Fields::default()
        }
    }

    pub(crate) fn grant_fields(&self) -> Fields {
        // A departing bot already published its pose and a full magazine.
        if self.aim.primary.is_some() {
            self.release_fields()
        } else {
            Fields::default()
        }
    }

    fn join_fields(&self, grant: Option<&Grant>, operational: bool) -> Fields {
        if !operational {
            return Fields::default();
        }
        if self.aim.primary.is_some() {
            return self.release_fields();
        }
        let mut fields = self.aim;
        if let Some(grant) = grant {
            fields.primary = grant.primary;
            fields.secondary = grant.secondary;
        }
        fields
    }

    /// Whether the player it is granted to has fired it since it was as `before`:
    /// the client says after each shot how many rounds are left.
    pub(crate) fn fired_since(&self, before: &Self) -> bool {
        let loaded = |turret: &Self| turret.grant.as_ref().and_then(|grant| grant.primary);
        let same = self.version == before.version;
        let rounds = loaded(before).zip(loaded(self)).filter(|_| same);
        rounds.is_some_and(|(before, now)| now.ammo_count < before.ammo_count && !now.reloading)
    }

    fn can_fire(&self, equipped: InventoryItem) -> bool {
        equipped.inventory_update_id == self.version
            && equipped.gear_slot == 0
            && equipped.ammo_pool == 0
    }

    /// Retail reports the selected, empty secondary inventory slot even
    /// when the current definition grants only a primary weapon.
    pub(crate) fn is_empty_secondary(&self, item: InventoryItem) -> bool {
        self.items[1].is_none()
            && item
                == InventoryItem {
                    inventory_update_id: self.version,
                    gear_slot: 1,
                    ammo_pool: 0,
                    ammo_count: 0,
                    reloading: false,
                }
    }

    pub(crate) fn report(&self, fields: Fields) -> Result<(Self, Fields), &'static str> {
        if fields
            .primary
            .into_iter()
            .chain(
                fields
                    .secondary
                    .filter(|item| !self.is_empty_secondary(*item)),
            )
            .any(|item| {
                item.inventory_update_id != self.version
                    || self
                        .items
                        .get(usize::from(item.gear_slot))
                        .is_none_or(Option::is_none)
            })
        {
            return Err("hospital_turret_stale_equipment");
        }
        let mut next = self.clone();
        let grant = next
            .grant
            .as_mut()
            .ok_or("hospital_turret_grant_required")?;
        let previous = [grant.primary, grant.secondary];
        if let Some(primary) = fields.primary {
            grant.primary = Some(primary);
        }
        if let Some(secondary) = fields.secondary {
            grant.secondary = Some(secondary);
        }
        let ready = grant.primary.is_some_and(|primary| self.can_fire(primary));
        if !ready && fields.primary.is_none() {
            return Err("hospital_turret_primary_not_initialized");
        }
        let mut relay = fields;
        if ready {
            next.aim.yaw = fields.yaw.or(next.aim.yaw);
            next.aim.pitch = fields.pitch.or(next.aim.pitch);
            next.aim.overheat_info = fields.overheat_info.or(next.aim.overheat_info);
        } else {
            relay.yaw = None;
            relay.pitch = None;
            relay.overheat_info = None;
        }
        // The 2.12 remote controller treats a lower count as a held trigger.
        // A new gunner's first report may include shots from before the
        // switch. Count only decreases within this grant, until a refill
        // catches up. Never use the observer count for equipment authority.
        if let Some(counts) = &mut next.observer_counts {
            for (i, (item, accepted)) in [
                (&mut relay.primary, &mut next.aim.primary),
                (&mut relay.secondary, &mut next.aim.secondary),
            ]
            .into_iter()
            .enumerate()
            {
                if let Some(item) = item {
                    *accepted = Some(*item);
                    let fired = previous[i].map_or(0, |before| {
                        before.ammo_count.saturating_sub(item.ammo_count)
                    });
                    counts[i] = item.ammo_count.max(counts[i].saturating_sub(fired));
                    item.ammo_count = counts[i];
                }
            }
        }
        Ok((next, relay))
    }
}

pub(crate) struct QualifiedPrimary {
    pub(crate) item_id: u16,
    pub(crate) equipped: InventoryItem,
    pub(crate) definition_version: u8,
}

pub(crate) struct QualifiedSecondary<'a> {
    pub(crate) index: u16,
    pub(crate) faction: u8,
    pub(crate) item_id: u16,
    pub(crate) version: u8,
    pub(crate) yaw: f32,
    pub(crate) pitch: f32,
    pub(crate) body: crate::vehicle_exit::BunkerTransform,
    pub(crate) turret: &'a Runtime,
}

/// Definitions and aim fit in one packet, followed by at most 16 owner rows.
pub(crate) const MAX_LATE_JOIN_PACKETS: usize = 17;

impl<W: Write> Engine<W> {
    pub(crate) fn has_hospital_turrets(&self) -> bool {
        self.bunker_world
            .as_ref()
            .is_some_and(|world| !world.hospital_turrets.is_empty())
    }

    fn hospital_authority(
        &self,
        actor: &Active,
        index: u16,
    ) -> Result<(&Runtime, &Grant), &'static str> {
        let world = self
            .bunker_world
            .as_ref()
            .ok_or("hospital_turret_world_required")?;
        let bunker = world
            .hospital(index)
            .ok_or("hospital_turret_unknown_index")?;
        let turret = world
            .hospital_turrets
            .get(&index)
            .ok_or("hospital_turret_unqualified")?;
        if !bunker.turret_operational
            || !actor.entered_game
            || !actor.ready_for_updates
            || actor.emplacement_creation.is_none()
            || actor.mounted_bunker != Some(index)
            || actor.mounted_seat != Some(0)
            || actor.team() != bunker.team
            || actor.reservation.character.faction != bunker.faction
            || !self.sole_gunner(index)
        {
            return Err("hospital_turret_requires_living_exclusive_owner");
        }
        let grant = turret
            .grant_for(actor)
            .ok_or("hospital_turret_grant_required")?;
        Ok((turret, grant))
    }

    fn sole_gunner(&self, index: u16) -> bool {
        self.bunker_occupants(index, Count::Everyone)
            .filter(|(seat, _)| *seat == 0)
            .count()
            == 1
    }

    /// The grant of turret `index`, while the player or the living bot it
    /// names is that gun's one occupant.
    fn hospital_gunner_grant(&self, index: u16) -> Option<&Grant> {
        let world = self.bunker_world.as_ref()?;
        let grant = world.hospital_turrets.get(&index)?.grant.as_ref()?;
        match grant.gunner {
            Gunner::Player { .. } => self
                .active
                .iter()
                .chain(self.peers.values())
                .find_map(|actor| self.hospital_authority(actor, index).ok())
                .map(|(_, grant)| grant),
            Gunner::Bot {
                index: bot,
                generation,
            } => {
                let bunker = world.hospital(index)?;
                let bot = self.bot_registry.bots.get(&bot)?;
                (bunker.turret_operational
                    && bot.health > 0
                    && bot
                        .target
                        .runtime
                        .is_some_and(|runtime| runtime.generation == generation)
                    && bot.seat.is_some_and(|held| {
                        held.seat
                            == SeatIdentity::Bunker {
                                index: Some(index),
                                seat: 0,
                            }
                    })
                    && bot.target.squad.team() == bunker.team
                    && bot.target.faction == bunker.faction
                    && self.sole_gunner(index))
                .then_some(grant)
            }
        }
    }

    /// The guns bots hold now: the turret, the bot and its life.
    pub(crate) fn bot_held_guns(&self) -> Vec<(u16, u16, u32)> {
        self.bunker_world
            .iter()
            .flat_map(|world| &world.hospital_turrets)
            .filter(|(_, turret)| turret.held_by_bot())
            .filter_map(
                |(&index, _)| match self.hospital_gunner_grant(index)?.gunner {
                    Gunner::Bot {
                        index: bot,
                        generation,
                    } => Some((index, bot, generation)),
                    Gunner::Player { .. } => None,
                },
            )
            .collect()
    }

    pub(crate) fn revoke_inactive_hospital_turrets(&mut self) {
        self.revoke_stale_hospital_turrets(Runtime::has_grant);
    }

    /// As [`Self::revoke_inactive_hospital_turrets`], for the turrets of bots
    /// only: the sweep decides when a player's grant ends.
    pub(crate) fn revoke_stale_bot_turrets(&mut self) {
        self.revoke_stale_hospital_turrets(Runtime::held_by_bot);
        self.revoke_stale_bot_ground_turrets();
    }

    /// The part of [`Self::revoke_stale_bot_turrets`] for vehicles: call it
    /// after installing a ground runtime that was copied before a bot could
    /// have left its gun.
    pub(crate) fn revoke_stale_bot_ground_turrets(&mut self) {
        let stale: Vec<_> = self
            .ground_runtime
            .iter()
            .flat_map(|runtime| runtime.vehicles())
            .filter(|vehicle| vehicle.turret.as_ref().is_some_and(Runtime::held_by_bot))
            .map(|vehicle| vehicle.key.index)
            .filter(|&index| self.ground_bot_gunner(index).is_none())
            .collect();
        for index in stale {
            self.revoke_ground_gunner(index);
        }
    }

    /// The turrets granted to bots, for [`Self::restore_bot_turrets`].
    pub(crate) fn bot_turrets(&self) -> BotTurrets {
        BotTurrets {
            hospitals: self
                .bunker_world
                .iter()
                .flat_map(|world| &world.hospital_turrets)
                .filter(|(_, turret)| turret.held_by_bot())
                .map(|(&index, turret)| (index, turret.clone()))
                .collect(),
            vehicles: self
                .ground_runtime
                .iter()
                .flat_map(|runtime| runtime.vehicles())
                .filter_map(|vehicle| Some((vehicle.key.index, vehicle.turret.clone()?)))
                .filter(|(_, turret)| turret.held_by_bot())
                .collect(),
        }
    }

    /// Match the turrets to the bots just put back from staged state: each of
    /// the `held` ones is its bot's again if that bot sits at it, and no other
    /// bot keeps one.
    pub(crate) fn restore_bot_turrets(&mut self, held: BotTurrets) {
        let lost = |current: &Runtime, turret: &Runtime| {
            !current.has_grant() && current.version == turret.version
        };
        for (index, turret) in held.hospitals {
            if let Some(current) = self
                .bunker_world
                .as_mut()
                .and_then(|world| world.hospital_turrets.get_mut(&index))
                .filter(|current| lost(current, &turret))
            {
                current.grant = turret.grant;
            }
        }
        for (index, turret) in held.vehicles {
            if let Some(runtime) = self.ground_runtime.as_mut()
                && let Some(mut current) = runtime
                    .get(index)
                    .and_then(|vehicle| vehicle.turret.clone())
                    .filter(|current| lost(current, &turret))
            {
                current.grant = turret.grant;
                runtime.install_turret(index, current);
            }
        }
        self.revoke_stale_bot_turrets();
    }

    fn revoke_stale_hospital_turrets(&mut self, checked: impl Fn(&Runtime) -> bool) {
        if let Some(world) = &self.bunker_world {
            let stale = world
                .hospital_turrets
                .iter()
                .filter_map(|(&index, turret)| {
                    (checked(turret) && self.hospital_gunner_grant(index).is_none())
                        .then_some(index)
                })
                .collect::<Vec<_>>();
            let world = self.bunker_world.as_mut().unwrap();
            for index in stale {
                world.hospital_turrets.get_mut(&index).unwrap().revoke();
            }
        }
    }

    pub(crate) fn hospital_primary_for_actor(
        &self,
        actor: &Active,
        hit: &bullet_hit::NetMessageHit,
    ) -> Result<QualifiedPrimary, &'static str> {
        let index = actor
            .mounted_bunker
            .ok_or("hospital_turret_unknown_index")?;
        let (turret, grant) = self.hospital_authority(actor, index)?;
        if hit.gear_index != 0 || hit.fire_mode != 0 {
            return Err("unsupported_hospital_turret_fire_mode");
        }
        let equipped = grant
            .primary
            .filter(|item| turret.can_fire(*item))
            .ok_or("hospital_turret_primary_not_initialized")?;
        Ok(QualifiedPrimary {
            item_id: turret.items[0].ok_or("hospital_turret_primary_missing")?,
            equipped,
            definition_version: turret.version,
        })
    }

    pub(crate) fn hospital_secondary_for_actor(
        &self,
        actor: &Active,
    ) -> Result<QualifiedSecondary<'_>, &'static str> {
        let index = actor
            .mounted_bunker
            .ok_or("hospital_turret_unknown_index")?;
        let (turret, grant) = self.hospital_authority(actor, index)?;
        if !grant.primary.is_some_and(|item| turret.can_fire(item))
            || !grant.secondary.is_some_and(|item| {
                item.inventory_update_id == turret.version
                    && item.gear_slot == 1
                    && item.ammo_pool == 0
            })
        {
            return Err("hospital_rocket_secondary_not_initialized");
        }
        let bunker = self
            .bunker_world
            .as_ref()
            .and_then(|world| world.hospital(index))
            .ok_or("hospital_turret_unknown_index")?;
        Ok(QualifiedSecondary {
            index,
            faction: bunker.faction,
            item_id: turret.items[1].ok_or("hospital_rocket_secondary_missing")?,
            version: turret.version,
            yaw: turret.yaw().unwrap_or(0.0),
            pitch: turret.aim.pitch.map_or(0.0, wire::Pitch::radians),
            body: bunker.exit_policy.transform,
            turret,
        })
    }

    pub(crate) fn prepare_hospital_turret_report(
        &self,
        actor: &Active,
        update: ClientUpdate,
        now: Duration,
    ) -> Result<(Runtime, Vec<Vec<u8>>), &'static str> {
        let (turret, _) = self.hospital_authority(actor, update.index)?;
        let (next, fields) = turret.report(update.fields)?;
        let packets = wire::encode_updates(
            1,
            now.as_millis() as u32,
            &[ServerUpdate {
                index: update.index,
                fields,
                definition: None,
            }],
            self.wire_profile,
        )?;
        Ok((next, packets))
    }

    pub(crate) fn hospital_turret_late_join(
        &self,
        now: Duration,
    ) -> Result<Vec<Vec<u8>>, &'static str> {
        let mut rows = Vec::new();
        let mut ownership = Vec::new();
        if let Some(world) = &self.bunker_world {
            for (&index, turret) in &world.hospital_turrets {
                let gunner = self.hospital_gunner_grant(index);
                let operational = world
                    .hospital(index)
                    .is_some_and(|bunker| bunker.turret_operational);
                let fields = turret.join_fields(gunner, operational);
                if gunner.is_some() {
                    ownership.push(
                        self.bunker_ownership_after(index, u16::MAX, None)
                            .encode_bunker_update_with_profile(
                                index,
                                1,
                                now.as_millis() as u32,
                                self.wire_profile,
                            )?,
                    );
                }
                rows.push(ServerUpdate {
                    index,
                    fields,
                    definition: Some(turret.definition(gunner.is_some())),
                });
            }
        }
        let mut packets =
            wire::encode_updates(1, now.as_millis() as u32, &rows, self.wire_profile)?;
        packets.extend(ownership);
        if packets.len() > MAX_LATE_JOIN_PACKETS {
            return Err("hospital_turret_late_join_budget_exceeded");
        }
        Ok(packets)
    }

    /// A slow observer must not veto another player's mount. On 1793
    /// queue_shared marks only that recipient for normal backlog cleanup.
    pub(crate) fn check_player_gun_queue(&self, packets: usize) -> Result<(), &'static str> {
        if self.v212.is_some() {
            return Ok(());
        }
        self.check_hospital_turret_queue(
            self.peers
                .values()
                .filter(|peer| peer.initial_objects.is_some()),
            packets,
            |_| 0,
        )
    }

    pub(crate) fn check_hospital_turret_queue<'a>(
        &self,
        recipients: impl Iterator<Item = &'a Active>,
        packets: usize,
        baseline_slots: impl Fn(&Active) -> usize,
    ) -> Result<(), &'static str> {
        if packets == 0 {
            return Ok(());
        }
        let forward_spawns = self.pending_forward_spawns();
        if recipients.into_iter().any(|actor| {
            let forward_slots = if forward_spawns.is_empty() {
                0
            } else {
                // Availability, one assignment per rule and at most one
                // personal assignment per rule for the recipient's squad.
                1 + forward_spawns.len()
                    + forward_spawns
                        .iter()
                        .filter(|rule| rule.squad_index == actor.squad_catalog.squad_index())
                        .count()
            };
            actor.replication_backlogged
                || actor.ordinary_shared_len() + baseline_slots(actor) + forward_slots + packets
                    > actor.shared_queue_limit
        }) {
            return Err("hospital_turret_publication_budget_exceeded");
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "hospital_turret_runtime_tests.rs"]
pub(crate) mod tests;

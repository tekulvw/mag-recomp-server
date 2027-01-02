//! Exchanging the primary weapons of a player and a dead enemy (2.12 worlds,
//! `MAG_GAMEPLAY_V212_WEAPON_SCAVENGE=swap`); see `weapon_scavenge` for the
//! request and docs/retail-v212-integration.md for the behaviour.
use super::*;
use crate::replication::{
    CharacterInventory, CharacterLoadout, InventoryHandle, InventoryItem, SINGLE_INVENTORY_INDEX,
};
use crate::weapon_scavenge::{Party, V212};

/// The farthest a body may be, sideways and in height. Generous, because the
/// client measures to the falling body and not to the position it reported.
const MAXIMUM_DISTANCE_M: f64 = 5.;
const MAXIMUM_HEIGHT_M: f64 = 3.;
/// What changes hands: the primary weapon and its attachments.
const EXCHANGED_SLOTS: [usize; 5] = [PRIMARY_SLOT, 14, 15, 16, 17];
const PRIMARY_SLOT: usize = 0;

/// Why a request was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub(crate) reason: &'static str,
    /// The weapon rules' own refusal, for `no_weapon_rules`.
    pub(crate) weapon_rules: Option<&'static str>,
}
impl From<&'static str> for Refusal {
    fn from(reason: &'static str) -> Self {
        Self {
            reason,
            weapon_rules: None,
        }
    }
}

/// An exchange that passed every check, ready to be recorded and committed.
pub(crate) struct Swap {
    looter: CharacterLoadout,
    body: CharacterLoadout,
    taken: u16,
    left: u16,
}
impl Swap {
    /// What the exchange adds to its record.
    pub(crate) fn audit(&self, record: &mut Value) {
        record["taken_item"] = json!(self.taken);
        record["left_item"] = json!(self.left);
        record["looter_update_id"] = json!(self.looter.handle.update_id);
        record["corpse_update_id"] = json!(self.body.handle.update_id);
    }
}

fn primary(kit: &CharacterLoadout) -> Option<u16> {
    kit.current_inventory()?.slots[PRIMARY_SLOT]
}

/// Give both characters a single inventory: a copy of what they carry, with
/// each other's primary weapon. Their loadouts stay as they are. `magazines`
/// are the full magazines of the looter's and the body's new weapon.
fn exchange(looter: &mut CharacterLoadout, body: &mut CharacterLoadout, magazines: [u8; 2]) {
    let (Some(mut own), Some(mut other)) = (
        looter.current_inventory().cloned(),
        body.current_inventory().cloned(),
    ) else {
        return;
    };
    for slot in EXCHANGED_SLOTS {
        std::mem::swap(&mut own.slots[slot], &mut other.slots[slot]);
    }
    for (kit, inventory, magazine) in [(looter, own, magazines[0]), (body, other, magazines[1])] {
        let update_id = replication::next_inventory_update_id(kit.handle.update_id);
        kit.single = Some(CharacterInventory {
            update_id,
            ..inventory
        });
        kit.handle = InventoryHandle {
            update_id,
            inventory_index: SINGLE_INVENTORY_INDEX,
        };
        // Every client puts the new primary into the character's hands.
        kit.primary = InventoryItem {
            inventory_update_id: update_id,
            gear_slot: PRIMARY_SLOT as u8,
            ammo_pool: 0,
            ammo_count: magazine,
            reloading: false,
        };
        kit.primary_equipped = true;
    }
}

impl Active {
    /// The caller queues the update that tells this player's own client. Until
    /// it is sent, a respawn waits behind it: a direct reply would arrive
    /// first, and the client would then go back to the exchanged inventory.
    pub(crate) fn install_single_inventory(&mut self, kit: CharacterLoadout) {
        self.current_inventory_handle = Some(kit.handle);
        self.observed_primary = Some(kit.primary);
        // The other weapon is the same one under the new version.
        if let Some(secondary) = &mut self.observed_secondary {
            secondary.inventory_update_id = kit.handle.update_id;
        }
        self.primary_equipped = kit.primary_equipped;
        self.spawned_loadout = Some(kit);
        // Launcher rounds and refire stay keyed by attachment and life.
        // Changing the inventory version must not reset either.
        self.weapon_scavenge.exchanged_life = match self.life {
            CharacterLife::Alive { generation, .. }
            | CharacterLife::Incapacitated { generation, .. }
            | CharacterLife::AwaitingRespawn { generation } => Some(generation),
            CharacterLife::AwaitingFirstSpawn => None,
        };
        self.ordered_health_pending = true;
    }

    /// An owner's report without the weapon fields that still name an earlier
    /// inventory: its client had not taken over the current one yet. Only for
    /// characters whose weapon was ever exchanged.
    pub(crate) fn without_replaced_weapons(
        &self,
        fields: &player_tracking::ClientCharacterFields,
    ) -> player_tracking::ClientCharacterFields {
        let mut fields = fields.clone();
        let Some(handle) = self
            .current_inventory_handle
            .filter(|_| self.weapon_scavenge.exchanged_life.is_some())
        else {
            return fields;
        };
        let current = |item: &InventoryItem| item.inventory_update_id == handle.update_id;
        let reported = fields.primary.is_some() || fields.secondary.is_some();
        fields.primary = fields.primary.filter(current);
        fields.secondary = fields.secondary.filter(current);
        if reported && fields.primary.is_none() && fields.secondary.is_none() {
            // Which of the replaced weapons was in hand says nothing now.
            fields.primary_equipped = None;
        }
        fields
    }
}

impl<W: Write> Engine<W> {
    /// Check one request, the original's own conditions first, and prepare
    /// both characters' new inventories. Changes nothing.
    pub(crate) fn plan_weapon_swap(
        &self,
        looter: &Active,
        looting: &Party,
        corpse: u16,
        body: Option<&Party>,
        now: Duration,
    ) -> Result<Swap, Refusal> {
        let body = body.ok_or("no_such_character")?;
        if body.state != "dead" {
            return Err("body_not_finally_dead".into());
        }
        if body.team == looting.team {
            return Err("same_team".into());
        }
        let mut body_kit = match self.bot_registry.bots.get(&corpse) {
            Some(bot) => Some(bot.target.loadout.clone()),
            None => self
                .actor_for_character(0x0380_0000 | u32::from(corpse))
                .and_then(Active::equipped_loadout),
        }
        .ok_or("body_without_primary")?;
        let taken = primary(&body_kit).ok_or("body_without_primary")?;

        if !self.match_started || self.match_terminal.is_some() || !self.round_combat_allowed(now) {
            return Err("match_not_running".into());
        }
        if !looter.life.is_alive() {
            return Err("looter_not_alive".into());
        }
        if looter.is_mounted() {
            return Err("looter_mounted".into());
        }
        let mut kit = looter.equipped_loadout().ok_or("looter_without_primary")?;
        let left = primary(&kit).ok_or("looter_without_primary")?;
        let (Some(from), Some(to)) = (looting.position, body.position) else {
            return Err("position_unknown".into());
        };
        if (to[0] - from[0]).hypot(to[2] - from[2]) > MAXIMUM_DISTANCE_M
            || (to[1] - from[1]).abs() > MAXIMUM_HEIGHT_M
        {
            return Err("too_far".into());
        }
        if looter
            .weapon_scavenge
            .last_swap
            .is_some_and(|last| now.saturating_sub(last) < V212.minimum_wait)
        {
            return Err("too_soon".into());
        }

        // A gun the server cannot deal damage with would be worse than none.
        let no_rules = |code| Refusal {
            reason: "no_weapon_rules",
            weapon_rules: Some(code),
        };
        let magazine = |item| {
            self.item_catalog
                .primary_magazine_capacity(item)
                .map_err(no_rules)
        };
        exchange(&mut kit, &mut body_kit, [magazine(taken)?, magazine(left)?]);
        retail_combat::RetailBulletProfile::from_equipped_with_items(
            &self.item_catalog,
            &kit,
            kit.primary,
            kit.primary.gear_slot,
            0,
            true,
        )
        .map_err(no_rules)?;
        Ok(Swap {
            looter: kit,
            body: body_kit,
            taken,
            left,
        })
    }

    /// The two updates of an exchange: the looter's and the body's.
    pub(crate) fn weapon_swap_packets(
        &self,
        swap: &Swap,
        looter: u16,
        corpse: u16,
        now: Duration,
    ) -> Result<[Vec<u8>; 2], &'static str> {
        let encode = |object_index, loadout| {
            replication::multiplayer::CharacterSingleInventory {
                timestamp_ms: now.as_millis() as u32,
                object_index,
                loadout,
            }
            .encode_with_profile(self.wire_profile)
        };
        Ok([encode(looter, &swap.looter)?, encode(corpse, &swap.body)?])
    }

    /// Install an exchange and tell every client that knows the characters,
    /// the two players' own included. Nobody is sent a held weapon: it would
    /// empty the looter's reserve ammunition.
    pub(crate) fn commit_weapon_swap(
        &mut self,
        swap: Swap,
        packets: [Vec<u8>; 2],
        looter: u16,
        corpse: u16,
        now: Duration,
    ) {
        let [looter_packet, body_packet] = packets;
        self.broadcast_human_inventory(&looter_packet);
        if let Some(actor) = self.human_mut(looter) {
            actor.install_single_inventory(swap.looter);
            actor.weapon_scavenge.last_swap = Some(now);
        }
        if let Some(bot) = self.bot_registry.bots.get_mut(&corpse) {
            bot.carry_single_inventory(swap.body);
            self.broadcast_bot_state_packet(corpse, body_packet);
        } else {
            if let Some(actor) = self.human_mut(corpse) {
                actor.install_single_inventory(swap.body);
            }
            self.broadcast_human_inventory(&body_packet);
        }
    }

    fn human_mut(&mut self, player: u16) -> Option<&mut Active> {
        self.active
            .iter_mut()
            .chain(self.peers.values_mut())
            .find(|actor| actor.reservation.player == player)
    }

    /// Humans are snapshotted to a client once, when it creates its objects.
    /// From then on it needs every change, on its deploy screen too.
    fn broadcast_human_inventory(&mut self, packet: &[u8]) {
        for recipient in self
            .active
            .iter_mut()
            .chain(self.peers.values_mut())
            .filter(|actor| actor.initial_objects.is_some())
        {
            recipient.queue_shared(packet.to_vec());
        }
    }
}

#[cfg(test)]
#[path = "weapon_swap_tests.rs"]
mod tests;

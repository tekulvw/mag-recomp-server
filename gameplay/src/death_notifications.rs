//! Transactional retail kill notices for direct hits and world effects.
use super::*;
use crate::{bot_gunners::GunMount, seated_death::SeatIdentity};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShooterMount {
    Hospital(u16),
    Ground(ground_seats::PassengerSeat),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Participant {
    id: u16,
    generation: u32,
    reservation: Option<String>,
    world: u32,
    squad: u16,
    health: u16,
    mount: Option<ShooterMount>,
}

/// Owned and consumed exactly at the successful terminal damage commit.
/// No clone/default and no post-death constructor: a duplicate must pass the
/// existing living-generation damage guard again before it can publish.
pub(super) struct Plan {
    attacker: Participant,
    victim: Participant,
    wire: [u8; protocol::RetailDeathNotification::ENCODED_LEN],
    item: u16,
    location: u8,
}

/// Selected from the admitted hit profile, never guessed from the equipment ID.
#[derive(Clone, Copy)]
pub(super) enum Weapon {
    Firearm(u16),
    Melee(u16),
    MountedPrimary(retail_combat::RetailBulletProfile),
}
impl Weapon {
    fn validate(self, catalog: &retail_combat::RetailCombatCatalog) -> Result<u16, &'static str> {
        match self {
            Self::Firearm(item) => catalog
                .bullet_for_damage(item)
                .map(|_| item)
                .map_err(|_| "unsupported_death_firearm"),
            Self::Melee(item) => catalog
                .melee_for_damage(item)
                .map(|_| item)
                .map_err(|_| "unsupported_death_melee"),
            // Only the admitted, source-bound Hospital/APC/Escort branches
            // construct this variant, after validating the held grant. A bot's
            // grant is checked with its seat, in `death_participant`.
            Self::MountedPrimary(profile) => Ok(profile.item_id()),
        }
    }
}

fn weapon_source(global_equipment_index: u16) -> (u8, i32) {
    // Retail HandleMessageHit 0x7def44..0x7def64: Weapon(2), followed
    // by sign-extended SimInventoryItem::globalEqIdx (int16 at +0x90).
    // DEV DIE0x04e08492 places SimWeaponKit::m_inventory at +4;
    // DIE0x04e04d48 names its SimInventoryItem vector, and DIE0x04e047ca
    // names globalEqIdx. Retail uses that +4 base, 0xa0 stride and +0x90.
    // See evidence/retail-bullet-native-20261026.json for the retail hit block.
    // The retail Swipe branch rejoins at 0x7def1c before these stores. These
    // are independent of damage kind, source object and client userdata.
    (2, i32::from(global_equipment_index as i16))
}
fn head_flag(
    catalog: &retail_combat::RetailCombatCatalog,
    location: u8,
) -> Result<protocol::HeadRegionHit, &'static str> {
    let body = catalog
        .body_for_damage(location)
        .map_err(|_| "unsupported_death_body")?;
    Ok(if body.armor_area == 0 {
        protocol::HeadRegionHit::Head
    } else {
        protocol::HeadRegionHit::NonHead
    })
}

impl Plan {
    pub(super) fn victim_matches(
        &self,
        id: u16,
        generation: u32,
        reservation: Option<&str>,
    ) -> bool {
        self.victim.id == id
            && self.victim.generation == generation
            && self.victim.reservation.as_deref() == reservation
    }
    pub(super) fn audit(&self) -> Value {
        let (source_type, source_index) = weapon_source(self.item);
        json!({"attacker":self.attacker.id,"attacker_generation":self.attacker.generation,
            "attacker_reservation":self.attacker.reservation,"defender":self.victim.id,
            "defender_generation":self.victim.generation,"defender_reservation":self.victim.reservation,
            "world_id":self.victim.world,"participant_squads":[self.attacker.squad,self.victim.squad],
            "damage_source_type":source_type,"damage_source_index":source_index,"weapon_item":self.item,
            "hit_location":self.location,"head_region":self.wire[11]&0x80!=0,"victim_was_mounted":self.wire[11]&0x40!=0,
            "payload_hex":protocol::encode_hex(&self.wire)})
    }
}
impl<W: Write> Engine<W> {
    fn death_participant(&self, id: u16, world: u32) -> Option<Participant> {
        if let Some(bot) = self.bot_registry.bots.get(&id) {
            let runtime = bot.target.runtime?;
            if bot.health == 0 || matches!(runtime.phase, development_target::BotPhase::Dead) {
                return None;
            }
            let mount = match bot.seat.map(|held| held.seat) {
                None => None,
                Some(seat) => Some(match (self.gun_of_bot(id, runtime.generation), seat) {
                    (Some(GunMount::Hospital(index)), _) => ShooterMount::Hospital(index),
                    (Some(GunMount::Ground(_)), SeatIdentity::Ground(seat)) => {
                        ShooterMount::Ground(seat)
                    }
                    // Like a player in a seat with no gun of its own, below.
                    _ => return None,
                }),
            };
            return Some(Participant {
                id,
                generation: runtime.generation,
                reservation: None,
                world,
                squad: bot.target.squad.squad_index(),
                health: bot.health,
                mount,
            });
        }
        let human = self
            .active
            .iter()
            .chain(self.peers.values())
            .find(|a| a.reservation.player == id && a.reservation.world == world)?;
        if !human.ready_for_updates || !human.entered_game || human.initial_objects.is_none() {
            return None;
        }
        let CharacterLife::Alive {
            generation,
            health_quarter_points,
        } = human.life
        else {
            return None;
        };
        if health_quarter_points == 0 {
            return None;
        }
        let mount = if human.is_indexed_hospital_gunner() {
            Some(ShooterMount::Hospital(human.mounted_bunker?))
        } else if self.is_ground_gunner(human) {
            Some(ShooterMount::Ground(human.ground_seat?))
        } else if human.is_mounted() {
            return None;
        } else {
            None
        };
        Some(Participant {
            id,
            generation,
            reservation: Some(human.reservation.id.clone()),
            world,
            squad: human.squad_catalog.squad_index(),
            health: health_quarter_points,
            mount,
        })
    }

    pub(super) fn plan_weapon_death(
        &self,
        world: u32,
        attacker: u16,
        victim: u16,
        weapon: Weapon,
        location: u8,
        damage: replication::CharacterDamage,
    ) -> Result<Option<Plan>, &'static str> {
        if self.wire_profile.application_id() != 20231
            || damage.health_quarter_points != 0
            || attacker == victim
        {
            return Ok(None);
        }
        let Some(attacker) = self.death_participant(attacker, world) else {
            return Ok(None);
        };
        let Some(victim) = self.death_participant(victim, world) else {
            return Ok(None);
        };
        if victim.mount.is_some()
            || attacker.mount.is_some() != matches!(weapon, Weapon::MountedPrimary(_))
        {
            return Ok(None);
        }
        let catalog = self.item_catalog.retail_combat()?;
        let item = weapon.validate(catalog)?;
        let (damage_source_type, damage_source_index) = weapon_source(item);
        let wire = protocol::RetailDeathNotification {
            attacker: Some(attacker.id),
            defender: victim.id,
            damage_source_type,
            damage_source_index,
            head_region_hit: head_flag(catalog, location)?,
            // This Hit path admits only an on-foot victim, even for mounted fire.
            victim_was_mounted: protocol::VictimWasMounted::NoAssociatedVehicle,
        }
        .encode()?;
        Ok(Some(Plan {
            attacker,
            victim,
            wire,
            item,
            location,
        }))
    }

    /// Caller must record Plan::audit before invoking this method. Existing
    /// human/bot terminal guards are the authority for exactly-once publication.
    /// `downed` is a bot victim's planned downed state (see
    /// `plan_bot_damage`); a human victim's life is committed separately.
    pub(super) fn commit_weapon_death(
        &mut self,
        plan: Plan,
        damage: replication::CharacterDamage,
        downed: Option<incapacitation::Downed>,
        now: Duration,
    ) -> Result<(), &'static str> {
        if damage.health_quarter_points != 0
            || self
                .death_participant(plan.attacker.id, plan.attacker.world)
                .as_ref()
                != Some(&plan.attacker)
            || self
                .death_participant(plan.victim.id, plan.victim.world)
                .as_ref()
                != Some(&plan.victim)
        {
            return Err("stale_firearm_death");
        }
        if let Some(reservation) = &plan.victim.reservation {
            let victim = self
                .active
                .as_mut()
                .filter(|a| a.reservation.id == *reservation)
                .or_else(|| self.peers.get_mut(reservation))
                .ok_or("stale_firearm_death")?;
            victim.apply_peer_damage(plan.victim.generation, damage, now)?;
        } else {
            self.commit_planned_bot_damage(
                plan.victim.id,
                plan.victim.generation,
                damage,
                downed,
                now,
            )?;
        }
        self.publish_death(
            plan.victim.id,
            &plan.wire,
            damage.conditions & 2 != 0,
            |a| {
                a.ready_for_updates
                    && a.initial_objects.is_some()
                    && a.reservation.world == plan.victim.world
                    && [plan.attacker.squad, plan.victim.squad]
                        .contains(&a.squad_catalog.squad_index())
            },
        );
        Ok(())
    }
}

/// Source-qualified world damage notice. Health/life mutation belongs to the
/// consumer; this owns the pre-death recipients and literal application bytes.
pub(crate) struct CharacterEffectNotice {
    victim: u16,
    recipients: Vec<String>,
    wire: [u8; protocol::RetailDeathNotification::ENCODED_LEN],
}
impl CharacterEffectNotice {
    pub(crate) fn audit(&self) -> Value {
        json!({"recipients":self.recipients,"payload_hex":protocol::encode_hex(&self.wire)})
    }
    pub(crate) fn exclude_notified<W: Write>(&mut self, engine: &Engine<W>) {
        for actor in engine.active.iter().chain(engine.peers.values()) {
            if actor.notified_collapses.contains(&self.victim) {
                self.recipients.retain(|id| *id != actor.reservation.id);
            }
        }
    }
    pub(crate) fn commit<W: Write>(self, engine: &mut Engine<W>) {
        let downed = engine.v212.is_some()
            && (engine.bot_is_downed(self.victim)
                || engine.active.iter().chain(engine.peers.values()).any(|a| {
                    a.reservation.player == self.victim
                        && matches!(a.life, CharacterLife::Incapacitated { .. })
                }));
        engine.publish_death(self.victim, &self.wire, downed, |actor| {
            self.recipients.contains(&actor.reservation.id)
        });
    }
}
pub(crate) struct CharacterEffectNoticeRequest {
    pub world: u32,
    pub victim: u16,
    pub attacker: u32,
    pub source_type: u32,
    pub source_index: i32,
    pub location: u8,
    pub mounted: protocol::VictimWasMounted,
}
impl<W: Write> Engine<W> {
    // A new collapse replaces the recipient set even after revival in the
    // same life. Remember only successfully queued notices, independently
    // of when each squad member drains the reliable FIFO.
    fn publish_death(
        &mut self,
        victim: u16,
        wire: &[u8],
        downed: bool,
        recipient: impl Fn(&Active) -> bool,
    ) {
        for actor in self.active.iter_mut().chain(self.peers.values_mut()) {
            if self.v212.is_some() {
                actor.notified_collapses.remove(&victim);
            }
            if !recipient(actor) {
                continue;
            }
            if actor.pending_notifications.len() >= match_flow::MAX_PENDING_NOTIFICATIONS {
                actor.replication_backlogged = true;
            } else {
                if self.v212.is_some() && downed {
                    actor.notified_collapses.insert(victim);
                }
                actor
                    .pending_notifications
                    .push_back(match_flow::Publication::Application(wire.to_vec()));
            }
        }
    }

    /// Source0/index-1 belongs to the owned KillSelf path, not a weapon row.
    pub(super) fn plan_self_kill_death(
        &self,
        actor: &Active,
        damage: replication::CharacterDamage,
        mounted: protocol::VictimWasMounted,
    ) -> Result<Option<CharacterEffectNotice>, &'static str> {
        if actor.wire_profile.application_id() != 20231
            || !actor.ready_for_updates
            || !actor.entered_game
            || actor.initial_objects.is_none()
            || !actor.life.is_alive()
            || damage.health_quarter_points != 0
            || self.item_catalog.retail_combat().is_err()
        {
            return Ok(None);
        }
        let id = 0x0380_0000 | u32::from(actor.reservation.player);
        if damage.last_attacker != id
            || damage.last_source_object != u32::MAX
            || damage.last_location_and_type != 0x10
            || damage.last_user_data != 0
        {
            return Err("invalid_self_kill_death_attribution");
        }
        self.character_effect_notice(CharacterEffectNoticeRequest {
            world: actor.reservation.world,
            victim: actor.reservation.player,
            attacker: id,
            source_type: 0,
            source_index: -1,
            location: 0,
            mounted,
        })
        .map(Some)
    }

    /// A qualified self fall uses its own source metadata, not a weapon ID.
    /// Falling damage remains available without the optional combat body map.
    pub(super) fn plan_falling_death(
        &self,
        actor: &Active,
        damage: replication::CharacterDamage,
    ) -> Result<Option<CharacterEffectNotice>, &'static str> {
        if actor.wire_profile.application_id() != 20231
            || !actor.ready_for_updates
            || !actor.entered_game
            || actor.initial_objects.is_none()
            || actor.is_mounted()
            || !actor.life.is_alive()
            || damage.health_quarter_points != 0
            || self.item_catalog.retail_combat().is_err()
        {
            return Ok(None);
        }
        let id = 0x0380_0000 | u32::from(actor.reservation.player);
        if damage.last_attacker != id
            || damage.last_source_object != u32::MAX
            || damage.last_location_and_type != 0x50
            || damage.last_user_data != 0
        {
            return Err("invalid_falling_death_attribution");
        }
        self.character_effect_notice(CharacterEffectNoticeRequest {
            world: actor.reservation.world,
            victim: actor.reservation.player,
            attacker: id,
            source_type: 1,
            source_index: -1,
            location: 0,
            mounted: protocol::VictimWasMounted::NoAssociatedVehicle,
        })
        .map(Some)
    }

    /// Whoever left the world (`world_bounds`) died by its own hand, on foot.
    /// Without the retail body catalog the death has no notice.
    pub(crate) fn plan_out_of_bounds_death(
        &self,
        world: u32,
        victim: u16,
        source_type: u32,
    ) -> Result<Option<CharacterEffectNotice>, &'static str> {
        if self.wire_profile.application_id() != 20231 || self.item_catalog.retail_combat().is_err()
        {
            return Ok(None);
        }
        self.character_effect_notice(CharacterEffectNoticeRequest {
            world,
            victim,
            attacker: 0x0380_0000 | u32::from(victim),
            source_type,
            source_index: -1,
            location: 0,
            mounted: protocol::VictimWasMounted::NoAssociatedVehicle,
        })
        .map(Some)
    }

    /// 2.12 Death uses category 2 and the signed equipment index for the
    /// HUD weapon-category lookup. A frag is not a generic explosion.
    pub(super) fn plan_frag_death_notice(
        &self,
        world: u32,
        victim: u16,
        attacker: u32,
        item: u16,
        location: u8,
    ) -> Result<CharacterEffectNotice, &'static str> {
        let (source_type, source_index) = weapon_source(item);
        self.character_effect_notice(CharacterEffectNoticeRequest {
            world,
            victim,
            attacker,
            source_type: u32::from(source_type),
            source_index,
            location,
            mounted: protocol::VictimWasMounted::NoAssociatedVehicle,
        })
    }

    /// A queued projectile keeps the admitted launch equipment, even after an
    /// equipment change, death or respawn of the same owning allocation.
    pub(crate) fn plan_rocket_death_notice(
        &self,
        source: &hospital_rocket_runtime::LaunchSource,
        victim: u16,
        location: u8,
    ) -> Result<CharacterEffectNotice, &'static str> {
        if self.wire_profile.application_id() != 20231 {
            return Err("unsupported_rocket_death_profile");
        }
        let attacker = self.hospital_rocket_blast_attacker(source)?;
        // Retail 7dcad0/7dcae0 selects signed16 globalEqIdx; projectile+74
        // retains it, then 108b97c..108b9d8 supplies Weapon2/index to damage.
        self.character_effect_notice(CharacterEffectNoticeRequest {
            world: source.world,
            victim,
            attacker,
            source_type: 2,
            source_index: i32::from(source.item as i16),
            location,
            mounted: protocol::VictimWasMounted::NoAssociatedVehicle,
        })
    }

    /// A ground vehicle hit an on-foot character. Retail names its Vehicle
    /// source type and the vehicle's object ID as the source index, and
    /// credits the driver.
    pub(super) fn plan_vehicle_impact_death_notice(
        &self,
        world: u32,
        victim: u16,
        driver: u32,
        vehicle_object_id: u32,
        source_type: u8,
    ) -> Result<CharacterEffectNotice, &'static str> {
        if self.wire_profile.application_id() != 20231 || source_type != 3 {
            return Err("unsupported_vehicle_impact_death_source");
        }
        self.character_effect_notice(CharacterEffectNoticeRequest {
            world,
            victim,
            attacker: driver,
            source_type: u32::from(source_type),
            source_index: vehicle_object_id as i32,
            location: 0,
            mounted: protocol::VictimWasMounted::NoAssociatedVehicle,
        })
    }

    pub(crate) fn plan_character_effect_notice(
        &self,
        request: CharacterEffectNoticeRequest,
    ) -> Result<CharacterEffectNotice, &'static str> {
        let supported = match (request.source_type, request.source_index) {
            (4, 1 | 2 | 6 | 7) => self.v212.is_some(),
            (4, 8) => {
                self.v212.is_some()
                    && request.mounted == protocol::VictimWasMounted::AssociatedVehicle
            }
            (4, -1) => self.v212.is_none(),
            (5 | 6 | 7 | 9 | 10, -1) => true,
            _ => false,
        };
        if self.wire_profile.application_id() != 20231 || !supported {
            return Err("unsupported_character_effect_death_source");
        }
        self.character_effect_notice(request)
    }

    fn character_effect_notice(
        &self,
        request: CharacterEffectNoticeRequest,
    ) -> Result<CharacterEffectNotice, &'static str> {
        let CharacterEffectNoticeRequest {
            world,
            victim,
            attacker,
            source_type,
            source_index,
            location,
            mounted,
        } = request;
        let squad_for = |id: u32| {
            self.active
                .iter()
                .chain(self.peers.values())
                .find(|a| {
                    a.reservation.world == world
                        && (0x0380_0000 | u32::from(a.reservation.player)) == id
                })
                .map(|a| a.squad_catalog.squad_index())
                .or_else(|| {
                    (id & 0xffff_0000 == 0x0380_0000)
                        .then(|| {
                            self.bot_registry
                                .bots
                                .get(&(id as u16))
                                .map(|b| b.target.squad.squad_index())
                        })
                        .flatten()
                })
        };
        let victim_squad = squad_for(0x0380_0000 | u32::from(victim))
            .ok_or("character_effect_death_victim_missing")?;
        let attacker_squad = squad_for(attacker);
        let wire = protocol::RetailDeathNotification {
            attacker: attacker_squad.map(|_| attacker as u16),
            defender: victim,
            damage_source_type: source_type as u8,
            damage_source_index: source_index,
            head_region_hit: head_flag(self.item_catalog.retail_combat()?, location)?,
            victim_was_mounted: mounted,
        }
        .encode()?;
        let recipients = self
            .active
            .iter()
            .chain(self.peers.values())
            .filter(|a| {
                a.reservation.world == world
                    && a.ready_for_updates
                    && a.initial_objects.is_some()
                    && (a.squad_catalog.squad_index() == victim_squad
                        || Some(a.squad_catalog.squad_index()) == attacker_squad)
            })
            .map(|a| a.reservation.id.clone())
            .collect();
        Ok(CharacterEffectNotice {
            victim,
            recipients,
            wire,
        })
    }
}

#[cfg(test)]
pub(crate) fn deaths(actor: &Active) -> Vec<&[u8]> {
    actor
        .pending_notifications
        .iter()
        .filter_map(|p| match p {
            match_flow::Publication::Application(wire) if wire.starts_with(&[1, 255]) => {
                Some(wire.as_slice())
            }
            _ => None,
        })
        .collect()
}

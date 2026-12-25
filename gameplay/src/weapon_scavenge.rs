//! Taking a dead character's primary weapon: the client is told which deaths
//! are final, so it can offer the pick-up, and its requests are recorded and,
//! with `swap`, granted (`weapon_swap`). Off unless
//! `MAG_GAMEPLAY_WEAPON_SCAVENGE` says otherwise; see docs/incapacitation.md.
use super::*;

/// The worker's setting, read once at startup.
pub const ENV: &str = "MAG_GAMEPLAY_WEAPON_SCAVENGE";
const INVALID: &str = "invalid_weapon_scavenge";

/// How much of weapon scavenging the worker's retail worlds have ([`ENV`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WeaponScavenge {
    /// Unset, empty or `0`: none. Death states and the request's handling are
    /// as before the feature.
    #[default]
    Off,
    /// `prompt`: other clients learn when a character is finally dead, which
    /// makes them offer its weapon, and each request is recorded.
    Prompt,
    /// `swap`: as `prompt`, and a request exchanges the two weapons.
    Swap,
}
impl WeaponScavenge {
    pub fn from_env() -> Result<Self, &'static str> {
        match std::env::var(ENV) {
            Ok(value) => Self::parse(Some(&value)),
            Err(std::env::VarError::NotPresent) => Ok(Self::Off),
            Err(std::env::VarError::NotUnicode(_)) => Err(INVALID),
        }
    }
    pub fn parse(value: Option<&str>) -> Result<Self, &'static str> {
        match value.unwrap_or("").trim() {
            "" | "0" => Ok(Self::Off),
            "prompt" => Ok(Self::Prompt),
            "swap" => Ok(Self::Swap),
            _ => Err(INVALID),
        }
    }
    /// The setting as it counts in a world of `application_id`: the message and
    /// field numbers are known for retail only.
    pub(crate) fn for_application(self, application_id: u32) -> Self {
        if application_id == 20231 {
            self
        } else {
            Self::Off
        }
    }
    pub fn describe(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Prompt => "prompt",
            Self::Swap => "swap",
        }
    }
}

/// What differs between client builds.
pub struct ClientBuild {
    /// The request for a dead character's weapon: one u16, the Character index
    /// of the corpse.
    pub request_message: u16,
    /// The least time between two exchanges of one player: a little less than
    /// the client itself waits before it offers a weapon again.
    pub(crate) minimum_wait: Duration,
}
/// Retail v1.0, whose client offers a weapon again after 1 s.
pub const V1: ClientBuild = ClientBuild {
    request_message: 0x021e,
    minimum_wait: Duration::from_millis(800),
};
/// The least time between two records of one player's requests.
const RECORD_INTERVAL: Duration = Duration::from_millis(500);

/// The death stage (first user-data byte of state 7) of a character that can
/// no longer be revived. Downed characters keep stage 0 from the server.
const FINAL_DEATH_STAGE: u8 = 3;

/// 0 HP without the downed condition: past reviving.
pub(crate) fn finally_dead(damage: &replication::CharacterDamage) -> bool {
    damage.health_quarter_points == 0 && damage.conditions & 2 == 0
}

/// The death state (7) the server sends. `mark` is
/// [`Engine::marks_final_deaths`], false for a character's own client.
pub(crate) fn death_state(mark: bool, finally_dead: bool) -> replication::CharacterState {
    let stage = if mark && finally_dead {
        FINAL_DEATH_STAGE
    } else {
        0
    };
    replication::CharacterState {
        state: 7,
        stance: 0,
        user_data: [stage, 0, 0],
    }
}

/// One Character update as each client gets it. A player's own client keeps
/// the unmarked death: what a server-sent final stage does there is unknown.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CharacterPackets {
    character: u16,
    own: Vec<u8>,
    /// Set only when the other clients get something else.
    others: Option<Vec<u8>>,
    /// The death of a player in a seat, which it leaves. A seated player is
    /// never downed.
    frees_seat: bool,
}
impl CharacterPackets {
    /// What `player`'s client gets.
    pub(crate) fn for_player(&self, player: u16) -> &Vec<u8> {
        match &self.others {
            Some(others) if player != self.character => others,
            _ => &self.own,
        }
    }
    /// What everybody but the character's own client gets.
    pub(crate) fn shared(&self) -> &Vec<u8> {
        self.others.as_ref().unwrap_or(&self.own)
    }
    pub(crate) fn is_split(&self) -> bool {
        self.others.is_some()
    }
    /// `packet` as `player` gets it: this update in that player's form, any
    /// other packet unchanged.
    pub(crate) fn view(&self, packet: &Vec<u8>, player: u16) -> Vec<u8> {
        if *packet == self.own || self.others.as_ref() == Some(packet) {
            self.for_player(player).clone()
        } else {
            packet.clone()
        }
    }
}

/// When a player's requests were last recorded, and how many were not since.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RequestLog {
    recorded: Option<Duration>,
    dropped: u32,
}
impl RequestLog {
    /// `Some(dropped since the last record)` when this request is recorded.
    fn admit(&mut self, now: Duration) -> Option<u32> {
        if self
            .recorded
            .is_some_and(|last| now.saturating_sub(last) < RECORD_INTERVAL)
        {
            self.dropped = self.dropped.saturating_add(1);
            return None;
        }
        self.recorded = Some(now);
        Some(std::mem::take(&mut self.dropped))
    }
}

/// What the server keeps about one player's weapon exchanges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PlayerState {
    log: RequestLog,
    pub(crate) last_swap: Option<Duration>,
    /// This character's weapon was exchanged at some time, by the player or
    /// from its body, so reports may still name an inventory it replaced.
    pub(crate) exchanged: bool,
}

/// What a request's record says about one character.
pub(crate) struct Party {
    kind: &'static str,
    pub(crate) state: &'static str,
    pub(crate) team: u8,
    pub(crate) position: Option<[f64; 3]>,
    primary_item: Option<u16>,
    dead_for_ms: Option<u64>,
}

/// The item in the kit's primary weapon slot.
fn primary_item(kit: &replication::CharacterLoadout) -> Option<u16> {
    kit.current_inventory()?
        .slots
        .get(usize::from(kit.primary.gear_slot))
        .copied()
        .flatten()
}

fn human(actor: &Active) -> Party {
    Party {
        kind: "human",
        state: match actor.life {
            CharacterLife::AwaitingFirstSpawn => "not_spawned",
            CharacterLife::Alive { .. } => "alive",
            CharacterLife::Incapacitated { .. } => "downed",
            CharacterLife::AwaitingRespawn { .. } => "dead",
        },
        team: actor.team(),
        position: actor
            .tracking
            .sample
            .map(|s| [s.position.x, s.position.y, s.position.z].map(f64::from)),
        primary_item: actor.equipped_loadout().as_ref().and_then(primary_item),
        // The server keeps no time of death for humans.
        dead_for_ms: None,
    }
}

fn bot(bot: &bot_registry::WorldBot, now: Duration) -> Party {
    let runtime = bot.target.runtime;
    let state = if bot.health > 0 {
        "alive"
    } else if bot.downed.is_some() {
        "downed"
    } else {
        "dead"
    };
    Party {
        kind: "bot",
        state,
        team: bot.target.squad.team(),
        position: runtime.map(|r| r.physical_position()),
        primary_item: primary_item(&bot.target.loadout),
        dead_for_ms: runtime
            .filter(|_| state == "dead")
            .map(|r| now.saturating_sub(r.since).as_millis() as u64),
    }
}

impl<W: Write> Engine<W> {
    pub(crate) fn reservation_actor(&self, reservation_id: &str) -> Option<&Active> {
        self.active
            .as_ref()
            .filter(|actor| actor.reservation.id == reservation_id)
            .or_else(|| self.peers.get(reservation_id))
    }
    fn weapon_scavenge(&self) -> WeaponScavenge {
        self.weapon_scavenge
            .for_application(self.wire_profile.application_id())
    }
    /// Whether this world tells clients which deaths are final.
    pub(crate) fn marks_final_deaths(&self) -> bool {
        self.weapon_scavenge() != WeaponScavenge::Off
    }
    /// Whether a client message of this number is a request here.
    pub(crate) fn is_weapon_scavenge_message(&self, message_type: u16) -> bool {
        message_type == V1.request_message && self.marks_final_deaths()
    }
    /// The Character index whose weapon this event asks for. A request of
    /// another size is left to the events, which call it malformed.
    pub(crate) fn weapon_scavenge_corpse(&self, request: &Request) -> Option<u16> {
        let Request::Event {
            payload_hex,
            direction: Direction::ClientToServer,
            rt_type: 0x3d,
            plugin_id: Some(1),
            ..
        } = request
        else {
            return None;
        };
        // Two bytes of message number and two of Character index.
        if payload_hex.len() != 8 || !self.marks_final_deaths() {
            return None;
        }
        let bytes = u32::from_str_radix(payload_hex, 16).ok()?;
        self.is_weapon_scavenge_message((bytes >> 16) as u16)
            .then_some(bytes as u16)
    }

    /// Encode a Character update for its own client and, when it leaves a
    /// human finally dead in a world that says so, for the others.
    pub(crate) fn character_packets(
        &self,
        update: replication::CharacterDamageUpdate,
    ) -> Result<CharacterPackets, &'static str> {
        let others = (self.marks_final_deaths()
            && finally_dead(&update.damage)
            && self
                .actor_for_character(0x0380_0000 | u32::from(update.object_index))
                .is_some())
        .then(|| {
            replication::CharacterDamageUpdate {
                forced_state: Some(death_state(true, true)),
                ..update
            }
            .encode_with_profile(self.wire_profile)
        })
        .transpose()?;
        let frees_seat = update.forced_state.is_some_and(|state| state.state == 7)
            && self
                .actor_for_character(0x0380_0000 | u32::from(update.object_index))
                .is_some_and(Active::is_mounted);
        Ok(CharacterPackets {
            character: update.object_index,
            frees_seat,
            own: update.encode_with_profile(self.wire_profile)?,
            others,
        })
    }

    /// [`Engine::broadcast_bot_packet`] with each client's own form.
    ///
    /// A client on its deploy screen gets one that frees a seat too. The next
    /// one's change into that seat waits in its queue, so without this it would
    /// be back to two people in one seat. It is never sent again, and so counts
    /// toward the separate bound for such state (`Active::queue_state_shared`),
    /// not toward the ordinary one.
    pub(crate) fn broadcast_character_packets(&mut self, packets: CharacterPackets) {
        for recipient in self
            .peers
            .values_mut()
            .chain(self.active.iter_mut())
            .filter(|a| a.initial_objects.is_some())
        {
            let packet = packets.for_player(recipient.reservation.player);
            if recipient.ready_for_updates {
                recipient.queue_shared(packet.clone());
            } else if packets.frees_seat {
                recipient.queue_state_shared(packet.clone());
            }
        }
    }

    /// Handle one request for the weapon of Character `corpse`: exchange the
    /// weapons if this world does that and nothing speaks against it, else
    /// record the request. It gets no reply either way. False when no admitted
    /// player sent it.
    pub(crate) fn request_weapon_scavenge(
        &mut self,
        reservation_id: &str,
        world: u32,
        player: u16,
        corpse: u16,
        now: Duration,
        wall: u64,
    ) -> Result<bool, &'static str> {
        let Some(actor) = self
            .reservation_actor(reservation_id)
            .filter(|a| a.reservation.player == player && a.reservation.world == world)
        else {
            return Ok(false);
        };
        let seated = actor.is_mounted();
        let looter = human(actor);
        let target = self
            .actor_for_character(0x0380_0000 | u32::from(corpse))
            .map(human)
            .or_else(|| self.bot_registry.bots.get(&corpse).map(|b| bot(b, now)));
        let offset = target
            .as_ref()
            .and_then(|t| Some((looter.position?, t.position?)))
            .map(|(from, to)| [0, 1, 2].map(|i| to[i] - from[i]));
        let distance = offset.map(|d| d.iter().map(|v| v * v).sum::<f64>().sqrt());
        let refusal = if self.exchanges_weapons() {
            match self.plan_weapon_swap(actor, &looter, corpse, target.as_ref(), now) {
                Ok(swap) => {
                    let packets = self.weapon_swap_packets(&swap, player, corpse, now)?;
                    let mut record = json!({"op":"weapon_scavenged",
                        "timestamp_ms":now.as_millis() as u64,
                        "reservation_id":reservation_id,"player_id":player,
                        "corpse_index":corpse,"corpse_kind":target.map(|t| t.kind),
                        "distance_m":distance,"height_difference_m":offset.map(|d| d[1])});
                    swap.audit(&mut record);
                    self.record(record, wall)?;
                    self.commit_weapon_swap(swap, packets, player, corpse, now);
                    return Ok(true);
                }
                Err(refusal) => Some(refusal),
            }
        } else {
            None
        };
        let Some(dropped) = self
            .active
            .iter_mut()
            .chain(self.peers.values_mut())
            .find(|actor| actor.reservation.id == reservation_id)
            .and_then(|actor| actor.weapon_scavenge.log.admit(now))
        else {
            return Ok(true);
        };
        let mut record = json!({"op":"weapon_scavenge_requested",
            "timestamp_ms":now.as_millis() as u64,
            "reservation_id":reservation_id,"player_id":player,
            "looter":{"state":looter.state,"seated":seated,"team":looter.team,
                "primary_item":looter.primary_item},
            "corpse_index":corpse,
            "corpse":target.as_ref().map(|t| json!({"kind":t.kind,"state":t.state,
                "same_team":t.team == looter.team,"dead_for_ms":t.dead_for_ms,
                "primary_item":t.primary_item})),
            "distance_m":distance,
            "height_difference_m":offset.map(|d| d[1]),
            "dropped_since_last_record":dropped});
        if let Some(refusal) = refusal {
            record["refused"] = json!(refusal.reason);
            if let Some(code) = refusal.weapon_rules {
                record["weapon_rules"] = json!(code);
            }
        }
        self.record(record, wall)?;
        Ok(true)
    }

    /// Whether a request in this world exchanges the two weapons.
    fn exchanges_weapons(&self) -> bool {
        self.weapon_scavenge() == WeaponScavenge::Swap
    }
}

#[cfg(test)]
#[path = "weapon_scavenge_tests.rs"]
pub(crate) mod tests;

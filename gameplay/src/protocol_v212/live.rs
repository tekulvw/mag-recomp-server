//! The live MAG 2.12 (protocol 1793) dialect: a boundary transcoder between a
//! 1793 client and the engine, which keeps speaking v1.0 retail (1740)
//! internally.
//!
//! Every client message is rewritten to its v1.0 form before the engine
//! decodes or records it, and every message the engine sends is rewritten to
//! its 2.12 form after the engine produced it. The engine's v1.0 behaviour is
//! therefore unchanged, and a v1.0 world never reaches this module.
//!
//! The dialect exists only with an [`OptIn`] (`MAG_GAMEPLAY_PROTOCOL_1793=1`)
//! and only for a world whose `configure_match` names protocol 1793.
//!
//! - **Inbound** ([`Dialect::inbound`]): IDs are renumbered from the 2.12 table.
//!   Packed handles in bodies (Hit, Repair, Mount/Dismount, `03EA`,
//!   TaggedObject, Resupply, Heal, Resuscitate, FireGrenade, rocket lock,
//!   command ability) move back to v1.0 numbering, including the entity
//!   families past the replication types that 2.12 renumbered (spawn point
//!   39 → 35, supply provider 45 → 42). The claim is rewritten to
//!   the v1.0 shape with a zero local IP, so the console OpenPSID and the voice
//!   flag are dropped before anything can decode or log them. Repair's two
//!   2.12 vectors are dropped. ObjectUpdate and CorrectionAck are transcoded.
//! - **Outbound** ([`Dialect::outbound`]): GameInfo `0005` becomes GameInfo
//!   `020C` followed by the new ClientReservationResponse `0005`.
//!   ScoreChange and EndOfGame widen their team to 2 bits; CharacterStats gets
//!   its trailing bit (0); `03EA` handles move; ObjectUpdate and CorrectionAck
//!   are transcoded ([`super::live_objects`]). A message with no 2.12 form is
//!   dropped and noted, never sent with its v1.0 number.
//! - **Three teams** ([`Dialect::with_team_count`], Escalation only): the
//!   engine writes the team-bearing members in their 2.12 width and shape,
//!   which are copied instead of widened, and its GameInfo carries team 2 in
//!   a trailer (`docs/three-team-design.md`).
use super::live_objects::{self, BitIn, BitOut};
use super::{Message, OptIn, Sender, first_match, v1_message, v212_message};
use crate::weapon_scavenge::WeaponScavenge;

/// Iterated (signed char, u16) entries at the end of a 2.12 Squad.
pub const SQUAD_ENTRIES_ENV: &str = "MAG_GAMEPLAY_V212_SQUAD_ENTRIES";
/// Bisecting aid: the object types ObjectUpdates may carry, as names or 2.12
/// numbers separated by `,` or `+` (for example `character,gamestate`).
/// Unset sends every supported type.
pub const SNAPSHOT_TYPES_ENV: &str = "MAG_GAMEPLAY_V212_SNAPSHOT_TYPES";
/// `v1=v212` index pairs for squads whose 2.12 level registers other indices.
pub const SQUAD_INDEX_MAP_ENV: &str = "MAG_GAMEPLAY_V212_SQUAD_INDEX_MAP";
/// `v1=v212` index pairs for objectives: a 2.12 objective's index is the
/// authored ID of its level entity.
pub const OBJECTIVE_INDEX_MAP_ENV: &str = "MAG_GAMEPLAY_V212_OBJECTIVE_INDEX_MAP";
/// When a 1793 client's gameplay messages go out: `gamestate-then-enter`
/// (default), `delay-all` or `off` (see [`super::hold`]).
pub const SNAPSHOT_HOLD_ENV: &str = "MAG_GAMEPLAY_V212_SNAPSHOT_HOLD";
/// The hold's delay in milliseconds (default 1500).
pub const SNAPSHOT_DELAY_ENV: &str = "MAG_GAMEPLAY_V212_SNAPSHOT_DELAY_MS";
/// A u8 (decimal or `0x..`) sent as the GameState flags byte (index 11) in
/// the hold's GameState update.
pub const GAMESTATE_FLAGS_ENV: &str = "MAG_GAMEPLAY_V212_GAMESTATE_FLAGS";
/// Bisecting aid: `type:field,...;type:...` (2.12 field indices) that outbound
/// updates may set; others go out unchanged.
pub const FIELDS_ENV: &str = "MAG_GAMEPLAY_V212_FIELDS";
/// `v1=v212` objective state renumbering (u8), in case 2.12 renumbered them.
pub const OBJECTIVE_STATES_ENV: &str = "MAG_GAMEPLAY_V212_OBJECTIVE_STATES";
/// Object types (names or 2.12 numbers) whose updates wait until the client
/// sends EnterGame, whatever the snapshot hold does.
pub const DEFER_TYPES_ENV: &str = "MAG_GAMEPLAY_V212_DEFER_TYPES";
/// Test aid: the deferred types ([`DEFER_TYPES_ENV`]) wait this many ms
/// after EnterGame instead of going out at once (0-120000; unset 0). With
/// `ground`, the GroundVehicle creates arrive once the client's vehicle packs
/// are resident.
pub const DEFER_DELAY_ENV: &str = "MAG_GAMEPLAY_V212_DEFER_DELAY_MS";
/// GameInfo is followed by ClockEndGameTime (`020E`) at the match start plus
/// this many seconds. Escalation and Interdiction, whose rounds end on a
/// clock, send their rules' clock instead (`round_clock`). Default 1200; 0
/// sends none in any mode.
pub const ROUND_SECONDS_ENV: &str = "MAG_GAMEPLAY_V212_ROUND_SECONDS";
/// 2.12 ClockEndGameTime: one u32, the round's end on the server clock (ms).
pub const CLOCK_END_GAME_TIME: u16 = 0x020e;
/// The ClockEndGameTime message for a round that ends at `end_ms`.
pub fn clock_end_game_time(end_ms: u32) -> Vec<u8> {
    let mut message = CLOCK_END_GAME_TIME.to_be_bytes().to_vec();
    message.extend(end_ms.to_be_bytes());
    message
}
/// `<owner>,<controller>`: overrides the two team indices 2.12 appends to
/// every objective's StateActor (by default the catalog's owning team and
/// the team controlling it now). Each is a number or `attacker` (team 0) /
/// `defender` (team 1).
pub const STATEACTOR_EXTRA_ENV: &str = "MAG_GAMEPLAY_V212_STATEACTOR_EXTRA";
/// Bisecting aid: 2.12 message IDs (hex, `,`-separated) never sent.
pub const DROP_MESSAGES_ENV: &str = "MAG_GAMEPLAY_V212_DROP_MESSAGES";
/// Diagnostic: `1` records every transcoded outbound ObjectUpdate's bytes.
pub const HEXDUMP_ENV: &str = "MAG_GAMEPLAY_V212_HEXDUMP";
/// Test aid: `1` follows every outbound ObjectUpdate that seats a character
/// with a MountSeat (`0228`: vehicle handle, seat, character handle). The
/// engine never sends MountSeat; this tests whether the 2.12 client needs it.
pub const SEAT_MOUNT_MESSAGES_ENV: &str = "MAG_GAMEPLAY_V212_SEAT_MOUNT_MESSAGES";
/// How a 2.12 turret wreck is sent: `operational` (default),
/// `operational-destroyedbit`, `operational-turret-inactive`,
/// `operational-turret-f8:<n>`, `destroyed` or `destroyed-nobit`.
pub const TURRET_WRECK_WIRE_ENV: &str = "MAG_GAMEPLAY_V212_TURRET_WRECK_WIRE";
/// Test aid: `<v1.0 objective index>:f<field>=<value>,...` fixes objective
/// fields 0, 5, 6, 7 or 9 on every outbound update carrying the objective.
pub const OBJECTIVE_FIELD_OVERRIDE_ENV: &str = "MAG_GAMEPLAY_V212_OBJECTIVE_FIELD_OVERRIDE";
/// `0`: a hospital emptied by damage is destroyed as in v1.0 instead of only
/// losing its turret (see [`LiveConfig::hospital_turret_wreck`]).
pub const HOSPITAL_TURRET_WRECK_ENV: &str = "MAG_GAMEPLAY_V212_HOSPITAL_TURRET_WRECK";
/// `0`: no GameState vehicle-wave deadlines (see
/// [`LiveConfig::vehicle_wave_deadlines`]). Unset or `1` publishes them.
pub const VEHICLE_WAVE_DEADLINES_ENV: &str = "MAG_GAMEPLAY_V212_VEHICLE_WAVE_DEADLINES";
/// `<ms>` (0-60000; unset 0, off): a bot-led squad's next automatic order
/// waits this long after the objective its order names closes (completed or
/// destroyed). The 2.12 client drops an objective's completion banner, XP
/// toast and marker change when the squad's order changes in the same update.
pub const ORDER_HOLD_ENV: &str = "MAG_GAMEPLAY_V212_ORDER_HOLD_MS";
/// A finite scale in 0..=1 for damage a character takes from a teammate in a
/// 2.12 world that has no character-damage rules file. Unset or empty keeps
/// the mode's authored default (0.5 in Escalation and Interdiction, 1
/// elsewhere). A rules file's `friendly_fire_multiplier` still wins (see
/// [`LiveConfig::team_damage_scale`]).
pub const TEAM_DAMAGE_SCALE_ENV: &str = "MAG_GAMEPLAY_V212_TEAM_DAMAGE_SCALE";
/// The vehicle and turret crews bots form, `,`-separated: `turrets` (bots man
/// bunker turrets), `escorts` (bots crew the Escorts their side captures, drive
/// them to their delivery and move parked APCs out of their way) and `apcs`
/// (in Interdiction and Domination, bots drive the APC of their squad to where
/// it fights). A crew fires its own vehicle's gun, and the last two need
/// `--vehicle-collision-rules`. Unset or empty: none. `rockets` is planned but
/// not built, so it refuses startup, as unknown names do (see [`BotCrews`]).
pub const BOT_CREWS_ENV: &str = "MAG_GAMEPLAY_V212_BOT_CREWS";
/// `0`: no gunner starts the match at its bunker (see
/// [`LiveConfig::bot_crew_starts`]). Unset or `1`: one for each gun does.
pub const BOT_CREW_STARTS_ENV: &str = "MAG_GAMEPLAY_V212_BOT_CREW_STARTS";
/// `0`: no squad of bots starts the match at its APC (see
/// [`LiveConfig::bot_apc_starts`]). Unset or `1`: those that can ride do.
pub const BOT_APC_STARTS_ENV: &str = "MAG_GAMEPLAY_V212_BOT_APC_STARTS";
/// The follow interval, in ms: how long the 2.12 client of a player aboard a
/// ground vehicle takes to follow each position the server sends (see
/// [`super::follow`]). Sent only with bot crews for `escorts` or `apcs`. Unset
/// or empty: 150. `0`: none is sent, and the client keeps its own default. Any
/// other whole number up to 65535 is used.
pub const VEHICLE_FOLLOW_ENV: &str = "MAG_GAMEPLAY_V212_VEHICLE_FOLLOW_MS";
const DEFAULT_VEHICLE_FOLLOW_MS: u16 = 150;
/// How long, in ms, a player aboard waits for the wheel of a vehicle that a bot
/// drives at 1 m/s or faster (see `bot_vehicles_wheel_pause.rs`). Unset or
/// empty: 100. `0`: no wait. At most 500.
pub const WHEEL_PAUSE_ENV: &str = "MAG_GAMEPLAY_WHEEL_PAUSE_MS";
const DEFAULT_WHEEL_PAUSE_MS: u16 = 100;
const MAXIMUM_WHEEL_PAUSE_MS: u16 = 500;
/// `0`: nobody dies for leaving the world (see [`LiveConfig::kill_box`]).
/// Unset or `1`: a character below -300 m or outside the 2048 m world square
/// dies.
pub const KILL_BOX_ENV: &str = "MAG_GAMEPLAY_V212_KILL_BOX";
/// Taking a dead character's weapon: unset, empty or `0` off, `prompt` lets the
/// client offer it and records its requests, `swap` also exchanges the weapons
/// (see [`WeaponScavenge`]).
pub const WEAPON_SCAVENGE_ENV: &str = "MAG_GAMEPLAY_V212_WEAPON_SCAVENGE";
/// Who dies for crossing its own team's map border (see [`MapBorderRule`]).
pub const MAP_BORDER_ENV: &str = "MAG_GAMEPLAY_V212_MAP_BORDER";
/// Test aid: Acquisition timed captures take this many seconds (the base
/// before the capture modifier) instead of the objective's authored time.
pub const DEV_ACQ_CAPTURE_SECONDS_ENV: &str = "MAG_GAMEPLAY_V212_DEV_ACQ_CAPTURE_SECONDS";
/// Test aid: this many seconds after a capture completes (and its Escort is
/// operational), the server delivers the Escort to its Arrival, with or
/// without a driver.
pub const DEV_ACQ_AUTO_DELIVER_ENV: &str = "MAG_GAMEPLAY_V212_DEV_ACQ_AUTO_DELIVER";
/// Test aid: `<spawn point token>` or `<token>@<dx>,<dy>,<dz>` (metres): a
/// human life that would start on foot starts at that point's authored
/// position plus the offset instead.
pub const DEV_SPAWN_POINT_ENV: &str = "MAG_GAMEPLAY_V212_DEV_SPAWN_POINT";
/// Test aid: `<team>:<objective index>[,...]` (team slot 0-2, the capture
/// point's objective pool index): in an Escalation world those of A, B and C
/// start each round, and come back after each D reset, held by that team
/// (Completed, owned and controlled by it), and the rules re-check the holds
/// so its bleed (or escalation) applies.
pub const DEV_ESC_PREHOLD_ENV: &str = "MAG_GAMEPLAY_V212_DEV_ESC_PREHOLD";
/// Test aid: `<squad index>[,...]` (0-47, in order of preference): a joining
/// human goes to the first listed squad that is on a team its faction may join
/// and has room; with none, the ordinary allocation applies.
pub const DEV_SQUAD_ENV: &str = "MAG_GAMEPLAY_V212_DEV_SQUAD";
/// Test aid: `1` sends every hospital (bunker) occupant who leaves to their
/// squad's on-foot alternate insertion, the exit search's last step, so a test
/// world can show that move on a real client. Unset or `0`: off.
pub const DEV_FORCE_BUNKER_EXIT_FALLBACK_ENV: &str =
    "MAG_GAMEPLAY_V212_DEV_FORCE_BUNKER_EXIT_FALLBACK";
/// `1` (default) or `7`: the StateActor state an Escalation capture point
/// held after a capture goes out in (see [`EscHeldState`]).
pub const ESC_HELD_STATE_ENV: &str = "MAG_GAMEPLAY_V212_ESC_HELD_STATE";
const ALL_TYPES: u32 = (1 << live_objects::V212_TYPE_BITS) - 1;

/// The 2.12 game type of an internal one. 2.12 renumbered its modes
/// (GameType64, GameType_96_Sabotage, GameType128, GameTypeInterdiction,
/// GameType256, GameTypeFactionExercise, GameTypeTraining): Sabotage stays 0,
/// Acquisition moves from 1 to 2, Domination from 2 to 4 and Suppression from
/// 3 to 5. Escalation (internal 4, [`crate::teams::ESCALATION_GAME_TYPE`]; v1.0
/// has no such mode) is 2.12 GameType_96_Sabotage, 1. Interdiction (internal
/// 5) maps to native GameTypeInterdiction, 3. Any other value has no 2.12
/// mode and is refused: passing it through would name another mode
/// (internal 4 sent as it is would be 2.12 Domination).
pub fn game_type_to_v212(internal: i8) -> Option<i8> {
    match internal {
        0 => Some(0),
        1 => Some(2),
        2 => Some(4),
        3 => Some(5),
        crate::teams::ESCALATION_GAME_TYPE => Some(1),
        crate::teams::INTERDICTION_GAME_TYPE => Some(3),
        _ => None,
    }
}

/// Per-recipient translation between the engine's ObjectUpdate sequence
/// space and the 2.12 client's. They are equal until an update is split
/// ([`Dialect::outbound`] returns several 0x0008 parts for one engine update):
/// its parts take consecutive 2.12 sequences and every later update moves up
/// by the extra parts. The client's NAKs and CorrectionAck items name 2.12
/// sequences and are mapped back. Bounded: splits older than the retained
/// window map as the oldest retained offset.
#[derive(Clone, Debug, Default)]
pub struct SequenceMap {
    /// (engine sequence, its first 2.12 sequence, part count), ascending.
    splits: std::collections::VecDeque<(u32, u32, u32)>,
    /// Extra 2.12 sequences before the oldest retained split.
    base_offset: u32,
}
const SEQUENCE_SPLITS_KEPT: usize = 1024;
impl SequenceMap {
    /// Whether no update was ever split (the mapping is the identity).
    pub fn is_identity(&self) -> bool {
        self.splits.is_empty() && self.base_offset == 0
    }
    /// Extra 2.12 sequences used by splits of engine updates before `v1`.
    fn offset_before(&self, v1: u32) -> u32 {
        self.splits
            .iter()
            .take_while(|(seq, _, _)| *seq < v1)
            .fold(self.base_offset, |o, (_, _, parts)| {
                o.wrapping_add(parts - 1)
            })
    }
    /// The first 2.12 sequence of engine update `v1` sent as `parts` updates;
    /// a first split of `v1` is recorded. A resent update keeps its numbers.
    pub fn outbound(&mut self, v1: u32, parts: u32) -> u32 {
        if let Some((_, first, _)) = self.splits.iter().find(|(seq, _, _)| *seq == v1) {
            return *first;
        }
        let first = v1.wrapping_add(self.offset_before(v1));
        if parts > 1 && self.splits.back().is_none_or(|(seq, _, _)| *seq < v1) {
            self.splits.push_back((v1, first, parts));
            if self.splits.len() > SEQUENCE_SPLITS_KEPT
                && let Some((_, _, parts)) = self.splits.pop_front()
            {
                self.base_offset = self.base_offset.wrapping_add(parts - 1);
            }
        }
        first
    }
    /// The engine sequence a 2.12 sequence stands for (a split's part names
    /// its engine update).
    pub fn inbound(&self, v212: u32) -> u32 {
        let mut offset = self.base_offset;
        for &(seq, first, parts) in &self.splits {
            if v212 < first {
                break;
            }
            if v212 < first.wrapping_add(parts) {
                return seq;
            }
            offset = offset.wrapping_add(parts - 1);
        }
        v212.wrapping_sub(offset)
    }
}

/// Rewrites the sequence (bytes 2..6) of a 0x0008 update.
pub fn set_update_sequence(update: &mut [u8], sequence: u32) {
    if update.len() >= 6 && update[..2] == [0x00, 0x08] {
        update[2..6].copy_from_slice(&sequence.to_be_bytes());
    }
}
/// The sequence and NAK (bytes 2..6, 6..10) of a 0x0008 update.
pub fn update_sequences(update: &[u8]) -> Option<(u32, u32)> {
    (update.len() >= 10 && update[..2] == [0x00, 0x08]).then(|| {
        (
            u32::from_be_bytes(update[2..6].try_into().unwrap()),
            u32::from_be_bytes(update[6..10].try_into().unwrap()),
        )
    })
}
/// Rewrites the NAK (bytes 6..10) of a 0x0008 update.
pub fn set_update_nak(update: &mut [u8], nak: u32) {
    if update.len() >= 10 && update[..2] == [0x00, 0x08] {
        update[6..10].copy_from_slice(&nak.to_be_bytes());
    }
}
/// Maps each CorrectionAck (0x0009) item's server sequence (u32 at item
/// offset 0; items of 12 bytes after the u8 count).
pub fn map_correction_ack_server_sequences(ack: &mut [u8], map: impl Fn(u32) -> u32) {
    if ack.len() < 3 || ack[..2] != [0x00, 0x09] {
        return;
    }
    let count = usize::from(ack[2]);
    for item in 0..count {
        let at = 3 + item * 12;
        if let Some(word) = ack.get_mut(at..at + 4) {
            let value = u32::from_be_bytes((&*word).try_into().unwrap());
            word.copy_from_slice(&map(value).to_be_bytes());
        }
    }
}

/// Explicit assumptions a first native join confirms or corrects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveConfig {
    /// The (signed char, u16) "spawnMembers" pairs at the end of a 2.12
    /// Squad. 2.12 always registers exactly one (30 fields), the pair v1.0
    /// sends as fields 24 and 25; this is an override, not a guess.
    pub squad_entries: u8,
    /// A mask of the 2.12 object types ObjectUpdates may carry.
    pub snapshot_types: u32,
    /// Record each transcoded outbound ObjectUpdate (`v212_update_hex`).
    pub hexdump: bool,
    /// Squad and objective index remaps (identity by default).
    pub indices: live_objects::IndexMap,
    /// When held gameplay messages are released.
    pub hold: super::hold::Hold,
    /// Overrides the flags byte in the hold's GameState update.
    pub game_state_flags: Option<u8>,
    /// Outbound field allow-lists.
    pub fields: live_objects::FieldFilter,
    /// 2.12 message IDs never sent (unused slots are 0).
    pub drop_messages: [u16; 8],
    /// A mask of 2.12 object types held until EnterGame.
    pub defer_types: u32,
    /// How long after EnterGame the deferred types wait.
    pub defer_delay: std::time::Duration,
    /// Seconds from the match start to its end for ClockEndGameTime (0: none).
    pub round_seconds: u32,
    /// Follow a seating update with a MountSeat (`0228`), a test aid.
    pub seat_mount_messages: SeatMountEcho,
    /// On (the default): damage that empties a hospital's health destroys
    /// its turret only. The gunner dies, passengers stay, the hospital keeps
    /// its spawns, and the engineer repair tool restores it (also from
    /// critical). Only the hospital's objective destroys the hospital itself.
    pub hospital_turret_wreck: bool,
    /// Each team's next vehicle wave goes out as the GameState vehicle spawn
    /// deadline (v1.0 field 6 + 2 * team, the same 2.12 field). The 2.12
    /// client looks it up by the team of a vehicle waiting for its wave, to
    /// start the respawn effect shortly before; v1.0 never needed it. On by
    /// default for 2.12; `0` turns it off.
    pub vehicle_wave_deadlines: bool,
    /// How long a squad's next automatic order waits after its ordered
    /// objective closes ([`ORDER_HOLD_ENV`]); zero is off.
    pub order_hold: std::time::Duration,
    /// Teammate damage scale without a character-damage rules file
    /// ([`TEAM_DAMAGE_SCALE_ENV`]); `None` keeps the mode's authored default.
    pub team_damage_scale: Option<TeamDamageScale>,
    /// On (the default): a character below -300 m or outside the 2048 m world
    /// square dies by its own hand, as the 2.12 server settings say
    /// ([`KILL_BOX_ENV`]; `world_bounds`).
    pub kill_box: bool,
    /// Who dies for crossing its own team's map border, on maps whose profile
    /// has the border data ([`MAP_BORDER_ENV`]; `world_bounds`).
    pub map_border: MapBorderRule,
    /// Taking a dead character's weapon ([`WEAPON_SCAVENGE_ENV`]); off by
    /// default.
    pub weapon_scavenge: WeaponScavenge,
    /// How a wrecked turret's hospital goes on the wire.
    pub turret_wreck_wire: crate::structures::WreckWire,
    /// The state an Escalation point held after a capture goes out in.
    pub esc_held_state: EscHeldState,
    /// The crews bots form ([`BOT_CREWS_ENV`]); none by default.
    pub bot_crews: BotCrews,
    /// On (the default): with turret crews, one bot for each bunker gun starts
    /// the match beside it ([`BOT_CREW_STARTS_ENV`]).
    pub bot_crew_starts: bool,
    /// On (the default): with APC crews, the bots of a squad without a player
    /// start the match beside its APC if that can drive off
    /// ([`BOT_APC_STARTS_ENV`]).
    pub bot_apc_starts: bool,
    /// The follow interval ([`VEHICLE_FOLLOW_ENV`]), in ms; 0: none is sent.
    /// [`Self::follow_interval`] says whether it applies.
    pub vehicle_follow_ms: u16,
    /// The wait for the wheel ([`WHEEL_PAUSE_ENV`]), in ms; 0: there is none.
    pub wheel_pause_ms: u16,
    /// Test levers, all off by default.
    pub dev: DevLevers,
}

/// The crews bots form in a 2.12 world ([`BOT_CREWS_ENV`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BotCrews {
    /// Bots man bunker turrets.
    pub turrets: bool,
    /// Bots crew captured Escorts and drive them along prepared roads
    /// (`bot_vehicles`).
    pub escorts: bool,
    /// Bots drive the APC of their squad to where it fights, in Interdiction and
    /// Domination.
    pub apcs: bool,
}
impl BotCrews {
    /// Parses [`BOT_CREWS_ENV`] (unset or blank: no crews).
    pub fn parse(value: Option<&str>) -> Result<Self, &'static str> {
        let mut crews = Self::default();
        let Some(list) = value.map(str::trim).filter(|v| !v.is_empty()) else {
            return Ok(crews);
        };
        for name in list.split(',') {
            match name.trim() {
                "turrets" => crews.turrets = true,
                "escorts" => crews.escorts = true,
                "apcs" => crews.apcs = true,
                "rockets" => return Err("v212_bot_crews_not_built"),
                _ => return Err("unknown_v212_bot_crews"),
            }
        }
        Ok(crews)
    }
    /// The crews switched on, for records.
    pub fn describe(self) -> Vec<&'static str> {
        [
            (self.turrets, "turrets"),
            (self.escorts, "escorts"),
            (self.apcs, "apcs"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect()
    }
    /// Whether bots drive vehicles and fire their guns.
    pub fn vehicles(self) -> bool {
        self.escorts || self.apcs
    }
}

/// A teammate damage scale: finite and within 0..=1, so never NaN, which
/// makes equality total.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TeamDamageScale(f32);
impl Eq for TeamDamageScale {}
impl TeamDamageScale {
    /// Parses [`TEAM_DAMAGE_SCALE_ENV`] (unset or empty: `None`, the mode's
    /// authored default).
    pub fn parse(value: Option<&str>) -> Result<Option<Self>, &'static str> {
        match value.map(str::trim).filter(|v| !v.is_empty()) {
            None => Ok(None),
            Some(v) => v
                .parse::<f32>()
                .ok()
                .filter(|scale| scale.is_finite() && (0.0..=1.0).contains(scale))
                .map(|scale| Some(Self(scale)))
                .ok_or("invalid_v212_team_damage_scale"),
        }
    }
    pub fn get(self) -> f32 {
        self.0
    }
}

/// `MAG_GAMEPLAY_V212_ESC_HELD_STATE`: the StateActor state of an Escalation
/// capture point its team holds after capturing it. The 2.12 minimap colours
/// Deactivated (1) by owner, Ally for the owner's team and Enemy for the
/// others, but inverts Completed (7), the Sabotage "taken from the owner"
/// meaning. A point held after a defence, or D opened for its holder, is
/// always Deactivated.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EscHeldState {
    /// `1` (default): Deactivated.
    #[default]
    Deactivated,
    /// `7`: Completed, the behaviour before this lever (inverted minimap).
    Completed,
}
impl EscHeldState {
    /// Parses the lever (unset or empty: the default).
    pub fn parse(value: Option<&str>) -> Result<Self, &'static str> {
        match value.unwrap_or("").trim() {
            "" | "1" => Ok(Self::Deactivated),
            "7" => Ok(Self::Completed),
            _ => Err("invalid_v212_esc_held_state"),
        }
    }
    pub fn describe(self) -> &'static str {
        match self {
            Self::Deactivated => "1",
            Self::Completed => "7",
        }
    }
}

/// 2.12 test-world levers (`MAG_GAMEPLAY_V212_DEV_*`). Each is off unless
/// set, and none changes a v1.0 world.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DevLevers {
    /// Acquisition capture time in milliseconds.
    pub acq_capture_ms: Option<u32>,
    /// Milliseconds from a capture's completion to its Escort's delivery.
    pub acq_auto_deliver_ms: Option<u32>,
    /// Spawn point token and offset in centimetres.
    pub spawn_point: Option<DevSpawnPoint>,
    /// Escalation capture points held from the round's start.
    pub escalation_prehold: DevPrehold,
    /// Squads joining humans are put in first.
    pub squads: DevSquads,
    /// Hospital exits go straight to the squad's alternate insertion.
    pub force_bunker_exit_fallback: bool,
}
/// `MAG_GAMEPLAY_V212_DEV_SQUAD`: squad indexes in order of preference, each
/// once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DevSquads([Option<u8>; DevSquads::COUNT]);
impl Default for DevSquads {
    fn default() -> Self {
        Self([None; Self::COUNT])
    }
}
impl DevSquads {
    /// Sixteen squad addresses for each of up to three teams.
    const COUNT: usize = 48;
    /// Parses the lever (unset or empty: none).
    pub fn parse(value: Option<&str>) -> Result<Self, &'static str> {
        const ERROR: &str = "invalid_v212_dev_squad";
        let mut squads = Self::default();
        let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else {
            return Ok(squads);
        };
        for (position, part) in value.split(',').enumerate() {
            let squad = part.trim().parse::<u8>().map_err(|_| ERROR)?;
            // Distinct indexes below COUNT always fit.
            if usize::from(squad) >= Self::COUNT || squads.0.contains(&Some(squad)) {
                return Err(ERROR);
            }
            squads.0[position] = Some(squad);
        }
        Ok(squads)
    }
    /// The squad indexes, in the order given.
    pub fn indexes(self) -> impl Iterator<Item = u16> {
        self.0.into_iter().flatten().map(u16::from)
    }
    /// The squad indexes; `None` while off.
    pub fn describe(self) -> Option<Vec<u16>> {
        self.0[0].map(|_| self.indexes().collect())
    }
}
/// `MAG_GAMEPLAY_V212_DEV_ESC_PREHOLD`: up to three `(team, objective index)`
/// pairs, each objective once.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DevPrehold([Option<(u8, u16)>; 3]);
impl DevPrehold {
    /// Parses the lever (unset or empty: none).
    pub fn parse(value: Option<&str>) -> Result<Self, &'static str> {
        const ERROR: &str = "invalid_v212_dev_esc_prehold";
        let mut holds = [None; 3];
        let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else {
            return Ok(Self(holds));
        };
        let parts: Vec<&str> = value.split(',').collect();
        if parts.len() > holds.len() {
            return Err(ERROR);
        }
        for (slot, part) in holds.iter_mut().zip(parts) {
            let (team, objective) = part.split_once(':').ok_or(ERROR)?;
            let team = team.trim().parse::<u8>().ok().filter(|t| *t <= 2);
            let objective = objective.trim().parse::<u16>().ok().filter(|i| *i < 128);
            let (Some(team), Some(objective)) = (team, objective) else {
                return Err(ERROR);
            };
            *slot = Some((team, objective));
        }
        let pairs: Vec<_> = holds.iter().flatten().collect();
        if pairs
            .iter()
            .enumerate()
            .any(|(i, (_, o))| pairs[..i].iter().any(|(_, other)| other == o))
        {
            return Err(ERROR);
        }
        Ok(Self(holds))
    }
    /// The `(team, objective index)` pairs, in the order given.
    pub fn holds(self) -> impl Iterator<Item = (u8, u16)> {
        self.0.into_iter().flatten()
    }
    pub fn is_empty(self) -> bool {
        self.holds().next().is_none()
    }
    /// `team:objective,...`; `None` while off.
    pub fn describe(self) -> Option<String> {
        (!self.is_empty()).then(|| {
            self.holds()
                .map(|(team, objective)| format!("{team}:{objective}"))
                .collect::<Vec<_>>()
                .join(",")
        })
    }
}
/// `MAG_GAMEPLAY_V212_DEV_SPAWN_POINT`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DevSpawnPoint {
    pub token: u32,
    pub offset_cm: [i32; 3],
}
impl DevSpawnPoint {
    /// The offset in metres.
    pub fn offset_m(self) -> [f32; 3] {
        self.offset_cm.map(|cm| cm as f32 / 100.)
    }
    pub fn describe(self) -> String {
        let [x, y, z] = self.offset_m();
        format!("{}@{x},{y},{z}", self.token)
    }
}
impl DevLevers {
    /// Parses the three levers (unset or empty: off).
    pub fn parse(
        capture_seconds: Option<&str>,
        auto_deliver: Option<&str>,
        spawn_point: Option<&str>,
    ) -> Result<Self, &'static str> {
        let seconds = |value: Option<&str>, error| -> Result<Option<u32>, &'static str> {
            value
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(|v| {
                    v.parse::<f64>()
                        .ok()
                        .filter(|s| s.is_finite() && (0.0..=3600.0).contains(s))
                        .map(|s| (s * 1000.).round() as u32)
                        .ok_or(error)
                })
                .transpose()
        };
        let acq_capture_ms = seconds(capture_seconds, "invalid_v212_dev_acq_capture_seconds")?;
        if acq_capture_ms == Some(0) {
            return Err("invalid_v212_dev_acq_capture_seconds");
        }
        let acq_auto_deliver_ms = seconds(auto_deliver, "invalid_v212_dev_acq_auto_deliver")?;
        const SPAWN: &str = "invalid_v212_dev_spawn_point";
        let spawn_point = match spawn_point.map(str::trim).filter(|v| !v.is_empty()) {
            None => None,
            Some(value) => {
                let (token, offset) = match value.split_once('@') {
                    Some((token, offset)) => (token, Some(offset)),
                    None => (value, None),
                };
                let token = token.trim();
                let token = match token.strip_prefix("0x") {
                    Some(hex) => u32::from_str_radix(hex, 16),
                    None => token.parse::<u32>(),
                }
                .ok()
                .filter(|t| *t != 0)
                .ok_or(SPAWN)?;
                let mut offset_cm = [0; 3];
                if let Some(offset) = offset {
                    let parts: Vec<&str> = offset.split(',').collect();
                    if parts.len() != 3 {
                        return Err(SPAWN);
                    }
                    for (slot, part) in offset_cm.iter_mut().zip(parts) {
                        *slot = part
                            .trim()
                            .parse::<f64>()
                            .ok()
                            .filter(|m| m.is_finite() && m.abs() <= 100.)
                            .map(|m| (m * 100.).round() as i32)
                            .ok_or(SPAWN)?;
                    }
                }
                Some(DevSpawnPoint { token, offset_cm })
            }
        };
        Ok(Self {
            acq_capture_ms,
            acq_auto_deliver_ms,
            spawn_point,
            ..Self::default()
        })
    }
}

/// `MAG_GAMEPLAY_V212_SEAT_MOUNT_MESSAGES`: whether, and in which form, a
/// seating update is followed by a MountSeat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SeatMountEcho {
    #[default]
    Off,
    /// `1`: the vehicle as a packed handle (`type << 24 | 0x800000 | index`).
    Handle,
    /// `flagless`: the vehicle as `type << 24 | index`, the form the 2.12
    /// client's own MountSeat uses.
    Flagless,
}
impl SeatMountEcho {
    pub fn describe(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Handle => "handle",
            Self::Flagless => "flagless",
        }
    }
}
/// Who the map border kills. Bots are left out by default: their routes and
/// goals do not know the borders, so some lead across them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MapBorderRule {
    Off,
    #[default]
    Humans,
    Everyone,
}
impl MapBorderRule {
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Humans => "humans",
            Self::Everyone => "humans_and_bots",
        }
    }
}

impl Default for LiveConfig {
    fn default() -> Self {
        Self {
            squad_entries: 1,
            snapshot_types: ALL_TYPES,
            hexdump: false,
            indices: live_objects::IndexMap::default(),
            hold: super::hold::Hold::GameStateThenEnter(super::hold::DEFAULT_DELAY),
            game_state_flags: None,
            fields: live_objects::ALL_FIELDS,
            drop_messages: [0; 8],
            defer_types: 0,
            defer_delay: std::time::Duration::ZERO,
            round_seconds: 1200,
            seat_mount_messages: SeatMountEcho::Off,
            hospital_turret_wreck: true,
            vehicle_wave_deadlines: true,
            order_hold: std::time::Duration::ZERO,
            team_damage_scale: None,
            kill_box: true,
            map_border: MapBorderRule::Humans,
            weapon_scavenge: WeaponScavenge::Off,
            turret_wreck_wire: crate::structures::WreckWire::Operational,
            esc_held_state: EscHeldState::Deactivated,
            bot_crews: BotCrews::default(),
            bot_crew_starts: true,
            bot_apc_starts: true,
            vehicle_follow_ms: DEFAULT_VEHICLE_FOLLOW_MS,
            wheel_pause_ms: DEFAULT_WHEEL_PAUSE_MS,
            dev: DevLevers::default(),
        }
    }
}
impl LiveConfig {
    pub fn from_env() -> Result<Self, &'static str> {
        let var = |name| std::env::var(name).ok();
        Self::from_values(var(SQUAD_ENTRIES_ENV).as_deref())?
            .with_diagnostics(
                var(SNAPSHOT_TYPES_ENV).as_deref(),
                var(HEXDUMP_ENV).as_deref(),
            )?
            .with_index_maps(
                var(SQUAD_INDEX_MAP_ENV).as_deref(),
                var(OBJECTIVE_INDEX_MAP_ENV).as_deref(),
            )?
            .with_hold(
                var(SNAPSHOT_HOLD_ENV).as_deref(),
                var(SNAPSHOT_DELAY_ENV).as_deref(),
            )?
            .with_game_state_flags(var(GAMESTATE_FLAGS_ENV).as_deref())?
            .with_bisect(
                var(FIELDS_ENV).as_deref(),
                var(DROP_MESSAGES_ENV).as_deref(),
            )?
            .with_objective_states(var(OBJECTIVE_STATES_ENV).as_deref())?
            .with_defer_types(var(DEFER_TYPES_ENV).as_deref())?
            .with_defer_delay(var(DEFER_DELAY_ENV).as_deref())?
            .with_round_seconds(var(ROUND_SECONDS_ENV).as_deref())?
            .with_vehicles(
                var(super::live_vehicles::VEHICLES_ENV).as_deref(),
                var(super::live_vehicles::TURRET_INVENTORY_SLOTS_ENV).as_deref(),
                var(super::live_vehicles::EMPLACEMENT_INDEX_MAP_ENV).as_deref(),
            )?
            .with_emplacement_only(var(super::live_vehicles::EMPLACEMENT_ONLY_ENV).as_deref())?
            .with_turret_create_first(
                var(super::live_vehicles::TURRET_CREATE_FIRST_ENV).as_deref(),
            )?
            .with_ground_only(var(super::live_vehicles::GROUND_ONLY_ENV).as_deref())?
            .with_ground_throttle(var(super::live_vehicles::GROUND_THROTTLE_ENV).as_deref())?
            .with_ground_create_fields(
                var(super::live_vehicles::GROUND_CREATE_FIELDS_ENV).as_deref(),
            )?
            .with_vehicle_follow(var(VEHICLE_FOLLOW_ENV).as_deref())?
            .with_wheel_pause(var(WHEEL_PAUSE_ENV).as_deref())?
            .with_ground_rotation(var(super::live_vehicles::GROUND_ROTATION_ENV).as_deref())?
            .with_dev_levers(
                var(DEV_ACQ_CAPTURE_SECONDS_ENV).as_deref(),
                var(DEV_ACQ_AUTO_DELIVER_ENV).as_deref(),
                var(DEV_SPAWN_POINT_ENV).as_deref(),
            )?
            .with_dev_escalation_prehold(var(DEV_ESC_PREHOLD_ENV).as_deref())?
            .with_dev_squads(var(DEV_SQUAD_ENV).as_deref())?
            .with_dev_force_bunker_exit_fallback(
                var(DEV_FORCE_BUNKER_EXIT_FALLBACK_ENV).as_deref(),
            )?
            .with_esc_held_state(var(ESC_HELD_STATE_ENV).as_deref())?
            .with_seat_mount_messages(var(SEAT_MOUNT_MESSAGES_ENV).as_deref())?
            .with_hospital_turret_wreck(var(HOSPITAL_TURRET_WRECK_ENV).as_deref())?
            .with_vehicle_wave_deadlines(var(VEHICLE_WAVE_DEADLINES_ENV).as_deref())?
            .with_order_hold(var(ORDER_HOLD_ENV).as_deref())?
            .with_team_damage_scale(var(TEAM_DAMAGE_SCALE_ENV).as_deref())?
            .with_kill_box(var(KILL_BOX_ENV).as_deref())?
            .with_map_border(var(MAP_BORDER_ENV).as_deref())?
            .with_weapon_scavenge(var(WEAPON_SCAVENGE_ENV).as_deref())?
            .with_turret_wreck_wire(var(TURRET_WRECK_WIRE_ENV).as_deref())?
            .with_objective_field_overrides(var(OBJECTIVE_FIELD_OVERRIDE_ENV).as_deref())?
            .with_state_actor_extra(var(STATEACTOR_EXTRA_ENV).as_deref())?
            .with_bot_crews(var(BOT_CREWS_ENV).as_deref())?
            .with_bot_crew_starts(var(BOT_CREW_STARTS_ENV).as_deref())?
            .with_bot_apc_starts(var(BOT_APC_STARTS_ENV).as_deref())
    }
    /// Selects the crews bots form ([`BotCrews::parse`]). Call it after
    /// [`Self::with_vehicles`]: turret crews need the `emplacement` and
    /// `turret` families, or no client could show or take the gun, and drivers
    /// need the `ground` family.
    pub fn with_bot_crews(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        let crews = BotCrews::parse(value)?;
        let sent = self.indices.vehicles();
        if crews.turrets && !(sent.emplacements() && sent.turrets()) {
            return Err("v212_bot_crews_require_emplacement_and_turret");
        }
        if crews.vehicles() && !sent.ground() {
            return Err("v212_bot_crews_require_ground");
        }
        self.bot_crews = crews;
        Ok(self)
    }
    /// `MAG_GAMEPLAY_V212_BOT_CREW_STARTS`: unset or `1` on, `0` off.
    pub fn with_bot_crew_starts(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.bot_crew_starts = match value.unwrap_or("").trim() {
            "" | "1" => true,
            "0" => false,
            _ => return Err("invalid_v212_bot_crew_starts"),
        };
        Ok(self)
    }
    /// `MAG_GAMEPLAY_V212_BOT_APC_STARTS`: unset or `1` on, `0` off.
    pub fn with_bot_apc_starts(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.bot_apc_starts = match value.unwrap_or("").trim() {
            "" | "1" => true,
            "0" => false,
            _ => return Err("invalid_v212_bot_apc_starts"),
        };
        Ok(self)
    }
    pub fn with_objective_field_overrides(
        mut self,
        list: Option<&str>,
    ) -> Result<Self, &'static str> {
        self.indices = self
            .indices
            .with_objective_field_overrides(list.unwrap_or(""))?;
        Ok(self)
    }
    pub fn with_turret_wreck_wire(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.turret_wreck_wire = crate::structures::WreckWire::parse(value)?;
        Ok(self)
    }
    /// `MAG_GAMEPLAY_V212_HOSPITAL_TURRET_WRECK`: unset or `1` on, `0` off.
    pub fn with_hospital_turret_wreck(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.hospital_turret_wreck = match value.unwrap_or("").trim() {
            "" | "1" => true,
            "0" => false,
            _ => return Err("invalid_v212_hospital_turret_wreck"),
        };
        Ok(self)
    }
    /// `MAG_GAMEPLAY_V212_ESC_HELD_STATE` ([`EscHeldState::parse`]).
    pub fn with_esc_held_state(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.esc_held_state = EscHeldState::parse(value)?;
        Ok(self)
    }
    pub fn with_order_hold(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.order_hold = match value.map(str::trim).filter(|v| !v.is_empty()) {
            None => std::time::Duration::ZERO,
            Some(ms) => ms
                .parse::<u64>()
                .ok()
                .filter(|ms| *ms <= 60_000)
                .map(std::time::Duration::from_millis)
                .ok_or("invalid_v212_order_hold")?,
        };
        Ok(self)
    }
    /// `MAG_GAMEPLAY_V212_TEAM_DAMAGE_SCALE`: 0..=1, unset the mode's default.
    pub fn with_team_damage_scale(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.team_damage_scale = TeamDamageScale::parse(value)?;
        Ok(self)
    }
    /// `MAG_GAMEPLAY_V212_KILL_BOX`: unset or `1` on, `0` off.
    pub fn with_kill_box(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.kill_box = match value.unwrap_or("").trim() {
            "" | "1" => true,
            "0" => false,
            _ => return Err("invalid_v212_kill_box"),
        };
        Ok(self)
    }
    /// `MAG_GAMEPLAY_V212_MAP_BORDER`: unset or `1` humans, `all` humans and
    /// bots, `0` nobody.
    pub fn with_map_border(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.map_border = match value.unwrap_or("").trim() {
            "" | "1" => MapBorderRule::Humans,
            "all" => MapBorderRule::Everyone,
            "0" => MapBorderRule::Off,
            _ => return Err("invalid_v212_map_border"),
        };
        Ok(self)
    }
    /// `MAG_GAMEPLAY_V212_WEAPON_SCAVENGE` ([`WeaponScavenge::parse`]).
    pub fn with_weapon_scavenge(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.weapon_scavenge = WeaponScavenge::parse(value)?;
        Ok(self)
    }
    pub fn with_vehicle_wave_deadlines(
        mut self,
        value: Option<&str>,
    ) -> Result<Self, &'static str> {
        self.vehicle_wave_deadlines = match value.unwrap_or("").trim() {
            "" | "1" => true,
            "0" => false,
            _ => return Err("invalid_v212_vehicle_wave_deadlines"),
        };
        Ok(self)
    }
    pub fn with_seat_mount_messages(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.seat_mount_messages = match value.unwrap_or("").trim() {
            "" | "0" => SeatMountEcho::Off,
            "1" => SeatMountEcho::Handle,
            "flagless" => SeatMountEcho::Flagless,
            _ => return Err("invalid_v212_seat_mount_messages"),
        };
        Ok(self)
    }
    /// Whether created Turrets go ahead of their parents (default with
    /// `turret`; `0` restores the single update).
    pub fn with_turret_create_first(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.indices = self
            .indices
            .with_vehicles(self.indices.vehicles().with_turret_create_first(value)?);
        Ok(self)
    }
    /// Sends one ground vehicle only (`<v1 index>`), a test aid.
    pub fn with_ground_only(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.indices = self
            .indices
            .with_vehicles(self.indices.vehicles().with_ground_only(value)?);
        Ok(self)
    }
    /// Fills 2.12 GroundVehicle creation fields the engine leaves out
    /// (`f<n>=<value>,...`), a test aid.
    pub fn with_ground_create_fields(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.indices = self
            .indices
            .with_vehicles(self.indices.vehicles().with_ground_create_fields(value)?);
        Ok(self)
    }
    /// `MAG_GAMEPLAY_V212_VEHICLE_FOLLOW_MS` ([`VEHICLE_FOLLOW_ENV`]).
    pub fn with_vehicle_follow(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.vehicle_follow_ms = match value.unwrap_or("").trim() {
            "" => DEFAULT_VEHICLE_FOLLOW_MS,
            ms if ms.bytes().all(|b| b.is_ascii_digit()) => {
                ms.parse().map_err(|_| "invalid_v212_vehicle_follow")?
            }
            _ => return Err("invalid_v212_vehicle_follow"),
        };
        Ok(self)
    }
    /// `MAG_GAMEPLAY_WHEEL_PAUSE_MS` ([`WHEEL_PAUSE_ENV`]).
    pub fn with_wheel_pause(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.wheel_pause_ms = match value.unwrap_or("").trim() {
            "" => DEFAULT_WHEEL_PAUSE_MS,
            ms if ms.bytes().all(|b| b.is_ascii_digit()) => ms
                .parse()
                .ok()
                .filter(|ms| *ms <= MAXIMUM_WHEEL_PAUSE_MS)
                .ok_or("invalid_wheel_pause")?,
            _ => return Err("invalid_wheel_pause"),
        };
        Ok(self)
    }
    /// The follow interval a client gets for the ground vehicle its player is
    /// aboard; `None` when none is sent, as without bots that drive. The
    /// creation aid's own interval
    /// ([`super::live_vehicles::GROUND_CREATE_FIELDS_ENV`]) holds for everyone
    /// instead, and the bisecting aids can leave out what it needs.
    pub fn follow_interval(&self) -> Option<u16> {
        const GROUND: u8 = 1;
        const UPDATE_RATE: u8 = 2;
        let vehicles = self.indices.vehicles();
        let sent = self.bot_crews.vehicles()
            && vehicles.ground()
            && !vehicles.creates_with_follow_interval()
            && self.snapshot_types & (1 << GROUND) != 0
            && self.fields.allowed(GROUND) & (1 << UPDATE_RATE) != 0
            && !self.drop_messages.contains(&OBJECT_UPDATE);
        (sent && self.vehicle_follow_ms != 0).then_some(self.vehicle_follow_ms)
    }
    /// `0` leaves the GroundVehicle rotation out of server-sent updates, a
    /// test aid.
    pub fn with_ground_rotation(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.indices = self
            .indices
            .with_vehicles(self.indices.vehicles().with_ground_rotation(value)?);
        Ok(self)
    }
    /// `0` strips the GroundVehicle throttle both ways (a fallback).
    pub fn with_ground_throttle(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.indices = self
            .indices
            .with_vehicles(self.indices.vehicles().with_ground_throttle(value)?);
        Ok(self)
    }
    /// The `MAG_GAMEPLAY_V212_DEV_*` test levers.
    pub fn with_dev_levers(
        mut self,
        capture_seconds: Option<&str>,
        auto_deliver: Option<&str>,
        spawn_point: Option<&str>,
    ) -> Result<Self, &'static str> {
        self.dev = DevLevers {
            escalation_prehold: self.dev.escalation_prehold,
            squads: self.dev.squads,
            ..DevLevers::parse(capture_seconds, auto_deliver, spawn_point)?
        };
        Ok(self)
    }
    /// `MAG_GAMEPLAY_V212_DEV_ESC_PREHOLD` ([`DEV_ESC_PREHOLD_ENV`]).
    pub fn with_dev_escalation_prehold(
        mut self,
        value: Option<&str>,
    ) -> Result<Self, &'static str> {
        self.dev.escalation_prehold = DevPrehold::parse(value)?;
        Ok(self)
    }
    /// `MAG_GAMEPLAY_V212_DEV_FORCE_BUNKER_EXIT_FALLBACK`
    /// ([`DEV_FORCE_BUNKER_EXIT_FALLBACK_ENV`]): unset, empty or `0` is off,
    /// `1` is on; anything else refuses.
    pub fn with_dev_force_bunker_exit_fallback(
        mut self,
        value: Option<&str>,
    ) -> Result<Self, &'static str> {
        self.dev.force_bunker_exit_fallback = match value.map(str::trim) {
            None | Some("") | Some("0") => false,
            Some("1") => true,
            Some(_) => return Err("invalid_v212_dev_force_bunker_exit_fallback"),
        };
        Ok(self)
    }
    /// `MAG_GAMEPLAY_V212_DEV_SQUAD` ([`DEV_SQUAD_ENV`]).
    pub fn with_dev_squads(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.dev.squads = DevSquads::parse(value)?;
        Ok(self)
    }
    /// Sends one emplacement only (`<v1 index>:<2.12 index>`), a test aid.
    pub fn with_emplacement_only(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.indices = self
            .indices
            .with_vehicles(self.indices.vehicles().with_emplacement_only(value)?);
        Ok(self)
    }
    /// Selects the vehicle-family objects sent, the client's turret inventory
    /// slot count and the emplacement index map.
    pub fn with_vehicles(
        mut self,
        families: Option<&str>,
        turret_inventory_slots: Option<&str>,
        emplacements: Option<&str>,
    ) -> Result<Self, &'static str> {
        self.indices = self
            .indices
            .with_vehicles(super::live_vehicles::Vehicles::parse(
                families,
                turret_inventory_slots,
            )?)
            .with(
                live_objects::IndexKind::Emplacement,
                emplacements.unwrap_or(""),
            )?;
        Ok(self)
    }
    pub fn with_state_actor_extra(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) else {
            return Ok(self);
        };
        let parse = |v: &str| match v.trim() {
            "attacker" => Ok(0),
            "defender" => Ok(1),
            n => n.parse::<u8>().map_err(|_| "invalid_v212_stateactor_extra"),
        };
        let (a, b) = value
            .split_once(',')
            .ok_or("invalid_v212_stateactor_extra")?;
        self.indices = self.indices.with_state_extra([parse(a)?, parse(b)?]);
        Ok(self)
    }
    pub fn with_round_seconds(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        if let Some(value) = value.map(str::trim).filter(|v| !v.is_empty()) {
            self.round_seconds = value
                .parse::<u32>()
                .ok()
                .filter(|s| *s <= 86_400)
                .ok_or("invalid_v212_round_seconds")?;
        }
        Ok(self)
    }
    pub fn with_defer_delay(mut self, value: Option<&str>) -> Result<Self, &'static str> {
        self.defer_delay = match value.map(str::trim).filter(|v| !v.is_empty()) {
            None => std::time::Duration::ZERO,
            Some(ms) => ms
                .parse::<u64>()
                .ok()
                .filter(|ms| *ms <= 120_000)
                .map(std::time::Duration::from_millis)
                .ok_or("invalid_v212_defer_delay")?,
        };
        Ok(self)
    }
    pub fn with_defer_types(mut self, list: Option<&str>) -> Result<Self, &'static str> {
        let mut mask = 0;
        for name in list
            .unwrap_or("")
            .split([',', '+', ' '])
            .filter(|n| !n.is_empty())
        {
            mask |= type_mask(name).map_err(|_| "invalid_v212_defer_types")?;
        }
        self.defer_types = mask;
        Ok(self)
    }
    /// The deferred type numbers, ascending, for records.
    pub fn defer_type_numbers(&self) -> Vec<u8> {
        (0..live_objects::V212_TYPE_BITS as u8)
            .filter(|t| self.defer_types & (1 << t) != 0)
            .collect()
    }
    pub fn with_objective_states(mut self, list: Option<&str>) -> Result<Self, &'static str> {
        self.indices = self.indices.with_states(list.unwrap_or(""))?;
        Ok(self)
    }
    /// Applies the field allow-lists and the dropped message IDs.
    pub fn with_bisect(
        mut self,
        fields: Option<&str>,
        drop_messages: Option<&str>,
    ) -> Result<Self, &'static str> {
        self.fields = live_objects::FieldFilter::parse(fields.unwrap_or(""), type_mask)?;
        // A terminal without its final transform could explode at a stale sample.
        for family in 17..=20 {
            let allowed = self.fields.allowed(family);
            if allowed & (1 << 3) != 0 && allowed & (1 << 5) == 0 {
                return Err("v212_projectile_state_requires_position");
            }
        }
        self.drop_messages = [0; 8];
        let ids: Vec<&str> = drop_messages
            .unwrap_or("")
            .split([',', ' '])
            .filter(|v| !v.is_empty())
            .collect();
        if ids.len() > 8 {
            return Err("invalid_v212_drop_messages");
        }
        for (slot, id) in self.drop_messages.iter_mut().zip(ids) {
            let id = id.trim_start_matches("0x");
            *slot = u16::from_str_radix(id, 16)
                .ok()
                .filter(|v| *v != 0)
                .ok_or("invalid_v212_drop_messages")?;
        }
        Ok(self)
    }
    /// The dropped message IDs, for records.
    pub fn dropped_messages(&self) -> Vec<String> {
        self.drop_messages
            .iter()
            .filter(|id| **id != 0)
            .map(|id| format!("{id:#06x}"))
            .collect()
    }
    pub fn with_game_state_flags(mut self, flags: Option<&str>) -> Result<Self, &'static str> {
        self.game_state_flags = match flags.map(str::trim).filter(|v| !v.is_empty()) {
            None => None,
            Some(value) => Some(
                match value
                    .strip_prefix("0x")
                    .or_else(|| value.strip_prefix("0X"))
                {
                    Some(hex) => u8::from_str_radix(hex, 16),
                    None => value.parse::<u8>(),
                }
                .map_err(|_| "invalid_v212_gamestate_flags")?,
            ),
        };
        Ok(self)
    }
    pub fn with_hold(
        mut self,
        mode: Option<&str>,
        delay_ms: Option<&str>,
    ) -> Result<Self, &'static str> {
        self.hold = super::hold::Hold::parse(mode, delay_ms)?;
        Ok(self)
    }
    /// Applies `v1=v212,...` squad and objective index remaps.
    pub fn with_index_maps(
        mut self,
        squads: Option<&str>,
        objectives: Option<&str>,
    ) -> Result<Self, &'static str> {
        self.indices = self
            .indices
            .with(live_objects::IndexKind::Squad, squads.unwrap_or(""))?
            .with(live_objects::IndexKind::Objective, objectives.unwrap_or(""))?;
        Ok(self)
    }
    /// Applies the bisecting switches.
    pub fn with_diagnostics(
        mut self,
        snapshot_types: Option<&str>,
        hexdump: Option<&str>,
    ) -> Result<Self, &'static str> {
        if let Some(list) = snapshot_types.filter(|v| !v.trim().is_empty()) {
            let mut mask = 0;
            for name in list.split([',', '+', ' ']).filter(|n| !n.is_empty()) {
                mask |= type_mask(name)?;
            }
            self.snapshot_types = mask;
        }
        self.hexdump = match hexdump.unwrap_or("") {
            "" | "0" => false,
            "1" => true,
            _ => return Err("invalid_v212_hexdump"),
        };
        Ok(self)
    }
    /// The allowed type numbers, ascending, for records.
    pub fn snapshot_type_numbers(&self) -> Vec<u8> {
        (0..live_objects::V212_TYPE_BITS as u8)
            .filter(|t| self.snapshot_types & (1 << t) != 0)
            .collect()
    }
    pub fn from_values(squad_entries: Option<&str>) -> Result<Self, &'static str> {
        let mut config = Self::default();
        if let Some(value) = squad_entries.filter(|v| !v.is_empty()) {
            config.squad_entries = value
                .parse::<u8>()
                .ok()
                .filter(|n| *n <= 16)
                .ok_or("invalid_v212_squad_entries")?;
        }
        Ok(config)
    }
}

/// The 2.12 type bits a name (or number) names.
fn type_mask(name: &str) -> Result<u32, &'static str> {
    Ok(match name.to_ascii_lowercase().as_str() {
        "ground" | "groundvehicle" => 1 << 1,
        "helo" => 1 << 2,
        "character" => 1 << 3,
        "mine" => 1 << 4,
        "dmgvolume" => 1 << 5,
        "dsp" | "dynamicsupplypoint" => 1 << 6,
        "gamestate" => 1 << 8,
        "squad" => 1 << 9,
        "objective" => 1 << 13,
        "emplacement" => 1 << 14,
        "turret" => 1 << 21,
        "projectile" => 0b1111 << 17,
        number => match number.parse::<u8>() {
            Ok(n) if usize::from(n) < live_objects::V212_TYPE_BITS => 1 << n,
            _ => return Err("invalid_v212_snapshot_types"),
        },
    })
}

/// A live 1793 world's transcoder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dialect {
    opt_in: OptIn,
    config: LiveConfig,
    /// See [`Dialect::with_vehicle_spawns`].
    vehicle_spawns: bool,
}

/// What becomes of a client message.
#[derive(Debug, PartialEq, Eq)]
pub enum Inbound {
    /// Its v1.0 form, for the engine.
    Forward(Vec<u8>),
    /// A valid 2.12 message the engine has no v1.0 counterpart for. It is
    /// recorded by number and length and otherwise ignored.
    Ignore(&'static str),
}

/// The 2.12 messages for one engine message, and anything dropped on the way.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outbound {
    pub messages: Vec<Vec<u8>>,
    pub notes: Vec<&'static str>,
    /// The deferred object types' part of an update, sent after EnterGame.
    pub deferred: Vec<Vec<u8>>,
    /// What an update tells its recipient about seats and ground vehicles.
    pub news: Vec<live_objects::News>,
}

/// v1.0 retail wire numbers of the DME-level messages.
const PROTOCOL_INFO: u16 = 0x0002;
const CLAIM: u16 = 0x0004;
const V1_GAME_INFO: u16 = 0x0005;
const OBJECT_UPDATE: u16 = 0x0008;
const CORRECTION_ACK: u16 = 0x0009;

impl Dialect {
    pub fn new(opt_in: OptIn, config: LiveConfig) -> Self {
        Self {
            opt_in,
            config,
            vehicle_spawns: false,
        }
    }
    pub fn config(&self) -> LiveConfig {
        self.config
    }
    /// The world's team count. Three (Escalation) makes the engine write the
    /// internal three-team format, which is copied instead of widened.
    pub fn with_team_count(mut self, teams: crate::teams::TeamCount) -> Self {
        self.config.indices = self.config.indices.with_team_count(teams);
        self
    }
    /// Whether the level has a vehicle or bunker spawn point, which a 2.12
    /// GameInfo says and the v1.0 one has no room for.
    pub fn with_vehicle_spawns(mut self, vehicle_spawns: bool) -> Self {
        self.vehicle_spawns = vehicle_spawns;
        self
    }
    pub fn team_count(&self) -> crate::teams::TeamCount {
        self.config.indices.team_count()
    }
    /// The squad index a 2.12 client is sent for engine squad `index` (the
    /// configured squad remap; identity by default).
    pub fn client_squad(&self, index: u16) -> u16 {
        self.cx(live_objects::Direction::ToV212).squad(index)
    }
    fn three_teams(&self) -> bool {
        self.team_count() == crate::teams::TeamCount::THREE
    }
    /// Records each objective's owning team (v1.0 index, team) for the
    /// StateActor's owner and controller members.
    pub fn with_objective_owners(mut self, owners: impl IntoIterator<Item = (u16, u8)>) -> Self {
        self.config.indices = self.config.indices.with_objective_owners(owners);
        self
    }
    /// Records the configured Interdiction posts for two-team StateActor translation.
    pub fn with_interdiction_objectives(mut self, indices: impl IntoIterator<Item = u16>) -> Self {
        self.config.indices = self.config.indices.with_interdiction_objectives(indices);
        self
    }
    /// Records the Acquisition captures and Arrivals (v1.0 index, owning
    /// team); see [`live_objects::IndexMap::with_acquisition_objectives`].
    pub fn with_acquisition_objectives(
        mut self,
        objectives: impl IntoIterator<Item = (u16, u8, bool)>,
    ) -> Self {
        self.config.indices = self.config.indices.with_acquisition_objectives(objectives);
        self
    }
    fn cx(&self, direction: live_objects::Direction) -> live_objects::Cx<'_> {
        live_objects::Cx {
            direction,
            map: &self.config.indices,
            fields: &live_objects::ALL_FIELDS,
            object: None,
            news: None,
        }
    }

    fn weapon_scavenge_message(&self, bytes: &[u8]) -> bool {
        self.config.weapon_scavenge != WeaponScavenge::Off
            && bytes.starts_with(&crate::weapon_scavenge::V212.request_message.to_be_bytes())
    }
    /// With [`WEAPON_SCAVENGE_ENV`] on: the Character index whose weapon this
    /// client message asks for. v1.0 has no such message, so the engine takes
    /// it before the translation; `inbound` refuses one of another size.
    pub fn weapon_scavenge_corpse(&self, bytes: &[u8]) -> Option<u16> {
        match bytes {
            [_, _, high, low] if self.weapon_scavenge_message(bytes) => {
                Some(u16::from_be_bytes([*high, *low]))
            }
            _ => None,
        }
    }

    /// A 2.12 client message → its v1.0 form. `Err` means the bytes are not a
    /// valid 2.12 message (or carry a value v1.0 cannot express).
    pub fn inbound(&self, bytes: &[u8]) -> Result<Inbound, &'static str> {
        self.inbound_with_guidance(bytes, false)
    }

    pub(crate) fn inbound_with_guidance(
        &self,
        bytes: &[u8],
        guided: bool,
    ) -> Result<Inbound, &'static str> {
        let wire = u16::from_be_bytes(
            bytes
                .get(..2)
                .ok_or("truncated_v212_message")?
                .try_into()
                .expect("two bytes"),
        );
        if self.weapon_scavenge_message(bytes) && self.weapon_scavenge_corpse(bytes).is_none() {
            return Err("invalid_v212_weapon_scavenge_length");
        }
        let message = match v212_message(self.opt_in, wire, Sender::Client, bytes.len() - 2) {
            Ok(message) => message,
            Err("ambiguous_1793_tag_frago_length") => {
                return Err("ambiguous_1793_tag_frago_length");
            }
            Err(_) => return Ok(Inbound::Ignore("v212_unmapped_client_message")),
        };
        let v1 = match message.v1_id() {
            Some(v1) => v1,
            None => return Ok(Inbound::Ignore("v212_client_message_without_v1")),
        };
        let mut out = bytes.to_vec();
        out[..2].copy_from_slice(&v1.to_be_bytes());
        let inbound = self.cx(live_objects::Direction::ToV1);
        // Handles in message bodies; seat messages name their vehicle without
        // the handle flag, so flagless object IDs are renumbered too.
        let back = |handle| inbound.object_id(handle);
        match message {
            Message::ClaimReservation => {
                return claim_to_v1(self.opt_in, bytes).map(Inbound::Forward);
            }
            Message::ObjectUpdate => {
                return live_objects::to_v1(bytes, self.config.squad_entries, &self.config.indices)
                    .map(|done| Inbound::Forward(done.bytes));
            }
            Message::CorrectionAck => {
                return self
                    .correction_ack(bytes, live_objects::Direction::ToV1)
                    .map(Inbound::Forward);
            }
            Message::Repair => {
                if bytes.len() != first_match::Repair::WIRE_BYTES {
                    return Err("invalid_v212_repair_length");
                }
                out.truncate(6);
                // A repair aimed at a Turret (type 21) repairs its parent: v1.0
                // has no Turret objects. A ground vehicle goes to the engine in
                // the flagless form its repair check matches.
                handles_at(
                    &mut out,
                    &[2],
                    |target| match super::live_vehicles::turret_parent_id(target) {
                        Some(parent) => Ok(parent),
                        None => back(target).map(flagless_ground),
                    },
                )?;
            }
            Message::Hit => {
                // A hit on a Turret hits its parent vehicle.
                handles_at(
                    &mut out,
                    &[9],
                    |target| match super::live_vehicles::turret_parent_id(target) {
                        Some(parent) => Ok(parent),
                        None => back(target),
                    },
                )?;
            }
            Message::VehicleReport | Message::MountSeat | Message::DismountSeat => {
                // The vehicle (the collision's attacker, the seat's vehicle)
                // reaches the engine as `0x0100_0000 | index` when it is a
                // ground vehicle, the form its collision and seat checks match,
                // whether or not the 2.12 client set the handle flag.
                let offsets = inbound_handles(message);
                handles_at(&mut out, offsets, back)?;
                handles_at(&mut out, &offsets[..1], |id| Ok(flagless_ground(id)))?;
            }
            Message::RocketLockState if guided => {
                // Release has no target dependency, including a filtered slot.
                if !matches!(bytes, [_, _, _, _, _, _, 0]) {
                    handles_at(&mut out, &[2], |id| rocket_target(id, inbound))?;
                }
            }
            Message::FireGrenade => {
                // The target and shooter follow the 10-bit power, unaligned.
                if bytes.len() != 57 {
                    return Err("invalid_v212_grenade_length");
                }
                out = projectile_handles(&out, inbound, guided)?;
            }
            Message::Heal => {
                let count = usize::from(u16::from_be_bytes(
                    out.get(2..4)
                        .ok_or("invalid_v212_heal")?
                        .try_into()
                        .expect("two bytes"),
                ));
                if out.len() != 5 + 4 * count {
                    return Err("invalid_v212_heal");
                }
                let offsets: Vec<usize> = (0..count).map(|i| 4 + 4 * i).collect();
                handles_at(&mut out, &offsets, back)?;
            }
            Message::ChangePlayerSquad => {
                // One u8 squad pool index.
                let index = *out.get(2).ok_or("invalid_v212_change_squad")?;
                out[2] = u8::try_from(self.cx(live_objects::Direction::ToV1).squad(index.into()))
                    .map_err(|_| "v212_squad_index_out_of_range")?;
            }
            Message::CommandAbility => {
                // u16 squad, u16 ability, then the target handle at 22.
                let squad = out.get(2..4).ok_or("invalid_v212_command_ability")?;
                let squad = u16::from_be_bytes(squad.try_into().expect("two bytes"));
                let squad = self.cx(live_objects::Direction::ToV1).squad(squad);
                out[2..4].copy_from_slice(&squad.to_be_bytes());
                // The ability number at 4 follows the engine's order; one
                // 2.12 does not have stays and is refused by the parser.
                let ability = out.get(4..6).ok_or("invalid_v212_command_ability")?;
                let ability = u16::from_be_bytes(ability.try_into().expect("two bytes"));
                if let Ok(ability) = crate::active_abilities::Ability::from_v212_code(ability) {
                    out[4..6].copy_from_slice(&ability.code().to_be_bytes());
                }
                handles_at(&mut out, &[22], back)?;
            }
            other => handles_at(&mut out, inbound_handles(other), back)?,
        }
        Ok(Inbound::Forward(out))
    }

    /// The local player's end-of-game stat sheet: its own last CharacterStats
    /// before CharacterStatsComplete, again with the trailing bit set, which
    /// 2.12 stores into the full per-ID sheet the results screens read. That
    /// path ignores the index and overwrites the local sheet, so it may only
    /// ever carry the recipient's own row; the row itself has already gone
    /// out with the bit clear for the scoreboard, squad and MVP views.
    pub fn final_sheet(&self, bytes: &[u8]) -> Outbound {
        let sheet = if bytes.get(..2) == Some(&[0x02, 0x04]) {
            stats_to_v212(bytes, true)
        } else {
            Err("v212_final_sheet_without_stats")
        };
        match sheet {
            Ok((sheet, dropped)) => Outbound {
                messages: vec![sheet],
                notes: if dropped {
                    vec!["v212_stat_without_212_id"]
                } else {
                    Vec::new()
                },
                deferred: Vec::new(),
                news: Vec::new(),
            },
            Err(reason) => Outbound {
                messages: Vec::new(),
                notes: vec![reason],
                deferred: Vec::new(),
                news: Vec::new(),
            },
        }
    }
    /// The update that sets the follow interval of these ground vehicles, for
    /// the recipient of engine update `v1` alone ([`super::follow`]). The caller
    /// numbers it.
    pub(crate) fn follow_update(
        &self,
        v1: &[u8],
        changes: &[super::follow::Change],
    ) -> Result<Vec<u8>, &'static str> {
        super::live_vehicles::follow_update(v1, changes)
    }
    /// Whether ground vehicles wait for EnterGame ([`DEFER_TYPES_ENV`]).
    pub(crate) fn defers_ground(&self) -> bool {
        self.config.defer_types & (1 << 1) != 0
    }
    /// One engine (v1.0) message → its 2.12 messages.
    pub fn outbound(&self, bytes: &[u8]) -> Outbound {
        match self.try_outbound(bytes) {
            Ok(mut done) => {
                let before = done.messages.len();
                done.messages.retain(|m| {
                    let id = m.get(..2).map_or(0, |b| u16::from_be_bytes([b[0], b[1]]));
                    !self.config.drop_messages.contains(&id)
                });
                if done.messages.len() != before {
                    done.notes.push("v212_message_dropped_by_config");
                }
                let echo = self.config.seat_mount_messages;
                if echo != SeatMountEcho::Off && bytes.get(..2) == Some(&[0x00, 0x08]) {
                    let seats = live_objects::seated_v212(
                        bytes,
                        self.config.squad_entries,
                        &self.config.indices,
                    );
                    for seat in seats {
                        done.messages.push(mount_seat(seat, echo));
                    }
                }
                done
            }
            Err(reason) => Outbound {
                messages: Vec::new(),
                notes: vec![reason],
                deferred: Vec::new(),
                news: Vec::new(),
            },
        }
    }

    /// One engine ObjectUpdate as 2.12 updates. 2.12 objects are wider, so an
    /// update the engine filled near the limit can outgrow it; it is then split
    /// at object boundaries into several updates (`v212_update_split`) instead
    /// of being dropped. The caller gives each part its own sequence
    /// ([`SequenceMap`]).
    fn bounded_update(&self, bytes: &[u8]) -> Outbound {
        let done = live_objects::to_v212_with(
            bytes,
            self.config.squad_entries,
            self.config.snapshot_types,
            &self.config.indices,
            &self.config.fields,
        );
        if done.notes.contains(&"v212_update_too_long")
            && let Some([first, second]) =
                live_objects::split_v1(bytes, self.config.squad_entries, &self.config.indices)
        {
            let mut done = self.bounded_update(&first);
            let more = self.bounded_update(&second);
            done.messages.extend(more.messages);
            done.news.extend(more.news);
            done.notes.extend(more.notes);
            done.notes.push("v212_update_split");
            done.notes.sort_unstable();
            done.notes.dedup();
            return done;
        }
        let mut messages: Vec<Vec<u8>> = done.ahead.into_iter().collect();
        if !done.bytes.is_empty() {
            messages.push(done.bytes);
        }
        Outbound {
            messages,
            notes: done.notes,
            deferred: Vec::new(),
            news: done.news,
        }
    }

    fn try_outbound(&self, bytes: &[u8]) -> Result<Outbound, &'static str> {
        let wire = u16::from_be_bytes(
            bytes
                .get(..2)
                .ok_or("truncated_v1_message")?
                .try_into()
                .expect("two bytes"),
        );
        let one = |bytes: Vec<u8>| Outbound {
            messages: vec![bytes],
            notes: Vec::new(),
            deferred: Vec::new(),
            news: Vec::new(),
        };
        match wire {
            V1_GAME_INFO => return self.game_info(bytes),
            OBJECT_UPDATE => {
                let deferred = self.config.defer_types & self.config.snapshot_types;
                let carried = live_objects::v1_mask(bytes)
                    .map(live_objects::carried_types)
                    .unwrap_or(0);
                if carried & deferred != 0 {
                    let part = |allowed| {
                        live_objects::to_v212_with(
                            bytes,
                            self.config.squad_entries,
                            allowed,
                            &self.config.indices,
                            &self.config.fields,
                        )
                    };
                    let now = part(self.config.snapshot_types & !deferred);
                    let later = part(deferred);
                    let keep = |notes: Vec<&'static str>| {
                        notes
                            .into_iter()
                            .filter(|n| *n != "v212_type_filtered")
                            .collect::<Vec<_>>()
                    };
                    let mut notes = keep(now.notes);
                    notes.extend(keep(later.notes));
                    let mut news = now.news;
                    news.extend(later.news);
                    return Ok(Outbound {
                        // An update of deferred types alone waits whole.
                        messages: if carried & !deferred == 0 {
                            Vec::new()
                        } else {
                            now.ahead.into_iter().chain([now.bytes]).collect()
                        },
                        notes,
                        deferred: later.ahead.into_iter().chain([later.bytes]).collect(),
                        news,
                    });
                }
                return Ok(self.bounded_update(bytes));
            }
            CORRECTION_ACK => {
                return self
                    .correction_ack(bytes, live_objects::Direction::ToV212)
                    .map(one);
            }
            // Already a 2.12 message, without a v1.0 form: the engine queues it
            // for 1793 clients only (`round_clock`).
            CLOCK_END_GAME_TIME => return Ok(one(bytes.to_vec())),
            PROTOCOL_INFO | CLAIM => return Err("v212_unexpected_server_message"),
            _ => {}
        }
        let message = v1_message(wire, Sender::Server).ok_or("v212_unmapped_server_message")?;
        let mut out = bytes.to_vec();
        out[..2].copy_from_slice(&message.v212_id(self.opt_in).to_be_bytes());
        match message {
            // A three-team engine already writes the 2-bit team.
            Message::ScoreChange | Message::EndOfGame if self.three_teams() => {}
            Message::ScoreChange => out = widen_team(&out, &[16, 3])?,
            Message::EndOfGame => out = widen_team(&out, &[1, 32])?,
            Message::CharacterStats => {
                let (stats, dropped) = stats_to_v212(&out, false)?;
                out = stats;
                if dropped {
                    return Ok(Outbound {
                        messages: vec![out],
                        notes: vec!["v212_stat_without_212_id"],
                        deferred: Vec::new(),
                        news: Vec::new(),
                    });
                }
            }
            Message::ObjectiveInteraction | Message::KillSelf => handles_at(&mut out, &[2], |h| {
                self.cx(live_objects::Direction::ToV212).object_id(h)
            })?,
            _ => {}
        }
        Ok(one(out))
    }

    /// v1.0 GameInfo (`0005`) → GameInfo `020C`, then ClientReservationResponse
    /// `0005` with the claimant's client index. A three-team world's GameInfo
    /// is followed by its trailer ([`crate::protocol::GameInfoThirdTeam`]):
    /// team 2's faction and points.
    fn game_info(&self, bytes: &[u8]) -> Result<Outbound, &'static str> {
        let mut r = Bytes { bytes, pos: 2 };
        let client_index = r.u16()?;
        let name_length = usize::from(r.u16()?);
        let level_name = std::str::from_utf8(r.take(name_length)?)
            .map_err(|_| "invalid_v1_game_info")?
            .to_owned();
        let start = r.u32()?;
        let attacking = r.take(1)?[0];
        let defending = r.take(1)?[0];
        let mut points = [0i16; 4];
        for value in &mut points {
            *value = r.u16()? as i16;
        }
        let game_type = r.take(1)?[0] as i8;
        let third = if self.three_teams() {
            let faction = r.take(1)?[0];
            Some((faction, r.u16()? as i16, r.u16()? as i16))
        } else {
            None
        };
        if r.pos != bytes.len() {
            return Err("invalid_v1_game_info");
        }
        let game_type = game_type_to_v212(game_type).ok_or("v212_game_type_without_212")?;
        let info = match third {
            // Team 0 is the attacking faction and team 1 the defending one.
            None => first_match::GameInfo::two_teams(
                level_name,
                start,
                [attacking, defending],
                [points[0], points[1]],
                [points[2], points[3]],
                game_type,
            ),
            Some((faction, maximum, current)) => first_match::GameInfo::three_teams(
                level_name,
                start,
                [attacking, defending, faction],
                [points[0], points[1], maximum],
                [points[2], points[3], current],
                game_type,
            )?,
        }
        .with_vehicle_spawns(self.vehicle_spawns);
        let mut messages: Vec<Vec<u8>> =
            first_match::claim_reply(self.opt_in, &info, client_index)?.into();
        // The 2.12 HUD counts down to this end time in the modes that end on a
        // clock; the engine puts their round's own end here (`round_clock`).
        if self.config.round_seconds > 0 {
            let end = start.wrapping_add(self.config.round_seconds * 1000);
            messages.push(clock_end_game_time(end));
        }
        Ok(Outbound {
            messages,
            notes: Vec::new(),
            deferred: Vec::new(),
            news: Vec::new(),
        })
    }

    /// CorrectionAck items: u8 count, then {u32, u32, u8 type, u16 index, u8 field}.
    /// The object type and its field index are renumbered; an item for a field
    /// the other build lacks is dropped.
    fn correction_ack(
        &self,
        bytes: &[u8],
        direction: live_objects::Direction,
    ) -> Result<Vec<u8>, &'static str> {
        let count = usize::from(*bytes.get(2).ok_or("invalid_correction_ack")?);
        if count > 7 || bytes.len() != 3 + 12 * count {
            return Err("invalid_correction_ack");
        }
        let mut items = Vec::new();
        for item in bytes[3..].as_chunks::<12>().0 {
            let (object_type, field) = match direction {
                live_objects::Direction::ToV212 => (
                    live_objects::type_to_v212(item[8]),
                    live_objects::field_to_v212(
                        item[8],
                        item[11],
                        self.config.squad_entries,
                        self.team_count(),
                    ),
                ),
                live_objects::Direction::ToV1 => (
                    live_objects::type_to_v1(item[8]),
                    live_objects::field_to_v1(
                        item[8],
                        item[11],
                        self.config.squad_entries,
                        self.team_count(),
                    ),
                ),
            };
            if let (Some(object_type), Some(field)) = (object_type, field) {
                let mut item = item.to_vec();
                // The object index of a remapped kind follows the remap.
                let v1_type = match direction {
                    live_objects::Direction::ToV212 => item[8],
                    live_objects::Direction::ToV1 => object_type,
                };
                let kind = live_objects::IndexKind::of_v1_type(v1_type);
                if let Some(kind) = kind {
                    let index = u16::from_be_bytes([item[9], item[10]]);
                    let index = match direction {
                        live_objects::Direction::ToV212 => self.config.indices.to_v212(kind, index),
                        live_objects::Direction::ToV1 => self.config.indices.to_v1(kind, index),
                    };
                    item[9..11].copy_from_slice(&index.to_be_bytes());
                }
                item[8] = object_type;
                item[11] = field;
                items.push(item);
            }
        }
        let mut out = bytes[..2].to_vec();
        out.push(items.len() as u8);
        items.iter().for_each(|item| out.extend(item));
        Ok(out)
    }
}

/// 2.12 MountSeat (`0228`, three u32): the vehicle (a packed handle, or
/// flagless as the client sends it), the seat, the character's packed handle.
fn mount_seat(seat: live_objects::Seat, echo: SeatMountEcho) -> Vec<u8> {
    const HANDLE_FLAG: u32 = 0x0080_0000;
    let flag = if echo == SeatMountEcho::Flagless {
        0
    } else {
        HANDLE_FLAG
    };
    let vehicle = u32::from(seat.object_type) << 24 | flag | u32::from(seat.object_index);
    let character = 3 << 24 | HANDLE_FLAG | u32::from(seat.character);
    let mut out = 0x0228u16.to_be_bytes().to_vec();
    out.extend(vehicle.to_be_bytes());
    out.extend(u32::from(seat.seat).to_be_bytes());
    out.extend(character.to_be_bytes());
    out
}

/// A v1.0 stat ID's 2.12 number. 2.12 inserted BattleExperienceRaw (3),
/// AutoMatchBonus (8), HappyHourBonus (12), TotalAwardedCash (13),
/// EnemyVehicleAssists (23) and EnemyTurretAssists (26), and appended IDs
/// from 127; only None, TotalExperience and BattleExperience keep theirs.
/// The Escalation statistics (`0x84`..=`0x89`, [`first_match::ESCALATION_STATS`])
/// have no v1.0 ID, so the engine names them by their 2.12 number and they
/// pass unchanged; only an Escalation world credits them. Other v1.0 IDs past
/// 0x78 have no 2.12 number.
pub fn stat_to_v212(v1: u8) -> Option<u8> {
    Some(match v1 {
        0..=2 => v1,
        3..=6 => v1 + 1,
        7..=9 => v1 + 2,
        0x0a..=0x12 => v1 + 4,
        0x13..=0x14 => v1 + 5,
        0x15..=0x78 => v1 + 6,
        first_match::ESCALATION_PRIMARY_OBJECTIVE_SECURED..=first_match::ESCALATION_EFK_RIBBONS => {
            v1
        }
        _ => return None,
    })
}

/// v1.0 StatUpdate (`0204`: u16 index, u8 count, count × (u8 ID, var-u32))
/// → 2.12 CharacterStats (`0215`): IDs renumbered, entries without a 2.12 ID
/// dropped (returned as `true`), then the trailing bit (`final_sheet`).
/// BattleExperienceRaw (3) is added equal to BattleExperience.
fn stats_to_v212(bytes: &[u8], final_sheet: bool) -> Result<(Vec<u8>, bool), &'static str> {
    let count = usize::from(*bytes.get(4).ok_or("invalid_v1_stats")?);
    let mut entries = Vec::new();
    let mut at = 5;
    for _ in 0..count {
        let id = *bytes.get(at).ok_or("invalid_v1_stats")?;
        let start = at + 1;
        let mut end = start;
        loop {
            let byte = *bytes.get(end).ok_or("invalid_v1_stats")?;
            end += 1;
            if byte & 0x80 == 0 {
                break;
            }
        }
        entries.push((id, &bytes[start..end]));
        at = end;
    }
    if at != bytes.len() {
        return Err("invalid_v1_stats");
    }
    let mut out = Message::CharacterStats
        .v212_id(OptIn(()))
        .to_be_bytes()
        .to_vec();
    out.extend_from_slice(&bytes[2..4]);
    let mut kept: Vec<_> = entries
        .iter()
        .filter_map(|(id, value)| stat_to_v212(*id).map(|id| (id, *value)))
        .collect();
    let dropped = kept.len() != entries.len();
    // BattleExperienceRaw (3, new in 2.12) goes with BattleExperience in the
    // scoreboard row and the full sheet: the engine keeps no pre-bonus XP.
    if !kept.iter().any(|(id, _)| *id == 3)
        && let Some(&(_, battle)) = kept.iter().find(|(id, _)| *id == 2)
    {
        kept.push((3, battle));
    }
    out.push(kept.len() as u8);
    for (id, value) in &kept {
        out.push(*id);
        out.extend_from_slice(value);
    }
    out.push(u8::from(final_sheet) << 7);
    Ok((out, dropped))
}

/// Byte offsets of packed handles in client bodies that keep their layout.
fn inbound_handles(message: Message) -> &'static [usize] {
    match message {
        Message::SquadTaggedObject
        | Message::KillSelf
        | Message::Resuscitate
        | Message::RocketLockState
        | Message::ObjectiveInteraction => &[2],
        Message::StaticResupply => &[3],
        // The vehicle first: [`Dialect::inbound`] also normalises it.
        Message::VehicleReport => &[3, 7],
        Message::Hit => &[9],
        // Vehicle and character; the seat between them is not a handle.
        Message::MountSeat | Message::DismountSeat => &[2, 10],
        _ => &[],
    }
}

/// A ground vehicle (type 1) as the engine names it in repair, collision and
/// seat checks: `0x0100_0000 | index`, without the handle flag. Other IDs
/// are unchanged.
fn flagless_ground(id: u32) -> u32 {
    if id >> 24 == 1 { id & !0x0080_0000 } else { id }
}

fn handles_at(
    bytes: &mut [u8],
    offsets: &[usize],
    convert: impl Fn(u32) -> Result<u32, &'static str>,
) -> Result<(), &'static str> {
    for &offset in offsets {
        let field = bytes
            .get_mut(offset..offset + 4)
            .ok_or("truncated_v212_handle")?;
        let value = convert(u32::from_be_bytes(
            (&*field).try_into().expect("four bytes"),
        ))?;
        field.copy_from_slice(&value.to_be_bytes());
    }
    Ok(())
}

// The sight and launch name the same vehicle, with or without the flag.
// Reject unmapped aliases (e.g. the old slot after moving 5 to 11).
fn rocket_target(id: u32, cx: live_objects::Cx<'_>) -> Result<u32, &'static str> {
    if id >> 24 != 14 {
        return cx.object_id(id);
    }
    let wire = id as u16;
    let kind = live_objects::IndexKind::Emplacement;
    let index = if let Some((only, at)) = cx.map.vehicles().emplacement_only() {
        if wire != at {
            return Err("v212_emplacement_filtered");
        }
        only
    } else {
        let index = cx.map.to_v1(kind, wire);
        if cx.map.to_v212(kind, index) != wire {
            return Err("v212_vehicle_index_taken");
        }
        index
    };
    Ok(0x0d00_0000 | (id & 0x00ff_0000) | u32::from(index))
}

fn projectile_handles(
    bytes: &[u8],
    cx: live_objects::Cx<'_>,
    guided: bool,
) -> Result<Vec<u8>, &'static str> {
    let mut src = BitIn::new(bytes);
    let mut dst = BitOut::new();
    // Opcode, ten f32, gear byte, ten power bits.
    dst.copy(&mut src, 354)?;
    let target = src.read(32)? as u32;
    // Only a guided target is optional. Keep an unrepresentable family
    // for the recorded fallback. The shooter always translates strictly.
    let target = if guided && bytes[42] == crate::infantry_rockets::GEAR_SLOT {
        rocket_target(target, cx).unwrap_or(target)
    } else {
        cx.handle(target)?
    };
    dst.write(target.into(), 32)?;
    dst.write(cx.handle(src.read(32)? as u32)?.into(), 32)?;
    dst.copy(&mut src, bytes.len() * 8 - 418)?;
    Ok(dst.finish())
}

/// Widens the 1-bit team right after the 16-bit number to 2 bits; `rest` are
/// the widths of the fields after it.
fn widen_team(bytes: &[u8], rest: &[usize]) -> Result<Vec<u8>, &'static str> {
    let mut src = BitIn::new(bytes);
    let mut dst = BitOut::new();
    dst.copy(&mut src, 16)?;
    dst.write(src.read(1)?, 2)?;
    for &width in rest {
        dst.copy(&mut src, width)?;
    }
    Ok(dst.finish())
}

/// 2.12 claim → v1.0 retail claim: identity, clan, a zero local IP, then the
/// three keys. The voice flag and the OpenPSID are not carried.
fn claim_to_v1(opt_in: OptIn, bytes: &[u8]) -> Result<Vec<u8>, &'static str> {
    let claim = first_match::ClaimReservation::decode(opt_in, bytes)?;
    let mut out = CLAIM.to_be_bytes().to_vec();
    out.extend_from_slice(claim.np_identity);
    let string = |out: &mut Vec<u8>, value: &[u8]| {
        out.extend((value.len() as u16).to_be_bytes());
        out.extend_from_slice(value);
    };
    string(&mut out, claim.clan);
    out.extend(0u32.to_be_bytes());
    for value in [claim.public_key, claim.private_key, claim.symmetric_key] {
        string(&mut out, value);
    }
    Ok(out)
}

struct Bytes<'a> {
    bytes: &'a [u8],
    pos: usize,
}
impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], &'static str> {
        let slice = self
            .bytes
            .get(self.pos..self.pos + n)
            .ok_or("invalid_v1_game_info")?;
        self.pos += n;
        Ok(slice)
    }
    fn u16(&mut self) -> Result<u16, &'static str> {
        Ok(u16::from_be_bytes(
            self.take(2)?.try_into().expect("two bytes"),
        ))
    }
    fn u32(&mut self) -> Result<u32, &'static str> {
        Ok(u32::from_be_bytes(
            self.take(4)?.try_into().expect("four bytes"),
        ))
    }
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;

//! MAG 2.12 (protocol 1793) codecs for the first-match path and the bodies the
//! private client review fully specifies. Offline only: every entry point needs
//! an [`OptIn`] and nothing in the live engine calls them.
//!
//! Field names say what is known. Where the review recorded a field's position
//! and width but not its meaning, the name says so (`unnamed_*` or `unknown_*`),
//! and callers must supply the value explicitly.
//!
//! The ObjectUpdate codec reads and writes the header and its 23-bit type mask
//! only. An update naming a type off the infantry path is refused with that
//! type's reason, and any other update with objects is refused as
//! [`OBJECT_BODIES_UNIMPLEMENTED`].
use super::{Message, OptIn};

/// Unfragmented plugin-message limit, the same as v1.0.
const MAX_MESSAGE_BYTES: usize = 1397;

fn id(message: Message, opt_in: OptIn) -> u16 {
    message.v212_id(opt_in)
}

/// MSB-first bit writer for the unaligned 2.12 bodies.
struct Bits {
    bytes: Vec<u8>,
    position: usize,
}
impl Bits {
    fn new() -> Self {
        Self {
            bytes: Vec::new(),
            position: 0,
        }
    }
    fn write(&mut self, value: u64, width: usize) -> Result<(), &'static str> {
        if width == 0 || width > 64 || (width < 64 && value >> width != 0) {
            return Err("v212_value_out_of_range");
        }
        if (self.position + width).div_ceil(8) > MAX_MESSAGE_BYTES {
            return Err("v212_message_too_long");
        }
        for shift in (0..width).rev() {
            if self.position.is_multiple_of(8) {
                self.bytes.push(0);
            }
            self.bytes[self.position / 8] |=
                (((value >> shift) & 1) as u8) << (7 - self.position % 8);
            self.position += 1;
        }
        Ok(())
    }
    fn bytes(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
        bytes.iter().try_for_each(|&b| self.write(b.into(), 8))
    }
    fn string(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
        let length = u16::try_from(bytes.len()).map_err(|_| "v212_string_too_long")?;
        self.write(length.into(), 16)?;
        self.bytes(bytes)
    }
    fn finish(self) -> Vec<u8> {
        self.bytes
    }
}

/// MSB-first bit reader. `finish` requires the rest of the final byte to be zero
/// and nothing after it.
struct Reader<'a> {
    bytes: &'a [u8],
    position: usize,
}
impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }
    fn read(&mut self, width: usize) -> Result<u64, &'static str> {
        if width == 0 || width > 64 || self.position + width > self.bytes.len() * 8 {
            return Err("truncated_v212_message");
        }
        let mut value = 0u64;
        for _ in 0..width {
            value = (value << 1)
                | u64::from((self.bytes[self.position / 8] >> (7 - self.position % 8)) & 1);
            self.position += 1;
        }
        Ok(value)
    }
    fn take(&mut self, length: usize) -> Result<&'a [u8], &'static str> {
        if !self.position.is_multiple_of(8) {
            return Err("unaligned_v212_bytes");
        }
        let start = self.position / 8;
        let slice = self
            .bytes
            .get(start..start + length)
            .ok_or("truncated_v212_message")?;
        self.position += length * 8;
        Ok(slice)
    }
    fn string(&mut self) -> Result<&'a [u8], &'static str> {
        let length = self.read(16)? as usize;
        self.take(length)
    }
    fn expect_id(&mut self, wire: u16) -> Result<(), &'static str> {
        if self.read(16)? != u64::from(wire) {
            return Err("wrong_v212_message");
        }
        Ok(())
    }
    fn finish(&mut self) -> Result<(), &'static str> {
        let end = self.position.div_ceil(8) * 8;
        if end != self.bytes.len() * 8 {
            return Err("trailing_v212_message_bytes");
        }
        if end > self.position && self.read(end - self.position)? != 0 {
            return Err("nonzero_v212_padding");
        }
        Ok(())
    }
}

/// The console's 16-byte OpenPSID, which 2.12 appends to every claim. It is a
/// **hardware identifier**: the server treats it as opaque, never requires or
/// validates a value, and never logs it. `Debug` prints `<redacted>`, and the
/// type has no `Display` or serialization. A client whose lookup failed sends
/// all zeros.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ConsoleOpenPsid {
    high: u64,
    low: u64,
}
impl ConsoleOpenPsid {
    /// The identifier in its natural byte order (high half first).
    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        let (high, low) = bytes.split_at(8);
        Self {
            high: u64::from_be_bytes(high.try_into().expect("8 bytes")),
            low: u64::from_be_bytes(low.try_into().expect("8 bytes")),
        }
    }
    pub fn to_bytes(self) -> [u8; 16] {
        let mut bytes = [0; 16];
        bytes[..8].copy_from_slice(&self.high.to_be_bytes());
        bytes[8..].copy_from_slice(&self.low.to_be_bytes());
        bytes
    }
}
impl std::fmt::Debug for ConsoleOpenPsid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<redacted>")
    }
}

/// 2.12 ClaimReservation (`0x0004`, client). Against v1.0 the u32 local IP after
/// the clan string is gone. After the three key strings come a bool that says
/// whether the console's voice port (headset) is available, then the console
/// OpenPSID: its low 8 bytes, then its high 8 bytes, each unaligned behind the
/// bool. Any bool value is accepted.
///
/// `Debug` shows only the voice flag and the string lengths: the identity, keys
/// and OpenPSID are redacted.
#[derive(Clone, PartialEq, Eq)]
pub struct ClaimReservation<'a> {
    pub np_identity: &'a [u8; 36],
    pub clan: &'a [u8],
    pub public_key: &'a [u8],
    pub private_key: &'a [u8],
    pub symmetric_key: &'a [u8],
    pub voice_port_available: bool,
    pub console_open_psid: ConsoleOpenPsid,
}
impl std::fmt::Debug for ClaimReservation<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClaimReservation")
            .field("np_identity", &format_args!("<redacted>"))
            .field("clan_bytes", &self.clan.len())
            .field("public_key_bytes", &self.public_key.len())
            .field("private_key_bytes", &self.private_key.len())
            .field("symmetric_key_bytes", &self.symmetric_key.len())
            .field("voice_port_available", &self.voice_port_available)
            .field("console_open_psid", &self.console_open_psid)
            .finish()
    }
}
impl<'a> ClaimReservation<'a> {
    pub fn decode(opt_in: OptIn, bytes: &'a [u8]) -> Result<Self, &'static str> {
        let mut r = Reader::new(bytes);
        r.expect_id(id(Message::ClaimReservation, opt_in))?;
        let np_identity = r
            .take(36)?
            .try_into()
            .map_err(|_| "invalid_np_identity_size")?;
        let clan = r.string()?;
        let public_key = r.string()?;
        let private_key = r.string()?;
        let symmetric_key = r.string()?;
        let voice_port_available = r.read(1)? != 0;
        // The low half is written first.
        let low = r.read(64)?;
        let high = r.read(64)?;
        r.finish()?;
        Ok(Self {
            np_identity,
            clan,
            public_key,
            private_key,
            symmetric_key,
            voice_port_available,
            console_open_psid: ConsoleOpenPsid { high, low },
        })
    }
    pub fn encode(&self, opt_in: OptIn) -> Result<Vec<u8>, &'static str> {
        let mut b = Bits::new();
        b.write(id(Message::ClaimReservation, opt_in).into(), 16)?;
        b.bytes(self.np_identity)?;
        for value in [
            self.clan,
            self.public_key,
            self.private_key,
            self.symmetric_key,
        ] {
            b.string(value)?;
        }
        b.write(self.voice_port_available.into(), 1)?;
        b.write(self.console_open_psid.low, 64)?;
        b.write(self.console_open_psid.high, 64)?;
        Ok(b.finish())
    }
}

/// Whether `bytes` have the shape of a 2.12 claim. This needs no opt-in: the
/// live engine uses it only to keep such a claim's OpenPSID out of its logs.
pub(crate) fn has_claim_shape(bytes: &[u8]) -> bool {
    ClaimReservation::decode(OptIn(()), bytes).is_ok()
}

/// A faction byte for a team the match does not have.
pub const NO_FACTION: u8 = 0xff;
/// The asset-faction value with which every team loads its own faction's.
pub const NO_ASSET_FACTION: i8 = -1;
/// The game type a server without match settings announces.
pub const GAME_TYPE_WITHOUT_MATCH_SETTINGS: i8 = 4;

/// 2.12 GameInfo (`0x020C`, server). It no longer carries the client index; that
/// moved to [`ClientReservationResponse`]. Every per-team member covers three
/// teams. A two-team match sends [`NO_FACTION`] and zero points for team 2;
/// [`GameInfo::two_teams`] builds one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameInfo {
    pub level_name: String,
    /// Match start time on the server clock, in milliseconds. Provisional: it
    /// takes v1.0's start-time slot, but its meaning is not fully proven.
    pub match_start_time_ms: u32,
    /// The original server sends the match's end time here. This one sends 0
    /// and a ClockEndGameTime right after the GameInfo.
    pub match_end_time_ms: u32,
    /// Faction of teams 0, 1 and 2, or [`NO_FACTION`].
    pub team_factions: [u8; 3],
    /// A faction 0..=2 here replaces the faction of every team but team 0 when
    /// the client loads vehicle equipment and abilities. The original server
    /// sends the faction that owns the level. [`NO_ASSET_FACTION`] replaces
    /// nothing.
    pub asset_faction: i8,
    /// Maximum (starting) points of teams 0, 1 and 2.
    pub maximum_points: [i16; 3],
    /// Current points of teams 0, 1 and 2.
    pub current_points: [i16; 3],
    /// The mode, or [`GAME_TYPE_WITHOUT_MATCH_SETTINGS`].
    pub game_type: i8,
    /// The level has a spawn point for a vehicle or a bunker. Only with it does
    /// the client load each team's vehicle equipment, which holds the models
    /// of the bunker miniguns and the other mounted guns with their own model.
    pub has_vehicle_spawns: bool,
}
impl GameInfo {
    const FIXED_BYTES: usize = 2 + 2 + 8 + 4 + 12 + 1 + 1;
    /// A two-team match: team 2 has no faction and zero points, the asset
    /// faction is team 1's own and the end time is 0. The level has no vehicle
    /// spawns until [`Self::with_vehicle_spawns`] says so.
    pub fn two_teams(
        level_name: String,
        match_start_time_ms: u32,
        team_factions: [u8; 2],
        maximum_points: [i16; 2],
        current_points: [i16; 2],
        game_type: i8,
    ) -> Self {
        Self {
            level_name,
            match_start_time_ms,
            match_end_time_ms: 0,
            team_factions: [team_factions[0], team_factions[1], NO_FACTION],
            asset_faction: team_factions[1] as i8,
            maximum_points: [maximum_points[0], maximum_points[1], 0],
            current_points: [current_points[0], current_points[1], 0],
            game_type,
            has_vehicle_spawns: false,
        }
    }
    /// A three-team match (Escalation): every team has a faction, which is
    /// what makes the 2.12 client build three teams, three score bars and
    /// three faction asset sets. `team_factions` maps team slots to factions
    /// in any order; each must be a distinct faction 0..=2. There is
    /// no asset faction: any would give teams 1 and 2 the same one.
    pub fn three_teams(
        level_name: String,
        match_start_time_ms: u32,
        team_factions: [u8; 3],
        maximum_points: [i16; 3],
        current_points: [i16; 3],
        game_type: i8,
    ) -> Result<Self, &'static str> {
        let mut sorted = team_factions;
        sorted.sort_unstable();
        if sorted != [0, 1, 2] {
            return Err("invalid_three_team_game_info");
        }
        Ok(Self {
            level_name,
            match_start_time_ms,
            match_end_time_ms: 0,
            team_factions,
            asset_faction: NO_ASSET_FACTION,
            maximum_points,
            current_points,
            game_type,
            has_vehicle_spawns: false,
        })
    }
    /// Whether the level has a vehicle or bunker spawn point.
    pub fn with_vehicle_spawns(mut self, has_vehicle_spawns: bool) -> Self {
        self.has_vehicle_spawns = has_vehicle_spawns;
        self
    }
    pub fn encode(&self, opt_in: OptIn) -> Result<Vec<u8>, &'static str> {
        if self.level_name.len() > MAX_MESSAGE_BYTES - Self::FIXED_BYTES {
            return Err("game_info_too_long");
        }
        let mut b = Bits::new();
        b.write(id(Message::GameInfo, opt_in).into(), 16)?;
        b.string(self.level_name.as_bytes())?;
        b.write(self.match_start_time_ms.into(), 32)?;
        b.write(self.match_end_time_ms.into(), 32)?;
        b.bytes(&self.team_factions)?;
        b.write(u64::from(self.asset_faction as u8), 8)?;
        for value in self.maximum_points.iter().chain(&self.current_points) {
            b.write(u64::from(*value as u16), 16)?;
        }
        b.write(u64::from(self.game_type as u8), 8)?;
        b.write(self.has_vehicle_spawns.into(), 8)?;
        Ok(b.finish())
    }
    pub fn decode(opt_in: OptIn, bytes: &[u8]) -> Result<Self, &'static str> {
        let mut r = Reader::new(bytes);
        r.expect_id(id(Message::GameInfo, opt_in))?;
        let level_name = std::str::from_utf8(r.string()?)
            .map_err(|_| "invalid_game_info_level_name")?
            .to_owned();
        let match_start_time_ms = r.read(32)? as u32;
        let match_end_time_ms = r.read(32)? as u32;
        let mut team_factions = [0; 3];
        for value in &mut team_factions {
            *value = r.read(8)? as u8;
        }
        let asset_faction = r.read(8)? as u8 as i8;
        let mut points = [0i16; 6];
        for value in &mut points {
            *value = r.read(16)? as u16 as i16;
        }
        let game_type = r.read(8)? as u8 as i8;
        let has_vehicle_spawns = match r.read(8)? {
            0 => false,
            1 => true,
            _ => return Err("invalid_game_info_vehicle_spawns"),
        };
        r.finish()?;
        Ok(Self {
            level_name,
            match_start_time_ms,
            match_end_time_ms,
            team_factions,
            asset_faction,
            maximum_points: [points[0], points[1], points[2]],
            current_points: [points[3], points[4], points[5]],
            game_type,
            has_vehicle_spawns,
        })
    }
}

/// New in 2.12 (`0x0005`, server): the claimant's client index, which v1.0 sent
/// inside GameInfo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientReservationResponse {
    pub client_index: u16,
}
impl ClientReservationResponse {
    pub fn encode(self, opt_in: OptIn) -> Vec<u8> {
        let mut bytes = id(Message::ClientReservationResponse, opt_in)
            .to_be_bytes()
            .to_vec();
        bytes.extend(self.client_index.to_be_bytes());
        bytes
    }
    pub fn decode(opt_in: OptIn, bytes: &[u8]) -> Result<Self, &'static str> {
        let mut r = Reader::new(bytes);
        r.expect_id(id(Message::ClientReservationResponse, opt_in))?;
        let client_index = r.read(16)? as u16;
        r.finish()?;
        Ok(Self { client_index })
    }
}

/// The server's reply to an accepted 2.12 claim, in send order: GameInfo first,
/// then the reservation response with the claimant's client index.
pub fn claim_reply(
    opt_in: OptIn,
    info: &GameInfo,
    client_index: u16,
) -> Result<[Vec<u8>; 2], &'static str> {
    Ok([
        info.encode(opt_in)?,
        ClientReservationResponse { client_index }.encode(opt_in),
    ])
}

/// Width of the 2.12 replication object-type mask (v1.0 retail uses 20).
pub const OBJECT_TYPE_BITS: usize = 23;
/// Header bits including the 16-bit message number (v1.0 retail: 148).
pub const UPDATE_HEADER_BITS: usize = 16 + 32 + 32 + 16 + OBJECT_TYPE_BITS + 32;

/// 2.12 ObjectUpdate header (`0x0008`): the v1.0 field order with a 23-bit type
/// mask. [`super::objects`] names each mask bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpdateHeader {
    pub sequence: u32,
    pub nak_sequence: u32,
    pub client_index: u16,
    pub object_type_mask: u32,
    pub timestamp_ms: u32,
}
impl UpdateHeader {
    /// Reads the header. Any update that carries objects is refused after the
    /// header is read: the 2.12 per-object schemas are unverified.
    pub fn decode(opt_in: OptIn, bytes: &[u8]) -> Result<Self, &'static str> {
        let mut r = Reader::new(bytes);
        r.expect_id(id(Message::ObjectUpdate, opt_in))?;
        let header = Self {
            sequence: r.read(32)? as u32,
            nak_sequence: r.read(32)? as u32,
            client_index: r.read(16)? as u16,
            object_type_mask: r.read(OBJECT_TYPE_BITS)? as u32,
            timestamp_ms: r.read(32)? as u32,
        };
        if header.object_type_mask != 0 {
            // Types off the infantry path are refused by name first.
            super::objects::infantry_types(opt_in, header.object_type_mask)?;
            // TODO(v212): decode infantry-path object bodies (Character 23
            // fields, GameState 12, and the v1-layout types) from their schemas.
            return Err(OBJECT_BODIES_UNIMPLEMENTED);
        }
        r.finish()?;
        Ok(header)
    }
    /// Encodes an update without objects. A nonzero mask is refused.
    pub fn encode_empty(&self, opt_in: OptIn) -> Result<Vec<u8>, &'static str> {
        if self.object_type_mask >> OBJECT_TYPE_BITS != 0 {
            return Err("v212_value_out_of_range");
        }
        if self.object_type_mask != 0 {
            super::objects::infantry_types(opt_in, self.object_type_mask)?;
            return Err(OBJECT_BODIES_UNIMPLEMENTED);
        }
        let mut b = Bits::new();
        b.write(id(Message::ObjectUpdate, opt_in).into(), 16)?;
        b.write(self.sequence.into(), 32)?;
        b.write(self.nak_sequence.into(), 32)?;
        b.write(self.client_index.into(), 16)?;
        b.write(self.object_type_mask.into(), OBJECT_TYPE_BITS)?;
        b.write(self.timestamp_ms.into(), 32)?;
        Ok(b.finish())
    }
}
/// Refusal for a 2.12 update whose objects are all on the infantry path: their
/// field lists are known, but no 2.12 object body codec exists yet.
pub const OBJECT_BODIES_UNIMPLEMENTED: &str = "v212_object_bodies_unimplemented";

/// One stat entry; v1.0 and 2.12 share this encoding.
pub use crate::protocol::StatValue;

/// The 2.12 Escalation character statistics (`docs/escalation-gameplay.md`,
/// "Rewards and statistics"). v1.0 has no such IDs, so the engine names them
/// by these 2.12 numbers and the transcoder passes them unchanged.
pub const ESCALATION_PRIMARY_OBJECTIVE_SECURED: u8 = 0x84;
pub const ESCALATION_PRIMARY_OBJECTIVE_DESECURED: u8 = 0x85;
pub const ESCALATION_ENEMY_FACTION_KILLER: u8 = 0x86;
pub const ESCALATION_QUICK_VICTORY: u8 = 0x87;
pub const ESCALATION_MVP: u8 = 0x88;
pub const ESCALATION_EFK_RIBBONS: u8 = 0x89;
/// Every Escalation statistic, (ID, 2.12 name), in ID order.
pub const ESCALATION_STATS: [(u8, &str); 6] = [
    (
        ESCALATION_PRIMARY_OBJECTIVE_SECURED,
        "EscalationPrimaryObjectiveSecured",
    ),
    (
        ESCALATION_PRIMARY_OBJECTIVE_DESECURED,
        "EscalationPrimaryObjectiveDesecured",
    ),
    (
        ESCALATION_ENEMY_FACTION_KILLER,
        "EscalationEnemyFactionKiller",
    ),
    (ESCALATION_QUICK_VICTORY, "EscalationQuickVictory"),
    (ESCALATION_MVP, "EscalationMVP"),
    (ESCALATION_EFK_RIBBONS, "EscalationEFKRibbons"),
];

/// 2.12 CharacterStats (`0x0215`, server): the v1.0 StatUpdate body with a
/// variable-length u32 per value, followed by one bool bit whose meaning is
/// not established.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CharacterStats {
    pub character_index: u16,
    pub stats: Vec<StatValue>,
    pub unnamed_trailing_flag: bool,
}
impl CharacterStats {
    pub fn encode(&self, opt_in: OptIn) -> Result<Vec<u8>, &'static str> {
        if self.character_index == u16::MAX || self.stats.is_empty() || self.stats.len() > 255 {
            return Err("invalid_stat_update");
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut b = Bits::new();
        b.write(id(Message::CharacterStats, opt_in).into(), 16)?;
        b.write(self.character_index.into(), 16)?;
        b.write(self.stats.len() as u64, 8)?;
        for entry in &self.stats {
            if !seen.insert(entry.stat) {
                return Err("duplicate_stat_update");
            }
            b.write(entry.stat.into(), 8)?;
            // Seven value bits per byte, least significant group first; the high
            // bit says another byte follows.
            let mut value = entry.value as u32;
            loop {
                let group = u64::from(value & 0x7f);
                value >>= 7;
                b.write(group | if value == 0 { 0 } else { 0x80 }, 8)?;
                if value == 0 {
                    break;
                }
            }
        }
        b.write(self.unnamed_trailing_flag.into(), 1)?;
        Ok(b.finish())
    }
    pub fn decode(opt_in: OptIn, bytes: &[u8]) -> Result<Self, &'static str> {
        let mut r = Reader::new(bytes);
        r.expect_id(id(Message::CharacterStats, opt_in))?;
        let character_index = r.read(16)? as u16;
        let count = r.read(8)? as usize;
        let mut stats = Vec::with_capacity(count);
        for _ in 0..count {
            let stat = r.read(8)? as u8;
            let mut value = 0u32;
            for group in 0.. {
                if group == 5 {
                    return Err("invalid_stat_value_encoding");
                }
                let byte = r.read(8)? as u32;
                // The fifth group holds only the top four bits of a u32.
                if group == 4 && byte & 0xf0 != 0 {
                    return Err("invalid_stat_value_encoding");
                }
                value |= (byte & 0x7f)
                    .checked_shl(7 * group)
                    .ok_or("invalid_stat_value_encoding")?;
                if byte & 0x80 == 0 {
                    break;
                }
            }
            stats.push(StatValue {
                stat,
                value: value as i32,
            });
        }
        let unnamed_trailing_flag = r.read(1)? != 0;
        r.finish()?;
        Ok(Self {
            character_index,
            stats,
            unnamed_trailing_flag,
        })
    }
}

/// 2.12 ScoreChange (`0x0219`, server): the team field is two bits wide instead
/// of one. Points (16 bits) and reason (3 bits) are unchanged.
#[derive(Clone, Copy, Debug)]
pub struct ScoreChange {
    /// Two bits on the wire: team 0, 1 or 2 (the third team in Escalation).
    pub team: u8,
    pub points: i16,
    pub reason: crate::protocol::ScoreChangeReason,
}
impl ScoreChange {
    pub fn encode(&self, opt_in: OptIn) -> Result<Vec<u8>, &'static str> {
        let mut b = Bits::new();
        b.write(id(Message::ScoreChange, opt_in).into(), 16)?;
        b.write(self.team.into(), 2)?;
        b.write(u64::from(self.points as u16), 16)?;
        b.write(self.reason as u64, 3)?;
        Ok(b.finish())
    }
}

/// 2.12 EndOfGame (`0x020D`, server): the winning team is two bits wide instead
/// of one. The major-victory bit and the u32 end time are unchanged.
#[derive(Clone, Copy, Debug)]
pub struct EndOfGame {
    /// Two bits on the wire: team 0, 1 or 2 (the third team in Escalation).
    pub winning_team: u8,
    pub major_victory: bool,
    pub end_time_ms: u32,
}
impl EndOfGame {
    pub fn encode(&self, opt_in: OptIn) -> Result<Vec<u8>, &'static str> {
        let mut b = Bits::new();
        b.write(id(Message::EndOfGame, opt_in).into(), 16)?;
        b.write(self.winning_team.into(), 2)?;
        b.write(self.major_victory.into(), 1)?;
        b.write(self.end_time_ms.into(), 32)?;
        Ok(b.finish())
    }
}

/// 2.12 Repair (`0x022F`, client): the v1.0 target, then two vectors of three
/// f32 each. What the vectors hold is not established.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Repair {
    pub target_object_id: u32,
    pub unnamed_first_vector: [f32; 3],
    pub unnamed_second_vector: [f32; 3],
}
impl Repair {
    pub const WIRE_BYTES: usize = 2 + 4 + 24;
    pub fn decode(opt_in: OptIn, bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() != Self::WIRE_BYTES {
            return Err("invalid_v212_repair_length");
        }
        let mut r = Reader::new(bytes);
        r.expect_id(id(Message::Repair, opt_in))?;
        let target_object_id = r.read(32)? as u32;
        let mut vector = || -> Result<[f32; 3], &'static str> {
            let mut values = [0.0; 3];
            for value in &mut values {
                *value = f32::from_bits(r.read(32)? as u32);
                if !value.is_finite() {
                    return Err("nonfinite_v212_repair_vector");
                }
            }
            Ok(values)
        };
        let unnamed_first_vector = vector()?;
        let unnamed_second_vector = vector()?;
        Ok(Self {
            target_object_id,
            unnamed_first_vector,
            unnamed_second_vector,
        })
    }
    pub fn encode(&self, opt_in: OptIn) -> Vec<u8> {
        let mut bytes = id(Message::Repair, opt_in).to_be_bytes().to_vec();
        bytes.extend(self.target_object_id.to_be_bytes());
        for value in self
            .unnamed_first_vector
            .iter()
            .chain(&self.unnamed_second_vector)
        {
            bytes.extend(value.to_bits().to_be_bytes());
        }
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::ScoreChangeReason;

    fn opt_in() -> OptIn {
        OptIn::from_value(Some("1")).unwrap()
    }
    fn hex(bytes: &[u8]) -> String {
        crate::protocol::encode_hex(bytes)
    }

    #[test]
    fn claim_drops_the_ip_and_appends_the_voice_flag_and_open_psid() {
        let opt_in = opt_in();
        let identity = [0x11; 36];
        // Invented identifier: high half 8000..0001, low half 0123..cdef.
        let mut psid = [0; 16];
        psid[0] = 0x80;
        psid[7] = 0x01;
        psid[8..].copy_from_slice(&0x0123_4567_89ab_cdef_u64.to_be_bytes());
        let claim = ClaimReservation {
            np_identity: &identity,
            clan: b"ab",
            public_key: b"p",
            private_key: b"",
            symmetric_key: b"sk",
            voice_port_available: true,
            console_open_psid: ConsoleOpenPsid::from_bytes(psid),
        };
        let wire = claim.encode(opt_in).unwrap();
        // id, identity, four strings (2+2, 2+1, 2+0, 2+2), then 129 bits in 17 bytes.
        assert_eq!(wire.len(), 2 + 36 + 4 + 3 + 2 + 4 + 17);
        assert_eq!(&wire[..2], &[0x00, 0x04]);
        let tail = &wire[wire.len() - 17..];
        // The flag bit, then the low half, then the high half.
        assert_eq!(hex(tail), "8091a2b3c4d5e6f7c00000000000000080");
        let decoded = ClaimReservation::decode(opt_in, &wire).unwrap();
        assert_eq!(decoded.console_open_psid.to_bytes(), psid);
        // Any flag value is accepted, and an all-zero identifier is ordinary.
        let quiet = ClaimReservation {
            voice_port_available: false,
            console_open_psid: ConsoleOpenPsid::from_bytes([0; 16]),
            ..claim.clone()
        };
        let quiet_wire = quiet.encode(opt_in).unwrap();
        assert_eq!(
            ClaimReservation::decode(opt_in, &quiet_wire).unwrap(),
            quiet
        );
        assert_eq!(ClaimReservation::decode(opt_in, &wire).unwrap(), claim);
        for length in 0..wire.len() {
            assert!(ClaimReservation::decode(opt_in, &wire[..length]).is_err());
        }
        let mut trailing = wire.clone();
        trailing.push(0);
        assert!(ClaimReservation::decode(opt_in, &trailing).is_err());
        let mut padded = wire.clone();
        *padded.last_mut().unwrap() |= 1;
        assert_eq!(
            ClaimReservation::decode(opt_in, &padded),
            Err("nonzero_v212_padding")
        );
    }

    #[test]
    fn claim_debug_never_shows_the_open_psid_identity_or_keys() {
        let identity = [0x5c; 36];
        let psid = [
            0xa1, 0xb2, 0xc3, 0xd4, 0xe5, 0xf6, 0x07, 0x18, 0x29, 0x3a, 0x4b, 0x5c, 0x6d, 0x7e,
            0x8f, 0x90,
        ];
        let claim = ClaimReservation {
            np_identity: &identity,
            clan: b"clan-secret",
            public_key: b"public-secret",
            private_key: b"private-secret",
            symmetric_key: b"symmetric-secret",
            voice_port_available: true,
            console_open_psid: ConsoleOpenPsid::from_bytes(psid),
        };
        let high = u64::from_be_bytes(psid[..8].try_into().unwrap());
        let low = u64::from_be_bytes(psid[8..].try_into().unwrap());
        for text in [
            format!("{claim:?}"),
            format!("{claim:#?}"),
            format!("{:?}", claim.console_open_psid),
        ] {
            assert!(text.contains("<redacted>"), "{text}");
            let lower = text.to_lowercase();
            for leak in [
                format!("{high}"),
                format!("{low}"),
                format!("{high:x}"),
                format!("{low:x}"),
                format!("{psid:?}"),
                format!("{:?}", &psid[..8]),
                format!("{:?}", &psid[8..]),
                crate::protocol::encode_hex(&psid),
                psid[0].to_string(),
                psid[15].to_string(),
                format!("{:?}", &identity[..4]),
                "secret".into(),
            ] {
                assert!(!lower.contains(&leak.to_lowercase()), "{leak} in {text}");
            }
        }
    }

    #[test]
    fn a_v1_claim_with_its_ip_is_not_a_212_claim() {
        // A v1.0 claim: identity, clan, the u32 IP, then three key strings.
        let mut v1 = vec![0x00, 0x04];
        v1.extend([0x22; 36]);
        v1.extend([0, 1, b'c']);
        v1.extend([10, 0, 0, 1]);
        v1.extend([0, 1, b'p', 0, 1, b'q', 0, 1, b'r']);
        assert!(ClaimReservation::decode(opt_in(), &v1).is_err());
    }

    #[test]
    fn game_info_then_reservation_response_in_send_order() {
        let opt_in = opt_in();
        let info = GameInfo {
            level_name: "synthetic".into(),
            match_start_time_ms: 0x0102_0304,
            match_end_time_ms: 0xa0b0_c0d0,
            team_factions: [1, 2, 3],
            asset_faction: 4,
            maximum_points: [-1, 2, -3],
            current_points: [4, -5, 6],
            game_type: -2,
            has_vehicle_spawns: true,
        };
        let [first, second] = claim_reply(opt_in, &info, 0x0102).unwrap();
        assert_eq!(&first[..2], &[0x02, 0x0c]);
        assert_eq!(first.len(), GameInfo::FIXED_BYTES + "synthetic".len());
        assert_eq!(
            hex(&first[2 + 2 + 9..]),
            "01020304a0b0c0d001020304ffff0002fffd0004fffb0006fe01"
        );
        assert_eq!(GameInfo::decode(opt_in, &first).unwrap(), info);
        assert_eq!(hex(&second), "00050102");
        assert_eq!(
            ClientReservationResponse::decode(opt_in, &second).unwrap(),
            ClientReservationResponse {
                client_index: 0x0102
            }
        );
        // A two-team match leaves team 2 without a faction or points.
        let two = GameInfo::two_teams("synthetic".into(), 9, [0, 1], [300, 300], [250, 300], 2);
        assert_eq!(two.team_factions, [0, 1, NO_FACTION]);
        assert_eq!((two.maximum_points[2], two.current_points[2]), (0, 0));
        assert_eq!((two.match_end_time_ms, two.has_vehicle_spawns), (0, false));
        let wire = two.encode(opt_in).unwrap();
        assert_eq!(
            hex(&wire[2 + 2 + 9..]),
            "000000090000000000 01ff01 012c012c0000 00fa012c0000 0200".replace(' ', "")
        );
        // The last byte is the level's vehicle spawns: 1 or 0, nothing else.
        let vehicles = two.clone().with_vehicle_spawns(true);
        let mut wire_vehicles = vehicles.encode(opt_in).unwrap();
        let last = wire.len() - 1;
        assert_eq!(wire_vehicles[..last], wire[..last]);
        assert_eq!((wire[last], wire_vehicles[last]), (0, 1));
        assert_eq!(GameInfo::decode(opt_in, &wire_vehicles).unwrap(), vehicles);
        wire_vehicles[last] = 2;
        assert_eq!(
            GameInfo::decode(opt_in, &wire_vehicles),
            Err("invalid_game_info_vehicle_spawns")
        );
        let none = GameInfo {
            asset_faction: NO_ASSET_FACTION,
            game_type: GAME_TYPE_WITHOUT_MATCH_SETTINGS,
            ..two
        };
        assert_eq!(
            GameInfo::decode(opt_in, &none.encode(opt_in).unwrap()).unwrap(),
            none
        );
        // v1.0 GameInfo was 0x0005; the 2.12 reservation response is not it.
        assert!(GameInfo::decode(opt_in, &second).is_err());
        assert!(ClientReservationResponse::decode(opt_in, &[0x00, 0x05, 0x01]).is_err());
        assert!(ClientReservationResponse::decode(opt_in, &[0x00, 0x05, 1, 2, 3]).is_err());
        let long = GameInfo {
            level_name: "x".repeat(MAX_MESSAGE_BYTES),
            ..info
        };
        assert_eq!(long.encode(opt_in), Err("game_info_too_long"));
    }

    #[test]
    fn object_update_header_has_a_23_bit_mask_and_refuses_objects() {
        let opt_in = opt_in();
        assert_eq!(UPDATE_HEADER_BITS, 151);
        let header = UpdateHeader {
            sequence: 7,
            nak_sequence: 6,
            client_index: 0x0102,
            object_type_mask: 0,
            timestamp_ms: 0xdead_beef,
        };
        let wire = header.encode_empty(opt_in).unwrap();
        assert_eq!(wire.len(), 19);
        assert_eq!(hex(&wire), "000800000007000000060102000001bd5b7dde");
        assert_eq!(UpdateHeader::decode(opt_in, &wire).unwrap(), header);
        // The highest mask bit is bit 22 (GroundDrone); bit 23 does not fit.
        let top = UpdateHeader {
            object_type_mask: 1 << 22,
            ..header
        };
        assert_eq!(top.encode_empty(opt_in), Err("v212_object_type_new"));
        let character = UpdateHeader {
            object_type_mask: 1 << 3,
            ..header
        };
        assert_eq!(
            character.encode_empty(opt_in),
            Err(OBJECT_BODIES_UNIMPLEMENTED)
        );
        let wide = UpdateHeader {
            object_type_mask: 1 << 23,
            ..header
        };
        assert_eq!(wide.encode_empty(opt_in), Err("v212_value_out_of_range"));
        // A header announcing an object is read, then refused visibly.
        let mut with_object = wire.clone();
        // The mask's lowest bit (AiSquad) is the second-to-last bit of byte 14,
        // and Character (bit 3) is the fifth-to-last.
        with_object[14] |= 0x02;
        assert_eq!(
            UpdateHeader::decode(opt_in, &with_object),
            Err("v212_object_schema_unverified")
        );
        let mut with_character = wire.clone();
        with_character[14] |= 0x10;
        assert_eq!(
            UpdateHeader::decode(opt_in, &with_character),
            Err(OBJECT_BODIES_UNIMPLEMENTED)
        );
        // A v1.0 empty update (20-bit mask, 148 bits) is not a 2.12 header.
        let v1_empty = crate::replication::ObjectUpdate {
            header: crate::replication::UpdateHeader {
                sequence: 7,
                nak_sequence: 6,
                client_index: 0x0102,
                object_type_mask: 0,
                timestamp_ms: 0xdead_beef,
            },
            wire: &[],
        }
        .encode_empty_with_profile(
            crate::wire_profile::WireProfileCatalog::embedded()
                .profile(20231)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(v1_empty.len(), 19);
        assert!(UpdateHeader::decode(opt_in, &v1_empty).is_err());
        let mut padded = wire;
        padded[18] |= 1;
        assert_eq!(
            UpdateHeader::decode(opt_in, &padded),
            Err("nonzero_v212_padding")
        );
    }

    #[test]
    fn character_stats_append_one_bit_after_the_v1_body() {
        let opt_in = opt_in();
        let stats = CharacterStats {
            character_index: 3,
            stats: vec![
                StatValue {
                    stat: 2,
                    value: 300,
                },
                StatValue { stat: 9, value: 5 },
            ],
            unnamed_trailing_flag: true,
        };
        let wire = stats.encode(opt_in).unwrap();
        let v1 = crate::protocol::StatUpdate {
            character_index: 3,
            stats: stats.stats.clone(),
        }
        .encode_with_profile(
            crate::wire_profile::WireProfileCatalog::embedded()
                .profile(20231)
                .unwrap(),
        )
        .unwrap();
        // Same body after the number, plus one byte holding the flag bit.
        assert_eq!(&wire[..2], &[0x02, 0x15]);
        assert_eq!(&wire[2..wire.len() - 1], &v1[2..]);
        assert_eq!(*wire.last().unwrap(), 0x80);
        assert_eq!(CharacterStats::decode(opt_in, &wire).unwrap(), stats);
        let cleared = CharacterStats {
            unnamed_trailing_flag: false,
            ..stats.clone()
        };
        assert_eq!(*cleared.encode(opt_in).unwrap().last().unwrap(), 0x00);
        // The v1.0 body without the flag byte is truncated under 2.12.
        let mut short = v1.clone();
        short[..2].copy_from_slice(&[0x02, 0x15]);
        assert!(CharacterStats::decode(opt_in, &short).is_err());
        let largest = CharacterStats {
            stats: vec![StatValue { stat: 1, value: -1 }],
            ..stats.clone()
        };
        let mut wire = largest.encode(opt_in).unwrap();
        assert_eq!(CharacterStats::decode(opt_in, &wire).unwrap(), largest);
        // ff ff ff ff 0f is u32::MAX; a fifth group above four bits overflows.
        assert_eq!(&wire[6..11], &[0xff, 0xff, 0xff, 0xff, 0x0f]);
        wire[10] = 0x1f;
        assert_eq!(
            CharacterStats::decode(opt_in, &wire),
            Err("invalid_stat_value_encoding")
        );
        let duplicate = CharacterStats {
            stats: vec![StatValue { stat: 1, value: 1 }; 2],
            ..stats
        };
        assert_eq!(duplicate.encode(opt_in), Err("duplicate_stat_update"));
    }

    #[test]
    fn score_change_and_end_of_game_widen_the_team_to_two_bits() {
        let opt_in = opt_in();
        let score = ScoreChange {
            team: 2,
            points: -2,
            reason: ScoreChangeReason::Death,
        };
        // 0x0219, then 10 | 1111111111111110 | 110 in five bytes (37 bits).
        assert_eq!(hex(&score.encode(opt_in).unwrap()), "0219bfffb0");
        let too_wide = ScoreChange { team: 4, ..score };
        assert_eq!(too_wide.encode(opt_in), Err("v212_value_out_of_range"));
        let end = EndOfGame {
            winning_team: 3,
            major_victory: true,
            end_time_ms: 0x8000_0001,
        };
        // 0x020D, then 11 | 1 | 32 time bits in seven bytes (51 bits).
        assert_eq!(hex(&end.encode(opt_in).unwrap()), "020df000000020");
        let too_wide = EndOfGame {
            winning_team: 4,
            ..end
        };
        assert_eq!(too_wide.encode(opt_in), Err("v212_value_out_of_range"));
    }

    #[test]
    fn repair_carries_two_vectors_after_the_target() {
        let opt_in = opt_in();
        let repair = Repair {
            target_object_id: 0x0e80_0005,
            unnamed_first_vector: [1.0, -2.5, 0.0],
            unnamed_second_vector: [0.0, 1.0, 0.0],
        };
        let wire = repair.encode(opt_in);
        assert_eq!(wire.len(), 30);
        assert_eq!(&wire[..6], &[0x02, 0x2f, 0x0e, 0x80, 0x00, 0x05]);
        assert_eq!(Repair::decode(opt_in, &wire).unwrap(), repair);
        // The v1.0 four-byte body is refused, as is any other length.
        assert_eq!(
            Repair::decode(opt_in, &[0x02, 0x2f, 0x0e, 0x80, 0x00, 0x05]),
            Err("invalid_v212_repair_length")
        );
        let mut nan = wire.clone();
        nan[6..10].copy_from_slice(&f32::NAN.to_bits().to_be_bytes());
        assert_eq!(
            Repair::decode(opt_in, &nan),
            Err("nonfinite_v212_repair_vector")
        );
        let mut v1_number = wire;
        v1_number[..2].copy_from_slice(&[0x02, 0x1d]);
        assert_eq!(
            Repair::decode(opt_in, &v1_number),
            Err("wrong_v212_message")
        );
    }
}

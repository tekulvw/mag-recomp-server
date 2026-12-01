//! Build primitives proven from original artifacts. Object body compatibility
//! and the retail stats runtime guard remain unvalidated.
use serde::Deserialize;
use std::{collections::BTreeMap, io, path::Path};

#[derive(Clone, Copy, Debug, Deserialize, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StatEncoding {
    FixedBeI32,
    UnsignedContinuationU32,
}

/// Retail NetDataMagInfo appends byte members at source offsets0x0A/0x0B.
/// Their meanings are unproved; neutral constructor values come from disk.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MagInfoExtensionDefaults {
    pub member_0a: u8,
    pub member_0b: u8,
}

/// Protocol numbers the lobby and DME exchange in ProtocolInfo (0x0002). The
/// application ID alone does not identify a gameplay wire format: retail v1.0
/// and 2.12 share application 20231, and 2.12 renumbers and reshapes most
/// gameplay messages.
pub const PROTOTYPE_PROTOCOL: u32 = 1725;
pub const RETAIL_V1_PROTOCOL: u32 = 1740;
pub const RETAIL_V212_PROTOCOL: u32 = 1793;
/// Bridge error for an event from a client whose ProtocolInfo was refused.
pub const CLIENT_PROTOCOL_REFUSED: &str = "client_protocol_refused";

/// Why no gameplay wire profile serves a requested protocol. Every refusal is
/// explicit; a caller never falls back to another protocol's message table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtocolRefusal {
    /// Protocol 1793 (MAG 2.12) has no wire profile of its own. It is refused
    /// unless the operator enabled the live transcoder
    /// (`MAG_GAMEPLAY_PROTOCOL_1793=1`, `protocol_v212::live`), which serves it
    /// in front of the v1.0 retail profile.
    Retail212Incomplete,
    /// The application/protocol pair names no known build.
    Unsupported,
}
impl ProtocolRefusal {
    pub fn code(self) -> &'static str {
        match self {
            Self::Retail212Incomplete => "gameplay_protocol_1793_unsupported",
            Self::Unsupported => "unsupported_gameplay_protocol",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WireProfile {
    application_id: u32,
    object_type_bits: usize,
    inventory_item_bits: usize,
    stat_encoding: StatEncoding,
    mag_info_extension: Option<MagInfoExtensionDefaults>,
    /// The world's team count. Two for every catalog profile; three only in
    /// an Escalation world behind the 2.12 transcoder (see [`Self::with_team_count`]).
    teams: crate::teams::TeamCount,
}
impl WireProfile {
    /// Legacy/test compatibility loads the same embedded JSON parameters.
    /// Production runtime loads a disk catalog once and passes its value explicitly.
    pub fn prototype() -> Self {
        WireProfileCatalog::embedded()
            .profile(20230)
            .expect("prototype wire profile")
    }
    pub fn application_id(self) -> u32 {
        self.application_id
    }
    /// The ProtocolInfo value this profile's clients report.
    pub fn protocol(self) -> u32 {
        legacy_protocol(self.application_id).expect("catalog profiles have a known protocol")
    }
    pub fn object_type_bits(self) -> usize {
        self.object_type_bits
    }
    pub fn header_bits(self) -> usize {
        128 + self.object_type_bits
    }
    pub fn inventory_item_bits(self) -> usize {
        self.inventory_item_bits
    }
    pub fn stat_encoding(self) -> StatEncoding {
        self.stat_encoding
    }
    pub fn mag_info_extension(self) -> Option<MagInfoExtensionDefaults> {
        self.mag_info_extension
    }
    /// This profile for a world with `teams` teams.
    ///
    /// A three-team world (Escalation, protocol 1793 only) writes the
    /// team-bearing fields in an internal three-team format the 2.12
    /// transcoder copies instead of widening (`docs/three-team-design.md`):
    /// 2-bit CharacterInfo, ScoreChange and EndOfGame teams, a 12-field
    /// GameState, a 64-bit objective StateActor and a GameInfo trailer. That
    /// format only exists between the engine and the transcoder, so three
    /// teams are refused for any profile but the retail one the transcoder
    /// fronts. Two teams leave the profile as it is.
    pub fn with_team_count(mut self, teams: crate::teams::TeamCount) -> Result<Self, &'static str> {
        if teams == crate::teams::TeamCount::THREE && self.application_id != 20231 {
            return Err("three_teams_require_retail_wire");
        }
        self.teams = teams;
        Ok(self)
    }
    pub fn team_count(self) -> crate::teams::TeamCount {
        self.teams
    }
    /// Whether this is a three-team world's internal format.
    pub fn three_teams(self) -> bool {
        self.teams == crate::teams::TeamCount::THREE
    }
    /// Width of the CharacterInfo, ScoreChange and EndOfGame team fields: 1
    /// (v1.0), or 2 in a three-team world.
    pub fn team_bits(self) -> usize {
        if self.three_teams() { 2 } else { 1 }
    }
    /// Fields of the GameState object: v1.0's 10, or 2.12's 12 (team 2's
    /// player and vehicle deadlines at 9 and 10, flags at 11) in a three-team
    /// world. Team `t`'s deadlines are fields `5 + 2t` and `6 + 2t` in both.
    pub fn game_state_fields(self) -> usize {
        if self.three_teams() { 12 } else { 10 }
    }
    /// Retail inserted NetMessageKeepAlive at 0x0003, moving every DME game
    /// message from prototype 0x0003..=0x0010 up by one (original retail mage_g.elf;
    /// docs/protocol/retail-join/DME-MESSAGE-IDS.md). Gameplay messages from 0x01FB are unchanged.
    fn app_message_shift(self) -> u16 {
        u16::from(self.application_id == 20231)
    }
    /// Wire number of a prototype-numbered DME game message.
    pub fn wire_message_type(self, prototype: u16) -> u16 {
        if (0x0003..=0x0010).contains(&prototype) {
            prototype + self.app_message_shift()
        } else {
            prototype
        }
    }
    /// Prototype number of a client-to-server wire message, or `None` for numbers
    /// this build assigns to something other than a DME game message (retail 0x0003).
    pub fn prototype_message_type(self, wire: u16) -> Option<u16> {
        if self.app_message_shift() == 0 {
            return Some(wire);
        }
        match wire {
            0x0003 => None,
            0x0004..=0x0011 => Some(wire - 1),
            _ => Some(wire),
        }
    }
    /// Only the prototype catalogs have verified numeric item bindings. Retail
    /// authored list-local ordinals cannot be used as wire IDs. This contains an
    /// unproven crash hypothesis; it does not prove a safe empty-inventory fallback.
    pub fn catalog_item_ids_valid(self) -> bool {
        self.application_id == 20230
    }
    /// Retail requires a ProtocolInfo exchange (0x0002) before the client claims.
    pub fn requires_protocol_info(self) -> bool {
        self.app_message_shift() != 0
    }
}
impl Default for WireProfile {
    fn default() -> Self {
        Self::prototype()
    }
}

#[derive(Clone)]
pub struct WireProfileCatalog {
    profiles: BTreeMap<u32, WireProfile>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    schema_version: u8,
    profiles: Vec<Entry>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    build: String,
    application_id: u32,
    object_type_bits: usize,
    inventory_item_bits: usize,
    stat_encoding: StatEncoding,
    #[serde(default)]
    mag_info_extension: Option<MagInfoExtensionDefaults>,
    evidence: String,
}
impl WireProfileCatalog {
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::from_json(&std::fs::read_to_string(path)?)
    }
    pub fn from_json(json: &str) -> io::Result<Self> {
        let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid_wire_profile_catalog");
        let file: File = serde_json::from_str(json).map_err(|_| invalid())?;
        if file.schema_version != 1 || file.profiles.is_empty() || file.profiles.len() > 2 {
            return Err(invalid());
        }
        let mut profiles = BTreeMap::new();
        for e in file.profiles {
            let matches = matches!(
                (
                    e.build.as_str(),
                    e.application_id,
                    e.object_type_bits,
                    e.inventory_item_bits,
                    e.stat_encoding
                ),
                ("prototype", 20230, 19, 10, StatEncoding::FixedBeI32)
                    | (
                        "retail",
                        20231,
                        20,
                        12,
                        StatEncoding::UnsignedContinuationU32
                    )
            );
            if !matches
                || (e.application_id == 20231) != e.mag_info_extension.is_some()
                || !(19..=20).contains(&e.object_type_bits)
                || !(10..=12).contains(&e.inventory_item_bits)
                || e.evidence.is_empty()
            {
                return Err(invalid());
            }
            let value = WireProfile {
                application_id: e.application_id,
                object_type_bits: e.object_type_bits,
                inventory_item_bits: e.inventory_item_bits,
                stat_encoding: e.stat_encoding,
                mag_info_extension: e.mag_info_extension,
                teams: crate::teams::TeamCount::TWO,
            };
            if profiles.insert(e.application_id, value).is_some() {
                return Err(invalid());
            }
        }
        Ok(Self { profiles })
    }
    /// Select the gameplay profile for a client's application and protocol.
    /// Only the v1.0 retail (1740) and prototype (1725) formats are complete;
    /// MAG 2.12 (1793) is refused rather than decoded with the v1.0 table.
    pub fn profile_for_protocol(
        &self,
        application_id: u32,
        protocol: u32,
    ) -> Result<WireProfile, ProtocolRefusal> {
        if let Some(refusal) = protocol_refusal(application_id, Some(protocol)) {
            return Err(refusal);
        }
        self.profile(application_id)
            .map_err(|_| ProtocolRefusal::Unsupported)
    }
    pub fn profile(&self, application_id: u32) -> Result<WireProfile, &'static str> {
        self.profiles
            .get(&application_id)
            .copied()
            .ok_or("unsupported_application_wire_profile")
    }
    pub(crate) fn embedded() -> Self {
        Self::from_json(include_str!("../data/synthetic-wire-profiles.json"))
            .expect("valid embedded compatibility catalog")
    }
}
pub fn default_application_id() -> u32 {
    20230
}
/// The protocol a bridge request implies when it names only an application.
/// Older bridges never send a protocol; they only ever served these formats.
/// Why a bridge-named protocol cannot be served, or `None` when it is the
/// application's legacy protocol or the bridge named none.
pub fn protocol_refusal(application_id: u32, protocol: Option<u32>) -> Option<ProtocolRefusal> {
    let protocol = protocol?;
    if application_id == 20231 && protocol == RETAIL_V212_PROTOCOL {
        Some(ProtocolRefusal::Retail212Incomplete)
    } else if legacy_protocol(application_id) != Some(protocol) {
        Some(ProtocolRefusal::Unsupported)
    } else {
        None
    }
}
pub fn legacy_protocol(application_id: u32) -> Option<u32> {
    match application_id {
        20230 => Some(PROTOTYPE_PROTOCOL),
        20231 => Some(RETAIL_V1_PROTOCOL),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_selection_uses_the_protocol_not_only_the_application() {
        let catalog = WireProfileCatalog::embedded();
        let retail = catalog.profile_for_protocol(20231, 1740).unwrap();
        assert_eq!(retail, catalog.profile(20231).unwrap());
        assert_eq!(retail.protocol(), RETAIL_V1_PROTOCOL);
        let prototype = catalog.profile_for_protocol(20230, 1725).unwrap();
        assert_eq!(prototype, catalog.profile(20230).unwrap());
        assert_eq!(prototype.protocol(), PROTOTYPE_PROTOCOL);
        // 2.12 shares application 20231 and must never fall back to v1.0.
        assert_eq!(
            catalog.profile_for_protocol(20231, 1793),
            Err(ProtocolRefusal::Retail212Incomplete)
        );
        assert_eq!(
            ProtocolRefusal::Retail212Incomplete.code(),
            "gameplay_protocol_1793_unsupported"
        );
        for (application, protocol) in [(20231, 1725), (20230, 1740), (20230, 1793), (20231, 0)] {
            assert_eq!(
                catalog.profile_for_protocol(application, protocol),
                Err(ProtocolRefusal::Unsupported),
                "{application}/{protocol}"
            );
        }
    }

    #[test]
    fn three_teams_are_only_the_retail_profile_and_change_nothing_else() {
        use crate::teams::TeamCount;
        let catalog = WireProfileCatalog::embedded();
        let retail = catalog.profile(20231).unwrap();
        assert_eq!(retail.team_count(), TeamCount::TWO);
        assert_eq!((retail.team_bits(), retail.game_state_fields()), (1, 10));
        // Two teams are the catalog profile itself.
        assert_eq!(retail.with_team_count(TeamCount::TWO), Ok(retail));
        let three = retail.with_team_count(TeamCount::THREE).unwrap();
        assert!(three.three_teams());
        assert_eq!((three.team_bits(), three.game_state_fields()), (2, 12));
        assert_eq!(
            (
                three.application_id(),
                three.header_bits(),
                three.inventory_item_bits(),
                three.protocol()
            ),
            (
                retail.application_id(),
                retail.header_bits(),
                retail.inventory_item_bits(),
                retail.protocol()
            )
        );
        assert_eq!(three.with_team_count(TeamCount::TWO), Ok(retail));
        assert_eq!(
            catalog
                .profile(20230)
                .unwrap()
                .with_team_count(TeamCount::THREE),
            Err("three_teams_require_retail_wire")
        );
    }

    #[test]
    fn retail_only_catalog_needs_no_prototype_entry() {
        let mut value: serde_json::Value =
            serde_json::from_str(include_str!("../data/synthetic-wire-profiles.json")).unwrap();
        let retail = value["profiles"][1].clone();
        value["profiles"] = serde_json::json!([retail]);
        let catalog = WireProfileCatalog::from_json(&value.to_string()).unwrap();
        assert_eq!(catalog.profile(20231).unwrap().inventory_item_bits(), 12);
        assert_eq!(
            catalog.profile(20230),
            Err("unsupported_application_wire_profile")
        );
    }
}

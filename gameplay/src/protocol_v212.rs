//! MAG 2.12 (protocol 1793) gameplay message numbering.
//!
//! 2.12 keeps application 20231 but renumbers almost every gameplay message,
//! and the shift is not a constant offset. Many v1.0 numbers name a different
//! 2.12 message (v1.0 `0x0217` DisMountSeat is 2.12 TaggedObject), so this is an
//! explicit table and every lookup that misses fails closed.
//!
//! Every lookup needs an [`OptIn`], which exists only when the operator sets
//! `MAG_GAMEPLAY_PROTOCOL_1793=1`. With it, [`live`] serves 1793 worlds in
//! front of the unchanged v1.0 engine; without it the engine keeps refusing
//! 1793 (`wire_profile::ProtocolRefusal::Retail212Incomplete`). See
//! `docs/retail-v212-integration.md`.
//!
//! The table covers every message the gameplay server handles for v1.0. IDs
//! come from a private review of the 2.12 client's message constructors and
//! serializers; only the numbers and the body status are recorded here.

pub mod first_match;
pub mod follow;
pub mod hold;
pub mod live;
pub mod live_objects;
pub mod live_vehicles;
pub mod objects;

/// Environment switch for the offline 2.12 gameplay tables. Only `1` enables it.
pub const OPT_IN_ENV: &str = "MAG_GAMEPLAY_PROTOCOL_1793";

/// Evidence that the operator explicitly enabled the offline 2.12 tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptIn(());
impl OptIn {
    pub fn from_env() -> Result<Self, &'static str> {
        Self::from_value(std::env::var(OPT_IN_ENV).ok().as_deref())
    }
    /// The switch value as read from the environment; anything but `1` is off.
    pub fn from_value(value: Option<&str>) -> Result<Self, &'static str> {
        match value {
            Some("1") => Ok(Self(())),
            _ => Err("gameplay_protocol_1793_disabled"),
        }
    }
}

/// Which side sends a message. A number can mean different messages in the two
/// directions (2.12 `0x020F` is Death from the server, v1.0 `0x020F` is Hit from
/// the client), so every lookup names its direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sender {
    Client,
    Server,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Senders {
    Client,
    Server,
    Both,
}
impl Senders {
    fn includes(self, sender: Sender) -> bool {
        matches!(
            (self, sender),
            (Self::Both, _) | (Self::Client, Sender::Client) | (Self::Server, Sender::Server)
        )
    }
}

/// How a 2.12 body relates to its v1.0 body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body {
    /// Same fields and widths; only the number may differ.
    Same,
    /// Fields differ; it needs its own 2.12 codec.
    Changed,
    /// No v1.0 counterpart.
    New,
}

/// Every gameplay message the server handles, named once for both protocols.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Message {
    ProtocolInfo,
    KeepAlive,
    ClaimReservation,
    GameInfo,
    ClientReservationResponse,
    ClientReady,
    EnterGame,
    ObjectUpdate,
    CorrectionAck,
    TimeRequest,
    TimeResponse,
    PluginId,
    SquadTaggedObject,
    SquadPlatoonFrago,
    ChangePlayerSquad,
    ChangePlayerSquadResult,
    ChangePlayerNominations,
    PingRequest,
    PingResponse,
    StaticResupply,
    VehicleReport,
    Hit,
    FireGrenade,
    ConfirmRespawn,
    CancelRespawn,
    CancelRespawnResult,
    KillSelf,
    MountSeat,
    DismountSeat,
    SquadSpawnSelection,
    CharacterSpawnSelection,
    SquadWaypoint,
    Heal,
    Resuscitate,
    Repair,
    RocketLockState,
    CommandAbility,
    StrategicAbility,
    SelectLoadout,
    VoiceCategory,
    ObjectiveInteraction,
    EndOfGame,
    Death,
    PlayerBlinded,
    CharacterStats,
    CharacterStatsComplete,
    ScoreChange,
}

#[derive(Clone, Copy, Debug)]
struct Row {
    message: Message,
    v1: Option<u16>,
    v212: u16,
    senders: Senders,
    body: Body,
    /// Identified by more than one independent path, or by an identical serializer.
    /// `false` marks a provisional entry that needs a live capture.
    verified: bool,
}
const fn row(message: Message, v1: u16, v212: u16, senders: Senders, body: Body) -> Row {
    Row {
        message,
        v1: Some(v1),
        v212,
        senders,
        body,
        verified: true,
    }
}

use Body::{Changed, New, Same};
use Message as M;
use Senders::{Both, Client, Server};

const TABLE: &[Row] = &[
    // DME session level: numbers are unchanged except GameInfo.
    row(M::ProtocolInfo, 0x0002, 0x0002, Both, Same),
    row(M::KeepAlive, 0x0003, 0x0003, Client, Same),
    row(M::ClaimReservation, 0x0004, 0x0004, Client, Changed),
    row(M::GameInfo, 0x0005, 0x020c, Server, Changed),
    Row {
        message: M::ClientReservationResponse,
        v1: None,
        v212: 0x0005,
        senders: Server,
        body: New,
        verified: true,
    },
    row(M::ClientReady, 0x0006, 0x0006, Client, Same),
    row(M::EnterGame, 0x0007, 0x0007, Client, Same),
    row(M::ObjectUpdate, 0x0008, 0x0008, Both, Changed),
    row(M::CorrectionAck, 0x0009, 0x0009, Both, Same),
    row(M::TimeRequest, 0x000b, 0x000b, Client, Same),
    row(M::TimeResponse, 0x000c, 0x000c, Server, Same),
    row(M::PluginId, 0x0011, 0x0011, Both, Same),
    // In-match, client to server.
    row(M::SquadTaggedObject, 0x0206, 0x0217, Client, Same),
    // Provisional: the 2.12 frago is constructed with the TaggedObject number.
    // `lookup` separates the two by body length until a capture proves the wire.
    Row {
        message: M::SquadPlatoonFrago,
        v1: None,
        v212: 0x0217,
        senders: Client,
        body: New,
        verified: false,
    },
    row(M::ChangePlayerSquad, 0x0202, 0x0213, Client, Same),
    row(M::ChangePlayerNominations, 0x0243, 0x025b, Client, Same),
    row(M::PingRequest, 0x0208, 0x021a, Client, Same),
    row(M::StaticResupply, 0x020b, 0x021d, Client, Same),
    row(M::VehicleReport, 0x020d, 0x021f, Client, Same),
    row(M::Hit, 0x020f, 0x0221, Client, Same),
    row(M::FireGrenade, 0x0210, 0x0222, Client, Same),
    row(M::ConfirmRespawn, 0x0211, 0x0223, Client, Same),
    row(M::CancelRespawn, 0x0213, 0x0225, Client, Same),
    // The admin path sends KillSelf to the client, too.
    row(M::KillSelf, 0x0215, 0x0227, Both, Same),
    row(M::MountSeat, 0x0216, 0x0228, Client, Same),
    row(M::DismountSeat, 0x0217, 0x0229, Client, Same),
    row(M::SquadSpawnSelection, 0x0218, 0x022a, Client, Same),
    row(M::CharacterSpawnSelection, 0x0219, 0x022b, Client, Same),
    row(M::SquadWaypoint, 0x021a, 0x022c, Client, Same),
    row(M::Heal, 0x021b, 0x022d, Client, Same),
    row(M::Resuscitate, 0x021c, 0x022e, Client, Same),
    row(M::Repair, 0x021d, 0x022f, Client, Changed),
    row(M::RocketLockState, 0x0229, 0x023d, Client, Same),
    row(M::CommandAbility, 0x0248, 0x0260, Client, Same),
    row(M::StrategicAbility, 0x0249, 0x0261, Client, Same),
    row(M::SelectLoadout, 0x0252, 0x026a, Client, Same),
    row(M::VoiceCategory, 0x0259, 0x0271, Client, Same),
    // Objective requests and their ack/nak share one unchanged number.
    row(M::ObjectiveInteraction, 0x03ea, 0x03ea, Both, Same),
    // In-match, server to client.
    row(M::EndOfGame, 0x01fe, 0x020d, Server, Changed),
    // Death also carries the revive notification.
    row(M::Death, 0x01ff, 0x020f, Server, Same),
    row(M::PlayerBlinded, 0x0200, 0x0210, Server, Same),
    row(M::ChangePlayerSquadResult, 0x0203, 0x0214, Server, Same),
    row(M::CharacterStats, 0x0204, 0x0215, Server, Changed),
    row(M::CharacterStatsComplete, 0x0205, 0x0216, Server, Same),
    row(M::ScoreChange, 0x0207, 0x0219, Server, Changed),
    row(M::PingResponse, 0x0209, 0x021b, Server, Same),
    row(M::CancelRespawnResult, 0x0214, 0x0226, Server, Same),
];

/// Body length after the 2-byte number that tells a 2.12 `0x0217` TaggedObject
/// (one u32) from a SquadPlatoonFrago (u32 + u16). Provisional.
pub const TAGGED_OBJECT_BODY_BYTES: usize = 4;
pub const PLATOON_FRAGO_BODY_BYTES: usize = 6;
const SHARED_TAG_FRAGO_ID: u16 = 0x0217;

impl Message {
    fn row(self) -> &'static Row {
        TABLE
            .iter()
            .find(|row| row.message == self)
            .expect("every message has one row")
    }
    /// The v1.0 (protocol 1740) number, or `None` for a message new in 2.12.
    pub fn v1_id(self) -> Option<u16> {
        self.row().v1
    }
    /// The 2.12 (protocol 1793) number.
    pub fn v212_id(self, _: OptIn) -> u16 {
        self.row().v212
    }
    pub fn body(self) -> Body {
        self.row().body
    }
    /// `false` for entries that still need a live capture (the frago).
    pub fn verified(self) -> bool {
        self.row().verified
    }
}

/// The v1.0 message a number names in one direction.
pub fn v1_message(wire: u16, sender: Sender) -> Option<Message> {
    TABLE
        .iter()
        .find(|row| row.v1 == Some(wire) && row.senders.includes(sender))
        .map(|row| row.message)
}

/// The 2.12 number for a v1.0 number in one direction. Fails for v1.0 numbers
/// the gameplay server does not handle.
pub fn v1_to_v212(opt_in: OptIn, wire: u16, sender: Sender) -> Result<u16, &'static str> {
    v1_message(wire, sender)
        .map(|message| message.v212_id(opt_in))
        .ok_or("unmapped_v1_gameplay_message")
}

/// The message a 2.12 packet carries. `body_bytes` is the length after the
/// 2-byte number; it only matters for the shared tag/frago number, where any
/// other length fails closed.
pub fn v212_message(
    _: OptIn,
    wire: u16,
    sender: Sender,
    body_bytes: usize,
) -> Result<Message, &'static str> {
    if wire == SHARED_TAG_FRAGO_ID && sender == Sender::Client {
        return match body_bytes {
            TAGGED_OBJECT_BODY_BYTES => Ok(Message::SquadTaggedObject),
            PLATOON_FRAGO_BODY_BYTES => Ok(Message::SquadPlatoonFrago),
            _ => Err("ambiguous_1793_tag_frago_length"),
        };
    }
    TABLE
        .iter()
        .find(|row| row.v212 == wire && row.senders.includes(sender))
        .map(|row| row.message)
        .ok_or("unknown_1793_gameplay_message")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opt_in() -> OptIn {
        OptIn::from_value(Some("1")).unwrap()
    }
    fn senders(row: &Row) -> &'static [Sender] {
        match row.senders {
            Client => &[Sender::Client],
            Server => &[Sender::Server],
            Both => &[Sender::Client, Sender::Server],
        }
    }
    fn body_bytes(message: Message) -> usize {
        if message == Message::SquadPlatoonFrago {
            PLATOON_FRAGO_BODY_BYTES
        } else {
            TAGGED_OBJECT_BODY_BYTES
        }
    }

    #[test]
    fn the_table_is_off_unless_the_switch_is_exactly_one() {
        for value in [
            None,
            Some(""),
            Some("0"),
            Some("true"),
            Some("yes"),
            Some(" 1"),
        ] {
            assert_eq!(
                OptIn::from_value(value),
                Err("gameplay_protocol_1793_disabled"),
                "{value:?}"
            );
        }
        assert!(OptIn::from_value(Some("1")).is_ok());
    }

    #[test]
    fn every_v1_message_maps_to_its_212_number_and_back() {
        let opt_in = opt_in();
        for row in TABLE {
            for &sender in senders(row) {
                if let Some(v1) = row.v1 {
                    assert_eq!(v1_message(v1, sender), Some(row.message), "{row:?}");
                    assert_eq!(v1_to_v212(opt_in, v1, sender), Ok(row.v212), "{row:?}");
                }
                assert_eq!(
                    v212_message(opt_in, row.v212, sender, body_bytes(row.message)),
                    Ok(row.message),
                    "{row:?}"
                );
            }
        }
    }

    #[test]
    fn spot_checks_follow_the_review() {
        let opt_in = opt_in();
        assert_eq!(Message::GameInfo.v212_id(opt_in), 0x020c);
        assert_eq!(Message::ClientReservationResponse.v1_id(), None);
        assert_eq!(Message::ClientReservationResponse.v212_id(opt_in), 0x0005);
        assert_eq!(Message::DismountSeat.v212_id(opt_in), 0x0229);
        assert_eq!(Message::SelectLoadout.v212_id(opt_in), 0x026a);
        assert_eq!(Message::ScoreChange.v212_id(opt_in), 0x0219);
        assert_eq!(Message::Repair.body(), Body::Changed);
        assert!(!Message::SquadPlatoonFrago.verified());
    }

    #[test]
    fn numbers_are_unique_per_direction_except_the_tag_frago_pair() {
        for (i, a) in TABLE.iter().enumerate() {
            for b in &TABLE[i + 1..] {
                for &sender in senders(a) {
                    if !b.senders.includes(sender) {
                        continue;
                    }
                    let pair = [a.message, b.message];
                    let shared = pair.contains(&Message::SquadTaggedObject)
                        && pair.contains(&Message::SquadPlatoonFrago);
                    assert!(a.v212 != b.v212 || shared, "2.12 {a:?} / {b:?}");
                    assert!(a.v1.is_none() || a.v1 != b.v1, "v1 {a:?} / {b:?}");
                }
            }
        }
    }

    #[test]
    fn renumbered_v1_ids_never_decode_as_their_old_message() {
        let opt_in = opt_in();
        // v1.0 DisMountSeat's number is the 2.12 tag; its 16-byte body is neither.
        assert_eq!(
            v212_message(opt_in, 0x0217, Sender::Client, 16),
            Err("ambiguous_1793_tag_frago_length")
        );
        for length in [0, 3, 5, 7] {
            assert_eq!(
                v212_message(opt_in, 0x0217, Sender::Client, length),
                Err("ambiguous_1793_tag_frago_length")
            );
        }
        // v1.0 SelectLoadout 0x0252 is a lobby message in 2.12; v1.0 Hit 0x020F is
        // 2.12 Death, which a client never sends.
        for wire in [
            0x0252, 0x020f, 0x0206, 0x0218, 0x021b, 0x0243, 0x0259, 0x0001,
        ] {
            assert_eq!(
                v212_message(opt_in, wire, Sender::Client, 4),
                Err("unknown_1793_gameplay_message"),
                "{wire:#06x}"
            );
        }
        // The new 0x0005 is the reservation response, never v1.0 GameInfo.
        assert_eq!(
            v212_message(opt_in, 0x0005, Sender::Server, 2),
            Ok(Message::ClientReservationResponse)
        );
        assert_eq!(
            v212_message(opt_in, 0x0005, Sender::Client, 2),
            Err("unknown_1793_gameplay_message")
        );
    }

    #[test]
    fn unhandled_v1_numbers_have_no_212_number() {
        let opt_in = opt_in();
        for wire in [0x0001, 0x000d, 0x01fc, 0x021e, 0x0223, 0x0256, 0x07d6] {
            for sender in [Sender::Client, Sender::Server] {
                assert_eq!(
                    v1_to_v212(opt_in, wire, sender),
                    Err("unmapped_v1_gameplay_message"),
                    "{wire:#06x}"
                );
            }
        }
        // Direction matters: the client never sends v1.0 Death.
        assert_eq!(
            v1_to_v212(opt_in, 0x01ff, Sender::Client),
            Err("unmapped_v1_gameplay_message")
        );
    }
}

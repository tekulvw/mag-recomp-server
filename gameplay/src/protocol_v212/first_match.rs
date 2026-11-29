//! MAG 2.12 (protocol 1793) codecs for the first-match path and the bodies the
//! private client review fully specifies. Offline only: every entry point needs
//! an [`OptIn`] and nothing in the live engine calls them.
//!
//! Field names say what is known. Where the review recorded a field's position
//! and width but not its meaning, the name says so (`unnamed_*`), and callers
//! must supply the value explicitly; no codec invents a default.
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

/// 2.12 ClaimReservation (`0x0004`, client). Against v1.0 the u32 local IP after
/// the clan string is gone, and a bool and two u64 values follow the three key
/// strings. That bool leaves both u64 values unaligned. Their meanings are not
/// established; the first is the one the client writes first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimReservation<'a> {
    pub np_identity: &'a [u8; 36],
    pub clan: &'a [u8],
    pub public_key: &'a [u8],
    pub private_key: &'a [u8],
    pub symmetric_key: &'a [u8],
    pub unnamed_flag: bool,
    pub unnamed_first_u64: u64,
    pub unnamed_second_u64: u64,
}
impl<'a> ClaimReservation<'a> {
    pub fn decode(opt_in: OptIn, bytes: &'a [u8]) -> Result<Self, &'static str> {
        let mut r = Reader::new(bytes);
        r.expect_id(id(Message::ClaimReservation, opt_in))?;
        let np_identity = r
            .take(36)?
            .try_into()
            .map_err(|_| "invalid_np_identity_size")?;
        let claim = Self {
            np_identity,
            clan: r.string()?,
            public_key: r.string()?,
            private_key: r.string()?,
            symmetric_key: r.string()?,
            unnamed_flag: r.read(1)? != 0,
            unnamed_first_u64: r.read(64)?,
            unnamed_second_u64: r.read(64)?,
        };
        r.finish()?;
        Ok(claim)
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
        b.write(self.unnamed_flag.into(), 1)?;
        b.write(self.unnamed_first_u64, 64)?;
        b.write(self.unnamed_second_u64, 64)?;
        Ok(b.finish())
    }
}

/// 2.12 GameInfo (`0x020C`, server). It no longer carries the client index; that
/// moved to [`ClientReservationResponse`]. The level name is the only member
/// whose meaning is established. By position the rest are two u32 values, four
/// enum bytes, six i16 values, an i8 and a trailing u8. The review suggests they
/// hold times, factions, three-team scores and the game type, which is not yet
/// proven, so callers supply every value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameInfo {
    pub level_name: String,
    pub unnamed_u32: [u32; 2],
    pub unnamed_enums: [u8; 4],
    pub unnamed_i16: [i16; 6],
    pub unnamed_i8: i8,
    pub unnamed_trailing_u8: u8,
}
impl GameInfo {
    const FIXED_BYTES: usize = 2 + 2 + 8 + 4 + 12 + 1 + 1;
    pub fn encode(&self, opt_in: OptIn) -> Result<Vec<u8>, &'static str> {
        if self.level_name.len() > MAX_MESSAGE_BYTES - Self::FIXED_BYTES {
            return Err("game_info_too_long");
        }
        let mut b = Bits::new();
        b.write(id(Message::GameInfo, opt_in).into(), 16)?;
        b.string(self.level_name.as_bytes())?;
        for value in self.unnamed_u32 {
            b.write(value.into(), 32)?;
        }
        b.bytes(&self.unnamed_enums)?;
        for value in self.unnamed_i16 {
            b.write(u64::from(value as u16), 16)?;
        }
        b.write(u64::from(self.unnamed_i8 as u8), 8)?;
        b.write(self.unnamed_trailing_u8.into(), 8)?;
        Ok(b.finish())
    }
    pub fn decode(opt_in: OptIn, bytes: &[u8]) -> Result<Self, &'static str> {
        let mut r = Reader::new(bytes);
        r.expect_id(id(Message::GameInfo, opt_in))?;
        let level_name = std::str::from_utf8(r.string()?)
            .map_err(|_| "invalid_game_info_level_name")?
            .to_owned();
        let mut info = Self {
            level_name,
            unnamed_u32: [0; 2],
            unnamed_enums: [0; 4],
            unnamed_i16: [0; 6],
            unnamed_i8: 0,
            unnamed_trailing_u8: 0,
        };
        for value in &mut info.unnamed_u32 {
            *value = r.read(32)? as u32;
        }
        for value in &mut info.unnamed_enums {
            *value = r.read(8)? as u8;
        }
        for value in &mut info.unnamed_i16 {
            *value = r.read(16)? as u16 as i16;
        }
        info.unnamed_i8 = r.read(8)? as u8 as i8;
        info.unnamed_trailing_u8 = r.read(8)? as u8;
        r.finish()?;
        Ok(info)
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
    /// Two bits on the wire. Which teams values 2 and 3 name is not verified.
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
    /// Two bits on the wire. Which teams values 2 and 3 name is not verified.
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
    fn claim_drops_the_ip_and_appends_an_unaligned_flag_and_two_u64() {
        let opt_in = opt_in();
        let identity = [0x11; 36];
        let claim = ClaimReservation {
            np_identity: &identity,
            clan: b"ab",
            public_key: b"p",
            private_key: b"",
            symmetric_key: b"sk",
            unnamed_flag: true,
            unnamed_first_u64: 0x0123_4567_89ab_cdef,
            unnamed_second_u64: 0x8000_0000_0000_0001,
        };
        let wire = claim.encode(opt_in).unwrap();
        // id, identity, four strings (2+2, 2+1, 2+0, 2+2), then 129 bits in 17 bytes.
        assert_eq!(wire.len(), 2 + 36 + 4 + 3 + 2 + 4 + 17);
        assert_eq!(&wire[..2], &[0x00, 0x04]);
        let tail = &wire[wire.len() - 17..];
        assert_eq!(hex(tail), "8091a2b3c4d5e6f7c00000000000000080");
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
            unnamed_u32: [0x0102_0304, 0xa0b0_c0d0],
            unnamed_enums: [1, 2, 3, 4],
            unnamed_i16: [-1, 2, -3, 4, -5, 6],
            unnamed_i8: -2,
            unnamed_trailing_u8: 0x7f,
        };
        let [first, second] = claim_reply(opt_in, &info, 0x0102).unwrap();
        assert_eq!(&first[..2], &[0x02, 0x0c]);
        assert_eq!(first.len(), GameInfo::FIXED_BYTES + "synthetic".len());
        assert_eq!(
            hex(&first[2 + 2 + 9..]),
            "01020304a0b0c0d001020304ffff0002fffd0004fffb0006fe7f"
        );
        assert_eq!(GameInfo::decode(opt_in, &first).unwrap(), info);
        assert_eq!(hex(&second), "00050102");
        assert_eq!(
            ClientReservationResponse::decode(opt_in, &second).unwrap(),
            ClientReservationResponse {
                client_index: 0x0102
            }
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
            target_object_id: 0x0c80_0005,
            unnamed_first_vector: [1.0, -2.5, 0.0],
            unnamed_second_vector: [0.0, 1.0, 0.0],
        };
        let wire = repair.encode(opt_in);
        assert_eq!(wire.len(), 30);
        assert_eq!(&wire[..6], &[0x02, 0x2f, 0x0c, 0x80, 0x00, 0x05]);
        assert_eq!(Repair::decode(opt_in, &wire).unwrap(), repair);
        // The v1.0 four-byte body is refused, as is any other length.
        assert_eq!(
            Repair::decode(opt_in, &[0x02, 0x2f, 0x0c, 0x80, 0x00, 0x05]),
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

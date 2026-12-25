//! MAG 2.12 (protocol 1793) replication object types. Offline only: every
//! lookup that depends on 2.12 needs an [`OptIn`].
//!
//! 2.12 inserts a Deployable type at 7, so every v1.0 type from 7 up moves up
//! by one. It also adds Turret (21) and GroundDrone (22), which is why the mask
//! is 23 bits wide. Packed object handles (`type << 24 | 0x800000 | index`) for
//! those types change with them, including handles carried inside message bodies.
//!
//! The private review verified the numbering and the field lists of the
//! infantry-path objects below. Vehicle, emplacement, turret, squad, platoon,
//! company and deployable layouts changed or are unresolved, so they are
//! refused. No 2.12 object body is encoded or decoded yet.
use super::OptIn;

/// A 2.12 replication object type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ObjectType {
    AiSquad,
    GroundVehicle,
    HeloVehicle,
    Character,
    Mine,
    DmgVolume,
    DynamicSupplyPoint,
    Deployable,
    GameState,
    Squad,
    Observer,
    Platoon,
    Company,
    Objective,
    DefensiveEmplacement,
    Projectile(u8),
    Turret,
    GroundDrone,
}

/// Whether an object type can join the first infantry-only 2.12 path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    /// The field list is known. `fields` counts every registered field,
    /// including the two common ones (active, owner).
    Infantry { fields: u8, layout: Layout },
    /// Refused. The reason names what is missing.
    Unsupported(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// The v1.0 field list and codecs, under the new type number.
    SameAsV1,
    /// Character: 23 fields. An owner-only bool after the 0..127 ranged field
    /// (index 15, by registration order) moves the MAG fields up by one, and
    /// the CharacterInfo team member is 2 bits instead of 1.
    Character212,
    /// GameState: the per-team spawn-time pair runs for three teams, so it has
    /// 12 fields and the flags byte moves to index 11.
    GameState212,
}

impl ObjectType {
    /// Every 2.12 type, in mask-bit order. Bits 15 and 16 name no type.
    pub const ALL: [Self; 21] = [
        Self::AiSquad,
        Self::GroundVehicle,
        Self::HeloVehicle,
        Self::Character,
        Self::Mine,
        Self::DmgVolume,
        Self::DynamicSupplyPoint,
        Self::Deployable,
        Self::GameState,
        Self::Squad,
        Self::Observer,
        Self::Platoon,
        Self::Company,
        Self::Objective,
        Self::DefensiveEmplacement,
        Self::Projectile(0),
        Self::Projectile(1),
        Self::Projectile(2),
        Self::Projectile(3),
        Self::Turret,
        Self::GroundDrone,
    ];

    /// The 2.12 type number (its mask bit and the top byte of its handle).
    pub fn v212_number(self, _: OptIn) -> u8 {
        match self {
            Self::AiSquad => 0,
            Self::GroundVehicle => 1,
            Self::HeloVehicle => 2,
            Self::Character => 3,
            Self::Mine => 4,
            Self::DmgVolume => 5,
            Self::DynamicSupplyPoint => 6,
            Self::Deployable => 7,
            Self::GameState => 8,
            Self::Squad => 9,
            Self::Observer => 10,
            Self::Platoon => 11,
            Self::Company => 12,
            Self::Objective => 13,
            Self::DefensiveEmplacement => 14,
            Self::Projectile(slot) => 17 + slot,
            Self::Turret => 21,
            Self::GroundDrone => 22,
        }
    }
    /// The type's v1.0 number, or `None` for a type new in 2.12.
    pub fn v1_number(self) -> Option<u8> {
        match self {
            Self::Deployable | Self::Turret | Self::GroundDrone => None,
            Self::Projectile(slot) => Some(16 + slot),
            other => {
                let n = other.v212_number(OptIn(()));
                Some(if n > 7 { n - 1 } else { n })
            }
        }
    }
    pub fn from_v212(opt_in: OptIn, number: u8) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|object| object.v212_number(opt_in) == number)
    }
    pub fn from_v1(number: u8) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|object| object.v1_number() == Some(number))
    }
    pub fn support(self) -> Support {
        use Layout::*;
        match self {
            Self::Character => Support::Infantry {
                fields: 23,
                layout: Character212,
            },
            Self::GameState => Support::Infantry {
                fields: 12,
                layout: GameState212,
            },
            Self::Objective => Support::Infantry {
                fields: 11,
                layout: SameAsV1,
            },
            Self::Projectile(_) | Self::Mine => Support::Infantry {
                fields: 8,
                layout: SameAsV1,
            },
            Self::DynamicSupplyPoint => Support::Infantry {
                fields: 7,
                layout: SameAsV1,
            },
            Self::DmgVolume => Support::Infantry {
                fields: 3,
                layout: SameAsV1,
            },
            Self::GroundVehicle | Self::HeloVehicle | Self::DefensiveEmplacement => {
                Support::Unsupported("v212_vehicle_schema_changed")
            }
            Self::Turret | Self::GroundDrone | Self::Deployable => {
                Support::Unsupported("v212_object_type_new")
            }
            Self::Squad | Self::Platoon | Self::Company => {
                Support::Unsupported("v212_squad_schema_unresolved")
            }
            Self::AiSquad | Self::Observer => Support::Unsupported("v212_object_schema_unverified"),
        }
    }
}

/// Refusal for a mask bit that names no 2.12 type, or a value wider than 23 bits.
pub const UNKNOWN_OBJECT_TYPE: &str = "v212_unknown_object_type";

/// The types a 2.12 mask names, in mask order. Fails on a bit that names no
/// type, then on the first type that is not on the infantry path.
pub fn infantry_types(opt_in: OptIn, mask: u32) -> Result<Vec<ObjectType>, &'static str> {
    let mut types = Vec::new();
    for bit in 0..32u8 {
        if mask & (1 << bit) == 0 {
            continue;
        }
        let object = ObjectType::from_v212(opt_in, bit).ok_or(UNKNOWN_OBJECT_TYPE)?;
        if let Support::Unsupported(reason) = object.support() {
            return Err(reason);
        }
        types.push(object);
    }
    Ok(types)
}

/// Renumbers a v1.0 object type, as carried in a CorrectionAck item.
pub fn v1_type_to_v212(opt_in: OptIn, number: u8) -> Result<u8, &'static str> {
    ObjectType::from_v1(number)
        .map(|object| object.v212_number(opt_in))
        .ok_or(UNKNOWN_OBJECT_TYPE)
}

const HANDLE_FLAG: u32 = 0x0080_0000;

/// Renumbers a v1.0 packed handle (`type << 24 | 0x800000 | index`) for 2.12.
/// Character, Mine, DmgVolume and DynamicSupplyPoint handles are unchanged;
/// every type from 7 up moves by one. A handle without the flag bit, or one
/// whose type has no 2.12 number, is refused.
pub fn v1_handle_to_v212(opt_in: OptIn, handle: u32) -> Result<u32, &'static str> {
    if handle & HANDLE_FLAG == 0 {
        return Err("v212_unpacked_object_handle");
    }
    let object = ObjectType::from_v1((handle >> 24) as u8).ok_or(UNKNOWN_OBJECT_TYPE)?;
    Ok(u32::from(object.v212_number(opt_in)) << 24 | (handle & 0x00ff_ffff))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opt_in() -> OptIn {
        OptIn::from_value(Some("1")).unwrap()
    }

    #[test]
    fn numbering_inserts_deployable_at_seven_and_fills_23_bits() {
        let opt_in = opt_in();
        let numbers: Vec<u8> = ObjectType::ALL
            .iter()
            .map(|object| object.v212_number(opt_in))
            .collect();
        assert_eq!(
            numbers,
            [
                0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 17, 18, 19, 20, 21, 22
            ]
        );
        assert_eq!(
            numbers.iter().fold(0u32, |mask, n| mask | 1 << n) | 0b11 << 15,
            (1 << super::super::first_match::OBJECT_TYPE_BITS) - 1
        );
        for (v1, v212) in [
            (3, 3),
            (6, 6),
            (7, 8),
            (8, 9),
            (10, 11),
            (12, 13),
            (13, 14),
            (16, 17),
            (19, 20),
        ] {
            assert_eq!(
                ObjectType::from_v1(v1).map(|object| object.v212_number(opt_in)),
                Some(v212),
                "v1 type {v1}"
            );
        }
        for missing in [14, 15, 20] {
            assert_eq!(ObjectType::from_v1(missing), None);
            assert_eq!(v1_type_to_v212(opt_in, missing), Err(UNKNOWN_OBJECT_TYPE));
        }
        assert_eq!(v1_type_to_v212(opt_in, 12), Ok(13));
        for new in [
            ObjectType::Deployable,
            ObjectType::Turret,
            ObjectType::GroundDrone,
        ] {
            assert_eq!(new.v1_number(), None);
        }
    }

    #[test]
    fn only_the_infantry_path_is_accepted() {
        let opt_in = opt_in();
        let character_and_state = 1 << 3 | 1 << 8;
        assert_eq!(
            infantry_types(opt_in, character_and_state),
            Ok(vec![ObjectType::Character, ObjectType::GameState])
        );
        let all_infantry = [3, 4, 5, 6, 8, 13, 17, 18, 19, 20]
            .iter()
            .fold(0u32, |mask, bit| mask | 1 << bit);
        assert_eq!(infantry_types(opt_in, all_infantry).unwrap().len(), 10);
        for (bit, reason) in [
            (0, "v212_object_schema_unverified"),
            (1, "v212_vehicle_schema_changed"),
            (2, "v212_vehicle_schema_changed"),
            (7, "v212_object_type_new"),
            (9, "v212_squad_schema_unresolved"),
            (10, "v212_object_schema_unverified"),
            (11, "v212_squad_schema_unresolved"),
            (12, "v212_squad_schema_unresolved"),
            (14, "v212_vehicle_schema_changed"),
            (15, UNKNOWN_OBJECT_TYPE),
            (16, UNKNOWN_OBJECT_TYPE),
            (21, "v212_object_type_new"),
            (22, "v212_object_type_new"),
            (23, UNKNOWN_OBJECT_TYPE),
        ] {
            assert_eq!(
                infantry_types(opt_in, 1 << 3 | 1 << bit),
                Err(reason),
                "bit {bit}"
            );
        }
        assert_eq!(
            ObjectType::Character.support(),
            Support::Infantry {
                fields: 23,
                layout: Layout::Character212
            }
        );
    }

    #[test]
    fn handles_from_type_seven_up_move_by_one() {
        let opt_in = opt_in();
        // Character handles are unchanged; an objective moves from 12 to 13.
        assert_eq!(v1_handle_to_v212(opt_in, 0x0380_0004), Ok(0x0380_0004));
        assert_eq!(v1_handle_to_v212(opt_in, 0x0c80_0005), Ok(0x0d80_0005));
        assert_eq!(v1_handle_to_v212(opt_in, 0x0d80_0000), Ok(0x0e80_0000));
        assert_eq!(v1_handle_to_v212(opt_in, 0x1380_0001), Ok(0x1480_0001));
        assert_eq!(
            v1_handle_to_v212(opt_in, 0x0c00_0005),
            Err("v212_unpacked_object_handle")
        );
        assert_eq!(
            v1_handle_to_v212(opt_in, 0x0e80_0001),
            Err(UNKNOWN_OBJECT_TYPE)
        );
    }
}

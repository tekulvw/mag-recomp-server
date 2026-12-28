//! Where a gunner's gun stands: on a bunker or on a ground vehicle.
//!
//! The rest of `bot_gunners` knows a gun by its [`GunMount`] only. What differs
//! is here: which weapon row and muzzle a gun has, what it stands on, how far
//! it turns, and the update that shows it to clients.
use super::*;
use crate::{
    ground_turrets::PolicyKind, ground_vehicles::TurretUpdate, hospital_turrets::Runtime as Turret,
    seated_death::SeatIdentity,
};

/// The gun of a bunker, or of a ground vehicle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum GunMount {
    Hospital(u16),
    Ground(u16),
}

impl GunMount {
    /// The gun of what `seat` is in.
    pub(crate) fn beside(seat: SeatIdentity) -> Option<Self> {
        match seat {
            SeatIdentity::Bunker { index, .. } => index.map(Self::Hospital),
            SeatIdentity::Ground(seat) => Some(Self::Ground(seat.vehicle_index)),
            SeatIdentity::Helo(_) => None,
        }
    }

    /// What it means that there is no turret here.
    pub(super) fn unqualified(self) -> &'static str {
        match self {
            Self::Hospital(_) => "hospital_turret_unqualified",
            Self::Ground(_) => "ground_turret_unqualified",
        }
    }

    /// Its number among all guns: the bunkers' first.
    pub(super) fn slot(self) -> u16 {
        match self {
            Self::Hospital(index) => index,
            Self::Ground(index) => TURRETS + index,
        }
    }

    /// Name it in a record.
    pub(super) fn name_in(self, receipt: &mut Value) {
        match self {
            Self::Hospital(index) => receipt["bunker_index"] = json!(index),
            Self::Ground(index) => receipt["vehicle_index"] = json!(index),
        }
    }
}

/// How far a gun turns, in degrees: to either side of straight ahead (None: all
/// the way round), down and up.
#[derive(Clone, Copy, Debug)]
pub(super) struct Traverse {
    side: Option<f64>,
    down: f64,
    up: f64,
}

const BUNKER_ARC: Traverse = Traverse {
    side: Some(60.),
    down: 10.,
    up: 30.,
};
/// The loaded rules hold no arc. The game's data for 2.12 lets the guns of all
/// Escorts and APCs turn all the way round, and farther up than this. Not all
/// APCs' point as far down as a bunker's.
const ESCORT_ARC: Traverse = Traverse {
    side: None,
    ..BUNKER_ARC
};
const APC_ARC: Traverse = Traverse {
    down: 8.,
    ..ESCORT_ARC
};

impl Traverse {
    /// Positive pitch points the barrel down.
    pub(super) fn holds(self, yaw: f64, pitch: f64) -> bool {
        self.side.is_none_or(|side| yaw.abs() <= side.to_radians())
            && (-self.up.to_radians()..=self.down.to_radians()).contains(&pitch)
    }

    /// The nearest to `pitch` that the gun can point.
    pub(super) fn steepest(self, pitch: f64) -> f64 {
        pitch.clamp(-self.up.to_radians(), self.down.to_radians())
    }

    /// `angle` as this gun takes it: one that turns all the way round never has
    /// more than half a turn to go.
    pub(super) fn wrap(self, angle: f64) -> f64 {
        use std::f64::consts::{PI, TAU};
        match self.side {
            Some(_) => angle,
            None => (angle + PI).rem_euclid(TAU) - PI,
        }
    }
}

/// A gun with its weapon, and where it stands and turns now.
#[derive(Clone, Copy, Debug)]
pub(super) struct MountedGun {
    pub(super) gun: Gun,
    pub(super) body: BunkerTransform,
    pub(super) muzzle: Muzzle,
    pub(super) arc: Traverse,
}

impl<W: Write> Engine<W> {
    /// The guns bots hold and fire now: the gun, the bot and its life. Those of
    /// vehicles only where bots crew vehicles.
    pub(super) fn guns_bots_fire(&self) -> Vec<(GunMount, u16, u32)> {
        let bunkers = self.bot_held_guns().into_iter();
        let mut guns: Vec<_> = bunkers
            .map(|(index, bot, life)| (GunMount::Hospital(index), bot, life))
            .collect();
        if self.v212_bot_crews().vehicles() {
            let vehicles = self.bot_held_ground_guns().into_iter();
            guns.extend(vehicles.map(|(index, bot, life)| (GunMount::Ground(index), bot, life)));
        }
        guns
    }

    /// The gun at `mount` as the loaded rules describe it, or what they lack to
    /// fire it.
    pub(super) fn gun_at(&self, mount: GunMount) -> Result<MountedGun, &'static str> {
        match mount {
            GunMount::Hospital(index) => self.bunker_gun(index),
            GunMount::Ground(index) => self.vehicle_gun(index),
        }
    }

    pub(super) fn bunker_gun(&self, index: u16) -> Result<MountedGun, &'static str> {
        let hospital = self
            .bunker_world
            .as_ref()
            .and_then(|world| world.hospital(index))
            .ok_or("hospital_turret_unknown_index")?;
        let turret = self
            .hospital_turret(index)
            .ok_or("hospital_turret_unqualified")?;
        let item = turret
            .primary_item()
            .ok_or("hospital_turret_primary_missing")?;
        let combat = self.item_catalog.retail_combat()?;
        let gun = Gun::new(
            RetailBulletProfile::from_hospital_item(combat, item)?,
            combat
                .hospital_primary_for_damage(item)
                .map_err(|_| "unsupported_hospital_primary_bullet")?,
        )?;
        // The loaded rules name one muzzle per turret, that of its rockets.
        let muzzle = turret
            .secondary_item()
            .zip(self.hospital_rockets.as_ref())
            .and_then(|(item, catalog)| catalog.secondary_for(hospital.faction, item))
            .ok_or("turret_muzzle_missing")?
            .muzzle;
        let gun = MountedGun {
            gun,
            body: hospital.exit_policy.transform,
            muzzle,
            arc: BUNKER_ARC,
        };
        let (from, rotation) = muzzle_pose(gun.body, muzzle, 0., 0.)?;
        turret_aim(
            gun.body,
            muzzle,
            ahead(from, rotation, [0., 0., 1.], RANGE_M),
        )?;
        Ok(gun)
    }

    fn vehicle_gun(&self, index: u16) -> Result<MountedGun, &'static str> {
        let policy = self
            .ground_turret_policy(index)
            .ok_or("ground_turret_unqualified")?;
        let vehicle = self
            .ground_runtime
            .as_ref()
            .and_then(|runtime| runtime.get(index))
            .ok_or("ground_turret_unknown_index")?;
        let combat = self.item_catalog.retail_combat()?;
        let (kind, item) = (policy.kind, policy.primary);
        Ok(MountedGun {
            gun: Gun::new(
                RetailBulletProfile::from_ground_item(combat, kind, item)?,
                combat.ground_primary_for_damage(kind, item)?,
            )?,
            body: BunkerTransform {
                position: vehicle.pose.position,
                rotation_xyzw: vehicle.pose.rotation,
            },
            muzzle: policy.muzzle(),
            arc: match kind {
                PolicyKind::Apc => APC_ARC,
                // Bots leave trucks alone; it is the Escort's gun.
                PolicyKind::Escort | PolicyKind::Truck => ESCORT_ARC,
            },
        })
    }

    /// Why no bot is to be sent to turret `index`, if there is a reason.
    pub(crate) fn unusable_bunker_gun(&self, index: u16) -> Option<&'static str> {
        self.bunker_gun(index).err()
    }

    /// Why the bot at the gun of vehicle `index` cannot fire it, if there is a
    /// reason.
    pub(crate) fn unusable_vehicle_gun(&self, index: u16) -> Option<&'static str> {
        self.vehicle_gun(index).err()
    }

    pub(crate) fn turret_at(&self, mount: GunMount) -> Option<&Turret> {
        match mount {
            GunMount::Hospital(index) => self.hospital_turret(index),
            GunMount::Ground(index) => self.ground_turret(index),
        }
    }

    pub(super) fn install_turret_at(&mut self, mount: GunMount, turret: Turret) {
        match mount {
            GunMount::Hospital(index) => {
                if let Some(world) = &mut self.bunker_world {
                    world.hospital_turrets.insert(index, turret);
                }
            }
            GunMount::Ground(index) => {
                if let Some(runtime) = &mut self.ground_runtime {
                    runtime.install_turret(index, turret);
                }
            }
        }
    }

    /// Whether what the gun stands on is whole.
    pub(super) fn gun_stands(&self, mount: GunMount) -> bool {
        match mount {
            GunMount::Hospital(index) => self
                .bunker_world
                .as_ref()
                .and_then(|world| world.hospital(index))
                .is_some_and(|hospital| hospital.turret_operational),
            // Without crews no bot fires one, and none is to be shown at rest.
            GunMount::Ground(index) => {
                self.v212_bot_crews().vehicles() && self.ground_vehicle_is_operational(index)
            }
        }
    }

    /// The gun bot `bot` holds in life `generation`: it sits at it and has its
    /// grant.
    pub(crate) fn gun_of_bot(&self, bot: u16, generation: u32) -> Option<GunMount> {
        let seat = self.bot_registry.bots.get(&bot)?.seat?.seat;
        let at_the_gun = match seat {
            SeatIdentity::Bunker { seat, .. } => seat == 0,
            SeatIdentity::Ground(seat) => {
                self.ground_roles(seat.vehicle_index, seat.seat.into())
                    .gunner
            }
            SeatIdentity::Helo(_) => false,
        };
        GunMount::beside(seat).filter(|&mount| {
            at_the_gun
                && self
                    .turret_at(mount)
                    .is_some_and(|turret| turret.bot_grant(bot, generation))
        })
    }

    /// Updates that show each of `guns` as `fields` has it: how it points and
    /// what is loaded. They change what clients have and create nothing.
    pub(super) fn encode_guns(
        &self,
        guns: impl IntoIterator<Item = (GunMount, Fields)>,
        now: Duration,
    ) -> Result<Vec<Vec<u8>>, &'static str> {
        let (mut bunkers, mut vehicles) = (Vec::new(), Vec::new());
        for (mount, fields) in guns {
            match mount {
                GunMount::Hospital(index) => bunkers.push(ServerUpdate {
                    index,
                    definition: None,
                    fields,
                }),
                GunMount::Ground(index) => vehicles.push(TurretUpdate {
                    index,
                    fields,
                    ..Default::default()
                }),
            }
        }
        let now = now.as_millis() as u32;
        let mut packets = wire::encode_updates(1, now, &bunkers, self.wire_profile)?;
        packets.extend(TurretUpdate::encode_rows(
            1,
            now,
            &vehicles,
            self.wire_profile,
        )?);
        Ok(packets)
    }
}

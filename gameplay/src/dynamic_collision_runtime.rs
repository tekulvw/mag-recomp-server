//! Read-only collection of actual Engine objects, separate from callback effects.
use crate::{
    acquisition_atomic::WorldKey,
    acquisition_volume_damage::{Target, TargetKey, TargetKind},
    dynamic_collision::{Catalog, Pose, Snapshot, geometry},
    *,
};
use serde::Deserialize;

#[derive(Clone, Copy)]
pub(crate) struct OwnerCollisionView<'a> {
    pub(crate) active_position: Option<replication::CharacterPosition>,
    pub(crate) ground: Option<&'a acquisition_ground_runtime::Runtime>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VehicleBinding {
    pub vehicle_type_token: u32,
    pub faction: u8,
    pub template: String,
    /// The variant's destroyed-hulk template. 2.12 catalogs bind it from the
    /// variant's authored `DestroyedHulk`; v1.0 catalogs leave the hulk to the
    /// gameplay configuration alone.
    #[serde(default)]
    pub hulk_template: Option<String>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeBindings {
    pub character_template: String,
    pub vehicles: Vec<VehicleBinding>,
}
impl RuntimeBindings {
    pub fn validate_for(
        &self,
        catalog: &Catalog,
        vehicles: Option<&ground_vehicles::Catalog>,
    ) -> Result<(), &'static str> {
        if catalog.template_kind(&self.character_template) != Some(TargetKind::Character)
            || self.vehicles.len() > 256
        {
            return Err("invalid_dynamic_body_bindings");
        }
        let mut seen = std::collections::BTreeSet::new();
        for b in &self.vehicles {
            if b.faction > 2
                || !seen.insert((b.vehicle_type_token, b.faction))
                || catalog.template_kind(&b.template) != Some(TargetKind::GroundVehicle)
                || b.hulk_template.as_ref().is_some_and(|hulk| {
                    *hulk == b.template
                        || catalog.template_kind(hulk) != Some(TargetKind::GroundVehicle)
                })
            {
                return Err("invalid_dynamic_body_bindings");
            }
        }
        if let Some(vehicles) = vehicles {
            for v in vehicles.creations() {
                if !self
                    .vehicles
                    .iter()
                    .any(|b| b.vehicle_type_token == v.vehicle_type_token && b.faction == v.faction)
                {
                    return Err("missing_dynamic_ground_template");
                }
            }
        }
        Ok(())
    }

    /// Every hulk a gameplay configuration names for a ground vehicle must be
    /// the one the catalog binds to that vehicle's variant, when the catalog
    /// binds one (2.12). A v1.0 catalog binds none and checks nothing here.
    pub fn validate_ground_hulks(
        &self,
        vehicles: &ground_vehicles::Catalog,
        capabilities: &[(u16, acquisition_ground_runtime::Capabilities)],
    ) -> Result<(), &'static str> {
        if self.vehicles.iter().all(|b| b.hulk_template.is_none()) {
            return Ok(());
        }
        for (index, capability) in capabilities {
            let vehicle = vehicles
                .vehicle(*index)
                .ok_or("ground_hulk_vehicle_missing")?;
            let bound = self
                .vehicles
                .iter()
                .find(|b| {
                    b.vehicle_type_token == vehicle.vehicle_type_token
                        && b.faction == vehicle.faction
                })
                .and_then(|b| b.hulk_template.as_deref());
            if let Some(bound) = bound
                && capability.hulk_template.as_deref() != Some(bound)
            {
                return Err("ground_hulk_template_source_mismatch");
            }
        }
        Ok(())
    }
}
/// The modes with moving ground vehicles, and so with dynamic bodies.
pub fn moves_ground_vehicles(game_type: i8) -> bool {
    matches!(game_type, 1 | 2 | teams::INTERDICTION_GAME_TYPE)
}
pub(crate) struct Resources {
    origin: std::sync::Arc<()>,
    pub(crate) catalog: Catalog,
    bindings: RuntimeBindings,
}
impl Resources {
    pub(crate) fn bindings(&self) -> &RuntimeBindings {
        &self.bindings
    }

    pub(crate) fn validate_profiles(
        &self,
        registry: &match_profiles::Registry,
    ) -> Result<(), &'static str> {
        registry.validate_dynamic_bodies(&self.catalog, &self.bindings)
    }
    pub(crate) fn vehicle_template(
        &self,
        v: &ground_vehicles::Creation,
    ) -> Result<&str, &'static str> {
        self.bindings
            .vehicles
            .iter()
            .find(|b| b.vehicle_type_token == v.vehicle_type_token && b.faction == v.faction)
            .map(|b| b.template.as_str())
            .ok_or("missing_dynamic_ground_template")
    }
    pub(crate) fn validate_vehicles(
        &self,
        vehicles: &ground_vehicles::Catalog,
    ) -> Result<(), &'static str> {
        for v in vehicles.creations() {
            self.vehicle_template(v)?;
        }
        Ok(())
    }
}
fn point(p: replication::CharacterPosition) -> [f64; 3] {
    [p.x.into(), p.y.into(), p.z.into()]
}
/// Whether the line from `from` to `to` comes within `reach` of `center`.
fn passes_within(from: [f64; 3], to: [f64; 3], center: [f64; 3], reach: f64) -> bool {
    let along = geometry::sub(to, from);
    let beside = geometry::sub(center, from);
    let length = geometry::dot(along, along);
    let part = if length > 0. {
        (geometry::dot(beside, along) / length).clamp(0., 1.)
    } else {
        0.
    };
    let off = geometry::sub(beside, geometry::scale(along, part));
    // Rounding must not hide a body that is just touched.
    geometry::dot(off, off).sqrt() <= reach + 0.01
}
pub(crate) fn vehicle_pose(v: &ground_vehicles::Creation) -> Pose {
    let transform = vehicle_exit::BunkerTransform {
        position: v.position,
        rotation_xyzw: v.rotation,
    };
    let columns = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]].map(|v| transform.rotate(v));
    Pose {
        translation: point(v.position),
        rotation: std::array::from_fn(|i| std::array::from_fn(|j| columns[j][i].into())),
    }
}
impl<W: Write> Engine<W> {
    pub(super) fn hospital_seat_position(
        &self,
        index: u16,
        seat: u8,
    ) -> Result<replication::CharacterPosition, &'static str> {
        self.bunker_world
            .as_ref()
            .and_then(|world| world.hospital(index))
            .and_then(|bunker| bunker.seat_position(seat))
            .ok_or("dynamic_body_mount_pose_unqualified")
    }

    pub(crate) fn domination_helo_passenger_position(
        actor: &Active,
    ) -> Result<replication::CharacterPosition, &'static str> {
        actor
            .tracking
            .sample
            .filter(|sample| matches!(sample.origin, player_tracking::PositionOrigin::ServerMount))
            .map(|sample| sample.position)
            .ok_or("domination_helo_passenger_pose_unavailable")
    }

    /// Query the actual current owned world for one allocated spawning chassis.
    /// The caller supplies the current filter table and explicit sweep tuning.
    /// This prepares collision results only; it does not publish corrections or
    /// acknowledge the complete native respawn command before its consumers run.
    pub fn acquisition_spawn_collisions(
        &self,
        source: acquisition_ground_runtime::Key,
        root: &str,
        rows: [u32; 32],
        settings: acquisition_world::Settings,
    ) -> Result<acquisition_world::SpawnResolution, &'static str> {
        let runtime = self
            .ground_runtime
            .as_ref()
            .and_then(|r| r.get(source.index))
            .filter(|v| v.key == source)
            .ok_or("stale_ground_vehicle_key")?;
        let creation = self
            .current_ground_vehicle(source.index)
            .ok_or("ground_vehicle_runtime_required")?;
        let statics = crate::static_collision_partition::StaticResources::for_engine(self)?;
        let snapshot = self.dynamic_collision_snapshot(rows[6])?;
        let mut world = statics.world(&snapshot, rows, settings)?;
        let target = Target {
            key: TargetKey {
                id: u64::from(source.object_id()),
                generation: runtime.key.generation,
            },
            kind: TargetKind::GroundVehicle,
            team: creation.team,
        };
        let key = acquisition_world::RootKey {
            entity: target.key.id,
            generation: target.key.generation,
            root: root.to_owned(),
        };
        if !world.has_root(&key) {
            let resources = self
                .dynamic_body_resources
                .as_ref()
                .ok_or("dynamic_body_resources_unavailable")?;
            world.add_allocated_spawn(
                &resources.catalog,
                resources.vehicle_template(&creation)?,
                target,
                vehicle_pose(&creation),
                root,
            )?;
        }
        let operational = self
            .ground_runtime
            .as_ref()
            .ok_or("ground_vehicle_runtime_required")?
            .vehicles()
            .filter(|v| v.state == 2)
            .map(|v| (u64::from(v.key.object_id()), v.key.generation))
            .collect();
        world.resolve_spawn(&key, &operational)
    }
    /// Explicit external resources only. Configuration must precede admission;
    /// this does not install Acquisition callbacks or create any mine/vehicle.
    pub fn with_dynamic_collision_bodies(
        mut self,
        catalog: Catalog,
        bindings: RuntimeBindings,
    ) -> Result<Self, &'static str> {
        if self.active.is_some()
            || !self.peers.is_empty()
            || self.wire_profile.application_id() != 20231
            || !moves_ground_vehicles(self.match_profile().game_type)
        {
            return Err("dynamic_bodies_require_idle_retail_acquisition");
        }
        bindings.validate_for(&catalog, self.ground_vehicles.as_ref())?;
        let resources = Resources {
            origin: std::sync::Arc::new(()),
            catalog,
            bindings,
        };
        if let Some(vehicles) = &self.ground_vehicles {
            resources.validate_vehicles(vehicles)?;
        }
        if let Some(profiles) = &self.match_profiles {
            resources.validate_profiles(profiles)?;
        }
        self.dynamic_body_resources = Some(resources);
        Ok(self)
    }
    /// Complete for the Engine's currently owned objects. Initial source inputs
    /// do not establish mutable native ground lifecycle or live mine authority.
    /// Ground poses, incarnations and root membership come from the owned
    /// mutable runtime; the catalog supplies immutable identity and geometry.
    /// Client vehicle driving admission is a separate unfinished consumer.
    pub fn dynamic_collision_snapshot(
        &self,
        current_filter_row6: u32,
    ) -> Result<Snapshot, &'static str> {
        self.owned_dynamic_collision_snapshot(current_filter_row6, None)
    }

    /// For a seat exit, the moving character is intentionally excluded from
    /// the candidate obstacle roster before resolving its mounted position.
    pub(crate) fn owned_dynamic_collision_snapshot(
        &self,
        current_filter_row6: u32,
        excluded_character: Option<u16>,
    ) -> Result<Snapshot, &'static str> {
        self.build_dynamic_collision_snapshot(current_filter_row6, excluded_character, None, None)
    }

    /// The current owner event may already have admitted movement into its
    /// plan. This snapshot is local to that plan and has no live origin binding.
    pub(crate) fn owner_collision_snapshot(
        &self,
        current_filter_row6: u32,
        view: OwnerCollisionView<'_>,
    ) -> Result<Snapshot, &'static str> {
        self.build_dynamic_collision_snapshot(current_filter_row6, None, Some(view), None)
    }

    /// Depot gas needs independent overlaps only. Missing character poses
    /// cannot hide another victim behind cover. Never bind this partial
    /// snapshot as a complete collision world.
    pub(crate) fn depot_gas_snapshot(
        &self,
        row6: u32,
        mut skip: impl FnMut(u64, &'static str),
    ) -> Result<Snapshot, &'static str> {
        self.build_dynamic_collision_snapshot(row6, None, None, Some(&mut skip))
    }

    fn build_dynamic_collision_snapshot(
        &self,
        current_filter_row6: u32,
        excluded_character: Option<u16>,
        owner: Option<OwnerCollisionView<'_>>,
        mut skip: Option<&mut dyn FnMut(u64, &'static str)>,
    ) -> Result<Snapshot, &'static str> {
        if self.failed {
            return Err("engine_unavailable");
        }
        if !moves_ground_vehicles(self.match_profile().game_type) {
            return Err("dynamic_bodies_require_acquisition");
        }
        let resources = self
            .dynamic_body_resources
            .as_ref()
            .ok_or("dynamic_body_resources_unavailable")?;
        let first = self
            .active
            .iter()
            .chain(self.peers.values())
            .next()
            .ok_or("dynamic_body_world_unavailable")?;
        let world = WorldKey {
            world_id: first.reservation.world,
            incarnation: self.round_number.max(1),
        };
        let ground = owner
            .and_then(|view| view.ground)
            .or(self.ground_runtime.as_ref());
        let mut roster = Vec::new();
        let mut rows = Vec::new();
        let mut character = |id: u16,
                             generation: u32,
                             team: u8,
                             position: Result<[f64; 3], &'static str>,
                             dead: bool|
         -> Result<(), &'static str> {
            let target = Target {
                key: TargetKey {
                    id: u64::from(0x03800000 | u32::from(id)),
                    generation: generation.max(1),
                },
                kind: TargetKind::Character,
                team,
            };
            let row = position.and_then(|p| {
                resources.catalog.instantiate(
                    &resources.bindings.character_template,
                    target,
                    Pose::at(p),
                    dead,
                )
            });
            match row {
                Ok(row) => {
                    roster.push(target);
                    rows.push(row);
                }
                Err(reason) => {
                    let Some(report) = &mut skip else {
                        return Err(reason);
                    };
                    report(target.key.id, reason);
                }
            }
            Ok(())
        };
        let actors = self
            .active
            .iter()
            .map(|actor| (actor, true))
            .chain(self.peers.values().map(|actor| (actor, false)));
        for (actor, active) in actors {
            if actor.reservation.world != world.world_id {
                return Err("dynamic_body_world_mismatch");
            }
            if excluded_character == Some(actor.reservation.player) {
                continue;
            }
            let (generation, dead) = match actor.life {
                CharacterLife::AwaitingFirstSpawn => (1, false),
                CharacterLife::Alive { generation, .. }
                | CharacterLife::Incapacitated { generation, .. } => (generation, false),
                CharacterLife::AwaitingRespawn { generation } => (generation, true),
            };
            let position = if let Some(seat) = actor.ground_seat {
                ground
                    .ok_or("dynamic_body_mount_vehicle_unavailable")
                    .and_then(|ground| self.ground_seat_position_in(seat, ground))
                    .map(point)
            } else if let (Some(index), Some(seat)) = (actor.mounted_bunker, actor.mounted_seat) {
                self.hospital_seat_position(index, seat).map(point)
            } else if actor.helo_seat.is_some() {
                Self::domination_helo_passenger_position(actor).map(point)
            } else if actor.mounted_seat.is_some() {
                Err("dynamic_body_mount_pose_unqualified")
            } else if let Some(position) = owner
                .filter(|_| active)
                .and_then(|view| view.active_position)
                .or(actor.tracking.sample.map(|sample| sample.position))
            {
                Ok(point(position))
            } else if matches!(actor.life, CharacterLife::AwaitingFirstSpawn) {
                Ok([0.; 3])
            } else {
                Err("dynamic_body_character_pose_unavailable")
            };
            character(
                actor.reservation.player,
                generation,
                actor.team(),
                position,
                dead,
            )?;
            if let Some(target) = &actor.development_target {
                let (position, generation) = target
                    .runtime
                    .map_or((point(target.position), target.generation), |r| {
                        (r.physical_position(), r.generation)
                    });
                character(
                    target.object_index,
                    generation,
                    target.squad.team(),
                    Ok(position),
                    actor.dummy_health == Some(0),
                )?;
            } else if actor.dummy_created {
                character(
                    dummy::OBJECT_INDEX,
                    1,
                    actor.team(),
                    self.development_dummy_position
                        .map(point)
                        .ok_or("dynamic_dummy_pose_unavailable"),
                    actor.dummy_health == Some(0),
                )?;
            }
        }
        for bot in self.bot_registry.bots.values() {
            let runtime = bot
                .target
                .runtime
                .ok_or("dynamic_body_bot_runtime_unavailable");
            character(
                bot.target.object_index,
                runtime.map_or(bot.target.generation, |r| r.generation),
                bot.target.squad.team(),
                runtime.map(|r| r.physical_position()),
                bot.health == 0 && bot.downed.is_none(),
            )?;
        }
        if let Some(vehicles) = &self.ground_vehicles {
            let ground = ground.ok_or("dynamic_ground_authority_unavailable")?;
            for v in vehicles.creations() {
                let runtime = ground
                    .get(v.index)
                    .ok_or("dynamic_ground_authority_unavailable")?;
                let current = self
                    .current_ground_vehicle_in(v.index, ground)
                    .ok_or("dynamic_ground_authority_unavailable")?;
                let target = Target {
                    key: TargetKey {
                        id: u64::from(v.object_id()),
                        generation: runtime.key.generation,
                    },
                    kind: TargetKind::GroundVehicle,
                    team: v.team,
                };
                roster.push(target);
                let pose = vehicle_pose(&current);
                rows.push(match self.vehicle_body(resources, v, &runtime.body)? {
                    Some(template) => resources
                        .catalog
                        .instantiate(template, target, pose, false)?,
                    None => resources.catalog.instantiate_inactive_ground(
                        resources.vehicle_template(v)?,
                        target,
                        pose,
                    )?,
                });
            }
        }
        // There is no accepted mine creation/registry in this Engine. These empty
        // owned mine rows do not claim support for native mines or unknown input.
        let snapshot = Snapshot::capture(world, self.sequence, &roster, rows, current_filter_row6)?;
        Ok(if owner.is_some() || skip.is_some() {
            snapshot
        } else {
            snapshot.bind_engine(&resources.origin)
        })
    }
    /// The template of the bodies vehicle `v` has now, if it has any.
    fn vehicle_body<'a>(
        &self,
        resources: &'a Resources,
        v: &ground_vehicles::Creation,
        body: &'a acquisition_ground_runtime::Body,
    ) -> Result<Option<&'a str>, &'static str> {
        let whole = resources.vehicle_template(v)?;
        Ok(match body {
            // No client shows this vehicle: rostered without a body.
            _ if self.unsent_ground(v.index) => None,
            acquisition_ground_runtime::Body::Inactive => None,
            acquisition_ground_runtime::Body::Operational => Some(whole),
            acquisition_ground_runtime::Body::Hulk { template } => Some(template),
        })
    }

    /// Whether a ground vehicle, or the hulk of one, is between `from` and `to`
    /// now for a bullet: the bodies of [`Self::dynamic_collision_snapshot`] that
    /// stop a rocket. Vehicle `except` is not looked at. `work` pays for it.
    pub(crate) fn vehicle_between(
        &self,
        from: [f64; 3],
        to: [f64; 3],
        except: Option<u16>,
        work: &mut usize,
    ) -> Result<bool, &'static str> {
        let (Some(resources), Some(vehicles), Some(ground)) = (
            &self.dynamic_body_resources,
            &self.ground_vehicles,
            &self.ground_runtime,
        ) else {
            return Ok(false);
        };
        let row = self
            .bot_sight_structures()
            .map_or(u32::MAX, |structures| structures.row);
        let phantom = |root: &str| {
            let contacts = self.projectile_contacts.as_ref();
            contacts.is_some_and(|contacts| contacts.ground_phantom(root))
        };
        for v in vehicles.creations().filter(|v| Some(v.index) != except) {
            *work = work.checked_sub(1).ok_or("body_query_budget")?;
            let Some(runtime) = ground.get(v.index) else {
                continue;
            };
            let Some(template) = self.vehicle_body(resources, v, &runtime.body)? else {
                continue;
            };
            let reach = resources
                .catalog
                .reach(template)
                .ok_or("missing_dynamic_body_template")?;
            if !passes_within(from, to, point(runtime.pose.position), reach) {
                continue;
            }
            let current = self
                .current_ground_vehicle_in(v.index, ground)
                .ok_or("dynamic_ground_authority_unavailable")?;
            let target = Target {
                key: TargetKey {
                    id: u64::from(v.object_id()),
                    generation: runtime.key.generation,
                },
                kind: TargetKind::GroundVehicle,
                team: v.team,
            };
            let pose = vehicle_pose(&current);
            let whole = resources
                .catalog
                .instantiate(template, target, pose, false)?;
            for body in &whole.bodies {
                *work = work.checked_sub(1).ok_or("body_query_budget")?;
                if row & (1 << body.layer) == 0
                    || phantom(&body.root)
                    || !body.ray_is_near(from, to)
                {
                    continue;
                }
                let hit = body.ray_fraction(from, to, Default::default(), work);
                match hit {
                    Ok(Some(fraction)) if fraction < 1. => return Ok(true),
                    Err("dynamic_collision_work_limit") => return Err("body_query_budget"),
                    // Too close to its edge to say.
                    Err(_) => return Ok(true),
                    Ok(_) => {}
                }
            }
        }
        Ok(false)
    }
    /// The callback owner must check this while serializing actual authority,
    /// before record/install. The caller must also recheck external current filter
    /// authority. Snapshot creation/query itself never mutates Engine state.
    pub fn dynamic_collision_snapshot_is_current(&self, snapshot: &Snapshot) -> bool {
        let Some(first) = self.active.iter().chain(self.peers.values()).next() else {
            return false;
        };
        !self.failed
            && self
                .dynamic_body_resources
                .as_ref()
                .is_some_and(|v| snapshot.is_from_engine(&v.origin))
            && snapshot.context()
                == (
                    WorldKey {
                        world_id: first.reservation.world,
                        incarnation: self.round_number.max(1),
                    },
                    self.sequence,
                )
    }
}

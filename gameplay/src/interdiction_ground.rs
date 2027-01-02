//! Interdiction's optional ground vehicles: both sides' APC insertions.
//!
//! A match profile opts in by naming `interdiction_ground` beside its
//! `ground_vehicles`; without it Interdiction has no vehicles. The world tick
//! runs the same ordered ground stages Acquisition and Domination run
//! (reinforcement waves, then timers, criticals and wrecks) on an owned
//! candidate, with this module's own waves, damage policy and collision rows.
//! Interdiction has no represented projectile scene, so its blasts use its
//! static collision world, as its Character doses do. See
//! docs/interdiction-gameplay.md, "Vehicles".
use crate::{
    acquisition_frag_ground::{self, Scope},
    acquisition_gameplay_config::configure_ground,
    acquisition_ground_damage::Policy,
    acquisition_ground_effects::GroundFrame,
    acquisition_ground_runtime::{Capabilities, Runtime as Ground},
    acquisition_vehicle_wave_effects::WaveFrame,
    acquisition_vehicle_waves::VehicleWaves,
    acquisition_world::Settings,
    domination_structural_world::BlastCover,
    ground_vehicles::Catalog,
    spawn_catalog::SpawnCatalog,
    structure_catalog::RepairParameters,
    *,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

const SCHEMA: &str = "mag_interdiction_ground_v1";
const MAX_BYTES: u64 = 1024 * 1024;
/// The ground vehicles' collision layer.
const VEHICLE_LAYER: u32 = 22;
const VEHICLE_QUERY_LAYER: usize = 6;

/// One file of the configuration, bound to its content.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Resource {
    path: PathBuf,
    sha256: String,
}

impl Resource {
    fn read(&self, directory: &Path) -> io::Result<Vec<u8>> {
        let mut path = self.path.clone();
        resources::resolve_manifest_path(directory, &mut path)?;
        let raw = read(&path)?;
        if format!("{:x}", Sha256::digest(&raw)) != self.sha256 {
            return Err(io::Error::other("interdiction_ground_resource_mismatch"));
        }
        Ok(raw)
    }
}

fn read(path: &Path) -> io::Result<Vec<u8>> {
    use io::Read;
    let mut raw = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut raw)?;
    if raw.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("interdiction_ground_resource_too_large"));
    }
    Ok(raw)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: String,
    map_name: String,
    native_elf_sha256: String,
    spawn_catalog_sha256: String,
    ground_catalog_sha256: String,
    /// Vehicle reinforcement period by team; the mode's authored spawn wave.
    team_interval_ms: [u32; 2],
    ground_damage: Resource,
    /// The Domination vehicle hit areas (`mag_domination_frag_ground_areas_*`):
    /// they are properties of the vehicle variants, not of the map.
    blast_areas: Resource,
    /// APC gunner rules (`mag_interdiction_apc_turrets_v1`). Without them the
    /// gunner seat stays closed.
    ground_turrets: Option<Resource>,
    /// The structure catalog holding the repair kit. Without it vehicles
    /// cannot be repaired by hand (`ground_repair_tool_source_required`).
    repair_tool: Option<Resource>,
    vehicles: Vec<Variant>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Variant {
    vehicle_type_token: u32,
    faction: u8,
    maximum_health_quarter_points: u16,
    capabilities: Capabilities,
}

/// One profile's validated, immutable vehicle rules.
pub struct Setup {
    native_elf_sha256: String,
    pub(crate) ground_damage: Policy,
    pub(crate) blast_areas: acquisition_frag_ground::Catalog,
    pub(crate) capabilities: Vec<(u16, Capabilities)>,
    pub(crate) filter_rows: [u32; 32],
    pub(crate) physics: Settings,
    pub(crate) repair_tool: Option<RepairParameters>,
    turret_source: Option<Vec<u8>>,
    team_interval_ms: [u32; 2],
}

impl Setup {
    /// `world` supplies the static geometry and the retail collision filter
    /// rows (the profile's `collision_filter_rows`).
    pub fn load(
        path: impl AsRef<Path>,
        spawns: &SpawnCatalog,
        grounds: &Catalog,
        world: &collision::CollisionWorld,
    ) -> io::Result<Self> {
        let path = path.as_ref();
        let directory = path
            .parent()
            .ok_or_else(|| io::Error::other("interdiction_ground_directory_missing"))?;
        let document: Document = serde_json::from_slice(&read(path)?).map_err(io::Error::other)?;
        document
            .validate(spawns, grounds)
            .map_err(io::Error::other)?;
        let filter_rows = world
            .filter_rows()
            .copied()
            .ok_or_else(|| io::Error::other("interdiction_ground_requires_filter_rows"))?;
        if [
            VEHICLE_QUERY_LAYER,
            collision::PROJECTILE_QUERY_LAYER,
            collision::BLAST_QUERY_LAYER,
        ]
        .iter()
        .any(|&row| filter_rows[row] & (1 << VEHICLE_LAYER) == 0)
        {
            return Err(io::Error::other(
                "interdiction_ground_vehicle_filter_required",
            ));
        }
        if world.stats().triangles == 0 || world.metadata().map_name != spawns.map_name() {
            return Err(io::Error::other(
                "interdiction_ground_requires_static_world",
            ));
        }
        let ground_damage: Policy =
            serde_json::from_slice(&document.ground_damage.read(directory)?)
                .map_err(io::Error::other)?;
        ground_damage.validate().map_err(io::Error::other)?;
        let blast_areas = acquisition_frag_ground::Catalog::from_bytes_for(
            &document.blast_areas.read(directory)?,
            Scope::Domination,
        )
        .map_err(io::Error::other)?;
        blast_areas
            .validate(&document.native_elf_sha256, grounds)
            .map_err(io::Error::other)?;
        let mut capabilities = Vec::new();
        for vehicle in grounds.creations() {
            ground_damage
                .validate_vehicle(vehicle)
                .map_err(io::Error::other)?;
            capabilities.push((
                vehicle.index,
                document.capabilities(vehicle).map_err(io::Error::other)?,
            ));
        }
        let mut runtime = Ground::from_catalog(grounds).map_err(io::Error::other)?;
        configure_ground(&mut runtime, &capabilities).map_err(io::Error::other)?;
        let repair_tool = document
            .repair_tool
            .as_ref()
            .map(|resource| {
                resource.read(directory)?;
                let mut path = resource.path.clone();
                resources::resolve_manifest_path(directory, &mut path)?;
                structural_repair_authority::load_retail_repair_tool(path)
            })
            .transpose()?;
        Ok(Self {
            turret_source: document
                .ground_turrets
                .as_ref()
                .map(|resource| resource.read(directory))
                .transpose()?,
            native_elf_sha256: document.native_elf_sha256,
            ground_damage,
            blast_areas,
            capabilities,
            filter_rows,
            physics: Settings::default(),
            repair_tool,
            team_interval_ms: document.team_interval_ms,
        })
    }

    /// Install the APC gunner rules, if the profile names them.
    pub(crate) fn bind_turrets(
        &self,
        grounds: &mut Catalog,
        spawns: &SpawnCatalog,
        items: &item_catalog::ItemCatalog,
    ) -> io::Result<()> {
        let Some(source) = &self.turret_source else {
            return Ok(());
        };
        let policies =
            ground_turrets::qualify(source, grounds, spawns, items, &self.native_elf_sha256)?;
        grounds.set_turret_policies(policies);
        Ok(())
    }

    /// The dynamic body catalog holds these vehicles, their wrecks and the
    /// bodies the hit areas were measured on.
    pub(crate) fn validate_bodies(
        &self,
        bodies: &dynamic_collision::Catalog,
        bindings: &dynamic_collision_runtime::RuntimeBindings,
        grounds: &Catalog,
    ) -> Result<(), &'static str> {
        bindings.validate_ground_hulks(grounds, &self.capabilities)?;
        self.blast_areas
            .validate_dynamic_parts(bodies, bindings, grounds)?;
        for (_, capabilities) in &self.capabilities {
            if capabilities.hulk_template.as_ref().is_none_or(|template| {
                bodies.template_kind(template)
                    != Some(acquisition_volume_damage::TargetKind::GroundVehicle)
            }) {
                return Err("interdiction_ground_hulk_template_missing");
            }
        }
        Ok(())
    }

    pub(crate) fn configure(&self, ground: &mut Ground) -> Result<(), &'static str> {
        configure_ground(ground, &self.capabilities)
    }

    pub(crate) fn blast_cover(&self) -> BlastCover<'_> {
        BlastCover::StaticWorld {
            filter_rows: &self.filter_rows,
            limits: self.physics.query_limits,
        }
    }
}

impl Document {
    fn validate(&self, spawns: &SpawnCatalog, grounds: &Catalog) -> Result<(), &'static str> {
        if self.schema != SCHEMA {
            return Err("unsupported_interdiction_ground_schema");
        }
        if !grounds.has_interdiction_insertions() {
            return Err("interdiction_ground_requires_insertion_catalog");
        }
        if self.map_name != spawns.map_name()
            || self.native_elf_sha256 != grounds.native_elf_sha256()
            || spawns.source_sha256() != Some(self.spawn_catalog_sha256.as_str())
            || self.ground_catalog_sha256 != grounds.raw_sha256()
        {
            return Err("interdiction_ground_source_mismatch");
        }
        if self.team_interval_ms.contains(&0)
            || self
                .team_interval_ms
                .iter()
                .ne(spawns.match_profile().spawn_wave_ms.iter())
        {
            return Err("interdiction_ground_wave_interval_mismatch");
        }
        Ok(())
    }

    fn capabilities(
        &self,
        vehicle: &ground_vehicles::Creation,
    ) -> Result<Capabilities, &'static str> {
        let mut rows = self.vehicles.iter().filter(|row| {
            (row.vehicle_type_token, row.faction) == (vehicle.vehicle_type_token, vehicle.faction)
        });
        rows.next()
            .filter(|row| {
                rows.next().is_none()
                    && row.maximum_health_quarter_points == vehicle.health_quarter_points
                    && row.capabilities.destruction.is_some()
                    && row.capabilities.hulk_template.is_some()
                    && row.capabilities.delivered_inert_seconds.is_none()
            })
            .map(|row| row.capabilities.clone())
            .ok_or("unbound_interdiction_ground_vehicle")
    }
}

/// One match's vehicle clocks. The vehicles themselves are the engine's
/// `ground_runtime`.
#[derive(Clone)]
pub(crate) struct Runtime {
    pub(crate) setup: Arc<Setup>,
    pub(crate) vehicle_waves: Option<VehicleWaves>,
    pub(crate) published_vehicle_deadlines: BTreeMap<(String, u8), u32>,
    last_update: Option<Duration>,
}

impl Runtime {
    pub(crate) fn new(setup: Arc<Setup>) -> Self {
        Self {
            setup,
            vehicle_waves: None,
            published_vehicle_deadlines: BTreeMap::new(),
            last_update: None,
        }
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::new(Arc::clone(&self.setup));
    }
}

impl<W: Write> Engine<W> {
    /// Advance the vehicles once: due reinforcement waves, then every
    /// vehicle's timers. Nothing is installed unless the whole step was
    /// prepared and recorded.
    pub(crate) fn tick_interdiction_ground(
        &mut self,
        now: Duration,
        wall: u64,
    ) -> Result<Vec<OutboundMessage>, &'static str> {
        let Some(mut runtime) = self.interdiction_ground.clone() else {
            return Ok(Vec::new());
        };
        if !self.match_started
            || self.match_terminal.is_some()
            || !self.active.iter().chain(self.peers.values()).any(|actor| {
                actor.entered_game && actor.ready_for_updates && actor.initial_objects.is_some()
            })
        {
            return Ok(Vec::new());
        }
        let setup = Arc::clone(&runtime.setup);
        let mut ground = self
            .ground_runtime
            .clone()
            .ok_or("ground_vehicle_runtime_required")?;
        if runtime.vehicle_waves.is_none() {
            let epoch = self.match_epoch.unwrap_or(now).as_millis() as u32;
            runtime.vehicle_waves = Some(VehicleWaves::start(epoch, setup.team_interval_ms)?);
        }
        let waves = runtime
            .vehicle_waves
            .as_mut()
            .ok_or("interdiction_vehicle_waves_unavailable")?;
        let dt = runtime
            .last_update
            .map_or(Some(Duration::ZERO), |last| now.checked_sub(last))
            .ok_or("interdiction_ground_time_regression")?
            .as_secs_f32();
        // A decided round keeps its wrecks burning but sends no more vehicles.
        let reinforcing = self.round.outcome.is_none();
        let mut native = self.owned_acquisition_characters();
        let mut changes = BTreeMap::new();
        let characters =
            self.prepare_acquisition_character_callback(&native, now, |engine, native| {
                let mut audit = Vec::new();
                let mut messages = Vec::new();
                if reinforcing {
                    let (rows, output) = engine.stage_ground_vehicle_waves(
                        WaveFrame {
                            waves,
                            policy: Some(&setup.ground_damage),
                            physics: setup.physics,
                            filter_rows: setup.filter_rows,
                            staged_spawns: None,
                            now,
                        },
                        &mut ground,
                        native,
                        &mut changes,
                    )?;
                    audit.extend(rows);
                    messages.extend(output);
                }
                let update = engine.stage_ground_updates(
                    GroundFrame {
                        now,
                        dt,
                        waves,
                        policy: Some(&setup.ground_damage),
                        filter_row: setup.filter_rows[VEHICLE_QUERY_LAYER],
                        limits: setup.physics.query_limits,
                        domination_blast: None,
                    },
                    &mut ground,
                    native,
                    &mut changes,
                )?;
                // Neither belongs to an insertion APC: it serves no objective,
                // and Interdiction has no helicopters.
                if !update.forced_fsp.is_empty() || !update.helo_doses.is_empty() {
                    return Err("unsupported_interdiction_ground_effect");
                }
                audit.extend(update.audit);
                messages.extend(update.messages);
                Ok((audit, messages))
            })?;
        runtime.last_update = Some(now);
        if characters.audit().is_empty() && changes.is_empty() {
            self.interdiction_ground = Some(runtime);
            return Ok(Vec::new());
        }
        let packet = self.encode_ground_changes(&ground, &changes, now)?;
        self.check_acquisition_character_effects(&characters, &native)?;
        self.record(
            json!({"op":"interdiction_ground_update","timestamp_ms":now.as_millis() as u64,
            "effects":characters.audit(),"messages":characters.messages(),
            "ground_update":packet.as_ref().map(|packet| protocol::encode_hex(packet))}),
            wall,
        )?;
        let messages = self.install_character_effects_after_record(characters, &mut native);
        self.ground_runtime = Some(ground);
        // Copied while a bot that has since died may have held its gun.
        self.revoke_stale_bot_ground_turrets();
        self.interdiction_ground = Some(runtime);
        if let Some(packet) = packet {
            self.broadcast_ground_packet(packet);
        }
        Ok(messages)
    }
}

//! Explicit retail static supply sessions for ordinary human healing and grenade refill.
use super::*;
use serde::Deserialize;
use std::{collections::BTreeSet, path::Path};

const MAX_BYTES: u64 = 65_536;
/// v1.0 family 42, the engine's numbering. A 2.12 client names a provider as
/// family 45; the 1793 transcoder renumbers its `0x020b` target to family 42
/// before the engine sees it (`protocol_v212::live_objects::RENUMBERED_FAMILIES`),
/// so a 2.12 world's catalog also lists family-42 targets.
const FAMILY_PREFIX: u32 = 0x2a80_0000;
#[cfg(test)]
const PANAMA: &str = "mag_panama_military_base_final";

/// The 2.12 engine (`retail-v2.12` source set). A catalog that names it is a
/// 2.12 projection and must name one of [`V212_LEVELS`].
pub(crate) const V212_ENGINE_SHA256: &str =
    "705a6ec6a25458b2401b869e75e2904597304e2c06d9534a171a1dcd54aca2b3";

/// (map, mode, level archive, CLV, authored providers) for the 2.12
/// projections (`tools/project-retail-human-resupply.py --source-set
/// retail-v2.12`). 2.12 authors a twelfth VOZ placement. The Interdiction
/// levels and two of the Escalation ones are the original add-on archives, the
/// others clean overlays.
const V212_LEVELS: [(&str, i8, &str, &str, usize); 15] = [
    (
        "mag_cosmodrome_final",
        0,
        "d49e5bd13f4d92735bb559711850a4600a43f4b97ea4df7447cd021f36d08b72",
        "43be2c62bb3e6669a7c06bb3e2117b26d99f374ff6571fd6f0ceda4371d9ae4d",
        5,
    ),
    (
        "mag_kennicott_final",
        0,
        "a2840b85384298d916b8011cc0f16ee501e5a936fd8dbd1a8047e8ec5ef70db7",
        "d841c2705acce2d8da27e90ccb0c7097b4e03f88521579e734c8ab0a91eaf957",
        4,
    ),
    (
        "mag_remote_comms_final",
        0,
        "4581c2c874a62f96933489895d7d20b1dc404e7d4caad33e6b405e1ab04e83da",
        "85b2bd689fc7cc33ccc43fa646c677f2b6633506fb924e04bfc6eeb3919736fa",
        5,
    ),
    (
        "mag_alaska_subpen_final",
        1,
        "266b774e9ac23a23b3aa80b75ea01a316851a33d5f1b1078d89310f416657ed6",
        "38d67b1fcc27e96fcdf051dd727d8e05b53d0c7b2e99036674e2cf5c8a2fc310",
        10,
    ),
    (
        "mag_panama_military_base_final",
        1,
        "a1309fe4460d24ce93ed58f7015b71ae6658364e4c6f205e3d7f7b7c69b80d0c",
        "13cc5cfa6bd2eb335e44421125c00b7d05a7e43bdc60490b5d539f8f9260fb7f",
        9,
    ),
    (
        "mag_voz_final",
        1,
        "4fb4c866e0597849baa086aa34edcfb864d5072630d82237f6bfc537fadac72e",
        "7c881beb633167fff39caef4a5dc968e4f9f822313f73ec35838c5b22a347b88",
        12,
    ),
    (
        "mag_baku_final",
        2,
        "d65df6f53bc824f574de5cd6be8abebe4bd552547ab2b3b8d0206fcaeead55d8",
        "be77631333ceb10beb67c8a8145b8cc902cbece3a75a35ef1ce68b502dd3247a",
        20,
    ),
    (
        "mag_canal_final",
        2,
        "29e2dce6365b51db54d12bc20a9de125faabf15b62f59f76bdb6853459ff0e8f",
        "68bfd55f0c0bb51bc1d48f81422c7f546a9f4869e976be74b4cdc59cb93abec4",
        20,
    ),
    (
        "mag_unalaska_final",
        2,
        "dcac9bfe7bf8039876ecf8c961c136a0d6bebf57550f010ada00c11159e1c74c",
        "0744e8d0f7ae3eb2234ab907e6ae77e09ea06da65f2cd72924d41d9197b4ccbd",
        21,
    ),
    (
        "mag_3fsabotage_valor_final",
        crate::teams::ESCALATION_GAME_TYPE,
        "bb343069c200da1e6a53315f6291d92ac62942f740ddf9b50a2c379faec17c81",
        "64858e3f430c2703253da3ec297f98f4ab018439f7ae72c75291c1be61064a84",
        3,
    ),
    (
        "mag_3fsabotage_raven_final",
        crate::teams::ESCALATION_GAME_TYPE,
        "37cc7bb20b834fe771788ebcd42bc9f90f34272a2e820d5a895b9e732405408c",
        "bc4987efcc9d66caecd59fc23ad2cc58b0b11672a7add891c7f2fcbef615a298",
        3,
    ),
    (
        "mag_3f_sabotage_sver_final",
        crate::teams::ESCALATION_GAME_TYPE,
        "9cf1d717dadb8f8162f0d4ff43c30ec7265fc165801507a2ee5a14fea8e96dda",
        "32a5f06ee17ac137c3d64a48ad2714d784e305899920eec2b43342e4a46da350",
        3,
    ),
    (
        "mag_interdiction_raven_final",
        crate::teams::INTERDICTION_GAME_TYPE,
        "4a9e7e2d13e29fd95030ecb1cba75e81262ef563064b5bd41b1f1ac20cca587e",
        "bbb8149c4aa946f064c7f0c87adf6c5bfd8e3e72a647b53e41780e50e4b8f274",
        5,
    ),
    (
        "mag_interdiction_sver_final",
        crate::teams::INTERDICTION_GAME_TYPE,
        "f8e0282501238dbe5ddc63e5f6605256c065a3642db5b94358f341dc50d4339e",
        "e3ff2fc6b205b0b2aeb884976ad84cf55fc0645439c7b945b357656884233449",
        8,
    ),
    (
        "mag_interdiction_valor_final",
        crate::teams::INTERDICTION_GAME_TYPE,
        "c272f4dcf6c5008cc655f242219eee8f0d70d4c7f83b51318a22f27009b35382",
        "31027677e990469beed28cd0e2d979aeb3cc2473cf30dcaf5968210df9b3b6d9",
        9,
    ),
];

/// Authored provider count for a catalog: a 2.12 catalog must name a pinned
/// 2.12 level and CLV; any other catalog keeps the v1.0 inventory.
fn provider_count(map: &str, mode: i8, source: &Source) -> Option<usize> {
    if source.retail_elf_sha256 == V212_ENGINE_SHA256 {
        return V212_LEVELS
            .iter()
            .find(|(name, level_mode, level, clv, _)| {
                *name == map
                    && *level_mode == mode
                    && *level == source.level_archive_sha256
                    && *clv == source.clv_sha256
            })
            .map(|row| row.4);
    }
    authored_provider_count(map, mode)
}

fn authored_provider_count(map: &str, mode: i8) -> Option<usize> {
    match (map, mode) {
        ("mag_cosmodrome_final" | "mag_remote_comms_final", 0) => Some(5),
        ("mag_kennicott_final", 0) => Some(4),
        ("mag_alaska_subpen_final", 1) => Some(10),
        ("mag_panama_military_base_final", 1) => Some(9),
        ("mag_voz_final", 1) => Some(11),
        ("mag_baku_final" | "mag_canal_final", 2) => Some(20),
        ("mag_unalaska_final", 2) => Some(21),
        _ => None,
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Catalog {
    schema_version: u32,
    format: String,
    application_id: u32,
    map: String,
    mode: i8,
    entity_family: u8,
    attacking_faction: u8,
    spawn_sha256: String,
    collision_sha256: String,
    source: Source,
    providers: Vec<Provider>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    retail_elf_sha256: String,
    level_archive_sha256: String,
    clv_sha256: String,
    clv_member: String,
    id_scope: String,
    allocation_pool_capacity: u16,
    allocation_proof_sha256: String,
    definition: Definition,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    offset: u32,
    token: u32,
    sha256: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Provider {
    packed_target: u32,
    low16: u16,
    tick_rate_seconds: f32,
    percent_refresh_rate: f32,
    #[serde(rename = "box")]
    bounds: ProviderBox,
    source: Placement,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Placement {
    instance_offset: u32,
    instance_name_token: u32,
    instance_sha256: String,
    prefab_path: [u32; 2],
    parent_instance_sha256: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProviderBox {
    center: [f64; 3],
    axes: [[f64; 3]; 3],
    euler_xyz_degrees: [f64; 3],
    scales_xyz: [f64; 3],
    start_tolerance_m: f64,
    unit_half_extent: f64,
}

fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn dot(left: [f64; 3], right: [f64; 3]) -> f64 {
    left.into_iter().zip(right).map(|(a, b)| a * b).sum()
}

impl ProviderBox {
    fn validate(&self) -> bool {
        self.center.into_iter().all(f64::is_finite)
            && self.euler_xyz_degrees.into_iter().all(f64::is_finite)
            && self
                .scales_xyz
                .into_iter()
                .all(|scale| scale.is_finite() && scale > 0.0)
            && self.start_tolerance_m == 1.0
            && self.unit_half_extent == 0.5
            && self
                .axes
                .iter()
                .flatten()
                .zip(
                    bot_resupply_catalog::authored_axes(self.euler_xyz_degrees)
                        .iter()
                        .flatten(),
                )
                .all(|(expected, actual)| (expected - actual).abs() < 1e-6)
    }

    fn contains(&self, position: [f64; 3]) -> bool {
        let displacement = std::array::from_fn(|i| position[i] - self.center[i]);
        self.axes.iter().zip(self.scales_xyz).all(|(axis, scale)| {
            dot(displacement, *axis).abs() <= scale * self.unit_half_extent + self.start_tolerance_m
        })
    }
}

impl Catalog {
    pub(crate) fn load(path: &Path) -> std::io::Result<Self> {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        Self::from_bytes(&bytes).map_err(std::io::Error::other)
    }

    fn from_bytes(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() as u64 > MAX_BYTES {
            return Err("static_resupply_catalog_size_limit");
        }
        let catalog: Self =
            serde_json::from_slice(bytes).map_err(|_| "invalid_static_resupply_catalog")?;
        let source = &catalog.source;
        if catalog.schema_version != 1
            || catalog.format != "mag_retail_human_static_resupply"
            || catalog.application_id != 20231
            || provider_count(&catalog.map, catalog.mode, source) != Some(catalog.providers.len())
            || catalog.entity_family != 42
            || catalog.attacking_faction > 2
            || source.id_scope != "retail_fresh_successful_compiled_load"
            || source.allocation_pool_capacity != 32
            || source.clv_member != format!("/run/mag/ps3/levels/{0}/{0}.clv", catalog.map)
            || source.definition.offset == 0
            || source.definition.token == 0
            || ![
                &catalog.spawn_sha256,
                &catalog.collision_sha256,
                &source.retail_elf_sha256,
                &source.level_archive_sha256,
                &source.clv_sha256,
                &source.allocation_proof_sha256,
                &source.definition.sha256,
            ]
            .into_iter()
            .all(|v| digest(v))
        {
            return Err("invalid_static_resupply_catalog");
        }
        let mut offsets = BTreeSet::new();
        let mut names = BTreeSet::new();
        let mut paths = BTreeSet::new();
        for (index, provider) in catalog.providers.iter().enumerate() {
            let placement = &provider.source;
            if usize::from(provider.low16) != index
                || provider.packed_target != FAMILY_PREFIX | u32::from(provider.low16)
                || !provider.tick_rate_seconds.is_finite()
                || provider.tick_rate_seconds <= 0.0
                || !(0.0..=100.0).contains(&provider.percent_refresh_rate)
                || !provider.bounds.validate()
                || placement.instance_offset == 0
                || placement.instance_name_token == 0
                || !digest(&placement.instance_sha256)
                || !digest(&placement.parent_instance_sha256)
                || !offsets.insert(placement.instance_offset)
                || !names.insert(placement.instance_name_token)
                || !paths.insert(placement.prefab_path)
            {
                return Err("invalid_static_resupply_provider");
            }
        }
        Ok(catalog)
    }

    pub(crate) fn bind(
        &self,
        spawn: &spawn_catalog::SpawnCatalog,
        collision: Option<&collision::CollisionWorld>,
        engine_sha256: &str,
        items: &item_catalog::ItemCatalog,
    ) -> Result<(), &'static str> {
        let world = collision.ok_or("static_resupply_requires_collision")?;
        let profile = spawn.match_profile();
        if spawn.map_name() != self.map
            || world.metadata().map_name != self.map
            || profile.game_type != self.mode
            || profile.attacking_faction != self.attacking_faction
            || spawn.source_sha256() != Some(self.spawn_sha256.as_str())
            || world.source_sha256() != self.collision_sha256
            || engine_sha256 != self.source.retail_elf_sha256
        {
            return Err("static_resupply_profile_source_mismatch");
        }
        items.retail_combat()?;
        Ok(())
    }

    /// The engine this catalog names, when it is of the level archive and CLV
    /// a profile's own configuration names.
    pub(crate) fn engine_of_level(&self, archive: &str, clv: &str) -> Option<&str> {
        (self.source.level_archive_sha256 == archive && self.source.clv_sha256 == clv)
            .then_some(self.source.retail_elf_sha256.as_str())
    }

    fn provider(&self, target: u32) -> Option<&Provider> {
        let index = target as u16;
        self.providers
            .get(usize::from(index))
            .filter(|provider| provider.packed_target == target)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Session {
    pub(super) target: u32,
    generation: u32,
    round: u64,
    elapsed: f32,
    interval: f32,
    updated: Duration,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Change {
    Start(Session),
    Stop(u32),
}

fn interval(base: f32, modifier: f32) -> Result<f32, &'static str> {
    let interval = base.mul_add(modifier, base);
    if interval.is_finite() && interval > 0.0 {
        Ok(interval)
    } else {
        Err("invalid_static_resupply_interval")
    }
}

/// The resupplied item and its inventory cap in each equipment gear.
fn equipped_grenades<W: Write>(
    actor: &Active,
    engine: &Engine<W>,
) -> [Option<(u16, u8)>; crate::GRENADE_GEARS.len()] {
    let kit = actor.equipped_loadout();
    crate::GRENADE_GEARS.map(|gear| {
        let item = resources::grenade_item(kit.as_ref(), gear, engine.uses_depot_gear())?;
        resupply_cap(actor, engine, item)
    })
}

fn resupply_cap<W: Write>(actor: &Active, engine: &Engine<W>, item: u16) -> Option<(u16, u8)> {
    if engine.gas_grenades.as_deref().is_some_and(|catalog| {
        catalog
            .variant(actor.reservation.character.faction, item)
            .is_some()
            && !catalog.allowed(actor)
    }) {
        return None;
    }
    // Exactly the same configured item/faction capability authorizes launch.
    let cap = engine
        .grenade_parameters(actor.reservation.character.faction, item)?
        .initial_count;
    (cap > 0).then_some((item, cap))
}

fn living_generation(actor: &Active) -> Option<u32> {
    match actor.life {
        CharacterLife::Alive {
            generation,
            health_quarter_points,
        } if health_quarter_points > 0
            && actor.ready_for_updates
            && actor.entered_game
            && actor.initial_objects.is_some()
            && !actor.is_mounted() =>
        {
            Some(generation)
        }
        _ => None,
    }
}

fn inside(actor: &Active, provider: &Provider) -> bool {
    actor.tracking.sample.as_ref().is_some_and(|sample| {
        let p = sample.position;
        provider.bounds.contains([p.x, p.y, p.z].map(f64::from))
    })
}

impl<W: Write> Engine<W> {
    fn static_resupply_catalog(&self) -> Option<&Catalog> {
        self.acquisition_gameplay
            .as_ref()
            .and_then(|world| world.setup.human_static_resupply.as_deref())
            .or_else(|| {
                self.domination_gameplay
                    .as_ref()?
                    .state
                    .human_static_resupply
                    .as_deref()
            })
            .or(self.profile_static_resupply.as_deref())
    }

    pub(super) fn plan_static_resupply(
        &self,
        actor: &Active,
        request: protocol::StaticResupply,
        now: Duration,
        leadership: &leadership_runtime::LeadershipPlan,
    ) -> Result<Option<Change>, &'static str> {
        use protocol::StaticResupplyPhase;
        let catalog = self
            .static_resupply_catalog()
            .ok_or("static_resupply_not_configured")?;
        let provider = catalog
            .provider(request.target)
            .ok_or("unknown_static_resupply_provider")?;
        let existing = actor
            .static_resupply
            .iter()
            .find(|session| session.target == request.target);
        if request.phase == StaticResupplyPhase::Stop {
            return existing
                .map(|_| Some(Change::Stop(request.target)))
                .ok_or("static_resupply_session_not_owned");
        }
        if !self.match_started || self.match_terminal.is_some() || !self.round_combat_allowed(now) {
            return Err("static_resupply_round_inactive");
        }
        let generation = living_generation(actor).ok_or("static_resupply_character_ineligible")?;
        if provider.percent_refresh_rate == 0.0
            && equipped_grenades(actor, self).iter().all(Option::is_none)
            && !self
                .infantry_rockets
                .as_deref()
                .is_some_and(|catalog| infantry_rocket_runtime::State::can_resupply(actor, catalog))
            && !self
                .guided_launchers
                .as_deref()
                .is_some_and(|c| infantry_rocket_runtime::State::can_resupply_guided(actor, c))
            && !self
                .underbarrel_launchers
                .as_deref()
                .is_some_and(|catalog| {
                    infantry_rocket_runtime::State::can_resupply_underbarrel(actor, catalog)
                })
        {
            return Err("static_resupply_ordinary_frag_required");
        }
        if !inside(actor, provider) {
            return Err("static_resupply_outside_provider");
        }
        if existing.is_some_and(|session| {
            session.generation == generation && session.round == self.round_number
        }) {
            return Ok(None);
        }
        Ok(Some(Change::Start(Session {
            target: request.target,
            generation,
            round: self.round_number,
            elapsed: 0.0,
            interval: interval(
                provider.tick_rate_seconds,
                leadership.modifiers(actor).value("kCharModResupplyRate"),
            )?,
            updated: now,
        })))
    }

    pub(super) fn tick_human_static_resupply(
        &mut self,
        now: Duration,
        wall: u64,
    ) -> Result<(), &'static str> {
        let Some(catalog) = self.static_resupply_catalog() else {
            return Ok(());
        };
        if !self
            .active
            .iter()
            .chain(self.peers.values())
            .any(|actor| !actor.static_resupply.is_empty())
        {
            return Ok(());
        }
        let round_active =
            self.match_started && self.match_terminal.is_none() && self.round_combat_allowed(now);
        let leadership = self.plan_leadership(now)?;
        let mut planned = Vec::new();
        let mut updates = Vec::new();
        let mut audit = Vec::new();
        for actor in self.active.iter().chain(self.peers.values()) {
            if actor.static_resupply.is_empty() {
                continue;
            }
            let generation = living_generation(actor);
            let frags = equipped_grenades(actor, self);
            let launcher = self
                .infantry_rockets
                .as_deref()
                .filter(|catalog| infantry_rocket_runtime::State::can_resupply(actor, catalog));
            let guided = self
                .guided_launchers
                .as_deref()
                .filter(|c| infantry_rocket_runtime::State::can_resupply_guided(actor, c));
            let underbarrel = self.underbarrel_launchers.as_deref().filter(|catalog| {
                infantry_rocket_runtime::State::can_resupply_underbarrel(actor, catalog)
            });
            let mut launcher_state = None;
            let modifiers = leadership.modifiers(actor);
            let mut health_update = None;
            let mut sessions = Vec::with_capacity(actor.static_resupply.len());
            let mut remaining = crate::GRENADE_GEARS.map(|gear| actor.grenade_count(gear));
            let mut changed = false;
            for session in &actor.static_resupply {
                let Some(provider) = catalog.provider(session.target).filter(|provider| {
                    round_active
                        && session.round == self.round_number
                        && generation == Some(session.generation)
                        && inside(actor, provider)
                }) else {
                    changed = true;
                    audit.push(json!({"reservation":actor.reservation.id,"provider":session.target,"operation":"cancel"}));
                    continue;
                };
                if provider.percent_refresh_rate == 0.0
                    && frags.iter().all(Option::is_none)
                    && launcher.is_none()
                    && underbarrel.is_none()
                    && guided.is_none()
                {
                    changed = true;
                    audit.push(json!({"reservation":actor.reservation.id,"provider":session.target,"operation":"cancel"}));
                    continue;
                }
                let elapsed = session.elapsed + now.saturating_sub(session.updated).as_secs_f32();
                if elapsed < session.interval || now <= session.updated {
                    sessions.push(*session);
                    continue;
                }
                let mut next = *session;
                next.elapsed = elapsed - session.interval;
                next.interval = interval(
                    provider.tick_rate_seconds,
                    modifiers.value("kCharModResupplyRate"),
                )?;
                next.updated = now;
                let before = health_update.unwrap_or(actor.last_damage);
                let heal = if provider.percent_refresh_rate > 0.0 {
                    modifiers.max_health_quarter_points()?;
                    static_supply_heal::apply(
                        before,
                        modifiers.max_health_hp(),
                        provider.percent_refresh_rate,
                    )
                } else {
                    None
                };
                if let Some(model) = heal {
                    health_update = Some(model);
                }
                let after: [u8; crate::GRENADE_GEARS.len()] =
                    std::array::from_fn(|gear| frags[gear].map_or(remaining[gear], |(_, cap)| cap));
                if launcher_state.is_none()
                    && let Some(catalog) = launcher
                {
                    launcher_state = infantry_rocket_runtime::State::refill_for(actor, catalog)?;
                }
                if let Some(catalog) = guided {
                    launcher_state = infantry_rocket_runtime::State::refill_guided_for(
                        actor,
                        catalog,
                        launcher_state,
                    )?;
                }
                if let Some(catalog) = underbarrel {
                    launcher_state = infantry_rocket_runtime::State::refill_underbarrel_for(
                        actor,
                        catalog,
                        launcher_state,
                    )?;
                }
                let mut pulse = json!({"reservation":actor.reservation.id,"provider":session.target,"operation":"pulse",
                    "world":actor.reservation.world,"round":session.round,"generation":session.generation,
                    "item":frags[0].map(|(item, _)| item),"before":remaining[0],"after":after[0],
                    "gear5_item":frags[1].map(|(item, _)| item),"gear5_before":remaining[1],"gear5_after":after[1],
                    "interval_seconds":next.interval,
                    "health_before":before.health_quarter_points,
                    "health_after":heal.map(|model| model.health_quarter_points),
                    "launcher_refilled":launcher_state.is_some()});
                if let Some((item, _)) = frags[2] {
                    pulse["gear3_item"] = json!(item);
                    pulse["gear3_before"] = json!(remaining[2]);
                    pulse["gear3_after"] = json!(after[2]);
                }
                audit.push(pulse);
                remaining = after;
                sessions.push(next);
                changed = true;
            }
            if changed {
                if let Some(damage) = health_update {
                    let packet = replication::CharacterDamageUpdate {
                        seated_exit: None,
                        sequence: 2,
                        timestamp_ms: now.as_millis() as u32,
                        object_index: actor.reservation.player,
                        damage,
                        forced_state: None,
                    }
                    .encode_with_profile(self.wire_profile)?;
                    updates.push(packet);
                }
                planned.push((
                    actor.reservation.id.clone(),
                    sessions,
                    remaining,
                    health_update.zip(generation),
                    launcher_state,
                ));
            }
        }
        if planned.is_empty() {
            return Ok(());
        }
        // Shared FIFO capacity excludes separately reserved Hospital bootstrap
        // frames. Deferral still lets the scheduler drain that FIFO this tick.
        if !updates.is_empty()
            && self.active.iter().chain(self.peers.values()).any(|actor| {
                actor.initial_objects.is_some()
                    && (actor.replication_backlogged
                        || actor.ordinary_shared_len().saturating_add(updates.len())
                            > actor.shared_queue_limit)
            })
        {
            return Ok(());
        }
        self.record(
            json!({"op":"human_static_resupply_tick","timestamp_ms":now.as_millis() as u64,
            "recipients":audit,"health_updates":updates.iter()
                .map(|packet| protocol::encode_hex(packet)).collect::<Vec<_>>()}),
            wall,
        )?;
        for (reservation, sessions, remaining, health, launcher_state) in planned {
            if let Some(actor) = self
                .active
                .as_mut()
                .filter(|actor| actor.reservation.id == reservation)
                .or_else(|| self.peers.get_mut(&reservation))
            {
                actor.static_resupply = sessions;
                for (gear, count) in crate::GRENADE_GEARS.into_iter().zip(remaining) {
                    actor.set_grenade_count(gear, count);
                }
                if let Some(state) = launcher_state {
                    actor.infantry_rocket_state = state;
                }
                if let Some((damage, generation)) = health {
                    actor.last_damage = damage;
                    actor.life = CharacterLife::Alive {
                        generation,
                        health_quarter_points: damage.health_quarter_points,
                    };
                }
            }
        }
        for actor in self
            .active
            .iter_mut()
            .chain(self.peers.values_mut())
            .filter(|actor| actor.initial_objects.is_some())
        {
            for packet in &updates {
                actor.queue_shared(packet.clone());
                actor.ordered_health_pending = true;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::spawn_progression::{dispatch, ready};
    use std::sync::Arc;

    fn document() -> Value {
        document_for(PANAMA, 1, 9)
    }

    pub(crate) fn document_for(map: &str, mode: i8, count: u32) -> Value {
        let hash = "a".repeat(64);
        json!({
            "schema_version":1,"format":"mag_retail_human_static_resupply",
            "application_id":20231,"map":map,"mode":mode,"entity_family":42,
            "attacking_faction":0,"spawn_sha256":hash,"collision_sha256":hash,
            "source":{"retail_elf_sha256":hash,"level_archive_sha256":hash,
                "clv_sha256":hash,"clv_member":format!("/run/mag/ps3/levels/{map}/{map}.clv"),
                "id_scope":"retail_fresh_successful_compiled_load","allocation_pool_capacity":32,
                "allocation_proof_sha256":hash,"definition":{"offset":32,"token":99,"sha256":hash}},
            "providers":(0..count).map(|index| json!({
                "packed_target":FAMILY_PREFIX | index,"low16":index,
                "tick_rate_seconds":1.0,"percent_refresh_rate":7.0,
                "box":{"center":[20.0,0.0,0.0],"axes":[[0.0,0.0,1.0],[0.0,1.0,0.0],[-1.0,0.0,0.0]],
                    "euler_xyz_degrees":[0.0,-90.0,0.0],"scales_xyz":[4.0,2.0,6.0],
                    "start_tolerance_m":1.0,"unit_half_extent":0.5},
                "source":{"instance_offset":100+index,"instance_name_token":200+index,
                    "instance_sha256":hash,"parent_instance_sha256":hash,"prefab_path":[300+index,0]}
            })).collect::<Vec<_>>()
        })
    }

    /// A pinned 2.12 level's supply points, bound to the given spawn catalog
    /// and collision world.
    pub(crate) fn level_document(map: &str, spawns: &str, collision: &str) -> Value {
        let row = V212_LEVELS.iter().find(|row| row.0 == map).unwrap();
        let mut value = document_for(map, row.1, row.4 as u32);
        value["spawn_sha256"] = json!(spawns);
        value["collision_sha256"] = json!(collision);
        value["source"]["retail_elf_sha256"] = json!(V212_ENGINE_SHA256);
        value["source"]["level_archive_sha256"] = json!(row.2);
        value["source"]["clv_sha256"] = json!(row.3);
        value
    }

    fn parse(value: &Value) -> Result<Catalog, &'static str> {
        Catalog::from_bytes(&serde_json::to_vec(value).unwrap())
    }

    /// A synthetic Sabotage supply catalog whose every box is centred on `at`,
    /// with the 0x020b request that starts or stops (`phase` 0 or 1) a session
    /// at its first provider.
    pub(crate) fn sabotage_supply_at(at: [f32; 3]) -> (Arc<Catalog>, impl Fn(u8) -> Vec<u8>) {
        let mut document = document_for("mag_cosmodrome_final", 0, 5);
        for provider in document["providers"].as_array_mut().unwrap() {
            provider["box"]["center"] = json!(at);
        }
        (Arc::new(parse(&document).unwrap()), |phase| {
            request(phase, FAMILY_PREFIX)
        })
    }

    fn fixture() -> Engine<Vec<u8>> {
        let mut engine = acquisition_structural::connected_tests::fixture();
        Arc::get_mut(&mut engine.acquisition_gameplay.as_mut().unwrap().setup)
            .unwrap()
            .human_static_resupply = Some(Arc::new(parse(&document()).unwrap()));
        engine.item_catalog = human_kill_reward_tests::grenade_items_with_cover();
        let mut equipped_engine = human_kill_reward_tests::fixture();
        let equipped = equipped_engine.active.as_mut().unwrap();
        let mut kit = equipped.spawned_loadout.take().unwrap();
        kit.inventories[0].slots[4] = Some(4);
        let source = engine.active.as_mut().unwrap();
        ready(source);
        source.mounted_bunker = None;
        source.mounted_seat = None;
        source.grenade_remaining = 1;
        source.current_inventory_handle = equipped.current_inventory_handle;
        source.spawned_loadout = Some(kit);
        source.life = CharacterLife::Alive {
            generation: 4,
            health_quarter_points: 400,
        };
        source.last_damage.health_quarter_points = 400;
        set_position(&mut engine, 20.0);
        engine
    }

    fn set_position(engine: &mut Engine<Vec<u8>>, x: f32) {
        engine.active.as_mut().unwrap().tracking.server_position(
            replication::CharacterPosition { x, y: 0., z: 0. },
            player_tracking::PositionOrigin::ServerSpawn,
            1,
        );
    }

    fn request(phase: u8, target: u32) -> Vec<u8> {
        let mut bytes = vec![2, 11, phase];
        bytes.extend(target.to_be_bytes());
        bytes
    }

    fn tick(engine: &mut Engine<Vec<u8>>, now_ms: u64) -> Result<(), &'static str> {
        engine.tick_human_static_resupply(Duration::from_millis(now_ms), 1)
    }

    fn ammo(engine: &Engine<Vec<u8>>) -> u8 {
        engine.active.as_ref().unwrap().grenade_remaining
    }

    #[test]
    fn human_static_resupply_refills_configured_smoke_without_frag_metadata() {
        let mut engine = fixture();
        let faction = engine
            .active
            .as_ref()
            .unwrap()
            .reservation
            .character
            .faction;
        let variants = std::array::from_fn(|index| crate::smoke_grenades::Variant {
            faction: index as u8,
            item_id: 451 + index as u16,
            ammo_token: 800 + index as u32,
            initial_count: 2,
            fuse_ms: 100,
            projectile_lifetime_ms: 2000,
            volume_duration_ms: 750,
        });
        engine.smoke_grenades = Some(Arc::new(crate::smoke_grenades::Catalog::synthetic(
            variants,
        )));
        let actor = engine.active.as_mut().unwrap();
        actor.spawned_loadout.as_mut().unwrap().inventories[0].slots[4] =
            Some(451 + u16::from(faction));
        actor.grenade_remaining = 0;
        dispatch(&mut engine, &request(0, FAMILY_PREFIX), 200).unwrap();
        tick(&mut engine, 1199).unwrap();
        assert_eq!(ammo(&engine), 0);
        tick(&mut engine, 1200).unwrap();
        assert_eq!(ammo(&engine), 2);
        for (slot, now) in [(3, 1201), (2, 1202)] {
            let launch = hospital_rocket_runtime::tests::launch_wire(&engine, slot, 4);
            dispatch(&mut engine, &launch, now).unwrap();
        }
        assert_eq!(ammo(&engine), 0);
        assert!(engine.active.as_ref().unwrap().projectiles.get(2).is_some());
        assert!(engine.active.as_ref().unwrap().projectiles.get(3).is_some());
    }

    #[test]
    fn heavy_only_supply_pulse_refills_the_current_single_inventory() {
        let mut e = fixture();
        e.v212 = Some(protocol_v212::live::Dialect::new(
            protocol_v212::OptIn::from_value(Some("1")).unwrap(),
            protocol_v212::live::LiveConfig::default(),
        ));
        e.smoke_grenades = Some(Arc::new(smoke_grenades::Catalog::depot(
            std::array::from_fn(|f| smoke_grenades::Variant {
                faction: f as u8,
                item_id: 451 + f as u16,
                ammo_token: 800 + f as u32,
                initial_count: 2,
                fuse_ms: 100,
                projectile_lifetime_ms: 2000,
                volume_duration_ms: 750,
            }),
            8.,
        )));
        let actor = e.active.as_mut().unwrap();
        let kit = actor.spawned_loadout.as_mut().unwrap();
        let mut single = kit.inventories[0].clone();
        single.slots[4] = None;
        single.slots[3] = Some(451 + u16::from(actor.reservation.character.faction));
        kit.single = Some(single);
        actor
            .current_inventory_handle
            .as_mut()
            .unwrap()
            .inventory_index = replication::SINGLE_INVENTORY_INDEX;
        actor.set_grenade_count(3, 0);
        dispatch(&mut e, &request(0, FAMILY_PREFIX), 200).unwrap();
        tick(&mut e, 1199).unwrap();
        assert_eq!(e.active.as_ref().unwrap().grenade_count(3), 0);
        tick(&mut e, 1200).unwrap();
        assert_eq!(e.active.as_ref().unwrap().grenade_count(3), 2);
        let wire = hospital_rocket_runtime::tests::launch_wire(&e, 0, 3);
        dispatch(&mut e, &wire, 1201).unwrap();
        assert_eq!(e.active.as_ref().unwrap().grenade_count(3), 1);
        assert_eq!(ammo(&e), 1);
    }

    #[test]
    fn v212_depot_gas_refills_and_throws_from_gear_five_without_skills() {
        let mut engine = fixture();
        let variants = std::array::from_fn(|f| crate::gas_grenades::Variant {
            faction: f as u8,
            item_id: 451 + f as u16,
            ammo_token: 800 + f as u32,
            initial_count: 2,
            fuse_ms: 100,
            projectile_lifetime_ms: 2000,
            volume_duration_ms: 5000,
            warmup_ms: 1000,
            interval_ms: 500,
            inner_radius_m: 2.,
            outer_radius_m: 4.,
            inner_scale: 0.5,
            outer_scale: 0.,
            character_hp_per_pulse: 5.,
        });
        engine.gas_grenades = Some(Arc::new(crate::gas_grenades::Catalog::depot(variants)));
        let actor = engine.active.as_mut().unwrap();
        actor.reservation.character.skills = None;
        actor.spawned_loadout.as_mut().unwrap().inventories[0].slots[5] =
            Some(451 + u16::from(actor.reservation.character.faction));
        actor.gear5_grenade_remaining = 0;
        dispatch(&mut engine, &request(0, FAMILY_PREFIX), 200).unwrap();
        tick(&mut engine, 1200).unwrap();
        assert_eq!(engine.active.as_ref().unwrap().gear5_grenade_remaining, 2);
        let wire = hospital_rocket_runtime::tests::launch_wire(&engine, 3, 5);
        dispatch(&mut engine, &wire, 1201).unwrap();
        assert_eq!(engine.active.as_ref().unwrap().gear5_grenade_remaining, 1);
    }

    #[test]
    fn human_static_resupply_refills_configured_flash_to_three_without_skill_53() {
        let mut engine = fixture();
        let variants = std::array::from_fn(|f| crate::flash_grenades::Variant {
            faction: f as u8,
            item_id: 451 + f as u16,
            ammo_token: 800 + f as u32,
            initial_count: 3,
            fuse_ms: 100,
            projectile_lifetime_ms: 2000,
            inner_radius_m: 10.,
            outer_radius_m: 40.,
            material_penetration: 1.7,
        });
        engine.flash_grenades = Some(Arc::new(crate::flash_grenades::Catalog::synthetic(
            variants,
        )));
        let actor = engine.active.as_mut().unwrap();
        actor.spawned_loadout.as_mut().unwrap().inventories[0].slots[4] =
            Some(451 + u16::from(actor.reservation.character.faction));
        actor.grenade_remaining = 0;
        actor.reservation.character.skills = Some([1, 0, 0, 0, 0]);
        dispatch(&mut engine, &request(0, FAMILY_PREFIX), 200).unwrap();
        tick(&mut engine, 1199).unwrap();
        assert_eq!(ammo(&engine), 0);
        tick(&mut engine, 1200).unwrap();
        assert_eq!(ammo(&engine), 3);
        for (slot, now) in [(3, 1201), (2, 1202), (1, 1203)] {
            let wire = hospital_rocket_runtime::tests::launch_wire(&engine, slot, 4);
            dispatch(&mut engine, &wire, now).unwrap();
        }
        assert_eq!(ammo(&engine), 0);
    }

    #[test]
    fn human_static_resupply_native_start_duplicate_due_and_refire() {
        let mut engine = fixture();
        let launch = hospital_rocket_runtime::tests::launch_wire(&engine, 3, 4);
        dispatch(&mut engine, &launch, 100).unwrap();
        assert_eq!(ammo(&engine), 0);
        assert!(engine.active.as_ref().unwrap().projectiles.get(3).is_some());
        let start = request(0, FAMILY_PREFIX);
        assert!(dispatch(&mut engine, &start, 200).unwrap().is_empty());
        assert!(dispatch(&mut engine, &start, 1100).unwrap().is_empty());
        tick(&mut engine, 1199).unwrap();
        assert_eq!(ammo(&engine), 0);
        tick(&mut engine, 1200).unwrap();
        assert_eq!(ammo(&engine), 1);
        let second_launch = hospital_rocket_runtime::tests::launch_wire(&engine, 2, 4);
        dispatch(&mut engine, &second_launch, 1201).unwrap();
        assert_eq!(ammo(&engine), 0);
        assert!(engine.active.as_ref().unwrap().projectiles.get(2).is_some());
        tick(&mut engine, 1200).unwrap();
        assert_eq!(ammo(&engine), 0);
    }

    #[test]
    fn human_static_resupply_rejects_wrong_world_and_plugin() {
        let mut engine = fixture();
        let packet = request(0, FAMILY_PREFIX);
        let actor = engine.active.as_ref().unwrap();
        let decoded = DecodedEvent::with_profile(
            &packet,
            actor.reservation.player,
            engine.wire_profile,
            engine.ground_driver_enabled(),
        );
        let anchor = (
            actor.reservation.id.clone(),
            actor.reservation.player,
            actor.reservation.world,
        );
        let event = |world, plugin| events::EventInput {
            reservation_id: anchor.0.clone(),
            player_id: anchor.1,
            world_id: world,
            transport: Transport::Udp,
            direction: Direction::ClientToServer,
            rt_type: 0x3d,
            plugin_id: Some(plugin),
            payload_hex: protocol::encode_hex(&packet),
        };
        assert_eq!(
            engine
                .handle_event(
                    event(anchor.2 + 1, 1),
                    &decoded,
                    Duration::from_millis(200),
                    1
                )
                .unwrap_err(),
            "identity_mismatch",
        );
        engine
            .handle_event(event(anchor.2, 2), &decoded, Duration::from_millis(300), 1)
            .unwrap();
        assert!(engine.active.as_ref().unwrap().static_resupply.is_empty());
    }

    #[test]
    fn human_static_resupply_stop_cancels_only_the_exact_owned_provider() {
        let mut engine = fixture();
        engine.active.as_mut().unwrap().grenade_remaining = 0;
        let start = request(0, FAMILY_PREFIX);
        dispatch(&mut engine, &start, 200).unwrap();
        dispatch(&mut engine, &request(1, FAMILY_PREFIX | 1), 300).unwrap();
        assert_eq!(engine.active.as_ref().unwrap().static_resupply.len(), 1);
        dispatch(&mut engine, &request(1, FAMILY_PREFIX), 400).unwrap();
        tick(&mut engine, 1400).unwrap();
        assert_eq!(ammo(&engine), 0);
        assert!(engine.active.as_ref().unwrap().static_resupply.is_empty());
    }

    #[test]
    fn human_static_resupply_requires_exact_provider_and_authored_position() {
        let catalog = parse(&document()).unwrap();
        let provider = catalog.provider(FAMILY_PREFIX).unwrap();
        assert!(provider.bounds.contains([24., 2., 3.]));
        assert!(!provider.bounds.contains([24.001, 2., 3.]));
        let mut engine = fixture();
        set_position(&mut engine, 24.01);
        dispatch(&mut engine, &request(0, FAMILY_PREFIX), 200).unwrap();
        set_position(&mut engine, 20.);
        dispatch(&mut engine, &request(0, FAMILY_PREFIX | 0xffff), 300).unwrap();
        assert!(engine.active.as_ref().unwrap().static_resupply.is_empty());

        dispatch(&mut engine, &request(0, FAMILY_PREFIX), 400).unwrap();
        set_position(&mut engine, 25.);
        tick(&mut engine, 1400).unwrap();
        assert!(engine.active.as_ref().unwrap().static_resupply.is_empty());
    }

    #[test]
    fn human_static_resupply_refused_record_preserves_timer_and_budget() {
        let mut engine = fixture();
        engine.active.as_mut().unwrap().grenade_remaining = 0;
        dispatch(&mut engine, &request(0, FAMILY_PREFIX), 200).unwrap();
        engine.max_log = 0;
        assert!(tick(&mut engine, 1200).is_err());
        assert_eq!(ammo(&engine), 0);
        let session = &engine.active.as_ref().unwrap().static_resupply[0];
        assert_eq!(session.updated, Duration::from_millis(200));
        assert_eq!(session.elapsed, 0.0);
    }

    #[test]
    fn human_static_resupply_refused_start_does_not_install_a_timer() {
        let mut engine = fixture();
        engine.max_log = engine.written;
        assert!(dispatch(&mut engine, &request(0, FAMILY_PREFIX), 200).is_err());
        assert!(engine.active.as_ref().unwrap().static_resupply.is_empty());
    }

    #[test]
    fn human_static_resupply_mount_cancels_before_a_due_pulse() {
        let mut engine = fixture();
        engine.active.as_mut().unwrap().grenade_remaining = 0;
        dispatch(&mut engine, &request(0, FAMILY_PREFIX), 200).unwrap();
        engine.active.as_mut().unwrap().mounted_seat = Some(1);
        tick(&mut engine, 1200).unwrap();
        assert_eq!(ammo(&engine), 0);
        assert!(engine.active.as_ref().unwrap().static_resupply.is_empty());
    }

    #[test]
    fn human_static_resupply_refused_staged_lethal_preserves_live_session() {
        use crate::acquisition_character_effects::{NativeState, Request, Target};
        let mut engine = fixture();
        dispatch(&mut engine, &request(0, FAMILY_PREFIX), 200).unwrap();
        let actor = engine.active.as_ref().unwrap();
        assert_eq!(actor.static_resupply.len(), 1);
        let target = Target {
            character_id: 0x0380_0000 | u32::from(actor.reservation.player),
            generation: 4,
            world: actor.reservation.world,
        };
        let mut native = std::collections::BTreeMap::from([(
            target.character_id,
            NativeState {
                invulnerability: Some(2),
                associated_vehicle: Some(protocol::VictimWasMounted::NoAssociatedVehicle),
            },
        )]);
        let candidate = engine
            .prepare_acquisition_character_effects(
                &[(
                    target,
                    Request::VolumeLethal {
                        victim_vector: [1., 0., 0.],
                    },
                )],
                &native,
                Duration::from_millis(250),
            )
            .unwrap();
        assert!(engine.active.as_ref().unwrap().life.is_alive());
        engine.max_log = engine.written;
        assert!(
            engine
                .record_acquisition_character_effects(candidate, &mut native, 1)
                .is_err()
        );
        let actor = engine.active.as_ref().unwrap();
        assert!(actor.life.is_alive());
        assert_eq!(actor.static_resupply.len(), 1);
    }

    #[test]
    fn human_static_resupply_late_update_consumes_only_one_interval() {
        let mut engine = fixture();
        engine.active.as_mut().unwrap().grenade_remaining = 0;
        dispatch(&mut engine, &request(0, FAMILY_PREFIX), 200).unwrap();
        tick(&mut engine, 3700).unwrap();
        assert_eq!(ammo(&engine), 1);
        let session = &engine.active.as_ref().unwrap().static_resupply[0];
        assert_eq!(session.elapsed, 2.5);
        assert_eq!(session.updated, Duration::from_millis(3700));
    }

    #[test]
    fn human_static_resupply_due_uses_stored_interval_before_refreshing_modifier() {
        let qualified_modifiers = |modifier| {
            let catalog = skill_catalog::SkillCatalog::from_value(json!({
                "application_id":20231,"schema_version":2,
                "table":{"Skills":{"MagCharacterSkill0":{"MagCharacterSkill":{
                    "Default":{"Modifier":"kCharModResupplyRate","ModifierValue":modifier},
                    "Green":{"Available":true},"Black":{"Available":true},"Red":{"Available":true}
                }}}}
            }))
            .unwrap();
            catalog.resolve(0, &[1, 0, 0, 0, 0]).unwrap()
        };
        let mut engine = fixture();
        let actor = engine.active.as_mut().unwrap();
        actor.modifiers = qualified_modifiers(0.25);
        actor.grenade_remaining = 0;
        dispatch(&mut engine, &request(0, FAMILY_PREFIX), 200).unwrap();
        let actor = engine.active.as_mut().unwrap();
        assert_eq!(actor.static_resupply[0].interval, 1.25);
        actor.modifiers = qualified_modifiers(0.5);
        tick(&mut engine, 1449).unwrap();
        assert_eq!(ammo(&engine), 0);
        tick(&mut engine, 1450).unwrap();
        assert_eq!(ammo(&engine), 1);
        let session = &engine.active.as_ref().unwrap().static_resupply[0];
        assert_eq!(session.interval, 1.5);
        assert_eq!(session.elapsed, 0.0);
    }

    #[test]
    fn human_static_resupply_requires_current_life_and_round() {
        let mut engine = fixture();
        let start = request(0, FAMILY_PREFIX);
        engine.active.as_mut().unwrap().grenade_remaining = 0;
        dispatch(&mut engine, &start, 200).unwrap();
        engine.active.as_mut().unwrap().life = CharacterLife::Alive {
            generation: 5,
            health_quarter_points: 400,
        };
        tick(&mut engine, 1200).unwrap();
        assert_eq!(ammo(&engine), 0);
        assert!(engine.active.as_ref().unwrap().static_resupply.is_empty());
        dispatch(&mut engine, &start, 1300).unwrap();
        engine.round_number += 1;
        tick(&mut engine, 2300).unwrap();
        assert_eq!(ammo(&engine), 0);
        assert!(engine.active.as_ref().unwrap().static_resupply.is_empty());
    }

    #[test]
    fn human_static_resupply_catalog_checks_each_mode_map_inventory() {
        for (map, mode, count) in [
            ("mag_cosmodrome_final", 0, 5),
            ("mag_kennicott_final", 0, 4),
            ("mag_remote_comms_final", 0, 5),
            ("mag_alaska_subpen_final", 1, 10),
            (PANAMA, 1, 9),
            ("mag_voz_final", 1, 11),
            ("mag_baku_final", 2, 20),
            ("mag_canal_final", 2, 20),
            ("mag_unalaska_final", 2, 21),
        ] {
            assert!(parse(&document_for(map, mode, count)).is_ok());
            assert!(parse(&document_for(map, 3 - mode, count)).is_err());
            assert!(parse(&document_for(map, mode, count - 1)).is_err());
        }
    }

    #[test]
    fn human_static_resupply_catalog_pins_2_12_levels_by_engine() {
        let voz = V212_LEVELS
            .iter()
            .find(|row| row.0 == "mag_voz_final")
            .unwrap();
        let v212 = |count: u32| {
            let mut value = document_for(voz.0, voz.1, count);
            value["source"]["retail_elf_sha256"] = json!(V212_ENGINE_SHA256);
            value["source"]["level_archive_sha256"] = json!(voz.2);
            value["source"]["clv_sha256"] = json!(voz.3);
            value
        };
        // 2.12 authors a twelfth VOZ provider; v1.0 has eleven.
        assert!(parse(&v212(12)).is_ok());
        assert!(parse(&v212(11)).is_err());
        assert!(parse(&document_for(voz.0, voz.1, 12)).is_err());
        assert!(parse(&document_for(voz.0, voz.1, 11)).is_ok());
        for (key, value) in [
            ("level_archive_sha256", "b".repeat(64)),
            ("clv_sha256", "b".repeat(64)),
        ] {
            let mut moved = v212(12);
            moved["source"][key] = json!(value);
            assert!(parse(&moved).is_err(), "{key}");
        }
        let mut other_mode = v212(12);
        other_mode["mode"] = json!(2);
        assert!(parse(&other_mode).is_err());
        for (map, mode, level, clv, count) in V212_LEVELS {
            let mut value = document_for(map, mode, count as u32);
            value["source"]["retail_elf_sha256"] = json!(V212_ENGINE_SHA256);
            value["source"]["level_archive_sha256"] = json!(level);
            value["source"]["clv_sha256"] = json!(clv);
            assert!(parse(&value).is_ok(), "{map}");
        }
    }

    #[test]
    fn human_static_resupply_catalog_rejects_unqualified_id_and_shape() {
        let mut invalid = document();
        invalid["providers"][0]["packed_target"] = json!(FAMILY_PREFIX | 1);
        assert!(parse(&invalid).is_err());
        let mut invalid = document();
        invalid["providers"][0]["box"]["axes"][0] = json!([0., 1., 0.]);
        assert!(parse(&invalid).is_err());
        let mut invalid = document();
        invalid["source"]["unexpected"] = json!(true);
        assert!(parse(&invalid).is_err());
    }
    fn wounded(engine: &mut Engine<Vec<u8>>, hp: u16) {
        let actor = engine.active.as_mut().unwrap();
        actor.life = CharacterLife::Alive {
            generation: 4,
            health_quarter_points: hp,
        };
        actor.last_damage = replication::CharacterDamage {
            health_quarter_points: hp,
            last_location_and_type: 0x23,
            conditions: 4,
            last_attacker: 0x0380_0007,
            last_source_object: 0x0680_0002,
            last_user_data: 123,
        };
        actor.grenade_remaining = 0;
    }

    fn configure_health_rate(engine: &mut Engine<Vec<u8>>, rate: f32) {
        let mut catalog = document();
        for provider in catalog["providers"].as_array_mut().unwrap() {
            provider["percent_refresh_rate"] = json!(rate);
        }
        Arc::get_mut(&mut engine.acquisition_gameplay.as_mut().unwrap().setup)
            .unwrap()
            .human_static_resupply = Some(Arc::new(parse(&catalog).unwrap()));
    }

    fn health(engine: &Engine<Vec<u8>>) -> u16 {
        engine
            .active
            .as_ref()
            .unwrap()
            .last_damage
            .health_quarter_points
    }

    #[test]
    fn human_static_resupply_health_without_frag_and_exact_timer() {
        let mut engine = fixture();
        configure_health_rate(&mut engine, 10.);
        wounded(&mut engine, 250);
        let actor = engine.active.as_mut().unwrap();
        actor.spawned_loadout.as_mut().unwrap().inventories[0].slots[4] = None;
        let skills = skill_catalog::SkillCatalog::from_value(json!({
            "schema_version":2,"application_id":20231,"table":{"Skills":{"MagCharacterSkill0":{"MagCharacterSkill":{
            "Default":{"Modifier":"kCharModHealth","ModifierValue":0.2},"Green":{"Available":true}}}}}
        })).unwrap();
        actor.modifiers = skills.resolve(0, &[1, 0, 0, 0, 0]).unwrap();
        dispatch(&mut engine, &request(0, FAMILY_PREFIX), 200).unwrap();
        tick(&mut engine, 1199).unwrap();
        assert_eq!(health(&engine), 250);
        let before_frames = engine.active.as_ref().unwrap().ordinary_shared_len();
        tick(&mut engine, 1200).unwrap();
        assert_eq!(health(&engine), 298);
        let actor = engine.active.as_ref().unwrap();
        let model = actor.last_damage;
        assert_eq!(
            (
                model.last_location_and_type,
                model.conditions,
                model.last_attacker,
                model.last_source_object,
                model.last_user_data
            ),
            (0x63, 4, 0x0380_0007, 0x0680_0002, 123)
        );
        assert!(matches!(
            actor.life,
            CharacterLife::Alive {
                generation: 4,
                health_quarter_points: 298
            }
        ));
        assert_eq!(actor.ordinary_shared_len(), before_frames + 1);
        assert!(actor.ordered_health_pending);
        assert!(actor.reward_statistics.is_empty());
        assert!(engine.pending_rewards.is_empty());
        assert_eq!(ammo(&engine), 0);
        dispatch(&mut engine, &request(1, FAMILY_PREFIX), 1250).unwrap();
        tick(&mut engine, 2200).unwrap();
        assert_eq!(health(&engine), 298);
    }

    #[test]
    fn human_static_resupply_sabotage_profile_catalog_heals_and_replies() {
        let mut engine = fixture();
        Arc::get_mut(&mut engine.acquisition_gameplay.as_mut().unwrap().setup)
            .unwrap()
            .human_static_resupply = None;
        wounded(&mut engine, 250);
        engine
            .active
            .as_mut()
            .unwrap()
            .spawned_loadout
            .as_mut()
            .unwrap()
            .inventories[0]
            .slots[4] = None;
        // Without a catalog the Start is refused and nothing heals.
        dispatch(&mut engine, &request(0, FAMILY_PREFIX | 1), 200).unwrap();
        assert!(engine.active.as_ref().unwrap().static_resupply.is_empty());
        tick(&mut engine, 1200).unwrap();
        assert_eq!(health(&engine), 250);

        let mut catalog = document_for("mag_cosmodrome_final", 0, 5);
        for provider in catalog["providers"].as_array_mut().unwrap() {
            provider["percent_refresh_rate"] = json!(10.0);
        }
        engine.profile_static_resupply = Some(Arc::new(parse(&catalog).unwrap()));
        dispatch(&mut engine, &request(0, FAMILY_PREFIX | 1), 1300).unwrap();
        assert_eq!(engine.active.as_ref().unwrap().static_resupply.len(), 1);
        let before_frames = engine.active.as_ref().unwrap().ordinary_shared_len();
        tick(&mut engine, 2299).unwrap();
        assert_eq!(health(&engine), 250);
        tick(&mut engine, 2300).unwrap();
        // Ten percent of 100 HP, in quarter points, with one health reply.
        assert_eq!(health(&engine), 290);
        let actor = engine.active.as_ref().unwrap();
        assert!(matches!(
            actor.life,
            CharacterLife::Alive {
                generation: 4,
                health_quarter_points: 290
            }
        ));
        assert_eq!(actor.ordinary_shared_len(), before_frames + 1);
        assert!(actor.ordered_health_pending);
        tick(&mut engine, 3300).unwrap();
        assert_eq!(health(&engine), 330);
    }

    #[test]
    fn human_static_resupply_does_not_start_or_heal_a_downed_character() {
        let downed = CharacterLife::Incapacitated {
            generation: 4,
            downed: crate::incapacitation::Downed {
                deadline: Duration::from_secs(30),
                accumulated_damage_hp: 0.,
            },
        };
        let mut engine = fixture();
        configure_health_rate(&mut engine, 10.);
        wounded(&mut engine, 250);
        engine.active.as_mut().unwrap().life = downed;
        dispatch(&mut engine, &request(0, FAMILY_PREFIX), 200).unwrap();
        assert!(engine.active.as_ref().unwrap().static_resupply.is_empty());

        // Going down inside the box ends an existing session before it heals.
        let mut engine = fixture();
        configure_health_rate(&mut engine, 10.);
        wounded(&mut engine, 250);
        dispatch(&mut engine, &request(0, FAMILY_PREFIX), 200).unwrap();
        assert_eq!(engine.active.as_ref().unwrap().static_resupply.len(), 1);
        engine.active.as_mut().unwrap().life = downed;
        tick(&mut engine, 1200).unwrap();
        assert_eq!(health(&engine), 250);
        assert!(engine.active.as_ref().unwrap().static_resupply.is_empty());
    }

    #[test]
    fn human_static_resupply_health_combines_pulses_into_one_frame_and_caps() {
        let mut engine = fixture();
        configure_health_rate(&mut engine, 10.);
        wounded(&mut engine, 250);
        for target in [FAMILY_PREFIX, FAMILY_PREFIX | 1] {
            dispatch(&mut engine, &request(0, target), 200).unwrap();
        }
        let baseline = engine.active.as_ref().unwrap().ordinary_shared_len();
        tick(&mut engine, 1200).unwrap();
        assert_eq!(health(&engine), 330);
        assert_eq!(ammo(&engine), 1);
        assert_eq!(
            engine.active.as_ref().unwrap().ordinary_shared_len(),
            baseline + 1
        );
        wounded(&mut engine, 396);
        tick(&mut engine, 2200).unwrap();
        assert_eq!(health(&engine), 400);
        assert_eq!(
            engine.active.as_ref().unwrap().ordinary_shared_len(),
            baseline + 2
        );
        tick(&mut engine, 3200).unwrap();
        assert_eq!(
            engine.active.as_ref().unwrap().ordinary_shared_len(),
            baseline + 2
        );
    }

    #[test]
    fn human_static_resupply_health_defers_without_consuming_due_pulse() {
        let mut engine = fixture();
        configure_health_rate(&mut engine, 10.);
        wounded(&mut engine, 250);
        dispatch(&mut engine, &request(0, FAMILY_PREFIX), 200).unwrap();
        engine.enable_world_ticks();
        let batches = engine.ground_vehicles.as_ref().unwrap().batch_count();
        engine.active.as_mut().unwrap().ground_vehicle_batch = batches;
        let prime = engine.tick_world(Duration::from_millis(250), 1, "prime".into());
        assert!(prime.ok, "{:?}", prime.error);
        let filler = replication::CharacterDamageUpdate {
            seated_exit: None,
            sequence: 2,
            timestamp_ms: 1000,
            object_index: engine.active.as_ref().unwrap().reservation.player,
            damage: engine.active.as_ref().unwrap().last_damage,
            forced_state: None,
        }
        .encode_with_profile(engine.wire_profile)
        .unwrap();
        // Current valid model packets occupy the ordinary FIFO; the reserved
        // Hospital bootstrap at its tail does not consume ordinary capacity.
        let actor = engine.active.as_mut().unwrap();
        actor
            .pending_shared
            .resize(multiplayer::MAX_SHARED_QUEUE, filler.clone());
        actor.queue_hospital_bootstrap(vec![filler]);
        let due = engine.tick_world(Duration::from_millis(1200), 1, "due".into());
        assert!(due.ok, "{:?}", due.error);
        assert!(!due.messages.is_empty(), "queue must still drain");
        assert_eq!(health(&engine), 250);
        assert_eq!(ammo(&engine), 0);
        let actor = engine.active.as_ref().unwrap();
        assert!(!actor.replication_backlogged);
        assert_eq!(actor.static_resupply[0].updated, Duration::from_millis(200));
        assert!(actor.ordinary_shared_len() < multiplayer::MAX_SHARED_QUEUE);
        let retry = engine.tick_world(Duration::from_millis(1250), 1, "retry".into());
        assert!(retry.ok, "{:?}", retry.error);
        assert_eq!(health(&engine), 290);
        assert_eq!(ammo(&engine), 1);
    }

    #[test]
    fn human_static_resupply_health_recorder_failure_preserves_candidate_state() {
        let mut engine = fixture();
        configure_health_rate(&mut engine, 10.);
        wounded(&mut engine, 250);
        dispatch(&mut engine, &request(0, FAMILY_PREFIX), 200).unwrap();
        let baseline = engine.active.as_ref().unwrap().ordinary_shared_len();
        engine.max_log = engine.written;
        assert_eq!(tick(&mut engine, 1200).unwrap_err(), "log_limit_reached");
        let actor = engine.active.as_ref().unwrap();
        assert_eq!(actor.static_resupply[0].updated, Duration::from_millis(200));
        assert_eq!(actor.ordinary_shared_len(), baseline);
        assert!(!actor.ordered_health_pending);
        assert_eq!(health(&engine), 250);
        assert_eq!(ammo(&engine), 0);
    }
    #[test]
    fn human_static_resupply_refills_spent_launcher_with_record_and_stop() {
        use crate::infantry_rocket_runtime::tests as rockets;
        for refuse_record in [false, true] {
            let mut engine = rockets::fixture();
            let mut document = document_for("mag_baku_final", 2, 20);
            for provider in document["providers"].as_array_mut().unwrap() {
                provider["percent_refresh_rate"] = json!(0.0);
            }
            engine
                .domination_gameplay
                .as_mut()
                .unwrap()
                .state
                .human_static_resupply = Some(Arc::new(parse(&document).unwrap()));
            let actor = engine.active.as_mut().unwrap();
            let kit = actor.spawned_loadout.as_mut().unwrap();
            kit.inventories[usize::from(kit.handle.inventory_index)].slots[4] = None;
            set_position(&mut engine, 20.0);
            rockets::launch(&mut engine, 0, 64, 1000);
            assert_eq!(rockets::rounds(&engine), 3);
            dispatch(&mut engine, &request(0, FAMILY_PREFIX), 1100).unwrap();
            assert_eq!(engine.active.as_ref().unwrap().static_resupply.len(), 1);
            tick(&mut engine, 2099).unwrap();
            assert_eq!(rockets::rounds(&engine), 3);
            let written = engine.written;
            if refuse_record {
                engine.max_log = written;
                assert_eq!(tick(&mut engine, 2100).unwrap_err(), "log_limit_reached");
                assert_eq!(rockets::rounds(&engine), 3);
                assert_eq!(engine.written, written);
                assert_eq!(
                    engine.active.as_ref().unwrap().static_resupply[0].updated,
                    Duration::from_millis(1100)
                );
            } else {
                tick(&mut engine, 2100).unwrap();
                assert_eq!(rockets::rounds(&engine), 4);
                assert!(
                    engine
                        .active
                        .as_ref()
                        .unwrap()
                        .infantry_rocket_state
                        .occupies(0)
                );
                rockets::launch(&mut engine, 1, 65, 2200);
                assert_eq!(rockets::rounds(&engine), 3);
                dispatch(&mut engine, &request(1, FAMILY_PREFIX), 2300).unwrap();
                tick(&mut engine, 3100).unwrap();
                assert_eq!(rockets::rounds(&engine), 3);
            }
        }
    }
}

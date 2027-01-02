//! Worker-wide 2.12 Depot grenades. Profile selection precedes negotiation,
//! so only install these catalogs when the world actually selects 1793.
use super::*;
use crate::retail_build::{V212, V212_SOURCE_SET};
use sha2::{Digest, Sha256};

// Deterministic projection of the reviewed engine, archive, ItemList and Depot.
// This binds the otherwise unrepresented native constants and purchase rows too.
const RULES_SHA256: &str = "c0820ee13fef22c8c64e4602a6d88ebd6105fe6144f4a0cf90f5ac3f55278ddf";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rules {
    schema: String,
    engine_sha256: String,
    archive_sha256: String,
    catalog_sha256: String,
    #[serde(rename = "depot_sha256")]
    _depot: String,
    smoke: [smoke_grenades::Variant; 3],
    smoke_radius_m: f64,
    flash: [flash_grenades::Variant; 3],
    flash_duration: Durations,
    facing_angle_rad: f32,
    gas: [gas_grenades::Variant; 3],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Durations {
    strong_duration_s: f32,
    weak_duration_s: f32,
}

pub(super) struct Catalogs {
    smoke: Arc<smoke_grenades::Catalog>,
    flash: Arc<flash_grenades::Catalog>,
    gas: Arc<gas_grenades::Catalog>,
}

impl Rules {
    fn bind(self, items: &item_catalog::ItemCatalog) -> Result<Catalogs, &'static str> {
        let provenance = items.retail_combat()?.provenance();
        if self.schema != "mag_retail_v212_grenades_v1"
            || self.engine_sha256 != V212.engine
            || self.archive_sha256 != V212.game_archive
            || !items.retail_combat_describes_items()
            || provenance["source_set"] != V212_SOURCE_SET
            || provenance["engine_sha256"] != self.engine_sha256
            || provenance["source_archive_sha256"] != self.archive_sha256
            || provenance["catalog_sha256"] != self.catalog_sha256
        {
            return Err("v212_grenade_source_mismatch");
        }
        let armory = items
            .retail_armory()
            .ok_or("v212_grenade_armory_required")?;
        for f in 0..3 {
            for (item, token) in [
                (self.smoke[f].item_id, self.smoke[f].ammo_token),
                (self.flash[f].item_id, self.flash[f].ammo_token),
                (self.gas[f].item_id, self.gas[f].ammo_token),
            ] {
                let weapon = items.weapon_parameters(item)?;
                if !armory.offers(f as u8, item)
                    || weapon["ammo_name"]
                        .as_str()
                        .and_then(crate::hospital_rockets::ammo_crc32)
                        != Some(token)
                {
                    return Err("v212_grenade_item_mismatch");
                }
            }
        }
        Ok(Catalogs {
            smoke: Arc::new(smoke_grenades::Catalog::depot(
                self.smoke,
                self.smoke_radius_m,
            )),
            flash: Arc::new(flash_grenades::Catalog::depot(
                self.flash,
                self.flash_duration.strong_duration_s,
                self.flash_duration.weak_duration_s,
                self.facing_angle_rad,
            )),
            gas: Arc::new(gas_grenades::Catalog::depot(self.gas)),
        })
    }
}

impl Loaded {
    fn validate_depot_grenades(
        &self,
        dynamic_bodies: bool,
        static_frags: bool,
    ) -> Result<(), &'static str> {
        if self.gas_grenade_source.is_some() || self.flash_grenade_source.is_some() {
            return Err("v212_grenade_source_conflict");
        }
        let scene = self
            .collision
            .as_ref()
            .ok_or("v212_grenade_collision_required")?;
        if self.damage.is_none()
            || scene.stats().triangles == 0
            || scene.metadata().map_name != self.spawns.map_name()
            || scene.query_row(24) != Some(0x0040_0601)
        {
            return Err("v212_grenade_world_required");
        }
        if crate::teams::static_world_weapons(self.summary.game_type) {
            let supply = self
                .profile_static_resupply
                .as_deref()
                .ok_or("v212_grenade_supply_required")?;
            if !static_frags || self.supply_engine_sha256(supply)? != V212.engine {
                return Err("v212_grenade_static_world_required");
            }
            return Ok(());
        }
        let rows = match (&self.acquisition, &self.domination) {
            (Some(a), None)
                if a.structural.is_some()
                    && a.has_projectile_contacts()
                    && a.has_human_static_resupply() =>
            {
                &a.filter_rows
            }
            (None, Some(d))
                if d.state.projectile_contacts.is_some()
                    && d.state.human_static_resupply.is_some() =>
            {
                d.frag_blast_collision().filter_rows
            }
            _ => return Err("v212_grenade_dynamic_world_required"),
        };
        if !dynamic_bodies
            || rows[6] & (1 << 21) == 0
            || rows[24] != 0x0040_0601
            || self
                .objectives
                .as_ref()
                .is_none_or(|o| o.source().source_image_sha256 != V212.engine)
        {
            return Err("v212_grenade_dynamic_collision_required");
        }
        Ok(())
    }
}

impl Registry {
    pub fn bind_v212_grenades(
        &mut self,
        path: &Path,
        items: &item_catalog::ItemCatalog,
        dynamic_bodies: bool,
        _enabled: protocol_v212::OptIn,
    ) -> io::Result<()> {
        absolute(path)?;
        if self.smoke_grenade_rules.is_some() || self.depot_grenades.is_some() {
            return Err(io::Error::other("v212_grenade_source_conflict"));
        }
        let mut raw = Vec::new();
        std::fs::File::open(path)?
            .take(1 << 20)
            .read_to_end(&mut raw)?;
        if format!("{:x}", Sha256::digest(&raw)) != RULES_SHA256 {
            return Err(io::Error::other("invalid_v212_grenade_rules"));
        }
        let rules: Rules = serde_json::from_slice(&raw)?;
        let catalogs = rules.bind(items).map_err(io::Error::other)?;
        for (id, profile) in &self.profiles {
            profile
                .validate_depot_grenades(
                    dynamic_bodies,
                    self.static_world
                        .get(id)
                        .is_some_and(static_world::Weapons::frags),
                )
                .map_err(|why| io::Error::other(format!("{id}: {why}")))?;
        }
        self.depot_grenades = Some(catalogs);
        Ok(())
    }
}

impl<W: Write> Engine<W> {
    pub(crate) fn configure_depot_grenades(&mut self) {
        if let Some(catalogs) = self
            .match_profiles
            .as_ref()
            .and_then(|r| r.depot_grenades.as_ref())
        {
            self.smoke_grenades = self.v212.map(|_| Arc::clone(&catalogs.smoke));
            self.gas_grenades = self.v212.map(|_| Arc::clone(&catalogs.gas));
            self.flash_grenades = self.v212.map(|_| Arc::clone(&catalogs.flash));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::static_world::tests::{ARMED, frag_items, selected_arena_engine};
    use super::*;
    use crate::protocol_v212::{
        OptIn,
        live::{Dialect, LiveConfig},
    };

    #[test]
    fn v212_grenades_follow_world_protocol_and_require_rules() {
        let mut e = selected_arena_engine(frag_items(), 1., None, ARMED);
        let dialect = Dialect::new(OptIn::from_value(Some("1")).unwrap(), LiveConfig::default());
        e.v212 = Some(dialect);
        e.configure_depot_grenades();
        assert!(
            e.smoke_grenades.is_none() && e.gas_grenades.is_none() && e.flash_grenades.is_none()
        );
        let registry = e.match_profiles.as_mut().unwrap();
        registry.depot_grenades = Some(Catalogs {
            smoke: crate::smoke_runtime_tests::fixture()
                .smoke_grenades
                .unwrap(),
            gas: crate::smoke_runtime_tests::gas_engine(true)
                .gas_grenades
                .unwrap(),
            flash: crate::flash_runtime_tests::fixture()
                .flash_grenades
                .unwrap(),
        });
        for active in [false, true, false] {
            e.v212 = active.then_some(dialect);
            e.configure_depot_grenades();
            assert_eq!(e.smoke_grenades.is_some(), active);
            assert_eq!(e.gas_grenades.is_some(), active);
            assert_eq!(e.flash_grenades.is_some(), active);
        }
    }
}

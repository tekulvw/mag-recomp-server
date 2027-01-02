//! Acquisition has the same defensive emplacement as Domination. Only the
//! guided launcher uses these optional operational meshes and damage areas.
//! The Structural objective still owns the bunker, exits and forward spawn.
use crate::{
    Engine, OutboundMessage,
    acquisition_character_effects::NativeState,
    domination_structural_world::{HospitalHulkAssets, SequenceCollisionState},
    hospital_blast_areas,
    retail_build::V212,
    structures::BunkerWorld,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Files {
    pub hospital_hulks: PathBuf,
    pub hospital_blast_areas: PathBuf,
}

pub(crate) struct Assets {
    pub bodies: Arc<HospitalHulkAssets>,
    pub areas: Arc<hospital_blast_areas::Catalog>,
}

impl Files {
    pub fn load(&self, map: &str, elf: &str, bunkers: Option<&BunkerWorld>) -> io::Result<Assets> {
        fn read(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
            let mut bytes = Vec::new();
            File::open(path)
                .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
                .map_err(|e| {
                    io::Error::new(
                        e.kind(),
                        format!("guided_emplacements {}: {e}", path.display()),
                    )
                })?;
            Ok(bytes)
        }
        let world =
            bunkers.ok_or_else(|| io::Error::other("guided_emplacements_require_hospitals"))?;
        if elf != V212.engine
            || world.damage_catalog().body_rows() != crate::vehicle_hit_areas::V212_ROWS
        {
            return Err(io::Error::other("guided_emplacements_require_v212"));
        }
        let bodies = HospitalHulkAssets::from_json(
            &read(&self.hospital_hulks, 4 << 20)?,
            map,
            elf,
            world
                .hospital_structure_sha256()
                .ok_or_else(|| io::Error::other("guided_emplacement_structure_required"))?,
        )
        .map_err(io::Error::other)?;
        let areas =
            hospital_blast_areas::Catalog::from_bytes(&read(&self.hospital_blast_areas, 16 << 10)?)
                .map_err(io::Error::other)?;
        areas
            .validate(elf, V212.main_archive, &bodies)
            .map_err(io::Error::other)?;
        Ok(Assets {
            bodies: Arc::new(bodies),
            areas: Arc::new(areas),
        })
    }
}

impl<W: Write> Engine<W> {
    pub(crate) fn guided_emplacements(&self) -> Option<&Assets> {
        if !self.depot_locks() || !self.hospital_turret_wreck() || self.v212_mount_hidden(true) {
            return None;
        }
        self.acquisition_gameplay
            .as_ref()?
            .setup
            .guided_emplacements
            .as_deref()
    }

    pub(crate) fn guided_hospital_scene(
        &self,
        base: &SequenceCollisionState,
    ) -> Result<Option<SequenceCollisionState>, &'static str> {
        let Some(assets) = self.guided_emplacements() else {
            return Ok(None);
        };
        let mut scene = base.clone();
        let world = self
            .bunker_world
            .as_ref()
            .ok_or("guided_emplacements_require_hospitals")?;
        for b in world.hospitals().filter(|b| b.operational) {
            scene.install_operational_hospital(b, &assets.bodies)?;
        }
        Ok(Some(scene))
    }

    /// Run inside Acquisition's existing character transaction, before the
    /// objective callbacks. Only the gunner can be lost to a turret wreck.
    pub(crate) fn stage_guided_turret_wrecks(
        &mut self,
        hospitals: &mut Option<BunkerWorld>,
        packets: &mut Vec<Vec<u8>>,
        native: &mut BTreeMap<u32, NativeState>,
        now: Duration,
    ) -> Result<(Vec<Value>, Vec<OutboundMessage>), &'static str> {
        let mut audit = Vec::new();
        let mut messages = Vec::new();
        let world = self
            .bunker_world
            .as_ref()
            .ok_or("guided_emplacements_require_hospitals")?;
        if !world.needs_turret_update() {
            return Ok((audit, messages));
        }
        let mut after = world.clone();
        after.set_wreck_wire(self.turret_wreck_wire());
        for (update, attacker) in after.advance_domination_hospital_damage_with(now, true)? {
            let index = update.object_index();
            if update.kills_gunner() {
                let previous = self.bunker_world.replace(after.clone());
                let result = self.stage_bunker_occupants(index, attacker, Some(0), native, now);
                self.bunker_world = previous;
                let (rows, output) = result?;
                audit.extend(rows);
                messages.extend(output);
            }
            audit.push(json!({"op":"acquisition_turret_damage","bunker_index":index,"wrecked":update.kills_gunner(),"attacker":attacker}));
            packets.extend(update.encode(1, now.as_millis() as u32, self.wire_profile)?);
        }
        *hospitals = Some(after);
        Ok((audit, messages))
    }
}

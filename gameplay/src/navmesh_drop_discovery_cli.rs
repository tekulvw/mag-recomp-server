//! Offline drop-link discovery from scratch.
//!
//! Given a mesh with no drop links, spawn points and goal points (all supplied
//! externally), find the walking components ("islands") that hold a spawn but
//! are not the component holding the most goals (the main component), and
//! certify drops from each island's open edges down onto the main component
//! (or, in later passes, onto an island already connected to it). No seed link or recorded coordinate is
//! used: launches come from the island's own open edges, landings from the
//! collision world below them, and every link is certified by the same
//! physics trace `add-drop` uses.
use crate::navmesh_spawn_exit_cli::{load_mesh, load_world, replay, supported, xz};
use mag_gameplay::{
    bot_physics::{BodyShape, WorldTerrain},
    navmesh::{self, Artifact, MovementProfile, NavMesh, Status},
};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
};

type Point = [f64; 3];

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Place {
    label: String,
    position: Point,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Parameters {
    sources: Vec<Place>,
    goals: Vec<Place>,
    /// Highest certified drop accepted, metres (for example a no-damage fall
    /// height from the game's own character data).
    max_drop_height_m: f64,
    /// Where `max_drop_height_m` comes from; recorded in the provenance.
    max_drop_height_source: String,
    #[serde(default = "default_links_per_island")]
    links_per_island: usize,
    /// Extra exits for islands many sources share: an island gets
    /// `ceil(sources * links_per_source)` links, at least `links_per_island`
    /// and at most `max_links_per_island` (default: `links_per_island`).
    #[serde(default)]
    links_per_source: f64,
    #[serde(default)]
    max_links_per_island: Option<usize>,
    /// Landings of one island's links at least this far apart (0: unchecked).
    #[serde(default)]
    min_landing_spacing_m: f64,
    #[serde(default = "default_spacing")]
    min_launch_spacing_m: f64,
    #[serde(default = "default_sample_spacing")]
    sample_spacing_m: f64,
    #[serde(default = "default_distances")]
    landing_distances_m: Vec<f64>,
    #[serde(default = "default_headings")]
    heading_offsets_radians: Vec<f64>,
    #[serde(default = "default_id_base")]
    id_base: u32,
    #[serde(default = "default_approach")]
    max_approach_m: f64,
    #[serde(default = "default_snap_radius")]
    snap_radius_m: f64,
    #[serde(default = "default_snap_height")]
    snap_height_m: f64,
    #[serde(default = "default_inset")]
    launch_inset_m: f64,
    #[serde(default = "default_passes")]
    passes: usize,
}
fn default_links_per_island() -> usize {
    3
}
fn default_spacing() -> f64 {
    5.
}
fn default_sample_spacing() -> f64 {
    1.
}
fn default_distances() -> Vec<f64> {
    vec![1., 1.5, 2., 3., 4., 5., 6., 8.]
}
fn default_headings() -> Vec<f64> {
    vec![0., -0.35, 0.35]
}
fn default_id_base() -> u32 {
    100
}
fn default_approach() -> f64 {
    300.
}
fn default_snap_radius() -> f64 {
    3.
}
fn default_snap_height() -> f64 {
    4.
}
fn default_inset() -> f64 {
    0.45
}
fn default_passes() -> usize {
    4
}
/// Intermediate islands one island's failed search may add.
const MAX_STEPPING: usize = 4;

impl Parameters {
    fn validate(&self) -> Result<(), &'static str> {
        let finite =
            |p: &Place| !p.label.trim().is_empty() && p.position.iter().all(|v| v.is_finite());
        if self.sources.is_empty()
            || self.sources.len() > 512
            || self.goals.is_empty()
            || self.goals.len() > 512
            || !self.sources.iter().all(finite)
            || !self.goals.iter().all(finite)
        {
            return Err("expected 1..512 labelled finite sources and goals");
        }
        if !(self.max_drop_height_m.is_finite()
            && self.max_drop_height_m > 0.
            && self.max_drop_height_m <= 16.)
            || self.max_drop_height_source.trim().is_empty()
        {
            return Err("invalid drop height cap or missing cap source");
        }
        if !(1..=8).contains(&self.links_per_island)
            || self
                .max_links_per_island
                .is_some_and(|m| !(self.links_per_island..=8).contains(&m))
            || !(0. ..=2.).contains(&self.links_per_source)
            || !(0. ..=20.).contains(&self.min_landing_spacing_m)
            || !(0.5..=20.).contains(&self.min_launch_spacing_m)
            || !(0.25..=5.).contains(&self.sample_spacing_m)
            || !(1. ..=2000.).contains(&self.max_approach_m)
            || !(0.05..=5.).contains(&self.snap_radius_m)
            || !(0.05..=32.).contains(&self.snap_height_m)
            || !(0.05..=2.).contains(&self.launch_inset_m)
            || !(1..=6).contains(&self.passes)
            || self.id_base == 0
        {
            return Err("invalid search spacing");
        }
        if self.landing_distances_m.is_empty()
            || self.landing_distances_m.len() > 16
            || self
                .landing_distances_m
                .iter()
                .any(|v| !v.is_finite() || *v <= 0. || *v > 16.)
            || self.heading_offsets_radians.is_empty()
            || self.heading_offsets_radians.len() > 16
            || self
                .heading_offsets_radians
                .iter()
                .any(|v| !v.is_finite() || v.abs() > std::f64::consts::PI)
        {
            return Err("invalid landing probes");
        }
        Ok(())
    }
}

/// The nearest point of the mesh to `p` within the snap column, with its component.
fn snap(mesh: &NavMesh, p: Point, radius: f64, height: f64) -> Option<(i32, Point)> {
    mesh.column_candidates(p, radius, height)
        .ok()?
        .into_iter()
        .min_by(|a, b| {
            let d = |q: Point| (0..3).map(|k| (q[k] - p[k]).powi(2)).sum::<f64>();
            d(a.1).total_cmp(&d(b.1))
        })
}

struct Sample {
    launch_probe: Point,
    outward: [f64; 2],
    source: usize,
    approach_m: f64,
}

#[allow(clippy::too_many_arguments)]
pub fn run(
    world_path: &str,
    coverage_path: Option<&str>,
    mesh_path: &str,
    parameters: &str,
    output: &str,
    movement_profile: Option<&MovementProfile>,
    shape: BodyShape,
) -> Result<(), Box<dyn std::error::Error>> {
    let config: Parameters = serde_json::from_slice(&fs::read(parameters)?)?;
    config.validate()?;
    let out = std::path::Path::new(output);
    fs::create_dir(out)?;
    let world = load_world(world_path, coverage_path)?;
    let hash = navmesh::sha256(&fs::read(world_path)?);
    let mut art: Artifact = serde_json::from_slice(&fs::read(mesh_path)?)?;
    if !art.drop_links.is_empty() {
        return Err("discovery starts from a mesh without drop links".into());
    }
    let mesh = load_mesh(
        art.clone(),
        &hash,
        &world.metadata().map_name,
        movement_profile,
        shape,
    )?;
    let world = world.with_character_movement_layers(mesh.artifact().character_movement_layers);
    mesh.validate_coverage(&world)?;
    let t = WorldTerrain::new(Some(&world), &world.metadata().map_name).map_err(|e| e.code())?;
    let body = mesh.body();

    // Goals: their components, and the main one (most goals; lowest id on a tie).
    let mut goal_rows = vec![];
    let mut goal_count = BTreeMap::<i32, usize>::new();
    for goal in &config.goals {
        let snapped = snap(
            &mesh,
            goal.position,
            config.snap_radius_m,
            config.snap_height_m,
        );
        if let Some((component, _)) = snapped {
            *goal_count.entry(component).or_default() += 1;
        }
        goal_rows.push(json!({"label":goal.label,"position":goal.position,
            "component":snapped.map(|s| s.0),"snapped":snapped.map(|s| s.1)}));
    }
    let main = goal_count
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
        .map(|(c, _)| *c)
        .ok_or("no goal is on the mesh")?;
    let goal_components: BTreeSet<i32> = goal_count.keys().copied().collect();

    // Sources: islands are source components that hold no goal.
    let mut source_rows = vec![];
    let mut islands = BTreeMap::<i32, Vec<(String, Point)>>::new();
    for (index, source) in config.sources.iter().enumerate() {
        let snapped = snap(
            &mesh,
            source.position,
            config.snap_radius_m,
            config.snap_height_m,
        );
        let stranded = snapped.is_some_and(|(c, _)| c != main);
        if let (true, Some((component, point))) = (stranded, snapped) {
            islands
                .entry(component)
                .or_default()
                .push((config.sources[index].label.clone(), point));
        }
        source_rows.push(json!({"label":source.label,"position":source.position,
            "component":snapped.map(|s| s.0),"snapped":snapped.map(|s| s.1),"stranded":stranded,
            "off_mesh":snapped.is_none()}));
    }

    let source_islands: Vec<i32> = islands.keys().copied().collect();
    // Source islands first; components their drops could only land on are
    // appended as intermediate islands, so a later pass can connect them and
    // a source island can then drop onto them.
    let mut island_ids = source_islands.clone();
    let mut connected = BTreeSet::from([main]);
    let mut links: Vec<navmesh::DropLink> = vec![];
    let mut island_rows = BTreeMap::<i32, serde_json::Value>::new();
    for pass in 0..config.passes {
        let before = (links.len(), island_ids.len());
        for ordinal in 0..island_ids.len() {
            let island = island_ids[ordinal];
            if connected.contains(&island) {
                continue;
            }
            let sources = islands[&island].clone();
            let mut stepping: Vec<(i32, Point)> = vec![];
            let mut failures = BTreeMap::<String, usize>::new();
            let edges = mesh.component_boundary(sources[0].1, 200_000)?;
            let mut samples = vec![];
            for edge in &edges {
                let length = (edge.b[0] - edge.a[0]).hypot(edge.b[2] - edge.a[2]);
                let n = ((length / config.sample_spacing_m).floor() as usize).max(1);
                for j in 0..n {
                    let s = (j as f64 + 0.5) / n as f64;
                    let at: Point =
                        std::array::from_fn(|k| edge.a[k] + (edge.b[k] - edge.a[k]) * s);
                    let probe = [
                        at[0] + edge.inward[0] * config.launch_inset_m,
                        at[1],
                        at[2] + edge.inward[1] * config.launch_inset_m,
                    ];
                    let (source, _) = sources
                        .iter()
                        .enumerate()
                        .map(|(i, (_, p))| (i, xz(*p, probe)))
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                        .unwrap();
                    let approach = match mesh.route(sources[source].1, probe, 0.3) {
                        Ok(r) if r.status == Status::Complete => r.length_m,
                        _ => {
                            *failures
                                .entry("probe_no_route_from_source".into())
                                .or_default() += 1;
                            continue;
                        }
                    };
                    if approach > config.max_approach_m {
                        *failures
                            .entry("probe_beyond_max_approach".into())
                            .or_default() += 1;
                        continue;
                    }
                    samples.push(Sample {
                        launch_probe: probe,
                        outward: [-edge.inward[0], -edge.inward[1]],
                        source,
                        approach_m: approach,
                    });
                }
            }
            samples.sort_by(|a, b| a.approach_m.total_cmp(&b.approach_m));
            let wanted = ((sources.len() as f64 * config.links_per_source).ceil() as usize).clamp(
                config.links_per_island,
                config
                    .max_links_per_island
                    .unwrap_or(config.links_per_island),
            );
            let mut accepted = vec![];
            'sample: for sample in &samples {
                if accepted.len() >= wanted {
                    break;
                }
                if accepted.iter().any(|l: &navmesh::DropLink| {
                    xz(l.launch, sample.launch_probe) < config.min_launch_spacing_m
                }) {
                    continue;
                }
                let Ok(launch) = supported(&t, sample.launch_probe, body) else {
                    *failures.entry("launch_unsupported".into()).or_default() += 1;
                    continue;
                };
                if mesh.component_id(launch).ok() != Some(island) {
                    *failures.entry("launch_off_island".into()).or_default() += 1;
                    continue;
                }
                let base = sample.outward[1].atan2(sample.outward[0]);
                for &distance in &config.landing_distances_m {
                    for &offset in &config.heading_offsets_radians {
                        let theta = base + offset;
                        let probe = [
                            launch[0] + distance * theta.cos(),
                            launch[1],
                            launch[2] + distance * theta.sin(),
                        ];
                        let Some(ground) = t.sample_ground(probe, 3., 15.).ok().flatten() else {
                            *failures.entry("landing_no_ground".into()).or_default() += 1;
                            continue;
                        };
                        let Ok(landing) = supported(&t, ground.position, body) else {
                            *failures.entry("landing_unsupported".into()).or_default() += 1;
                            continue;
                        };
                        if landing[1] >= launch[1] - 0.1 {
                            *failures.entry("landing_not_lower".into()).or_default() += 1;
                            continue;
                        }
                        let Ok(component) = mesh.component_id(landing) else {
                            *failures.entry("landing_off_mesh".into()).or_default() += 1;
                            continue;
                        };
                        if !connected.contains(&component) {
                            *failures.entry("landing_not_connected".into()).or_default() += 1;
                            if stepping.len() < MAX_STEPPING
                                && !islands.contains_key(&component)
                                && !stepping.iter().any(|(c, _)| *c == component)
                            {
                                stepping.push((component, landing));
                            }
                            continue;
                        }
                        if accepted
                            .iter()
                            .any(|l| xz(l.landing, landing) < config.min_landing_spacing_m)
                        {
                            *failures.entry("landing_spacing".into()).or_default() += 1;
                            continue;
                        }
                        if links.len() + accepted.len() >= 64 {
                            // The runtime takes at most 64 links: report, keep what fits.
                            *failures.entry("mesh_link_limit".into()).or_default() += 1;
                            break 'sample;
                        }
                        let id = config
                            .id_base
                            .checked_add(ordinal as u32 * 10 + accepted.len() as u32)
                            .ok_or("link ID overflow")?;
                        let link = match navmesh::DropLink::certify_with_body(
                            &world, &hash, id, launch, landing, 4.5, body,
                        ) {
                            Ok(link) => link,
                            Err(e) => {
                                *failures.entry(e.0.into()).or_default() += 1;
                                continue;
                            }
                        };
                        if link.max_drop_height > config.max_drop_height_m {
                            *failures.entry("drop_above_cap".into()).or_default() += 1;
                            continue;
                        }
                        if links
                            .iter()
                            .chain(accepted.iter())
                            .any(|other| mag_gameplay::drop_passages_exclusive(other, &link, 1.5))
                        {
                            *failures
                                .entry("overlapping_protected_corridor".into())
                                .or_default() += 1;
                            continue;
                        }
                        // Stand the body at the source the way a probe is stood up.
                        let source_point = supported(&t, sources[sample.source].1, body)
                            .unwrap_or(sources[sample.source].1);
                        if let Err(e) = replay(&t, &mesh, source_point, launch, body, None) {
                            *failures.entry(format!("prefix_{e}")).or_default() += 1;
                            continue 'sample;
                        }
                        println!(
                            "island={island} id={id} launch={:?} landing={:?} drop={} approach={:.1}",
                            link.launch, link.landing, link.max_drop_height, sample.approach_m
                        );
                        accepted.push(link);
                        continue 'sample;
                    }
                }
            }
            let labels: Vec<_> = sources.iter().map(|(label, _)| label.clone()).collect();
            if accepted.is_empty() {
                for (component, landing) in stepping {
                    islands.insert(
                        component,
                        vec![(format!("intermediate below island {island}"), landing)],
                    );
                    island_ids.push(component);
                }
            }
            island_rows.insert(island, json!({"component":island,"pass":pass,"sources":labels,
                "intermediate":!source_islands.contains(&island),
                "open_edges":edges.len(),"samples":samples.len(),
                "links":accepted.iter().map(|l| json!({"id":l.id,"launch":l.launch,"landing":l.landing,
                    "max_drop_height":l.max_drop_height,
                    "landing_component":mesh.component_id(l.landing).ok()})).collect::<Vec<_>>(),
                "failures":failures}));
            if !accepted.is_empty() {
                connected.insert(island);
                links.extend(accepted);
            }
        }
        if (links.len(), island_ids.len()) == before {
            break;
        }
    }
    links.sort_by_key(|l| l.id);
    art.drop_links = links.clone();
    // The result must load as the runtime loads it.
    load_mesh(
        art.clone(),
        &hash,
        &world.metadata().map_name,
        movement_profile,
        shape,
    )?;
    let mesh_bytes = serde_json::to_vec(&art)?;
    fs::write(out.join("world-drops.mag-nav"), &mesh_bytes)?;
    let unconnected: Vec<i32> = source_islands
        .iter()
        .copied()
        .filter(|i| !connected.contains(i))
        .collect();
    fs::write(
        out.join("evidence.json"),
        serde_json::to_vec_pretty(
            &json!({"main_component":main,"goal_components":goal_components,
            "goals":goal_rows,"sources":source_rows,"islands":island_rows.values().collect::<Vec<_>>(),
            "unconnected_islands":unconnected,"intermediate_islands":island_ids.len() - source_islands.len(),
            "links":links.len()}),
        )?,
    )?;
    let file_sha = |p: &str| fs::read(p).map(|b| navmesh::sha256(&b));
    fs::write(
        out.join("provenance.json"),
        serde_json::to_vec_pretty(&json!({"format":"mag_drop_discovery_v1",
            "seed_links":"none: discovery starts from a mesh without drop links and no recorded coordinates",
            "world_sha256":hash,"coverage_sha256":coverage_path.map(file_sha).transpose()?,
            "input_mesh_sha256":file_sha(mesh_path)?,"parameters_sha256":file_sha(parameters)?,
            "movement_profile_sha256":mesh.artifact().movement_profile_sha256,
            "output_mesh_sha256":navmesh::sha256(&mesh_bytes),"speed_m_s":4.5,
            "max_drop_height_m":config.max_drop_height_m,"max_drop_height_source":config.max_drop_height_source,
            "links":links.len(),"unconnected_islands":unconnected.len(),
            "production_follower_acceptance":"not established by discovery"}))?,
    )?;
    println!(
        "done islands={} connected={} links={} unconnected={}",
        source_islands.len(),
        source_islands.len() - unconnected.len(),
        links.len(),
        unconnected.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parameters_are_explicit_and_bounded() {
        let base = r#"{"sources":[{"label":"s","position":[0,0,0]}],"goals":[{"label":"g","position":[1,0,1]}],
            "max_drop_height_m":5.5,"max_drop_height_source":"synthetic"}"#;
        let p: Parameters = serde_json::from_str(base).unwrap();
        assert!(p.validate().is_ok());
        assert_eq!((p.links_per_island, p.id_base, p.passes), (3, 100, 4));
        let mut v: serde_json::Value = serde_json::from_str(base).unwrap();
        v["max_drop_height_source"] = json!(" ");
        assert!(
            serde_json::from_value::<Parameters>(v.clone())
                .unwrap()
                .validate()
                .is_err()
        );
        v["max_drop_height_source"] = json!("synthetic");
        v["max_drop_height_m"] = json!(20.);
        assert!(
            serde_json::from_value::<Parameters>(v.clone())
                .unwrap()
                .validate()
                .is_err()
        );
        v["max_drop_height_m"] = json!(5.5);
        v["links_per_island"] = json!(9);
        assert!(
            serde_json::from_value::<Parameters>(v.clone())
                .unwrap()
                .validate()
                .is_err()
        );
        v["links_per_island"] = json!(4);
        v["max_links_per_island"] = json!(3);
        assert!(
            serde_json::from_value::<Parameters>(v.clone())
                .unwrap()
                .validate()
                .is_err()
        );
        v["max_links_per_island"] = json!(8);
        v["links_per_source"] = json!(0.25);
        v["min_landing_spacing_m"] = json!(6.);
        assert!(
            serde_json::from_value::<Parameters>(v.clone())
                .unwrap()
                .validate()
                .is_ok()
        );
        v["links_per_island"] = json!(2);
        v["seed_link"] = json!(1);
        assert!(serde_json::from_value::<Parameters>(v).is_err());
    }
}

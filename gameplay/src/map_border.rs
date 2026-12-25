//! Each team's map border (docs/retail-v212-integration.md, "Crossing the map
//! border").
//!
//! A border is one closed X/Z outline per team, projected from the 2.12 level
//! files by `tools/extraction/project-retail-v212-map-borders.py` and named by
//! a match profile's `map_border`. `world_bounds` applies it.
use crate::spawn_catalog::SpawnCatalog;
use serde::Deserialize;
use std::{
    io::{self, Read},
    path::Path,
};

pub const FORMAT: &str = "mag_map_borders";
/// The only build whose borders the 2.12 rule may use.
const SOURCE_SET: &str = "retail-v2.12";
const MAX_BYTES: u64 = 256 * 1024;
const MAX_CORNERS: usize = 256;
const WORLD_SIDE: f64 = 2048.;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    format: String,
    schema_version: u32,
    source_set: String,
    map_name: String,
    source: Source,
    borders: Vec<Row>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    level_archive_sha256: String,
    level_clv_sha256: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    team: u8,
    #[serde(rename = "path_token")]
    _path_token: u32,
    source_record_sha256: String,
    outline_xz: Vec<[f64; 2]>,
}

/// One team's closed outline, with the box around it for a quick refusal.
#[derive(Debug)]
struct Outline {
    corners: Vec<[f64; 2]>,
    low: [f64; 2],
    high: [f64; 2],
}
impl Outline {
    fn new(corners: Vec<[f64; 2]>) -> Result<Self, &'static str> {
        if !(3..=MAX_CORNERS).contains(&corners.len())
            || corners
                .iter()
                .flatten()
                .any(|value| !(0. ..=WORLD_SIDE).contains(value))
        {
            return Err("invalid_map_border_outline");
        }
        let bound = |axis: usize, pick: fn(f64, f64) -> f64| {
            corners.iter().map(|c| c[axis]).reduce(pick).unwrap()
        };
        let outline = Self {
            low: [bound(0, f64::min), bound(1, f64::min)],
            high: [bound(0, f64::max), bound(1, f64::max)],
            corners,
        };
        if outline.low[0] == outline.high[0] || outline.low[1] == outline.high[1] {
            return Err("invalid_map_border_outline");
        }
        Ok(outline)
    }
    /// Whether the point is enclosed: a ray from it crosses the outline an odd
    /// number of times.
    fn contains(&self, x: f64, z: f64) -> bool {
        if !(self.low[0]..=self.high[0]).contains(&x) || !(self.low[1]..=self.high[1]).contains(&z)
        {
            return false;
        }
        let mut inside = false;
        let mut previous = self.corners[self.corners.len() - 1];
        for &corner in &self.corners {
            let ([ax, az], [bx, bz]) = (previous, corner);
            if (az > z) != (bz > z) && x < ax + (bx - ax) * (z - az) / (bz - az) {
                inside = !inside;
            }
            previous = corner;
        }
        inside
    }
}

/// The borders of one map, by team index.
#[derive(Debug)]
pub struct Borders {
    map_name: String,
    teams: Vec<Outline>,
}
impl Borders {
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        let mut text = String::new();
        std::fs::File::open(path)
            .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))?
            .take(MAX_BYTES + 1)
            .read_to_string(&mut text)?;
        if text.len() as u64 > MAX_BYTES {
            return Err(io::Error::other("map_border_too_large"));
        }
        Self::from_json(&text)
    }
    pub fn from_json(text: &str) -> io::Result<Self> {
        let document: Document = serde_json::from_str(text).map_err(io::Error::other)?;
        Self::new(document).map_err(io::Error::other)
    }
    fn new(document: Document) -> Result<Self, &'static str> {
        let digest =
            |value: &str| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit());
        if document.format != FORMAT
            || document.schema_version != 1
            || document.map_name.is_empty()
            || !digest(&document.source.level_archive_sha256)
            || !digest(&document.source.level_clv_sha256)
            || document.borders.iter().enumerate().any(|(team, row)| {
                usize::from(row.team) != team || !digest(&row.source_record_sha256)
            })
        {
            return Err("invalid_map_border");
        }
        if document.source_set != SOURCE_SET {
            return Err("map_border_is_not_from_retail_v212");
        }
        Ok(Self {
            map_name: document.map_name,
            teams: document
                .borders
                .into_iter()
                .map(|row| Outline::new(row.outline_xz))
                .collect::<Result<_, _>>()?,
        })
    }

    /// The borders must be this map's, one per team, and no squad may spawn
    /// outside its own: such a border would kill on arrival.
    pub fn bind(&self, spawns: &SpawnCatalog) -> Result<(), &'static str> {
        if self.map_name != spawns.map_name() {
            return Err("map_border_map_mismatch");
        }
        if self.teams.len() != spawns.match_profile().team_count.len() {
            return Err("map_border_team_count_mismatch");
        }
        let map = spawns.map_pool();
        let forward = map.forward_spawns.iter();
        let forward = forward.map(|rule| (rule.squad_index, rule.spawn_point_index));
        let available = map.squads.iter().flat_map(|squad| {
            let points = squad.available.iter();
            points.map(|&point| (squad.index, point))
        });
        for (squad, point) in available.chain(forward) {
            let team = map.squads.iter().find(|row| row.index == squad);
            let team = team.ok_or("map_border_unknown_squad")?.team;
            let point = spawns.point(point).ok_or("map_border_unknown_spawn")?;
            let arrivals = if point.parachute.is_some() { 8 } else { 1 };
            for ordinal in 0..arrivals {
                let position = if point.parachute.is_some() {
                    point.parachute_position(ordinal)?
                } else {
                    point.position
                };
                if self.outside(team, f64::from(position.x), f64::from(position.z)) {
                    return Err("map_border_excludes_a_spawn");
                }
            }
        }
        Ok(())
    }

    /// Whether a character of this team has crossed its border.
    pub fn outside(&self, team: u8, x: f64, z: f64) -> bool {
        self.teams
            .get(usize::from(team))
            .is_some_and(|outline| !outline.contains(x, z))
    }
}

#[cfg(test)]
#[path = "map_border_tests.rs"]
pub(crate) mod tests;

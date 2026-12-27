//! Where an occupant leaves a ground vehicle when no exit point beside it is
//! clear, so that a wedged APC or Escort never keeps anyone inside.
use crate::{
    bunker_seats::{
        EXIT_BODY_CLEARANCE_M, EXIT_SEARCH_RADII_M, ExitWorld, compass, occupied_by_body,
    },
    replication::CharacterPosition,
    spawn_catalog::{SpawnKind, SpawnLocation},
    *,
};

/// A ground vehicle exit chosen by [`Engine::current_ground_exit`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct QualifiedGroundExit {
    pub(crate) exit: vehicle_exit::BunkerExit,
    /// Why the exit is not a clear authored point, if it is not.
    pub(crate) fallback: Option<&'static str>,
    /// The spawn point the occupant was moved to, if any.
    pub(crate) spawn_point: Option<u16>,
}

impl QualifiedGroundExit {
    pub(crate) fn audit(&self) -> Value {
        let p = self.exit.position;
        let candidate = self
            .spawn_point
            .is_none()
            .then_some(self.exit.candidate_index);
        json!({"candidate_index":candidate,"position":[p.x,p.y,p.z],
            "fallback":self.fallback,"spawn_point":self.spawn_point})
    }
}

/// Squad `squad`'s active points where a life starts on foot: its alternate
/// insertion first, then any other. An alternate is what a life gets when its
/// APC cannot seat it; Acquisition squads that insert on foot have none.
fn on_foot_points(catalog: &spawn_catalog::SpawnCatalog, squad: u16) -> Vec<SpawnLocation> {
    let mut points: Vec<_> = catalog
        .available_for_squad(squad)
        .unwrap_or_default()
        .iter()
        .filter_map(|&index| catalog.alpha(index).copied())
        .filter_map(|point| {
            let rank = match point.kind {
                SpawnKind::Alternate => 0,
                SpawnKind::Insertion | SpawnKind::OnFoot => 1,
                _ => return None,
            };
            Some((rank, point))
        })
        .collect();
    points.sort_by_key(|(rank, _)| *rank);
    points.into_iter().map(|(_, point)| point).collect()
}

fn spawn_fallback(kind: SpawnKind) -> &'static str {
    match kind {
        SpawnKind::Alternate => "alternate_insertion",
        _ => "on_foot_spawn",
    }
}

impl<W: Write> Engine<W> {
    /// Whether a place is taken, given what the check of the bodies there said.
    /// Two that just touch are too close to call, and the check fails. That
    /// takes a body whose radius ends exactly on a ring of the search, as the
    /// synthetic one of 0.4 m does; the shipped 2.12 body of 0.41 m simply
    /// overlaps there. Once bots have sat in a vehicle such a place counts as
    /// taken and the next is tried, so that nobody is held inside by a bot
    /// beside it.
    pub(crate) fn touching_is_occupied(
        &self,
        occupied: Result<bool, &'static str>,
    ) -> Result<bool, &'static str> {
        match occupied {
            Err("dynamic_collision_boundary_uncertain") if self.bot_registry.ground_seats_used => {
                Ok(true)
            }
            other => other,
        }
    }

    /// The vehicle's clear authored exit point, or else the nearest clear
    /// standing place found around those points and in the open from the
    /// vehicle, or else the squad's on-foot insertion. Every place found here
    /// has a clear standing body; no vehicle is ever on it. Refused only when
    /// geometry resources are missing or even the insertions are blocked.
    pub(crate) fn current_ground_exit(
        &self,
        vehicle: &ground_vehicles::Creation,
        character: u16,
        catalog: &spawn_catalog::SpawnCatalog,
        squad: u16,
    ) -> Result<QualifiedGroundExit, &'static str> {
        self.current_ground_exit_with_reserved(vehicle, character, catalog, squad, &[])
    }

    /// [`Self::current_ground_exit`] clear of the places in `reserved`, which
    /// others leaving at the same time are about to stand on.
    pub(crate) fn current_ground_exit_with_reserved(
        &self,
        vehicle: &ground_vehicles::Creation,
        character: u16,
        catalog: &spawn_catalog::SpawnCatalog,
        squad: u16,
        reserved: &[CharacterPosition],
    ) -> Result<QualifiedGroundExit, &'static str> {
        const BLOCKED: &str = "ground_exit_no_qualified_current_candidate";
        match self.ground_exit_with_reserved(vehicle, character, reserved) {
            Err(BLOCKED) => {}
            exit => {
                return exit.map(|exit| QualifiedGroundExit {
                    exit,
                    fallback: None,
                    spawn_point: None,
                });
            }
        }
        let policy = vehicle.exit_policy().ok_or("ground_exit_policy_required")?;
        let preferred = policy.exit(u32::MAX)?;
        // `ground_exit` has checked that this is the current map's scene.
        let world = self.exit_world(
            self.collision_world
                .as_ref()
                .ok_or("ground_exit_current_geometry_required")?,
        );
        let bodies = self
            .dynamic_body_resources
            .as_ref()
            .map(|_| self.owned_dynamic_collision_snapshot(u32::MAX, Some(character)))
            .transpose()?;
        let occupied = |position: CharacterPosition, characters| {
            if reserved.iter().any(|other| overlaps(*other, position)) {
                return Ok(true);
            }
            bodies.as_ref().map_or(Ok(false), |bodies| {
                self.touching_is_occupied(occupied_by_body(bodies, character, position, characters))
            })
        };
        let pose = [vehicle.position.x, vehicle.position.y, vehicle.position.z].map(f64::from);
        let offsets = policy.offsets();
        if let Some((candidate_index, position)) = beside(&world, pose, &offsets, &occupied)? {
            return Ok(QualifiedGroundExit {
                exit: vehicle_exit::BunkerExit {
                    candidate_index,
                    position,
                    ..preferred
                },
                fallback: Some("nearby_search"),
                spawn_point: None,
            });
        }
        let points = on_foot_points(catalog, squad);
        let (point, position) = at_insertion(&world, &points, &occupied)?.ok_or(BLOCKED)?;
        Ok(QualifiedGroundExit {
            exit: vehicle_exit::BunkerExit {
                position,
                ..preferred
            },
            fallback: Some(spawn_fallback(point.kind)),
            spawn_point: Some(point.index),
        })
    }
}

/// Whether two standing bodies would touch.
pub(crate) fn overlaps(a: CharacterPosition, b: CharacterPosition) -> bool {
    const HALF_WIDTH: f32 = 0.35;
    const HALF_HEIGHT: f32 = 0.9;
    (a.x - b.x).abs() < 2. * HALF_WIDTH
        && (a.y - b.y).abs() < 2. * HALF_HEIGHT
        && (a.z - b.z).abs() < 2. * HALF_WIDTH
}

/// [`ExitWorld::stand_at`], with no standing place where a position cannot be
/// sent to clients at all.
fn stand(
    world: &ExitWorld<'_>,
    [x, y, z]: [f64; 3],
) -> Result<Option<CharacterPosition>, &'static str> {
    if [x, z].iter().any(|v| !(0. ..2048.).contains(v)) {
        return Ok(None);
    }
    world.stand_at(x, z, y)
}

/// Rings around a point, nearest first, with the point itself as radius 0.
fn rings() -> impl Iterator<Item = (f64, f64)> {
    std::iter::once((0., 0.)).chain(
        EXIT_SEARCH_RADII_M
            .into_iter()
            .flat_map(|radius| compass().map(move |(dx, dz)| (radius * dx, radius * dz))),
    )
}

/// A clear, unoccupied standing place near the vehicle's exit points and the
/// exit point it belongs to. It is never nearer to the vehicle than its
/// closest exit point, which keeps it off the hull where no bodies are
/// loaded, and nothing solid separates it from the vehicle's origin or from
/// 1 m above that, which uneven ground hides less.
pub(crate) fn beside(
    world: &ExitWorld<'_>,
    pose: [f64; 3],
    offsets: &[[f64; 3]],
    occupied: &impl Fn(CharacterPosition, bool) -> Result<bool, &'static str>,
) -> Result<Option<(usize, CharacterPosition)>, &'static str> {
    for (index, at) in around(pose, offsets) {
        if let Some(position) = stand_beside(world, pose, at, occupied)? {
            return Ok(Some((index, position)));
        }
    }
    Ok(None)
}

/// [`beside`] for up to `count` people at once, none of whom touches another,
/// even one above the other, at places whose x and z `suit`. A place that can't
/// be examined is left out. If none is found, that is the reason.
pub(crate) fn all_beside(
    world: &ExitWorld<'_>,
    pose: [f64; 3],
    offsets: &[[f64; 3]],
    suits: &impl Fn([f64; 2]) -> bool,
    occupied: &impl Fn(CharacterPosition, bool) -> Result<bool, &'static str>,
    count: usize,
) -> Result<Vec<(usize, CharacterPosition)>, &'static str> {
    let mut found: Vec<(usize, CharacterPosition)> = Vec::new();
    let mut failed = None;
    for (index, at) in around(pose, offsets) {
        if found.len() >= count {
            break;
        }
        // Looking at the ground there costs far more than this.
        let touches = |other: CharacterPosition| {
            let [x, z] = [at[0] as f32, at[2] as f32];
            overlaps(other, CharacterPosition { x, z, ..other })
        };
        if !suits([at[0], at[2]]) || found.iter().any(|(_, other)| touches(*other)) {
            continue;
        }
        match stand_beside(world, pose, at, occupied) {
            Ok(Some(position)) => {
                if !found.iter().any(|(_, other)| overlaps(*other, position)) {
                    found.push((index, position));
                }
            }
            Ok(None) => {}
            Err(code) => failed = failed.or(Some(code)),
        }
    }
    match failed {
        Some(code) if found.is_empty() => Err(code),
        _ => Ok(found),
    }
}

/// The places to look at round the exit points of a vehicle, each with its exit
/// point, in the order [`beside`] tries them.
fn around(pose: [f64; 3], offsets: &[[f64; 3]]) -> impl Iterator<Item = (usize, [f64; 3])> {
    let closest = offsets
        .iter()
        .map(|[x, _, z]| x.hypot(*z))
        .fold(f64::INFINITY, f64::min);
    rings().flat_map(move |(dx, dz)| {
        let offsets = offsets.iter().enumerate();
        offsets.filter_map(move |(index, offset)| {
            let (x, z) = (offset[0] + dx, offset[2] + dz);
            let off = x.hypot(z) >= closest - 1e-3;
            off.then_some((index, [pose[0] + x, pose[1] + offset[1], pose[2] + z]))
        })
    })
}

/// The standing place at `at`, if it is clear, unoccupied and in the open from
/// the vehicle.
fn stand_beside(
    world: &ExitWorld<'_>,
    pose: [f64; 3],
    at: [f64; 3],
    occupied: &impl Fn(CharacterPosition, bool) -> Result<bool, &'static str>,
) -> Result<Option<CharacterPosition>, &'static str> {
    let Some(position) = stand(world, at)? else {
        return Ok(None);
    };
    let [x, y, z] = pose;
    let above = [x, y + 1., z];
    let free = !occupied(position, true)?
        && (world.open_between(chest(position), pose)?
            || world.open_between(chest(position), above)?);
    Ok(free.then_some(position))
}

/// A place at one of the insertion `points`: a clear and unoccupied one at or
/// near the first point that has it. When other players fill them all, or the
/// map data has no floor there, the first point a body fits at that no vehicle
/// stands on.
fn at_insertion(
    world: &ExitWorld<'_>,
    points: &[SpawnLocation],
    occupied: &impl Fn(CharacterPosition, bool) -> Result<bool, &'static str>,
) -> Result<Option<(SpawnLocation, CharacterPosition)>, &'static str> {
    for &point in points {
        let [x, y, z] = [point.position.x, point.position.y, point.position.z].map(f64::from);
        for (dx, dz) in rings() {
            let Some(position) = stand(world, [x + dx, y, z + dz])? else {
                continue;
            };
            if ((dx, dz) == (0., 0.) || world.open_between(chest(position), [x, y + 1., z])?)
                && !occupied(position, true)?
            {
                return Ok(Some((point, position)));
            }
        }
    }
    for &point in points {
        let [x, y, z] = [point.position.x, point.position.y, point.position.z].map(f64::from);
        let position = match stand(world, [x, y, z])? {
            Some(position) => position,
            None => {
                let position = correction_ack::quantized(point.position)?;
                let [x, y, z] = [position.x, position.y, position.z].map(f64::from);
                if !world.body_clear(x, y, z, EXIT_BODY_CLEARANCE_M)? {
                    continue;
                }
                position
            }
        };
        if !occupied(position, false)? {
            return Ok(Some((point, position)));
        }
    }
    Ok(None)
}

pub(crate) fn chest(position: CharacterPosition) -> [f64; 3] {
    [
        f64::from(position.x),
        f64::from(position.y) + 0.9,
        f64::from(position.z),
    ]
}

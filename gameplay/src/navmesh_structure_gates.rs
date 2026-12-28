//! Route gating of the static navmesh by the placed structures standing now.
//!
//! # Behaviour
//!
//! The navmesh is baked from the static world, so its polygons run straight
//! through gates, bunker shells and other placed structures. Polygons cannot
//! be split at runtime, so each polygon a structure touches is instead
//! described by where a bot can stand inside it:
//!
//! * the polygon is sampled on a grid of cells (0.25 m, coarser for very large
//!   polygons); a cell is free when the bot body standing on the polygon
//!   surface there, lifted by its step height so floors and sills do not
//!   count, does not penetrate a structure;
//! * free cells are grouped into connected regions;
//! * for each link to a neighbouring polygon, the regions touching the shared
//!   edge are recorded, and among them the "through" regions, which also
//!   touch another link (a dead-end pocket is not a way through).
//!
//! A route may cross the polygon from one link (or its start point) to another
//! link (or its goal) only when the two share a region. An entry edge that
//! several through regions touch (a wall crossing the edge itself) cannot
//! tell which one the route arrived in, so each of them must reach the exit.
//! The search pays a prohibitive cost for a sealed crossing, so it goes
//! around through any opening (another gate, a bunker door); when none
//! exists the route is cut at the sealed crossing and ends as a partial route
//! in front of it. Gates are rebuilt whenever the structure snapshot changes,
//! so a destroyed gate opens its road again.
//!
//! A mesh may also be baked with the floors of placed structures (a bridge's
//! deck, `PlacedFloors`). Those polygons have no ground of their own, so the
//! rule is reversed for them: a cell is free only while a standing structure
//! has a floor there. A deck polygon with no such cell is left out of routes
//! altogether, from the moment the mesh loads until the bridge stands. A
//! wrecked bridge carries routes on what is left of its deck: goals over a
//! hole are refused, and straight legs are steered around it.
use crate::bot_structure_collision::{Obstacle, STRUCTURE_WORK_LIMIT, StructureObstacles};
use crate::navmesh::{
    GateCache, HOLE, NavMesh, PlacedFloor, PolyGate, ROUNDING_M, TOO_LONG, horizontal_m,
};
use std::collections::{BTreeMap, BinaryHeap};
use std::sync::Arc;

const CELL_M: f64 = 0.25;
const MAX_CELLS_PER_AXIS: usize = 192;
const MAX_REGIONS: usize = 64;
/// Surfaces looked at in one column of a placed floor, and the least distance
/// between two of them.
const MAX_SURFACES: usize = 32;
const SAME_SURFACE_M: f64 = 0.01;
/// Extra room route legs keep from structures, beyond the body's own.
const STEER_MARGIN_M: f64 = 0.3;

/// Identities of the structures a polygon's gate was computed from.
pub(crate) type GateSources = Vec<(String, String, [u64; 12])>;
/// Gated polygons with their sources, and how many were reused.
type Gates = (Vec<(GateSources, PolyGate)>, usize);

/// Compute and install the gates of `snapshot` on `mesh` now, unless they
/// are current. A polygon whose structures are unchanged since the previous
/// gates reuses its gate. Returns (gated polygons, of them reused) when it
/// rebuilt the gates. Runs off the world tick; routes use the previous gates
/// until the new ones are installed.
pub(crate) fn install_now(
    mesh: &NavMesh,
    snapshot: Option<&Arc<StructureObstacles>>,
) -> Result<Option<(usize, usize)>, &'static str> {
    let key = snapshot.map(|s| s.key());
    if mesh.structure_gate_key() == key {
        return Ok(None);
    }
    match gates(mesh, snapshot.map(|s| &**s)) {
        Ok((gates, reused)) => {
            let count = gates.len();
            install(mesh, snapshot, gates)?;
            Ok(Some((count, reused)))
        }
        Err(error) => {
            // Never leave stale gates: routes fall back to the static mesh,
            // without any placed floor.
            let (closed, _) = gates(mesh, None)?;
            install(mesh, snapshot, closed)?;
            Err(error)
        }
    }
}

/// Close every placed floor of a mesh just loaded.
pub(crate) fn close_placed_floors(mesh: &NavMesh) -> Result<(), &'static str> {
    let (closed, _) = gates(mesh, None)?;
    install(mesh, None, closed)
}

fn install(
    mesh: &NavMesh,
    snapshot: Option<&Arc<StructureObstacles>>,
    gates: Vec<(GateSources, PolyGate)>,
) -> Result<(), &'static str> {
    let (gates, cache): (Vec<PolyGate>, _) = gates
        .into_iter()
        .map(|(sources, gate)| (gate.clone(), (gate.poly, (sources, gate))))
        .unzip();
    mesh.set_structure_gates(snapshot, &gates, cache)
        .map_err(|e| e.0)
}

/// Every gated polygon of `snapshot` (None: nothing stands), with the
/// structures it was computed from, and how many were reused from the
/// installed gates. Placed floors are always gated unless wholly free.
fn gates(mesh: &NavMesh, snapshot: Option<&StructureObstacles>) -> Result<Gates, &'static str> {
    let body = mesh.body();
    let reach = body.radius + 2.0 * CELL_M;
    let obstacles = snapshot.map_or(&[][..], |s| s.obstacles());
    let floors = mesh.placed_floor_polys();
    let mut polys = floors.clone();
    for obstacle in obstacles {
        let min = [
            obstacle.min[0] - reach,
            obstacle.min[1] - body.height - 1.0,
            obstacle.min[2] - reach,
        ];
        let max = [
            obstacle.max[0] + reach,
            obstacle.max[1] + 1.0,
            obstacle.max[2] + reach,
        ];
        polys.extend(mesh.polys_in_box(min, max).map_err(|e| e.0)?);
    }
    let previous = mesh.structure_gate_cache();
    let mut gates = Vec::new();
    let mut reused = 0;
    for poly in polys {
        let info = mesh.poly_info(poly).map_err(|e| e.0)?;
        let relevant = relevant(obstacles, &info.vertices, body);
        let floor = floors.contains(&poly);
        if relevant.is_empty() && !floor {
            continue;
        }
        let sources: GateSources = relevant.iter().map(|o| o.identity()).collect();
        if let Some((old, gate)) = previous.get(&poly)
            && *old == sources
        {
            gates.push((sources, gate.clone()));
            reused += 1;
            continue;
        }
        if let Some(gate) = poly_gate(mesh, &relevant, poly, &info, body, floor)? {
            gates.push((sources, gate));
        }
    }
    Ok((gates, reused))
}

/// Structures that can reach a body standing anywhere on the polygon.
fn relevant<'a>(
    obstacles: &'a [Obstacle],
    vertices: &[[f64; 3]],
    body: crate::bot_physics::Body,
) -> Vec<&'a Obstacle> {
    if vertices.len() < 3 {
        return Vec::new();
    }
    let lo = |axis: usize| {
        vertices
            .iter()
            .map(|v| v[axis])
            .fold(f64::INFINITY, f64::min)
    };
    let hi = |axis: usize| {
        vertices
            .iter()
            .map(|v| v[axis])
            .fold(f64::NEG_INFINITY, f64::max)
    };
    obstacles
        .iter()
        .filter(|o| {
            o.min[0] <= hi(0) + body.radius
                && o.max[0] >= lo(0) - body.radius
                && o.min[2] <= hi(2) + body.radius
                && o.max[2] >= lo(2) - body.radius
                && o.min[1] <= hi(1) + body.height + 0.5
                && o.max[1] >= lo(1) - 0.5
        })
        .collect()
}

fn inside_convex(vertices: &[[f64; 3]], x: f64, z: f64) -> bool {
    let n = vertices.len();
    let mut sign = 0.0;
    for i in 0..n {
        let a = vertices[i];
        let b = vertices[(i + 1) % n];
        let cross = (b[0] - a[0]) * (z - a[2]) - (b[2] - a[2]) * (x - a[0]);
        if cross.abs() < 1e-9 {
            continue;
        }
        if sign == 0.0 {
            sign = cross.signum();
        } else if cross.signum() != sign {
            return false;
        }
    }
    true
}

/// Heights of the standing structures' floors near a placed floor baked at
/// `at`, nearest first: from a step below it to two steps above, since a
/// repaired deck can stand prouder than the one that was baked.
fn standing(relevant: &[&Obstacle], at: [f64; 3], step: f64) -> Result<Vec<f64>, &'static str> {
    let below = [at[0], at[1] - step, at[2]];
    let mut heights = Vec::new();
    for obstacle in relevant {
        // Every surface on the way down, from a step above the highest floor.
        let mut from = at[1] + 3.0 * step;
        while from > below[1] && heights.len() < MAX_SURFACES {
            let mut work = STRUCTURE_WORK_LIMIT;
            let above = [at[0], from, at[2]];
            let hit = obstacle
                .mesh
                .posed_raycast(obstacle.pose, above, below, &mut work)?;
            let Some((_, hit, _)) = hit else { break };
            heights.push(hit[1]);
            from = hit[1] - SAME_SURFACE_M;
        }
    }
    // From the top: a surface less than a step below a floor is the underside
    // of its slab, or is stepped over, so a body stands on the upper one.
    heights.retain(|&y| y <= at[1] + 2.0 * step);
    heights.sort_by(|a, b| b.total_cmp(a));
    let mut floor = f64::INFINITY;
    heights.retain(|&y| {
        let own = floor - y > step;
        if own {
            floor = y;
        }
        own
    });
    heights.sort_by(|a, b| (a - at[1]).abs().total_cmp(&(b - at[1]).abs()));
    Ok(heights)
}

/// Whether the lifted body clears every structure with its feet at `at`.
fn fits(
    relevant: &[&Obstacle],
    at: [f64; 3],
    body: crate::bot_physics::Body,
) -> Result<bool, &'static str> {
    let (up, half) = lifted(body);
    let at = [at[0], at[1] + up, at[2]];
    for obstacle in relevant {
        let mut work = STRUCTURE_WORK_LIMIT;
        if obstacle
            .mesh
            .posed_sweep_aabb(obstacle.pose, at, at, half, false, &mut work)?
            .is_some()
        {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The gate of one polygon, None when no cell is blocked. `floor`: the polygon
/// is a placed structure's floor, so its cells also need one standing there.
fn poly_gate(
    mesh: &NavMesh,
    relevant: &[&Obstacle],
    poly: u64,
    info: &crate::navmesh::PolyInfo,
    body: crate::bot_physics::Body,
    floor: bool,
) -> Result<Option<PolyGate>, &'static str> {
    let fold = |axis: usize, f: fn(f64, f64) -> f64, init: f64| {
        info.vertices.iter().map(|v| v[axis]).fold(init, f)
    };
    let (min_x, max_x) = (
        fold(0, f64::min, f64::INFINITY),
        fold(0, f64::max, f64::NEG_INFINITY),
    );
    let (min_z, max_z) = (
        fold(2, f64::min, f64::INFINITY),
        fold(2, f64::max, f64::NEG_INFINITY),
    );
    let extent = (max_x - min_x).max(max_z - min_z);
    let cell = CELL_M.max(extent / MAX_CELLS_PER_AXIS as f64);
    let nx = ((max_x - min_x) / cell).ceil().max(1.0) as usize;
    let nz = ((max_z - min_z) / cell).ceil().max(1.0) as usize;
    let centre = |x: usize, z: usize| {
        [
            min_x + (x as f64 + 0.5) * cell,
            min_z + (z as f64 + 0.5) * cell,
        ]
    };
    let mut cells = Vec::new();
    for z in 0..nz {
        for x in 0..nx {
            let [px, pz] = centre(x, z);
            if inside_convex(&info.vertices, px, pz) {
                cells.push((x, z, [px, pz]));
            }
        }
    }
    let xz: Vec<[f64; 2]> = cells.iter().map(|c| c.2).collect();
    let heights = mesh.poly_heights(poly, &xz).map_err(|e| e.0)?;
    let grid = Grid {
        origin: [min_x, min_z],
        cell,
        size: [nx, nz],
    };
    // The height a body stands at in each free cell; None outside or blocked.
    // `bare`: the same whatever else stands there, for a placed floor's holes.
    let mut free = vec![None; nx * nz];
    let mut bare = vec![None; nx * nz];
    let mut labels = vec![0u8; nx * nz];
    let mut blocked_any = false;
    let mut holed = false;
    let mut missing = floor;
    let mut sampled = false;
    let step = body.max_step;
    for ((x, z, [px, pz]), height) in cells.iter().zip(heights) {
        let Some(y) = height else { continue };
        sampled = true;
        let candidates = if floor {
            standing(relevant, [*px, y, *pz], step)?
        } else {
            vec![y]
        };
        let i = x + z * nx;
        missing &= candidates.is_empty();
        if floor && candidates.is_empty() {
            labels[i] = HOLE;
            holed = true;
        }
        bare[i] = candidates.first().copied();
        let mut stands = None;
        for y in candidates {
            if fits(relevant, [*px, y, *pz], body)? {
                stands = Some(y);
                break;
            }
        }
        blocked_any |= stands.is_none();
        free[i] = stands;
    }
    if floor && !sampled {
        // A sliver holding no cell centre: one test decides for all of it.
        let n = info.vertices.len() as f64;
        let middle = std::array::from_fn(|i| info.vertices.iter().map(|v| v[i]).sum::<f64>() / n);
        missing = standing(relevant, middle, step)?.is_empty();
        if missing {
            labels.fill(HOLE);
            holed = true;
        }
    }
    let gate = |heights: &[Option<f64>], partial: bool| {
        grid.gate(
            poly,
            info,
            heights,
            labels.clone(),
            floor.then_some(step),
            partial,
            missing,
        )
    };
    let holes = if floor { gate(&bare, holed) } else { None };
    let gated = gate(&free, blocked_any || holed);
    Ok(gated.map(|gated| PolyGate {
        holes: holes.map(Box::new),
        ..gated
    }))
}

/// The cells of a polygon.
struct Grid {
    origin: [f64; 2],
    cell: f64,
    size: [usize; 2],
}

impl Grid {
    /// The gate of a polygon with a body standing at `heights`, `labels`
    /// holding its holes. None when every cell connects. `ledge`: the polygon
    /// is a placed floor, parted wherever neighbours differ by more than this
    /// (static ground was baked walkable). `partial`: some cell is not free.
    #[allow(clippy::too_many_arguments)]
    fn gate(
        &self,
        poly: u64,
        info: &crate::navmesh::PolyInfo,
        heights: &[Option<f64>],
        mut labels: Vec<u8>,
        ledge: Option<f64>,
        partial: bool,
        mut missing: bool,
    ) -> Option<PolyGate> {
        let [nx, nz] = self.size;
        let connected = |a: usize, b: usize| match (heights[a], heights[b]) {
            (Some(a), Some(b)) => ledge.is_none_or(|step| f64::abs(a - b) <= step),
            _ => false,
        };
        let parted = |i: usize| {
            let apart = |j: usize| heights[i].is_some() && heights[j].is_some() && !connected(i, j);
            (i % nx + 1 < nx && apart(i + 1)) || (i / nx + 1 < nz && apart(i + nx))
        };
        if !partial && !(ledge.is_some() && (0..heights.len()).any(parted)) {
            return None;
        }
        // Connected free regions, 4-neighbour.
        let mut regions = 0usize;
        for start in 0..heights.len() {
            if heights[start].is_none() || labels[start] != 0 {
                continue;
            }
            regions += 1;
            if regions > MAX_REGIONS {
                // Too fragmented to describe: leave the polygon to body
                // physics, or, when it is a placed floor, out of routes.
                ledge?;
                labels.fill(HOLE);
                missing = true;
                break;
            }
            labels[start] = regions as u8;
            let mut stack = vec![start];
            while let Some(i) = stack.pop() {
                let (x, z) = (i % nx, i / nx);
                let mut visit = |j: usize| {
                    if connected(i, j) && labels[j] == 0 {
                        labels[j] = regions as u8;
                        stack.push(j);
                    }
                };
                if x > 0 {
                    visit(i - 1);
                }
                if x + 1 < nx {
                    visit(i + 1);
                }
                if z > 0 {
                    visit(i - nx);
                }
                if z + 1 < nz {
                    visit(i + nx);
                }
            }
        }
        // Regions at each shared edge: the labelled cells nearest each edge
        // sample.
        let near_cells = |p: [f64; 2]| -> u64 {
            let mut mask = 0u64;
            for label in near(&labels, self.origin, self.cell, self.size, p) {
                if label != 0 && label != HOLE {
                    mask |= 1 << (label - 1);
                }
            }
            mask
        };
        let mut links = Vec::with_capacity(info.links.len());
        for (neighbour, left, right) in &info.links {
            let length = (right[0] - left[0]).hypot(right[2] - left[2]);
            let samples = ((length / (self.cell * 0.5)).ceil() as usize).max(1);
            let mut mask = 0u64;
            for k in 0..=samples {
                let t = k as f64 / samples as f64;
                mask |= near_cells([
                    left[0] + (right[0] - left[0]) * t,
                    left[2] + (right[2] - left[2]) * t,
                ]);
            }
            links.push((*neighbour, mask));
        }
        // A through region touches at least two links.
        let mut seen = 0u64;
        let mut through = 0u64;
        for &(_, mask) in &links {
            through |= seen & mask;
            seen |= mask;
        }
        Some(PolyGate {
            poly,
            origin_xz: self.origin,
            cell: self.cell,
            size: self.size,
            labels,
            links: links
                .into_iter()
                .map(|(neighbour, mask)| (neighbour, mask, mask & through))
                .collect(),
            floor: ledge.map(|_| {
                if missing {
                    PlacedFloor::Missing
                } else {
                    PlacedFloor::Partial
                }
            }),
            holes: None,
        })
    }
}

/// Labels of the cells within one cell of `p`.
fn near(
    labels: &[u8],
    origin: [f64; 2],
    cell: f64,
    size: [usize; 2],
    p: [f64; 2],
) -> impl Iterator<Item = u8> + '_ {
    let cx = ((p[0] - origin[0]) / cell).floor() as i64;
    let cz = ((p[1] - origin[1]) / cell).floor() as i64;
    (-1..=1).flat_map(move |dz| {
        (-1..=1).filter_map(move |dx| {
            let (x, z) = (cx + dx, cz + dz);
            (x >= 0 && z >= 0 && x < size[0] as i64 && z < size[1] as i64)
                .then(|| labels[x as usize + z as usize * size[0]])
        })
    })
}

/// The body as structure tests see it: lifted by its step height, so floors,
/// sills and the ground under a structure do not count.
fn lifted(body: crate::bot_physics::Body) -> (f64, [f64; 3]) {
    let half = [
        body.radius,
        (body.height - body.max_step) * 0.5,
        body.radius,
    ];
    (body.max_step + half[1], half)
}

/// A corridor polygon that is a placed floor, or static ground sharing a
/// position with one, and the gate of the holes in it.
struct Layer<'a> {
    poly: u64,
    vertices: Vec<[f64; 3]>,
    placed: bool,
    holes: Option<&'a PolyGate>,
}

/// The placed floors of a route's corridor and the ground under or over them.
struct Floors<'a> {
    mesh: &'a NavMesh,
    snapshot: &'a StructureObstacles,
    layers: Vec<Layer<'a>>,
    /// Whether other structures hold the body back, or only holes.
    walls: bool,
}

impl<'a> Floors<'a> {
    fn of(
        mesh: &'a NavMesh,
        snapshot: &'a StructureObstacles,
        gates: &'a GateCache,
        corridor: &[u64],
        walls: bool,
    ) -> Self {
        let placed = |poly: &u64| mesh.placed_floor_polys().contains(poly);
        let mut layers = Vec::new();
        if corridor.iter().any(placed) {
            layers.extend(corridor.iter().filter_map(|&poly| {
                Some(Layer {
                    poly,
                    vertices: mesh.poly_info(poly).ok()?.vertices,
                    placed: placed(&poly),
                    holes: gates.get(&poly).and_then(|(_, gate)| gate.holes.as_deref()),
                })
            }));
            let span = |layer: &Layer, axis: usize| {
                let along = layer.vertices.iter().map(|v| v[axis]);
                along.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                    (lo.min(v), hi.max(v))
                })
            };
            let decks: Vec<_> = layers
                .iter()
                .filter(|l| l.placed)
                .map(|l| (span(l, 0), span(l, 2)))
                .collect();
            let meets = |a: (f64, f64), b: (f64, f64)| a.0 <= b.1 && b.0 <= a.1;
            layers.retain(|l| {
                let (x, z) = (span(l, 0), span(l, 2));
                decks.iter().any(|d| meets(x, d.0) && meets(z, d.1))
            });
        }
        Self {
            mesh,
            snapshot,
            layers,
            walls,
        }
    }

    /// Where a body crossing `p` puts its feet, on the layer nearest its
    /// height; None over a hole.
    fn settle(&self, p: [f64; 3]) -> Option<Footing> {
        let mut nearest: Option<(&Layer, f64)> = None;
        for layer in &self.layers {
            if !inside_convex(&layer.vertices, p[0], p[2]) {
                continue;
            }
            let height = self.mesh.poly_heights(layer.poly, &[[p[0], p[2]]]).ok()?[0];
            let y = height.unwrap_or(p[1]);
            let gap = |y: f64| (y - p[1]).abs();
            if nearest.is_none_or(|(old, at)| {
                gap(y) < gap(at) || (gap(y) == gap(at) && layer.placed && !old.placed)
            }) {
                nearest = Some((layer, y));
            }
        }
        let Some((layer, y)) = nearest.filter(|(layer, _)| layer.placed) else {
            return Some(Footing {
                at: p,
                placed: false,
            });
        };
        if layer
            .holes
            .is_some_and(|gate| hole(gate, &layer.vertices, p[0], p[2]))
        {
            return None;
        }
        let baked = [p[0], y, p[2]];
        let body = self.mesh.body();
        let relevant = relevant(self.snapshot.obstacles(), &[baked; 3], body);
        let at = standing(&relevant, baked, body.max_step)
            .ok()?
            .into_iter()
            .map(|y| [p[0], y, p[2]])
            .find(|&at| !self.walls || fits(&relevant, at, body).unwrap_or(false));
        Some(Footing {
            at: at.unwrap_or(baked),
            placed: true,
        })
    }
}

/// A point of a route settled on the floor there.
#[derive(Clone, Copy)]
struct Footing {
    at: [f64; 3],
    /// On a placed floor; elsewhere the height is only the route's own.
    placed: bool,
}

impl Footing {
    /// Whether no ledge of a placed floor parts two neighbouring points.
    fn steps_to(self, other: Self, step: f64) -> bool {
        !(self.placed && other.placed) || (self.at[1] - other.at[1]).abs() <= step
    }
}

/// Whether a placed floor is missing at a point inside its polygon. A cell
/// centred outside the polygon was never tested, so its neighbours tell.
fn hole(gate: &PolyGate, vertices: &[[f64; 3]], x: f64, z: f64) -> bool {
    let cx = ((x - gate.origin_xz[0]) / gate.cell).floor();
    let cz = ((z - gate.origin_xz[1]) / gate.cell).floor();
    let centre = |c: f64, axis: usize| gate.origin_xz[axis] + (c + 0.5) * gate.cell;
    let inside = cx >= 0.0
        && cz >= 0.0
        && (cx as usize) < gate.size[0]
        && (cz as usize) < gate.size[1]
        && inside_convex(vertices, centre(cx, 0), centre(cz, 1));
    if inside {
        return gate.labels[cx as usize + cz as usize * gate.size[0]] == HOLE;
    }
    let mut holed = false;
    for label in near(&gate.labels, gate.origin_xz, gate.cell, gate.size, [x, z]) {
        if label != 0 && label != HOLE {
            return false;
        }
        holed |= label == HOLE;
    }
    holed
}

/// Steer a route's straight path around structures standing inside its
/// corridor polygons. The polygon gates already chose a corridor whose
/// polygons connect around every structure; a segment the body cannot follow
/// straight is replaced by a shortest grid path over free cells inside those
/// polygons, then shortened to the fewest straight legs. A segment that no
/// grid path replaces is kept: body physics still stops at the structure.
/// Legs over a placed floor are tested at its height, and holes in it are
/// steered around like structures. `walls` false: only those holes count (a
/// route that starts in a structure's enclosed room). With `spare_m`, a route
/// that gets longer by more than that is an error (`TOO_LONG`).
pub(crate) fn refine(
    mesh: &NavMesh,
    snapshot: &StructureObstacles,
    gates: &GateCache,
    waypoints: Vec<[f64; 3]>,
    corridor: &[u64],
    walls: bool,
    mut spare_m: Option<f64>,
) -> Result<Vec<[f64; 3]>, crate::navmesh::Error> {
    if waypoints.len() < 2 || snapshot.obstacles().is_empty() {
        return Ok(waypoints);
    }
    let body = mesh.body();
    let (up, half) = lifted(body);
    // Legs keep this much more room from a structure than the body needs,
    // so bots crossing in opposite directions next to a wall can pass; a
    // passage narrower than that is still used at the body's own width.
    let wide = [half[0] + STEER_MARGIN_M, half[1], half[2] + STEER_MARGIN_M];
    let centre = |p: [f64; 3]| [p[0], p[1] + up, p[2]];
    let floors = Floors::of(mesh, snapshot, gates, corridor, walls);
    if !walls && floors.layers.is_empty() {
        return Ok(waypoints);
    }
    let sweep = |a: [f64; 3], b: [f64; 3]| -> bool {
        if !walls {
            return true;
        }
        let mut work = STRUCTURE_WORK_LIMIT;
        matches!(
            snapshot.sweep_aabb(centre(a), centre(b), wide, &mut work),
            Ok(None)
        )
    };
    let clear = |a: [f64; 3], b: [f64; 3]| -> bool {
        if floors.layers.is_empty() {
            return sweep(a, b);
        }
        let steps = ((b[0] - a[0]).hypot(b[2] - a[2]) / CELL_M).ceil().max(1.0) as usize;
        let Some(mut last) = floors.settle(a) else {
            return false;
        };
        (1..=steps).all(|k| {
            let t = k as f64 / steps as f64;
            let p = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
            floors.settle(p).is_some_and(|p| {
                let from = std::mem::replace(&mut last, p);
                from.steps_to(p, body.max_step) && sweep(from.at, p.at)
            })
        })
    };
    if waypoints.windows(2).all(|w| clear(w[0], w[1])) {
        return Ok(waypoints);
    }
    let mut polygons: Option<Vec<Vec<[f64; 3]>>> = None;
    let mut out = vec![waypoints[0]];
    for w in waypoints.windows(2) {
        if clear(w[0], w[1]) {
            out.push(w[1]);
            continue;
        }
        let polygons = match &mut polygons {
            Some(p) => p,
            None => polygons.insert(
                corridor
                    .iter()
                    .filter_map(|&poly| mesh.poly_info(poly).ok().map(|i| i.vertices))
                    .collect(),
            ),
        };
        match detour(snapshot, &floors, polygons, w[0], w[1], wide, up)
            .or_else(|| detour(snapshot, &floors, polygons, w[0], w[1], half, up))
        {
            Some(points) => {
                if let Some(spare_m) = &mut spare_m {
                    *spare_m -= horizontal_m(&[&w[..1], &points].concat()) - horizontal_m(w);
                    if *spare_m < -ROUNDING_M {
                        return Err(crate::navmesh::Error(TOO_LONG));
                    }
                }
                out.extend(points)
            }
            None => out.push(w[1]),
        }
    }
    Ok(out)
}

/// Grid path from `a` to `b` (excluding `a`) over cells inside the corridor
/// polygons where the lifted body clears every structure and no placed floor
/// is missing.
fn detour(
    snapshot: &StructureObstacles,
    floors: &Floors,
    polygons: &[Vec<[f64; 3]>],
    a: [f64; 3],
    b: [f64; 3],
    half: [f64; 3],
    up: f64,
) -> Option<Vec<[f64; 3]>> {
    const MARGIN_M: f64 = 8.0;
    const MAX_AXIS: usize = 320;
    const MAX_EXPANSIONS: usize = 8_000;
    let min = [a[0].min(b[0]) - MARGIN_M, a[2].min(b[2]) - MARGIN_M];
    let max = [a[0].max(b[0]) + MARGIN_M, a[2].max(b[2]) + MARGIN_M];
    let cell = CELL_M.max((max[0] - min[0]).max(max[1] - min[1]) / MAX_AXIS as f64);
    let nx = ((max[0] - min[0]) / cell).ceil() as i64;
    let nz = ((max[1] - min[1]) / cell).ceil() as i64;
    let length = (b[0] - a[0]).hypot(b[2] - a[2]).max(1e-9);
    let step = floors.mesh.body().max_step;
    // Height along the segment; structures sit on locally even ground.
    let height = |x: f64, z: f64| {
        let t = (((x - a[0]) * (b[0] - a[0]) + (z - a[2]) * (b[2] - a[2])) / (length * length))
            .clamp(0.0, 1.0);
        a[1] + (b[1] - a[1]) * t
    };
    let point = |c: (i64, i64)| {
        let x = min[0] + (c.0 as f64 + 0.5) * cell;
        let z = min[1] + (c.1 as f64 + 0.5) * cell;
        [x, height(x, z), z]
    };
    let window: Vec<&Vec<[f64; 3]>> = polygons
        .iter()
        .filter(|p| {
            let lo = |axis: usize| p.iter().map(|v| v[axis]).fold(f64::INFINITY, f64::min);
            let hi = |axis: usize| p.iter().map(|v| v[axis]).fold(f64::NEG_INFINITY, f64::max);
            lo(0) <= max[0] && hi(0) >= min[0] && lo(2) <= max[1] && hi(2) >= min[1]
        })
        .collect();
    let mut free_cache: BTreeMap<(i64, i64), Option<Footing>> = BTreeMap::new();
    let mut footing = |c: (i64, i64)| -> Option<Footing> {
        if c.0 < 0 || c.1 < 0 || c.0 >= nx || c.1 >= nz {
            return None;
        }
        *free_cache.entry(c).or_insert_with(|| {
            let p = point(c);
            if !window.iter().any(|poly| inside_convex(poly, p[0], p[2])) {
                return None;
            }
            let footing = floors.settle(p)?;
            let p = footing.at;
            let mut work = STRUCTURE_WORK_LIMIT;
            let blocked = floors.walls
                && snapshot
                    .obstacles()
                    .iter()
                    .filter(|o| {
                        o.min[0] <= p[0] + half[0]
                            && o.max[0] >= p[0] - half[0]
                            && o.min[2] <= p[2] + half[2]
                            && o.max[2] >= p[2] - half[2]
                    })
                    .any(|o| {
                        let at = [p[0], p[1] + up, p[2]];
                        !matches!(
                            o.mesh
                                .posed_sweep_aabb(o.pose, at, at, half, false, &mut work),
                            Ok(None)
                        )
                    });
            (!blocked).then_some(footing)
        })
    };
    let cell_of = |p: [f64; 3]| {
        (
            ((p[0] - min[0]) / cell).floor() as i64,
            ((p[2] - min[1]) / cell).floor() as i64,
        )
    };
    // Nearest free cell to an endpoint, within a metre.
    let settle = |c: (i64, i64), footing: &mut dyn FnMut((i64, i64)) -> Option<Footing>| {
        let reach = (1.0 / cell).ceil() as i64;
        let mut best = None;
        for dz in -reach..=reach {
            for dx in -reach..=reach {
                let d = dx * dx + dz * dz;
                if best.is_some_and(|(bd, _)| bd <= d) {
                    continue;
                }
                if footing((c.0 + dx, c.1 + dz)).is_some() {
                    best = Some((d, (c.0 + dx, c.1 + dz)));
                }
            }
        }
        best.map(|(_, c)| c)
    };
    let start = settle(cell_of(a), &mut footing)?;
    let goal = settle(cell_of(b), &mut footing)?;
    // A* over 8 neighbours; a diagonal needs both of its side cells free.
    let h = |c: (i64, i64)| {
        let (dx, dz) = ((c.0 - goal.0).abs(), (c.1 - goal.1).abs());
        (dx.max(dz) * 10 + dx.min(dz) * 4) as u64
    };
    let mut open = BinaryHeap::new();
    let mut cost: BTreeMap<(i64, i64), u64> = BTreeMap::new();
    let mut parent: BTreeMap<(i64, i64), (i64, i64)> = BTreeMap::new();
    cost.insert(start, 0);
    open.push(std::cmp::Reverse((h(start), start)));
    let mut expansions = 0;
    let mut found = false;
    while let Some(std::cmp::Reverse((_, c))) = open.pop() {
        if c == goal {
            found = true;
            break;
        }
        expansions += 1;
        #[cfg(test)]
        crate::navmesh::work::add(1);
        if expansions > MAX_EXPANSIONS {
            return None;
        }
        let base = cost[&c];
        let here = footing(c)?;
        let mut open_to = |n| footing(n).is_some_and(|there| here.steps_to(there, step));
        for (dx, dz) in [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (1, -1),
            (-1, 1),
            (-1, -1),
        ] {
            let n = (c.0 + dx, c.1 + dz);
            if !open_to(n)
                || (dx != 0 && dz != 0 && (!open_to((c.0 + dx, c.1)) || !open_to((c.0, c.1 + dz))))
            {
                continue;
            }
            let next = base + if dx != 0 && dz != 0 { 14 } else { 10 };
            if cost.get(&n).is_none_or(|&old| next < old) {
                cost.insert(n, next);
                parent.insert(n, c);
                open.push(std::cmp::Reverse((next + h(n), n)));
            }
        }
    }
    if !found {
        return None;
    }
    let mut cells = vec![goal];
    while let Some(&p) = parent.get(cells.last().unwrap()) {
        cells.push(p);
    }
    cells.reverse();
    // Fewest straight legs whose cells are all free.
    let mut line_free = |from: (i64, i64), to: (i64, i64)| {
        let steps = (to.0 - from.0).abs().max((to.1 - from.1).abs()) * 2;
        let mut last = footing(from);
        (0..=steps.max(1)).all(|k| {
            let t = k as f64 / steps.max(1) as f64;
            let x = from.0 as f64 + (to.0 - from.0) as f64 * t;
            let z = from.1 as f64 + (to.1 - from.1) as f64 * t;
            // Every cell the leg's body footprint touches.
            [
                (x.floor(), z.floor()),
                (x.ceil(), z.ceil()),
                (x.floor(), z.ceil()),
                (x.ceil(), z.floor()),
            ]
            .into_iter()
            .all(|(cx, cz)| {
                let here = footing((cx as i64, cz as i64));
                let from = std::mem::replace(&mut last, here);
                from.zip(here).is_some_and(|(a, b)| a.steps_to(b, step))
            })
        })
    };
    let mut legs = Vec::new();
    let mut i = 0;
    while i + 1 < cells.len() {
        let mut j = cells.len() - 1;
        while j > i + 1 && !line_free(cells[i], cells[j]) {
            j -= 1;
        }
        let p = point(cells[j]);
        legs.push(floors.settle(p).map_or(p, |f| f.at));
        i = j;
    }
    legs.pop();
    legs.push(b);
    Some(legs)
}

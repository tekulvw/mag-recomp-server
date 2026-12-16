//! Open edges of one walking component, for offline drop discovery.
//!
//! An open edge is a polygon edge, or the part of one, that no neighbouring
//! polygon shares: the walkable surface ends there (a ledge, a wall foot or
//! the map edge). Drop discovery probes beyond these edges; nothing at runtime
//! uses them.
use super::*;
use mag_navmesh_sys::mag_nav_poly_component;
use std::collections::BTreeSet;

/// Boxes larger than this are split before a polygon query.
const QUERY_CHUNK_M: f64 = 24.;
/// Polygon references one box query may return.
const QUERY_CAP: usize = 4096;
/// Shortest open piece reported.
const MIN_OPEN_M: f64 = 0.25;
/// A portal end within this distance of an edge lies on it.
const ON_EDGE_M: f64 = 0.02;

/// An open edge piece of a walking component.
#[derive(Clone, Debug, Serialize)]
pub struct BoundaryEdge {
    pub component: i32,
    pub a: Point,
    pub b: Point,
    /// Unit horizontal direction from the edge into its polygon.
    pub inward: [f64; 2],
}

fn xz_distance_to_segment(p: Point, a: Point, b: Point) -> (f64, f64) {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    let length2 = dx * dx + dz * dz;
    let t = if length2 > 0. {
        (((p[0] - a[0]) * dx + (p[2] - a[2]) * dz) / length2).clamp(0., 1.)
    } else {
        0.
    };
    let (qx, qz) = (a[0] + dx * t, a[2] + dz * t);
    ((p[0] - qx).hypot(p[2] - qz), t)
}

/// The parts of [0, 1] that `covered` leaves open.
fn open_intervals(mut covered: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    covered.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut open = vec![];
    let mut cursor = 0.;
    for (low, high) in covered {
        if low > cursor {
            open.push((cursor, low));
        }
        cursor = f64::max(cursor, high);
    }
    if cursor < 1. {
        open.push((cursor, 1.));
    }
    open
}

impl NavMesh {
    /// Walking component of polygon `poly`.
    fn poly_component(&self, poly: u64) -> Result<i32, Error> {
        let h = self.lock_native()?;
        let id = unsafe { mag_nav_poly_component(h.0, poly) };
        if id < 0 {
            return err("navmesh_structure_polygon_invalid");
        }
        Ok(id)
    }

    fn polys_in_chunked_box(
        &self,
        min: Point,
        max: Point,
        out: &mut BTreeSet<u64>,
    ) -> Result<(), Error> {
        let span = (max[0] - min[0]).max(max[2] - min[2]);
        if span <= QUERY_CHUNK_M
            && let Ok(polys) = self.polys_in_box(min, max)
            && polys.len() < QUERY_CAP
        {
            out.extend(polys);
            return Ok(());
        }
        if span < 0.5 {
            return err("navmesh_structure_polygons_overflow");
        }
        // Split the longer horizontal axis.
        let axis = if max[0] - min[0] >= max[2] - min[2] {
            0
        } else {
            2
        };
        let middle = (min[axis] + max[axis]) * 0.5;
        let (mut low_max, mut high_min) = (max, min);
        low_max[axis] = middle;
        high_min[axis] = middle;
        self.polys_in_chunked_box(min, low_max, out)?;
        self.polys_in_chunked_box(high_min, max, out)
    }

    /// Open edge pieces of the walking component at `seed`, at most
    /// `max_edges` of them, in polygon-reference order.
    pub fn component_boundary(
        &self,
        seed: Point,
        max_edges: usize,
    ) -> Result<Vec<BoundaryEdge>, Error> {
        let component = self.component_id(seed)?;
        let diagnostic = self.component_diagnostic(seed, seed)?;
        let bound = |key: &str| -> Result<Point, Error> {
            let value = &diagnostic["bounds"][key];
            let at = |i: usize| value[i].as_f64().ok_or(Error("navmesh_invalid_start"));
            Ok([at(0)?, at(1)?, at(2)?])
        };
        let (mut min, mut max) = (bound("min")?, bound("max")?);
        for i in 0..3 {
            min[i] -= 0.5;
            max[i] += 0.5;
        }
        let mut polys = BTreeSet::new();
        self.polys_in_chunked_box(min, max, &mut polys)?;
        let mut edges = vec![];
        for poly in polys {
            if self.poly_component(poly)? != component {
                continue;
            }
            let info = self.poly_info(poly)?;
            let n = info.vertices.len();
            if n < 3 {
                continue;
            }
            let centre = info
                .vertices
                .iter()
                .fold([0.; 3], |s, v| [s[0] + v[0], s[1] + v[1], s[2] + v[2]])
                .map(|v| v / n as f64);
            for i in 0..n {
                let (a, b) = (info.vertices[i], info.vertices[(i + 1) % n]);
                let length = (b[0] - a[0]).hypot(b[2] - a[2]);
                if length < MIN_OPEN_M {
                    continue;
                }
                let covered = info
                    .links
                    .iter()
                    .filter_map(|(_, p, q)| {
                        let (dp, tp) = xz_distance_to_segment(*p, a, b);
                        let (dq, tq) = xz_distance_to_segment(*q, a, b);
                        (dp <= ON_EDGE_M && dq <= ON_EDGE_M).then(|| (tp.min(tq), tp.max(tq)))
                    })
                    .collect();
                // Into the polygon: the edge normal on the centre's side.
                let (nx, nz) = (-(b[2] - a[2]) / length, (b[0] - a[0]) / length);
                let side = (centre[0] - a[0]) * nx + (centre[2] - a[2]) * nz;
                let inward = if side >= 0. { [nx, nz] } else { [-nx, -nz] };
                for (low, high) in open_intervals(covered) {
                    if (high - low) * length < MIN_OPEN_M {
                        continue;
                    }
                    let at = |t: f64| std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t);
                    if edges.len() >= max_edges {
                        return err("navmesh_boundary_edge_limit");
                    }
                    edges.push(BoundaryEdge {
                        component,
                        a: at(low),
                        b: at(high),
                        inward,
                    });
                }
            }
        }
        Ok(edges)
    }
}

#[cfg(test)]
mod tests {
    // SYNTHETIC: the floors are authored in code; no game catalogs or captures.
    use super::super::*;
    use super::open_intervals;

    /// A 16 m ground square at y=0 and a separate 6 m platform at y=3 above
    /// one corner region, with no ramp between them.
    fn ground_and_platform() -> NavMesh {
        let mut vertices = Vec::new();
        let mut triangles = Vec::new();
        let mut quad = |x0: f32, x1: f32, y: f32, z0: f32, z1: f32| {
            let n = vertices.len() as u32;
            vertices.extend([[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]]);
            triangles.extend([[n, n + 2, n + 1], [n, n + 3, n + 2]]);
        };
        quad(-8., 8., 0., -8., 8.);
        quad(-6., 0., 3., -6., 0.);
        let mut digest = Sha256::new();
        digest.update(b"MAG-NAV-GEOMETRY-v1\0");
        digest.update((vertices.len() as u32).to_le_bytes());
        digest.update((triangles.len() as u32).to_le_bytes());
        for x in vertices.iter().flatten() {
            digest.update(x.to_le_bytes());
        }
        for x in triangles.iter().flatten() {
            digest.update(x.to_le_bytes());
        }
        let (min, max) = ([-9., -2., -9.], [9., 8., 9.]);
        let artifact = bake(BakeInput {
            format: "mag_navmesh_bake_input_v1".into(),
            map_name: "synthetic".into(),
            world_sha256: "0".repeat(64),
            geometry_sha256: format!("{:x}", digest.finalize()),
            bounds: Bounds { min, max },
            physics_regions: vec![crate::collision::PhysicsRegion {
                min,
                max,
                ground_verified: true,
                obstacles_verified: true,
                provenance: vec!["synthetic ground and platform".into()],
            }],
            vertices,
            triangles,
        })
        .unwrap();
        NavMesh::load(artifact, &"0".repeat(64), "synthetic").unwrap()
    }

    #[test]
    fn platform_boundary_rings_the_platform_and_points_into_it() {
        let mesh = ground_and_platform();
        let platform = mesh.component_id([-3., 3., -3.]).unwrap();
        assert_ne!(platform, mesh.component_id([5., 0., 5.]).unwrap());
        let edges = mesh.component_boundary([-3., 3., -3.], 4096).unwrap();
        assert!(!edges.is_empty());
        let mut open = 0.;
        for edge in &edges {
            assert_eq!(edge.component, platform);
            let mid: Point = std::array::from_fn(|k| (edge.a[k] + edge.b[k]) * 0.5);
            // On the platform, near its rim (the bake erodes by the body radius).
            assert!((mid[1] - 3.).abs() < 0.3, "{edge:?}");
            let rim = (mid[0] + 6.)
                .abs()
                .min(mid[0].abs())
                .min((mid[2] + 6.).abs())
                .min(mid[2].abs());
            assert!(rim < 1.0, "{edge:?}");
            // Stepping inward moves towards the platform centre.
            let inside = [mid[0] + edge.inward[0], mid[2] + edge.inward[1]];
            assert!((inside[0] + 3.).hypot(inside[1] + 3.) < (mid[0] + 3.).hypot(mid[2] + 3.));
            open += (edge.b[0] - edge.a[0]).hypot(edge.b[2] - edge.a[2]);
        }
        // Close to the eroded 6 m square's perimeter.
        assert!((14.0..24.0).contains(&open), "{open}");
        assert_eq!(
            mesh.component_boundary([-3., 3., -3.], 1).unwrap_err().0,
            "navmesh_boundary_edge_limit"
        );
    }

    #[test]
    fn open_intervals_are_the_uncovered_parts_of_an_edge() {
        assert_eq!(open_intervals(vec![]), vec![(0., 1.)]);
        assert_eq!(open_intervals(vec![(0., 1.)]), vec![]);
        assert_eq!(
            open_intervals(vec![(0.5, 0.75), (0., 0.25)]),
            vec![(0.25, 0.5), (0.75, 1.)]
        );
        assert_eq!(open_intervals(vec![(0., 0.6), (0.4, 1.)]), vec![]);
    }
}

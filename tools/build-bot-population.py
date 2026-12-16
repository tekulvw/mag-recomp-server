#!/usr/bin/env python3
"""Build a squad-bound bot population (`mag_bot_population_v1`) from a spawn catalog and a
static collision world.

Inputs are explicit files. Nothing is read from an earlier population: every slot is placed
fresh from the spawn catalog's authored squads and points on the collision world's ground.

Placement rule:
- Each squad in the catalog gets `--per-squad` slots (default: the catalog's squad capacity).
- A squad's slots are shared round-robin between its eligible points: the default spawn first,
  then every other point the squad may use that is active and of kind insertion or alternate
  (passenger and unsupported points are never used). A point that runs out of room passes its
  remaining slots to the squad's other points.
- Candidate cells lie on a square grid (`--grid`) around the point, nearest first, within
  `--radius` metres horizontally. A cell is skipped when it is within `--spawn-clearance` of
  any active catalog point (human spawns stay free) or within `--spacing` of a placed slot.
- A cell is kept only when nine rays under a 0.8 m footprint all reach ground within the band
  below the point and agree within 0.6 m, and a 0.9 x 1.9 x 0.9 m box standing `--lift` above
  the highest of them overlaps no triangle of the world (or of any `--obstacles` world, such as
  placed structures, in world coordinates). The box is wider than the worker's 0.7 m bot box,
  so the worker's own start check (no initial penetration) has margin.
- The cell's ground must join the ground under the point: samples every 0.25 m along the
  straight line between them never rise or drop more than 0.4 m (the bot step), so a slot is
  never on a roof, crate or ledge above or below the spawn.
- The slot stands `--lift` metres above that ground. The worker settles every slot again at
  load and refuses one that is not grounded.

Policy blocks (objective_policy, firearms, healing, ...) are operator configuration. They are
copied verbatim from `--policy`, a JSON object holding only population policy keys.

usage: build-bot-population.py --world W --spawns S --policy P --output OUT
       [--obstacles O ...] [--ladders L] [--per-squad N]
Prints one JSON summary line (output sha256, input sha256s, per-squad sources).
"""
import argparse
import hashlib
import json
import math
from pathlib import Path

POLICY_KEYS = frozenset((
    'autonomous', 'objective_policy', 'firearms', 'healing', 'incapacitation', 'perception',
    'cover', 'repair', 'demolition', 'blast', 'squad_orders', 'breach', 'assault'))
ELIGIBLE_KINDS = ('insertion', 'alternate')
CELL = 4.0
FOOT = 0.4
BODY_HALF = 0.45
BODY_HEIGHT = 1.9
MAX_SLOTS = 256
BINDING_LIMIT_M = 8.0


def require(ok, message):
    if not ok:
        raise SystemExit(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


class Triangles:
    """Triangles near the anchors, bucketed on a horizontal grid."""

    def __init__(self, keep, margin):
        self.keep = keep
        self.margin = margin
        self.grid = {}

    def add_world(self, world):
        require(world.get('format') == 'mag_collision_world'
                and world.get('coordinate_space') == 'world', 'Expected a world-space collision world')
        for inst in world['instances']:
            v = inst['vertices_xyz']
            for t in inst['triangles']:
                p0, p1, p2 = v[t[0]], v[t[1]], v[t[2]]
                lo = [min(p0[k], p1[k], p2[k]) for k in range(3)]
                hi = [max(p0[k], p1[k], p2[k]) for k in range(3)]
                if not any(lo[0] - self.margin <= x <= hi[0] + self.margin
                           and lo[2] - self.margin <= z <= hi[2] + self.margin for x, z in self.keep):
                    continue
                tri = (p0, p1, p2, lo, hi)
                for i in range(math.floor(lo[0] / CELL), math.floor(hi[0] / CELL) + 1):
                    for j in range(math.floor(lo[2] / CELL), math.floor(hi[2] / CELL) + 1):
                        self.grid.setdefault((i, j), []).append(tri)

    def hits(self, a, b):
        """Parameters t in [0, 1] where segment a->b crosses a triangle."""
        lo = [min(a[i], b[i]) - 0.01 for i in range(3)]
        hi = [max(a[i], b[i]) + 0.01 for i in range(3)]
        d = [b[i] - a[i] for i in range(3)]
        cand = {}
        for i in range(math.floor(lo[0] / CELL), math.floor(hi[0] / CELL) + 1):
            for j in range(math.floor(lo[2] / CELL), math.floor(hi[2] / CELL) + 1):
                for tri in self.grid.get((i, j), ()):
                    cand[id(tri)] = tri
        out = []
        for p0, p1, p2, tl, th in cand.values():
            if any(th[k] < lo[k] or tl[k] > hi[k] for k in range(3)):
                continue
            e1 = [p1[i] - p0[i] for i in range(3)]
            e2 = [p2[i] - p0[i] for i in range(3)]
            h = [d[1] * e2[2] - d[2] * e2[1], d[2] * e2[0] - d[0] * e2[2], d[0] * e2[1] - d[1] * e2[0]]
            det = sum(e1[i] * h[i] for i in range(3))
            if abs(det) < 1e-12:
                continue
            f = 1 / det
            s = [a[i] - p0[i] for i in range(3)]
            u = f * sum(s[i] * h[i] for i in range(3))
            if u < 0 or u > 1:
                continue
            q = [s[1] * e1[2] - s[2] * e1[1], s[2] * e1[0] - s[0] * e1[2], s[0] * e1[1] - s[1] * e1[0]]
            v = f * sum(d[i] * q[i] for i in range(3))
            if v < 0 or u + v > 1:
                continue
            t = f * sum(e2[i] * q[i] for i in range(3))
            if 0 <= t <= 1:
                out.append(t)
        return out

    def ground1(self, x, top, z, depth):
        ts = self.hits([x, top, z], [x, top - depth, z])
        return None if not ts else top - depth * min(ts)

    def connected(self, a, b, top, depth, step=0.25, max_step=0.4):
        """Ground runs from a to b (x, y, z) with no rise or drop over max_step between samples."""
        n = max(1, math.ceil(math.hypot(b[0] - a[0], b[2] - a[2]) / step))
        last = a[1]
        for k in range(1, n + 1):
            x = a[0] + (b[0] - a[0]) * k / n
            z = a[2] + (b[2] - a[2]) * k / n
            g = self.ground1(x, top, z, depth)
            if g is None or abs(g - last) > max_step:
                return False
            last = g
        return abs(last - b[1]) <= max_step

    def ground(self, x, top, z, depth):
        gs = []
        for dx in (-FOOT, 0, FOOT):
            for dz in (-FOOT, 0, FOOT):
                ts = self.hits([x + dx, top, z + dz], [x + dx, top - depth, z + dz])
                if not ts:
                    return None
                gs.append(top - depth * min(ts))
        return max(gs) if max(gs) - min(gs) < 0.6 else None

    def box_free(self, lo, hi):
        """True when no triangle overlaps the axis-aligned box lo..hi (separating axis test)."""
        c = [(lo[i] + hi[i]) / 2 for i in range(3)]
        e = [(hi[i] - lo[i]) / 2 for i in range(3)]
        seen = set()
        for i in range(math.floor(lo[0] / CELL), math.floor(hi[0] / CELL) + 1):
            for j in range(math.floor(lo[2] / CELL), math.floor(hi[2] / CELL) + 1):
                for tri in self.grid.get((i, j), ()):
                    if id(tri) in seen:
                        continue
                    seen.add(id(tri))
                    if tri_box_overlap(tri, c, e):
                        return False
        return True

    def clear(self, x, y, z, half, height):
        return self.box_free([x - half, y, z - half], [x + half, y + height, z + half])


def tri_box_overlap(tri, c, e):
    p0, p1, p2, tl, th = tri
    if any(th[k] < c[k] - e[k] or tl[k] > c[k] + e[k] for k in range(3)):
        return False
    v = [[p[k] - c[k] for k in range(3)] for p in (p0, p1, p2)]
    f = [[v[1][k] - v[0][k] for k in range(3)], [v[2][k] - v[1][k] for k in range(3)],
         [v[0][k] - v[2][k] for k in range(3)]]
    for edge in f:
        for axis in ((0, -edge[2], edge[1]), (edge[2], 0, -edge[0]), (-edge[1], edge[0], 0)):
            ps = [sum(axis[k] * q[k] for k in range(3)) for q in v]
            r = sum(e[k] * abs(axis[k]) for k in range(3))
            if min(ps) > r or max(ps) < -r:
                return False
    n = [f[0][1] * f[1][2] - f[0][2] * f[1][1], f[0][2] * f[1][0] - f[0][0] * f[1][2],
         f[0][0] * f[1][1] - f[0][1] * f[1][0]]
    d = sum(n[k] * v[0][k] for k in range(3))
    r = sum(e[k] * abs(n[k]) for k in range(3))
    return abs(d) <= r


def offsets(grid, radius):
    n = int(radius // grid)
    cells = [(i * grid, j * grid) for i in range(-n, n + 1) for j in range(-n, n + 1)
             if math.hypot(i * grid, j * grid) <= radius + 1e-9]
    return sorted(cells, key=lambda o: (math.hypot(*o), o))


def build(world, spawns, policy, obstacles=(), ladders=None, per_squad=None, grid=1.5, radius=6.0,
          spacing=1.4, spawn_clearance=1.0, lift=0.05, band_up=1.5, band_down=6.0):
    require(spawns.get('format') == 'mag_spawn_catalog' and len(spawns.get('maps', ())) == 1,
            'Expected a one-map mag_spawn_catalog')
    require(isinstance(policy, dict) and set(policy) <= POLICY_KEYS,
            'Policy may only hold population policy keys')
    require(radius < BINDING_LIMIT_M, 'Radius must stay inside the worker binding limit')
    m = spawns['maps'][0]
    per_squad = per_squad or spawns['match_profile']['squad_capacity']
    loc = {l['index']: l for l in m['locations']}
    active_points = [l['position'] for l in m['locations'] if l['active']]
    plan = []
    for s in sorted(m['squads'], key=lambda s: s['index']):
        eligible = [s['default_spawn']] + [i for i in s['available'] if i != s['default_spawn']]
        eligible = [i for i in eligible if loc[i]['active'] and loc[i]['kind'] in ELIGIBLE_KINDS]
        require(eligible and eligible[0] == s['default_spawn'],
                f"Squad {s['index']} default spawn is not an eligible point")
        plan.append((s, eligible))
    anchors = sorted({i for _, e in plan for i in e})
    tris = Triangles([(loc[i]['position']['x'], loc[i]['position']['z']) for i in anchors],
                     radius + 2.0)
    tris.add_world(world)
    for o in obstacles:
        tris.add_world(o)
    cells = offsets(grid, radius)
    slots = []
    report = []

    def free(x, z):
        if any(math.hypot(x - p['x'], z - p['z']) < spawn_clearance for p in active_points):
            return False
        return not any(math.hypot(x - q['position']['x'], z - q['position']['z']) < spacing
                       for q in slots)

    cursor = {}
    base = {}
    for i in anchors:
        a = loc[i]['position']
        base[i] = tris.ground1(a['x'], a['y'] + band_up, a['z'], band_up + band_down)
        require(base[i] is not None, f'No ground under point {i}')

    def place(s, source):
        a = loc[source]['position']
        k = cursor.get(source, 0)
        while k < len(cells):
            ox, oz = cells[k]
            k += 1
            x, z = a['x'] + ox, a['z'] + oz
            if not free(x, z):
                continue
            g = tris.ground(x, a['y'] + band_up, z, band_up + band_down)
            if g is None or not tris.clear(x, g + lift + 0.01, z, BODY_HALF, BODY_HEIGHT):
                continue
            if not tris.connected((a['x'], base[source], a['z']), (x, g, z), a['y'] + band_up, band_up + band_down):
                continue
            cursor[source] = k
            slots.append({'team': s['team'], 'squad': s['index'], 'source_spawn': source,
                          'position': {'x': x, 'y': g + lift, 'z': z}, 'sprint': False})
            return True
        cursor[source] = k
        return False

    for s, eligible in plan:
        counts = dict.fromkeys(eligible, 0)
        live = list(eligible)
        turn = 0
        while sum(counts.values()) < per_squad and live:
            source = live[turn % len(live)]
            if place(s, source):
                counts[source] += 1
                turn += 1
            else:
                live.remove(source)
        require(sum(counts.values()) == per_squad,
                f"Squad {s['index']}: only {sum(counts.values())} of {per_squad} cells fit")
        report.append({'squad': s['index'], 'team': s['team'],
                       'sources': {str(k): v for k, v in counts.items() if v}})
    require(len(slots) <= MAX_SLOTS, 'Population exceeds the worker slot limit')
    pop = {'format': 'mag_bot_population_v1', 'map_name': m['name'], 'autonomous': True}
    pop.update(policy)
    pop['slots'] = slots
    if ladders is not None:
        pop['ladder_links'] = ladders
    return pop, report


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('--world', type=Path, required=True, help='static mag_collision_world (world space)')
    ap.add_argument('--spawns', type=Path, required=True, help='mag_spawn_catalog for the map')
    ap.add_argument('--policy', type=Path, required=True, help='operator policy blocks (JSON object)')
    ap.add_argument('--obstacles', type=Path, nargs='*', default=[],
                    help='extra world-space mag_collision_world files to keep slots clear of')
    ap.add_argument('--ladders', type=Path, help='ladder_links JSON list to include')
    ap.add_argument('--per-squad', type=int)
    ap.add_argument('--grid', type=float, default=1.5)
    ap.add_argument('--radius', type=float, default=6.0)
    ap.add_argument('--spacing', type=float, default=1.4)
    ap.add_argument('--spawn-clearance', type=float, default=1.0)
    ap.add_argument('--lift', type=float, default=0.05)
    ap.add_argument('--output', type=Path, required=True)
    args = ap.parse_args()
    raw = {p: p.read_bytes() for p in [args.world, args.spawns, args.policy, *args.obstacles]
           + ([args.ladders] if args.ladders else [])}
    pop, report = build(json.loads(raw[args.world]), json.loads(raw[args.spawns]),
                        json.loads(raw[args.policy]), [json.loads(raw[p]) for p in args.obstacles],
                        json.loads(raw[args.ladders]) if args.ladders else None, args.per_squad,
                        args.grid, args.radius, args.spacing, args.spawn_clearance, args.lift)
    out = (json.dumps(pop, indent=1) + '\n').encode()
    args.output.write_bytes(out)
    print(json.dumps({'output_sha256': sha(out), 'slots': len(pop['slots']), 'map': pop['map_name'],
                      'inputs': {str(p): sha(b) for p, b in raw.items()},
                      'parameters': {k: getattr(args, k) for k in
                                     ('per_squad', 'grid', 'radius', 'spacing', 'spawn_clearance', 'lift')},
                      'squads': report}))


if __name__ == '__main__':
    main()

# Objective trigger volumes

`tools/extraction/extract-retail-objective-volumes.py` reads every retail level
archive and emits, for each objective, the authored trigger volumes its
`ObjectiveTriggerProperties` records link to. Its output is game-derived data:
write it outside the source checkout and never commit it. Public tests use only
invented values.

```sh
python3 tools/extraction/extract-retail-objective-volumes.py --source-set SET --disc DISC [--game-archive GAME] [--map LEVEL]... --output OBJECTIVE_VOLUMES
```

`--source-set` (`retail-v1.0` or `retail-v2.12`) is required; with 2.12 every level
archive must be one of the set's pinned clean level overlays and `--game-archive` its
script overlay. `--game-archive` only adds the configured map name, mode and owning faction.
`--map` restricts extraction to named levels. `--check` regenerates in memory
and requires the existing output to be byte-identical.

## Box semantics

Every objective trigger volume in the supported retail build is a
`TriggerVolumeBoxProperties` instance. The extractor fails on any other class
rather than approximating it. The original engine's construction and
containment test, verified for the supported retail executable, are:

- `Translate` is the box centre.
- `RotateX/Y/Z` are degrees, composed as `Rx * Ry * Rz` for row vectors. The
  rows of that matrix are the box axes, exactly as
  `retail_map_helpers.euler_basis` returns them.
- `ScaleX/Y/Z` are the full edge lengths along those axes. The uniform `Scale`
  field is not used. Half-extents are half of each scale.
- A point `p` is enclosed with padding `r` when, for every axis `e_i`,
  `|(p - Translate) · e_i| <= Scale_i / 2 + r`.

## Output

```json
{
  "schema_version": 1,
  "format": "mag_retail_objective_trigger_volumes",
  "application_id": 20231,
  "volume_semantics": "oriented_box_half_scale",
  "maps": [{
    "map": "LEVEL",
    "source": {"archive": "...", "archive_sha256": "...", "clv_member": "...", "clv_sha256": "..."},
    "objectives": [{
      "objective_token": "0x...",
      "objective_class": "ObjectiveSecureAndHoldProperties",
      "triggers": [{
        "trigger_token": "0x...", "volume_token": "0x...",
        "trigger_position": [0, 0, 0],
        "box": {"centre": [0, 0, 0], "rotate_degrees": [0, 0, 0], "scale": [1, 1, 1],
                "half_extents": [0.5, 0.5, 0.5], "axes": [[1, 0, 0], [0, 1, 0], [0, 0, 1]]}
      }]
    }]
  }]
}
```

Triggers are listed in level-file order. Arrival, secure-and-hold and
structural-demolition objectives are all included; the runtime decides which
ones it uses.

## Runtime use

`project-retail-objective-runtime.py --include-interactions --trigger-volumes OBJECTIVE_VOLUMES`
attaches each interaction or demolition rule's boxes as `trigger_volumes` and
sets `distance_policy: "authored_trigger_box"`. The linked trigger tokens in the
authored objective metadata must match the volume catalog exactly, with one box
per `trigger_count`. For a catalog that was already projected, apply the same
step without re-running the projection:

```sh
python3 tools/extraction/apply-objective-trigger-volumes.py --source-set SET --runtime-catalog OBJECTIVE_RUNTIME --catalog OBJECTIVE_METADATA --trigger-volumes OBJECTIVE_VOLUMES --output OBJECTIVE_RUNTIME_WITH_BOXES
```

`OBJECTIVE_METADATA` must be the exact file recorded in the runtime catalog's
`source.authored_catalog_sha256`.

Under `authored_trigger_box`, the gameplay server checks the vertical column
from tracked feet to default body height against the padded local faces of
the oriented box. An indexed interaction must still match its selected box.
`maximum_distance_m` applies only to `development_point_distance` spheres.

- Protocol 1793 players get 0.50 m of padding for captures, stops, arming and
  defusing. The 2.12 standing capsule radius (0.43 m) and keep distance
  (0.07 m) come from `scripts/character.zpr`. The client uses a common
  objective trigger for Secure & Hold and structural demolition. Adding the
  two values is the server's approximation of prompt reach. The same padding
  applies when the server stages, commits and checks the hold.
- Protocol 1740 and bot contact checks use the default body radius (0.35 m).
  Bot planning still aims for grounded points inside the box.
- Human structural repair in Domination and Acquisition uses a separate
  tool query on 2.12. For structures with authored boxes, each packet needs
  either contact with any linked box or a reachable surface on that same
  structure. The server checks the current collision mesh within the repair
  catalog's tool distance plus tool radius of the body column. This bounds
  possible hits without reconstructing aim or line of sight. When no surface
  is available only box contact qualifies. A miss is logged as
  `structural_repair_out_of_range`. Structures without authored boxes and
  protocol 1740 keep their prior repair admission rules.

## Not established

- Exact client contact at corners, vertical limits or in other stances.
- The client's additional approach-angle gate for interactive objects.
- The mapping from native trigger index to the linked volumes.
- Runtime pool indices and live interaction acceptance.

#!/usr/bin/env python3
"""Turn a 2.12 Acquisition initial-load objective catalog into the gameplay catalog.

Only `--source-set retail-v2.12`. The input is the pool-census catalog of
`project-retail-acquisition-initial-objectives.py` after `project-retail-acquisition-structural.py`
added the Structural interactions. This step, in our own words:

- Every SecureAndHold objective that owns interaction triggers (on the retail maps the four Escort
  captures) gets its hold interaction: the authored owner, activation, completion and deactivation
  times and `CanDeactivate`, over the authored 2.12 trigger boxes in the census trigger order. A
  SecureAndHold objective without triggers is moved by scripts only and gets none. Arrivals get none:
  their trigger is a contact test of the gameplay configuration.
- The Sim order and trigger order must be the census's and every objective must have been inactive at
  level load. Acquisition has no single startup mapping (the mode's scripts activate the first
  targets), so nothing about the later states is claimed.
- The catalog then names the 2.12 rules catalog and its game rules resource, and loses its
  initial-load scope, which is what makes the worker treat it as gameplay.

Nothing is filled from v1.0: a v1.0 identity in any input stops the run.
"""
import argparse
import json
from pathlib import Path
import runpy
import sys

TOOLS = Path(__file__).resolve().parent
sys.path.insert(0, str(TOOLS))
import source_sets  # noqa: E402
import v212_census  # noqa: E402

V212 = source_sets.V212
STRUCTURAL = runpy.run_path(str(TOOLS / 'project-retail-acquisition-structural.py'))
SHARED = runpy.run_path(str(TOOLS / 'project-retail-domination-gameplay-objectives.py'))
SECURE = STRUCTURAL['SECURE']
# Authored trigger types of 2.12 character interactions: 1 on the Acquisition captures and the Sabotage
# demolitions, 3 on every other hold and demolition. Type 6 (Arrivals) is a vehicle contact.
CHARACTER_TRIGGERS = ('deadbeef000000010000000001', STRUCTURAL['DEMOLITION_TRIGGER'])
INITIAL_SCOPE = 'pre_mission_start_before_dynamic_creation'
GAME_RULES = 'settings/gameproperties.zpr'
require, sha, token = STRUCTURAL['require'], STRUCTURAL['sha'], STRUCTURAL['token']


def hold_interaction(definition, instance, ordered):
    """The authored hold rule of one SecureAndHold objective over its ordered trigger volumes."""
    raw = SHARED['fields'](definition)
    names = {row['name'] for row in instance['fields']}
    require(not names.intersection(raw), 'Unexpected instance gameplay property override')
    require(raw['ActivationScoreValue'] == raw['DeactivationScoreValue'] == 0,
            'A hold objective requires direct score effects')
    require(all(volume['trigger_type_raw_hex'] in CHARACTER_TRIGGERS for volume in ordered),
            'Unqualified hold trigger type')
    boxes = [{key: volume['box'][key] for key in ('centre', 'axes', 'half_extents')} for volume in ordered]
    placed = {row['name']: row['value'] for row in instance['fields']}
    integer = SHARED['integer']
    rule = dict(**SHARED['range_fields']([placed['Translate' + axis] for axis in 'XYZ'], boxes),
                owner_team=integer(raw['OwnerTeam'], 1),
                can_deactivate=SHARED['valid_bool'](raw['CanDeactivate'], 'CanDeactivate'),
                activate_ms=integer(raw['TimeToActivateMs'], 3_600_000),
                complete_ms=integer(raw['TimeToCompleteMs'], 3_600_000),
                deactivate_ms=integer(raw['TimeToDeactivateMs'], 3_600_000))
    require(rule['activate_ms'] and rule['deactivate_ms'], 'Invalid hold action durations')
    return rule


def project(objective_raw, layer_raw, metadata_raw, volumes_raw, rules_raw):
    objective = json.loads(objective_raw)
    name = objective['map_name']
    _, authored = STRUCTURAL['v212_authored'](metadata_raw, name)
    source = STRUCTURAL['v212_objective'](objective, metadata_raw, name)
    layer = v212_census.objective_slots(layer_raw, name)
    require(source['binding_capture_sha256'] == source['startup_proof_sha256'] == layer['sha256']
            and source.get('initial_load_scope') == INITIAL_SCOPE,
            'Require the initial-load catalog bound by this census layer')
    rules_sha = source_sets.check(V212, 'rules', rules_raw)
    game_rules = json.loads(rules_raw)['resources'][GAME_RULES]['sha256']
    definitions = {row['definition_token']: row for row in authored['objectives']['definitions']}
    instances = {token(row['name_token']): row for row in authored['objectives']['instances']}
    by_token = {token(row['token']): row for row in objective['objects']}
    require(layer['ordered_tokens'] == [token(row['token']) for row in objective['objects']]
            and all(layer['objects'][key]['object_index'] == row['object_index'] for key, row in by_token.items()),
            'The census layer and the objective catalog disagree')
    if layer['startup'] is not None:
        require(all(v212_census.inactive_at_load(layer['startup'], key) for key in by_token),
                'An objective was not inactive at level load')
    vectors = STRUCTURAL['v212_trigger_vectors'](layer, authored, volumes_raw, by_token, instances, definitions)
    objects = []
    for row in objective['objects']:
        key = token(row['token'])
        definition = definitions[instances[key]['definition_token']]
        require(row['initial_state'] == 0 and 'interaction' not in row, 'Require inactive initial-load objects')
        if definition['class_name'] == STRUCTURAL['STRUCTURAL']:
            require(row.get('native_class') == 'structural' and 'repair' in row,
                    'Add the Structural interactions first (project-retail-acquisition-structural.py)')
        vector = vectors.get(key)
        if definition['class_name'] == SECURE and vector:
            ordered = [vector[index] for index in range(len(vector))]
            row = dict(row, interaction=hold_interaction(definition, instances[key], ordered))
        objects.append(row)
    require(any('interaction' in row for row in objects), 'No hold objective has an interaction trigger')
    bound = {key: value for key, value in source.items() if key != 'initial_load_scope'}
    bound.update(rules_catalog_sha256=rules_sha, game_rules_sha256=game_rules)
    return dict(objective, source=bound, objects=objects)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    source_sets.add_argument(parser)
    for name in ('objectives', 'census-bindings', 'authored-catalog', 'trigger-volumes', 'rules', 'output'):
        parser.add_argument('--' + name, type=Path, required=True)
    parser.add_argument('--check', action='store_true')
    args = parser.parse_args()
    try:
        require(args.source_set == V212, 'this step is for the retail-v2.12 source set only')
        inputs = [args.objectives, args.census_bindings, args.authored_catalog, args.trigger_volumes, args.rules]
        output = args.output.resolve()
        require(not output.is_relative_to(TOOLS.parents[1]) and output not in {path.resolve() for path in inputs},
                'Output must be outside the source checkout and inputs')
        STRUCTURAL['write_projected'](output, project(*(path.read_bytes() for path in inputs)), args.check)
    except (KeyError, TypeError, ValueError, OSError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()

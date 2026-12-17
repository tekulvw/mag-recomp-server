"""The 2.12 vehicle hit-area rule, specified in our own words from the 2.12 engine and data.

Behaviour (2.12 engine 705a6ec6; places are the `w4areas_classifier` witness section of
`native-targets/v212-wave4-areas.json`):

- A hit point is taken into the vehicle's own frame. The vehicle's cached chassis box (the
  operational chassis shape's bounds, widened by the bounds inflation on every axis) gives a
  minimum and maximum per axis.
- The point's outside distance is the largest, over the three axes, of how far it lies beyond the
  nearer face (negative inside). Above the `MaxImpactErrorDistance` of
  `vehicle_collision_info.lua` (the classifier reads the field that name registers) the hit is
  the NonImpact area.
- Otherwise the vehicle kind decides, by two class predicates: a Helo splits front, middle and
  rear at its box's maximum and minimum z scaled by the Helo coefficient, and each band into a
  left (local x above zero) and a right column; a Ground vehicle splits at the Ground coefficient
  into Front, Rear and, between them, Left or Right by the same column test; any other vehicle
  (the hospital emplacement) is one area.
- Area numbers are the authored names of `vehicle_collision_info.lua` (Front 0, FrontRight 1,
  Right 2, RearRight 3, Rear 4, RearLeft 5, Left 6, FrontLeft 7, NonImpact 10); the class
  predicates and the other-vehicle area are witnessed, the band order is the matched function.

The rule replaces the v1.0 single-coefficient, six-area rule (areas 1..6); a 2.12 catalog carries
it as data (`hit_area_rule` and each variant's `hit_areas`).
"""
import math
import re
import struct

RULE_FORMAT = 'mag_v212_vehicle_hit_area_rule'
COLLISION_INFO = '/run/mag/ps3/scripts/vehicle_collision_info.lua'
# Witness section fields and their matcher kinds (`hospital-turrets native_values`).
CLASSIFIER_SECTION = 'w4areas_classifier'
CLASSIFIER_KINDS = {
    'classifier': 'code', 'helo_coefficient': 'tocptr_f32x4', 'ground_coefficient': 'tocptr_f32x4',
    'other_vehicle_area': 'simm', 'non_impact_field': 'simm', 'non_impact_field_registration': 'simm',
    'helo_is_helo': 'virtual_const', 'helo_is_ground': 'virtual_const', 'ground_is_helo': 'virtual_const',
    'ground_is_ground': 'virtual_const', 'emplacement_is_helo': 'virtual_const',
    'emplacement_is_ground': 'virtual_const'}
AREA_NAMES = ('Front', 'FrontRight', 'Right', 'RearRight', 'Rear', 'RearLeft', 'Left', 'FrontLeft', 'NonImpact')
# Bands and columns of each vehicle class, as area names: [left (local x > 0), right].
BANDS = {
    'helo': {'front': ('FrontLeft', 'FrontRight'), 'middle': ('Left', 'Right'), 'rear': ('RearLeft', 'RearRight')},
    'ground': {'front': ('Front', 'Front'), 'middle': ('Left', 'Right'), 'rear': ('Rear', 'Rear')},
}
KINDS = {'helo': 'helo', 'ground': 'ground', 'defensiveemplacement': 'other'}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def f32(value):
    return struct.unpack('>f', struct.pack('>f', value))[0]


def authored_areas(text):
    """The authored hit-area numbers (`--Name = N` header lines) and `MaxImpactErrorDistance`."""
    names = {}
    for line in text.splitlines():
        match = re.fullmatch(r'\s*--\s*([A-Za-z]+)\s*=\s*(\d+)\s*', line)
        if match and match.group(1) in AREA_NAMES:
            require(match.group(1) not in names, f'duplicate authored hit area {match.group(1)}')
            names[match.group(1)] = int(match.group(2))
        if line.strip().startswith('VehicleCollisionData'):
            break
    require(set(names) == set(AREA_NAMES) and len(set(names.values())) == len(names),
            'vehicle_collision_info.lua does not name the 2.12 hit areas')
    distance = re.findall(r'^\s*MaxImpactErrorDistance\s*=\s*"([^"]+)"', text, re.M)
    require(len(distance) == 1, 'expected one authored MaxImpactErrorDistance')
    value = float(distance[0])
    require(math.isfinite(value) and 0 <= value <= 100, 'invalid authored MaxImpactErrorDistance')
    return names, value


def rule(native, collision_info_raw):
    """The 2.12 hit-area rule from the classifier witness section and the authored areas."""
    values = native['values']
    require(set(values) == set(CLASSIFIER_KINDS), 'classifier witness section has different fields')
    require(values['non_impact_field'] == values['non_impact_field_registration'],
            'the classifier does not read the MaxImpactErrorDistance field')
    require((values['helo_is_helo'], values['helo_is_ground'], values['ground_is_helo'], values['ground_is_ground'],
             values['emplacement_is_helo'], values['emplacement_is_ground']) == (1, 0, 0, 1, 0, 0),
            'unexpected 2.12 vehicle class predicates')
    coefficients = {}
    for kind in ('helo', 'ground'):
        vector = values[f'{kind}_coefficient']
        require(len(vector) == 4 and all(math.isfinite(v) for v in vector) and 0 < vector[0] <= 1,
                f'invalid 2.12 {kind} coefficient')
        coefficients[kind] = vector[0]  # the classifier splats lane 0
    names, distance = authored_areas(collision_info_raw.decode('utf-8-sig'))
    require(values['other_vehicle_area'] == names['Front'], 'other vehicles are not the authored Front area')
    classes = {kind: {'coefficient': coefficients[kind],
                      'bands': {band: [names[left], names[right]] for band, (left, right) in BANDS[kind].items()}}
               for kind in BANDS}
    classes['other'] = {'area': values['other_vehicle_area']}
    return {'format': RULE_FORMAT, 'schema_version': 1, 'engine_verified': True,
            'max_impact_error_distance': distance, 'non_impact_area': names['NonImpact'],
            'column': 'local x > 0 selects the left column, otherwise the right',
            'bands': 'front when local z > max_z * coefficient; rear when local z < min_z * coefficient; '
                     'middle otherwise (tested in that order)',
            'outside_distance': 'max over x, y, z of max(min - p, p - max); NonImpact when above '
                                'max_impact_error_distance (tested first)',
            'authored_area_names': names, 'classes': classes}


def axis_bounds(center, half, inflation):
    """Cached (min, max) of one axis: the chassis extent widened by the inflation, as f32."""
    require(math.isfinite(center) and abs(center) <= 1000 and math.isfinite(half) and 0 < half <= 1000,
            'invalid 2.12 cached chassis bounds')
    inflated = f32(half + f32(inflation))
    lo, hi = f32(center - inflated), f32(center + inflated)
    model_center, model_radius = f32(f32(lo + hi) * .5), f32(f32(hi - lo) * .5)
    return f32(model_center - model_radius), f32(model_center + model_radius)


def variant_areas(kind, center_xyz, half_xyz, inflation, hit_rule):
    """A variant's hit areas: its box, z thresholds (Helo and Ground) and band/column areas."""
    cls = KINDS[kind]
    bounds = [axis_bounds(c, h, inflation) for c, h in zip(center_xyz, half_xyz, strict=True)]
    row = {'class': cls, 'bounds_min_xyz': [b[0] for b in bounds], 'bounds_max_xyz': [b[1] for b in bounds],
           'max_impact_error_distance': hit_rule['max_impact_error_distance'],
           'non_impact_area': hit_rule['non_impact_area']}
    if cls == 'other':
        area = hit_rule['classes']['other']['area']
        return dict(row, rear_threshold_z=None, front_threshold_z=None,
                    bands={band: [area, area] for band in ('front', 'middle', 'rear')})
    coefficient = f32(hit_rule['classes'][cls]['coefficient'])
    rear, front = f32(bounds[2][0] * coefficient), f32(bounds[2][1] * coefficient)
    require(rear < front, '2.12 chassis thresholds out of order')
    return dict(row, rear_threshold_z=rear, front_threshold_z=front, bands=hit_rule['classes'][cls]['bands'])


def classify(local, areas):
    """Reference classification of a local-frame point (tests and documentation)."""
    outside = max(max(lo - p, p - hi) for p, lo, hi in zip(local, areas['bounds_min_xyz'], areas['bounds_max_xyz']))
    if outside > areas['max_impact_error_distance']:
        return areas['non_impact_area']
    if areas['front_threshold_z'] is not None and local[2] > areas['front_threshold_z']:
        band = 'front'
    elif areas['rear_threshold_z'] is not None and local[2] < areas['rear_threshold_z']:
        band = 'rear'
    else:
        band = 'middle'
    return areas['bands'][band][0 if local[0] > 0 else 1]

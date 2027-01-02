#!/usr/bin/env python3
"""Project the private 1793 award script and ELF into a deterministic catalog."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import struct

SCRIPT = '6300445245fe1c2552b0099c3a98cc3ba9e473e0fe23466512ce45b122177bf6'
EXPERIENCE = '3eb7cfb93c36cc9dbf508f197c4253a6baf14e83b4f09a572b065e8f8d6b4e97'
ELF = '705a6ec6a25458b2401b869e75e2904597304e2c06d9534a171a1dcd54aca2b3'


def parse(script):
    """Read only the script's named tables, strings and unsigned integers."""
    tokens = iter(re.findall(r'"[^"\n]*"|\w+|\S', re.sub(r'--[^\n]*', '', script)))

    def require(expected):
        if next(tokens, None) != expected:
            raise ValueError(f'expected {expected}')

    def fields():
        result = {}
        while (key := next(tokens, None)) != '}':
            if not key or key in result or not key.isidentifier():
                raise ValueError('invalid or duplicate field')
            require('=')
            value = next(tokens, None)
            if value == '{':
                result[key] = fields()
            elif value and value.isdecimal():
                result[key] = int(value)
            elif value and value.startswith('"') and value.endswith('"'):
                result[key] = value[1:-1]
            else:
                raise ValueError(f'unsupported value for {key}')
            sep = next(tokens, None)
            if sep == '}':
                break
            if sep != ',':
                raise ValueError('expected comma')
        return result

    require('CharacterAwardTable')
    require('=')
    require("{")
    result = fields()
    if next(tokens, None) is not None:
        raise ValueError('unexpected trailing input')
    return result


def extract(script, ids, xp):
    root = parse(script)
    rows = []
    for group, scope in [('Medals', 'career'), ('Ribbons', 'match')]:
        awards = root[group]['Awards']
        for index, (key, entry) in enumerate(awards.items()):
            if key != f'CharacterAward{index}' or index >= 128 or set(entry) != {'CharacterAward'}:
                raise ValueError('unexpected award slot')
            row = entry['CharacterAward']
            if not row:
                continue
            if set(row) != {'Name', 'Desc', 'Stat', 'Value', 'CashAward'}:
                raise ValueError(f'invalid fields for {key}')
            token = row['Stat']
            if token not in ids or type(row['Value']) is not int or row['Value'] <= 0 or type(row['CashAward']) is not int:
                raise ValueError(f'invalid threshold, cash or statistic for {key}')
            mode = next((m.lower() for m in ('Escalation', 'Interdiction')
                         if token.startswith('kCharStat' + m)), 'any')
            rows.append(dict(id=index, name=row['Name'], scope=scope, stat=ids[token], token=token,
                             threshold=row['Value'], mode=mode, cash=row['CashAward'], xp=xp[scope]))
    return rows


def project(script, elf, experience):
    if hashlib.sha256(script).hexdigest() != SCRIPT or hashlib.sha256(elf).hexdigest() != ELF:
        raise ValueError('expected retail 2.12 character_awards.zpr and mage_g.elf')
    if hashlib.sha256(experience).hexdigest() != EXPERIENCE:
        raise ValueError('expected retail 2.12 experience.zpr')
    xp = {}
    for key, scope in [('MedalEarned', 'career'), ('RibbonEarned', 'match')]:
        rate, = re.findall(r'^\s*' + key + r'\s*=\s*(\d+),', experience.decode('ascii'), re.M)
        xp[scope] = int(rate)
    # Indexed enum keys. The first PT_LOAD maps file offset 0 at address 0x10000.
    ids = {}
    for index in range(138):
        offset = struct.unpack_from('>I', elf, 0x15fcd4c + 4 * index)[0] - 0x10000
        token = elf[offset:elf.index(b'\0', offset)].decode('ascii')
        if not token.startswith('kCharStat') or token in ids:
            raise ValueError('invalid stat table')
        ids[token] = index
    rows = extract(script.decode('ascii'), ids, xp)
    if len(rows) != 114 or sum(r['scope'] == 'match' for r in rows) != 48:
        raise ValueError('incomplete award table')
    return dict(protocol=1793, script_sha256=SCRIPT, elf_sha256=ELF, experience_sha256=EXPERIENCE, awards=rows)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ('script', 'elf', 'experience', 'output'):
        parser.add_argument(arg, type=Path)
    args = parser.parse_args()
    data = project(args.script.read_bytes(), args.elf.read_bytes(), args.experience.read_bytes())
    encoded = (json.dumps(data, sort_keys=True, indent=2) + '\n').encode()
    with args.output.open('xb') as out:
        out.write(encoded)
    print(hashlib.sha256(encoded).hexdigest(), len(data['awards']), 'awards')


if __name__ == '__main__':
    main()

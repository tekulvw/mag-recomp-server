#!/usr/bin/env python3
"""Match functions and their data references between two big-endian PPC64 retail engines.

Static file comparison only: nothing is executed, disassembled to text or written back.
The tool finds the 2.12 function that corresponds to a v1.0 function by relocation-masked
instruction anchoring, scores the candidates by aligned similarity, and maps selected v1.0
instruction or data references through that alignment. Its output names only addresses,
sizes, hashes, scores and the scalar values read at the mapped places.

Library use: `Image(raw)`, `Matcher(v1, v212)`, `Matcher.run(targets)`.
CLI use: `native_matcher.py --targets T [--targets T2 ...] --old-elf A --new-elf B --output OUT`.
Target files may carry `sections` ({section: {field: target name}}); the map keeps them for
`project-retail-native-witnesses.py`. `v212_references` name places a restructured 2.12 function
added (no v1.0 instruction to align): a semantic role inside an established 2.12 scope, or a
virtual slot of a class the 2.12 run-time type names identify (see `Matcher.v212_reference`).
"""

import argparse
import bisect
from array import array
import difflib
import hashlib
import json
from pathlib import Path
import struct
import sys

ELF_HEADER = struct.Struct('>16sHHIQQQIHHHHHH')
PROGRAM_HEADER = struct.Struct('>IIQQQQQQ')
SECTION_HEADER = struct.Struct('>IIQQQQIIQQ')
ELF_LIMIT = 64 * 1024**2
TOC_RESTORE = 0xe8410028  # ld r2,40(r1) after a call; becomes a nop when the callee shares the TOC
NOP = 0x60000000
# D-form loads and stores (and addi/addis) whose base register can be r2 (the TOC pointer).
D_FORM = {14, 15, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50,
          51, 52, 53, 54, 55, 58, 62}
LOADS = {'f32': {48}, 'f64': {50}, 'u32': {32}, 'u16': {40}, 's16': {42}, 'u8': {34}, 'u64': {58}}
CONFIDENCE = ('exact', 'high', 'medium', 'low', 'none')
# Kinds whose value sits behind the TOC cell: a C string or a table of big-endian words.
POINTER_KINDS = ('tocptr_cstring', 'tocptr2_cstring', 'tocptr_u32x2', 'tocptr_u32x4', 'tocptr_u32x8')
STRING_LIMIT = 256


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def signed16(value):
    return value - 0x10000 if value & 0x8000 else value


def hexa(value):
    return f'{value:08x}'


def branch_target(word, site):
    displacement = word & 0x3fffffc
    if displacement & 0x2000000:
        displacement -= 0x4000000
    return site + displacement


def mask_relocations(word):
    """Remove the fields a relink or a moved TOC changes; keep everything else."""
    if word == TOC_RESTORE:
        return NOP
    op = word >> 26
    if op == 18:                               # b / bl: target moves
        return word & 0xfc000003
    if op == 16:                               # bc: displacement moves
        return word & 0xffff0003
    if op in D_FORM and (word >> 16) & 31 == 2:  # r2-relative displacement
        return word & 0xffff0000 if op != 58 else word & 0xffff0003
    if op == 15 and (word >> 16) & 31 == 0:      # lis: absolute high half
        return word & 0xffff0000
    return word


def mask_registers(word):
    """Additionally remove register numbers (register allocation changes between builds)."""
    word = mask_relocations(word)
    op = word >> 26
    if op in (4, 19, 30, 31, 59, 63):
        return word & ~((31 << 21) | (31 << 16) | (31 << 11))
    if op in D_FORM or op in (7, 8, 10, 11, 12, 13, 24, 25, 26, 27, 28, 29):
        return word & ~((31 << 21) | (31 << 16))
    if op in (20, 21, 23):
        return word & ~((31 << 21) | (31 << 16) | (31 << 11))
    return word


def mask_offsets(word):
    """Additionally remove D-form displacements and immediates (structure layouts move)."""
    word = mask_registers(word)
    op = word >> 26
    if op in D_FORM or op in (7, 8, 10, 11, 12, 13, 24, 25, 26, 27, 28, 29):
        return word & 0xffff0000 if op not in (58, 62) else word & 0xffff0003
    return word


class Image:
    """A hash-identified big-endian ELF64 PPC image with its function descriptor table."""

    def __init__(self, raw):
        require(len(raw) <= ELF_LIMIT, 'ELF exceeds input bound')
        require(len(raw) >= ELF_HEADER.size, 'Truncated ELF header')
        header = ELF_HEADER.unpack_from(raw)
        require(header[0].startswith(b'\x7fELF\x02\x02') and header[2] == 21,
                'Expected a big-endian ELF64 PPC64 image')
        self.raw = raw
        self.sha256 = sha(raw)
        self.entry = header[4]
        phoff, shoff, phsize, phnum, shsize, shnum = header[5], header[6], header[9], header[10], header[11], header[12]
        require(phsize == PROGRAM_HEADER.size and 0 < phnum and phoff + phnum * phsize <= len(raw),
                'Invalid program header table')
        self.segments = []
        for index in range(phnum):
            kind, flags, offset, address, _, size, memory, _ = PROGRAM_HEADER.unpack_from(raw, phoff + index * phsize)
            if kind == 1 and size:
                require(size <= memory and offset + size <= len(raw), 'Invalid load segment')
                self.segments.append((offset, address, size, flags))
        self.text = [(o, a, s) for o, a, s, f in self.segments if f & 1]
        require(self.text, 'No executable load segment')
        sections = []
        if shnum:
            require(shsize == SECTION_HEADER.size and shoff + shnum * shsize <= len(raw), 'Invalid section table')
            sections = [SECTION_HEADER.unpack_from(raw, shoff + index * shsize) for index in range(shnum)]
        self.descriptors = self._descriptors(sections)
        self._words = None
        # Function starts: descriptor entries, direct call targets and prologues after a
        # terminator. A function without a descriptor inherits the TOC of the nearest
        # described function before it.
        targets = self._call_targets()
        # Destinations reached only through TOC-switching call stubs are function starts too.
        targets |= {self.resolve(target) for target in targets}
        self.starts = sorted(set(self.descriptors) | targets)
        self.call_sites.sort()
        self._described = sorted(self.descriptors)
        self._callers = None

    def _descriptors(self, sections):
        """Function descriptors (entry, TOC) from the section that holds the entry descriptor."""
        holder = [row for row in sections if row[3] and row[3] <= self.entry < row[3] + row[5]]
        require(len(holder) == 1, 'Expected one section holding the entry descriptor')
        _, _, _, address, offset, size, *_ = holder[0]
        require(size % 8 == 0 and offset + size <= len(self.raw), 'Invalid descriptor section')
        result = {}
        for position in range(0, size, 8):
            function, toc = struct.unpack_from('>II', self.raw, offset + position)
            if function and self.is_text(function) and function % 4 == 0 and self.is_data(toc):
                if function in result:
                    require(result[function] == toc, f'Conflicting descriptor TOCs at {hexa(function)}')
                result[function] = toc
        require(result, 'No function descriptors')
        return result

    @staticmethod
    def _terminator(word):
        # blr, bctr, an unconditional branch, alignment padding
        return word in (0x4e800020, 0x4e800420, 0, NOP) or word & 0xfc000003 == 0x48000000

    def _call_targets(self):
        """Direct call targets plus prologues that follow a terminating instruction."""
        targets = set()
        self.call_sites = []
        for address, values in self.text_words():
            previous = 0
            for index, word in enumerate(values):
                if self._terminator(previous) and (word & 0xffff0003 == 0xf8210001 or word == 0x7c0802a6):
                    targets.add(address + 4 * index)
                previous = word
                if word & 0xfc000003 == 0x48000001:
                    site = address + 4 * index
                    target = branch_target(word, site)
                    if self.is_text(target):
                        targets.add(target)
                        self.call_sites.append((site, target))
        return targets

    def resolve(self, target):
        """Follow a TOC-switching call stub (save r2, adjust r2, branch) to its destination."""
        for _ in range(2):
            try:
                words = self.words(target, target + 16)
            except ValueError:
                return target
            if words[0] == 0xf8410028 and words[1] >> 16 == 0x3c42 and words[2] >> 16 == 0x3842 \
                    and words[3] & 0xfc000003 == 0x48000000:
                target = branch_target(words[3], target + 12)
            else:
                return target
        return target

    def callees(self, start, end):
        """Resolved direct call targets inside [start, end), in order."""
        low = bisect.bisect_left(self.call_sites, (start, 0))
        high = bisect.bisect_left(self.call_sites, (end, 0))
        return [self.resolve(target) for _, target in self.call_sites[low:high]]

    def callers(self, target):
        """Function starts that directly call `target` (through stubs)."""
        if self._callers is None:
            self._callers = {}
            for site, raw_target in self.call_sites:
                self._callers.setdefault(self.resolve(raw_target), set()).add(self.function(site)[0])
        return self._callers.get(target, set())

    def literals(self, start, end):
        """Float constants loaded TOC-relative inside [start, end)."""
        values = []
        for index, word in enumerate(self.words(start, end)):
            op = word >> 26
            if op in (48, 50) and (word >> 16) & 31 == 2:
                target = self.toc_reference(start + 4 * index)
                try:
                    values.append(self.scalar(target, 'f32' if op == 48 else 'f64'))
                except ValueError:
                    pass
        return values

    def is_text(self, address):
        return any(a <= address < a + s for _, a, s in self.text)

    def is_data(self, address):
        return any(a <= address < a + s for _, a, s, f in self.segments if not f & 1)

    def read(self, address, size):
        matches = [o + address - a for o, a, s, _ in self.segments if a <= address and address + size <= a + s]
        require(len(matches) == 1, f'Expected one file-backed range at {hexa(address)}')
        return self.raw[matches[0]:matches[0] + size]

    def word(self, address):
        return struct.unpack('>I', self.read(address, 4))[0]

    def scalar(self, address, kind):
        fmt = {'f32': '>f', 'f64': '>d', 'u32': '>I', 'u16': '>H', 's16': '>h', 'u8': '>B', 'u64': '>Q'}[kind]
        return struct.unpack(fmt, self.read(address, struct.calcsize(fmt)))[0]

    def function(self, address):
        """(start, end) of the described function holding `address` (end = next descriptor)."""
        index = bisect.bisect_right(self.starts, address) - 1
        require(index >= 0, f'No function descriptor at or before {hexa(address)}')
        start = self.starts[index]
        segment_end = [a + s for _, a, s in self.text if a <= start < a + s][0]
        end = min(self.starts[index + 1] if index + 1 < len(self.starts) else segment_end, segment_end)
        # Trailing zero padding is not part of the function.
        used = len(self.read(start, end - start).rstrip(b'\0'))
        return start, max(start + 4, start + (used + 3) // 4 * 4)

    def toc(self, address):
        index = bisect.bisect_right(self._described, address) - 1
        require(index >= 0, f'No described function at or before {hexa(address)}')
        return self.descriptors[self._described[index]]

    def words(self, start, end):
        return list(struct.unpack(f'>{(end - start) // 4}I', self.read(start, end - start)))

    def text_words(self):
        """All executable words as (segment address, array) pairs, decoded once."""
        if self._words is None:
            self._words = []
            for offset, address, size in self.text:
                values = array('I', self.raw[offset:offset + size - size % 4])
                if sys.byteorder == 'little':
                    values.byteswap()
                self._words.append((address, values))
        return self._words

    def toc_reference(self, address):
        """Effective address of an r2-relative D/DS-form access at `address`, else None."""
        word = self.word(address)
        op = word >> 26
        if op not in D_FORM or (word >> 16) & 31 != 2:
            return None
        displacement = word & 0xffff
        if op in (58, 62):
            displacement &= 0xfffc
        return (self.toc(address) + signed16(displacement)) & 0xffffffff


class Masked:
    """A masked copy of every executable word, searchable for anchor windows."""

    def __init__(self, image, mask):
        self.image = image
        self.mask = mask
        self.parts = []
        for address, values in image.text_words():
            masked = array('I', (mask(w) for w in values))
            self.parts.append((address, masked.tobytes()))

    def find(self, pattern_words, limit):
        pattern = array('I', pattern_words).tobytes()
        hits = []
        for address, blob in self.parts:
            cursor = blob.find(pattern)
            while cursor >= 0:
                if cursor % 4 == 0:
                    hits.append(address + cursor)
                    if len(hits) > limit:
                        return hits
                cursor = blob.find(pattern, cursor + 1)
        return hits


def ratio(left, right):
    if not left and not right:
        return 1.0
    blocks = difflib.SequenceMatcher(a=left, b=right, autojunk=False).get_matching_blocks()
    return 2.0 * sum(block.size for block in blocks) / (len(left) + len(right))


class Matcher:
    """Find v1 functions and references in the newer image."""

    WINDOW = 6

    def __init__(self, old, new):
        self.old, self.new = old, new
        self._masked = {}
        self._semantic = {}
        self.functions = {}
        self.resolved = {}

    def masked(self, mask):
        if mask not in self._masked:
            self._masked[mask] = Masked(self.new, mask)
        return self._masked[mask]

    def candidates(self, start, end, mask, limit=24):
        words = [mask(w) for w in self.old.words(start, end)]
        votes = {}
        if len(words) < self.WINDOW:
            windows = [0] if words else []
            size = len(words)
        else:
            size = self.WINDOW
            step = max(1, (len(words) - size) // 48)
            windows = range(0, len(words) - size + 1, step)
        searcher = self.masked(mask)
        for index in windows:
            window = words[index:index + size]
            if len(set(window)) < 3 and len(words) >= self.WINDOW:
                continue
            hits = searcher.find(window, limit)
            if not hits or len(hits) > limit:
                continue
            for hit in hits:
                function = self.new.function(hit)[0]
                votes[function] = votes.get(function, 0) + 1.0 / len(hits)
        return sorted(votes.items(), key=lambda row: -row[1])[:8]

    def score(self, old_bounds, new_bounds):
        left = self.old.words(*old_bounds)
        right = self.new.words(*new_bounds)
        return {'relocation': ratio([mask_relocations(w) for w in left], [mask_relocations(w) for w in right]),
                'register': ratio([mask_registers(w) for w in left], [mask_registers(w) for w in right]),
                'layout': ratio([mask_offsets(w) for w in left], [mask_offsets(w) for w in right])}

    COMMON_CALLEE = 40  # callees with more callers than this carry little identity

    def mapped_callees(self, old_bounds, depth):
        """v1 callees of a function that match exactly or with high confidence."""
        mapped = {}
        for callee in dict.fromkeys(self.old.callees(*old_bounds)):
            if len(self.old.callers(callee)) > self.COMMON_CALLEE or self.old.function(callee) == old_bounds:
                continue
            record = self.match_function(callee, depth=depth - 1)
            if record.get('confidence') in ('exact', 'high'):
                mapped[callee] = int(record['v212']['start'], 16)
        return mapped

    NEIGHBOURS = 4

    def neighbourhood(self, old_bounds, depth):
        """2.12 interval implied by the nearest confidently matched v1 neighbours (link order)."""
        if depth <= 0:
            return None, None
        index = self.old.starts.index(old_bounds[0])
        low = high = None
        for step in range(1, self.NEIGHBOURS + 1):
            if low is None and index - step >= 0:
                record = self.match_function(self.old.starts[index - step], depth=0)
                if record.get('confidence') in ('exact', 'high'):
                    low = int(record['v212']['start'], 16)
            if high is None and index + step < len(self.old.starts):
                record = self.match_function(self.old.starts[index + step], depth=0)
                if record.get('confidence') in ('exact', 'high'):
                    high = int(record['v212']['start'], 16)
        if low is not None and high is not None and low >= high:
            return None, None
        return low, high

    @staticmethod
    def multiset_agreement(left, right):
        if not left or not right:
            return None
        counts = {}
        for value in left:
            counts[value] = counts.get(value, 0) + 1
        common = 0
        for value in right:
            if counts.get(value, 0):
                counts[value] -= 1
                common += 1
        return 2.0 * common / (len(left) + len(right))

    def match_function(self, address, hint=None, depth=1):
        """Return the best match record for the v1 function holding `address`.

        Candidates come from relocation-, register- and layout-masked anchor windows and,
        with depth > 0, from callers of the function's confidently matched callees. Each
        candidate is scored by register-masked aligned similarity, callee agreement and
        float-literal agreement; confidence depends on the composite and its margin.
        """
        old_bounds = self.old.function(address)
        key = (old_bounds, depth, hint)
        if key in self.functions:
            return self.functions[key]
        self.functions[key] = {'v1': self.bounds_record(self.old, old_bounds), 'confidence': 'none',
                               'method': 'in_progress'}
        pool = {}
        for mask in (mask_relocations, mask_registers, mask_offsets):
            for function, votes in self.candidates(*old_bounds, mask):
                pool[function] = max(pool.get(function, 0), votes)
            if pool and mask is mask_relocations and max(pool.values()) >= 1:
                break
        mapped = self.mapped_callees(old_bounds, depth) if depth > 0 else {}
        graph = {}
        for target in mapped.values():
            for caller in self.new.callers(target):
                graph[caller] = graph.get(caller, 0) + 1
        for caller, count in sorted(graph.items(), key=lambda row: -row[1])[:16]:
            if count >= max(1, len(mapped) // 2):
                pool.setdefault(caller, 0)
        if hint is not None:
            pool.setdefault(self.new.function(hint)[0], 0)
        old_literals = self.old.literals(*old_bounds)
        low, high = self.neighbourhood(old_bounds, depth)
        scored = []
        for function in pool:
            bounds = self.new.function(function)
            scores = self.score(old_bounds, bounds)
            if mapped:
                called = set(self.new.callees(*bounds))
                scores['callee_agreement'] = sum(1 for t in mapped.values() if t in called) / len(mapped)
            literal = self.multiset_agreement(old_literals, self.new.literals(*bounds))
            if literal is not None and len(old_literals) >= 2:
                scores['literal_agreement'] = literal
            if low is not None or high is not None:
                scores['neighbourhood'] = float((low is None or low < function)
                                                and (high is None or function < high))
            # Code evidence decides; link order (neighbourhood) only breaks near-ties and can
            # support a borderline match, because a wrong neighbour match would mislead it.
            weights = {'register': 0.5, 'callee_agreement': 0.3 if len(mapped) >= 2 else 0.0,
                       'literal_agreement': 0.2}
            total = sum(weights[k] for k in weights if k in scores and weights[k])
            scores['composite'] = sum(scores[k] * weights[k] for k in weights if k in scores and weights[k]) / total
            rank = scores['composite'] + 0.02 * scores.get('neighbourhood', 0.0)
            scored.append((scores['composite'], scores['register'], function, bounds, scores, rank))
        scored.sort(key=lambda row: (-row[5], -row[1], row[2]))
        record = {'v1': self.bounds_record(self.old, old_bounds), 'candidates': len(scored),
                  'mapped_callees': len(mapped)}
        if not scored:
            record.update(confidence='none', method='no_anchor')
            self.functions[key] = record
            return record
        best = scored[0]
        second = scored[1][0] if len(scored) > 1 else 0.0
        old_words, new_words = self.old.words(*old_bounds), self.new.words(*best[3])
        identical = old_words == new_words
        masked_equal = [mask_relocations(w) for w in old_words] == [mask_relocations(w) for w in new_words]
        margin = best[0] - second
        if identical or masked_equal:
            confidence = 'exact'
        elif (best[0] >= 0.85 and margin >= 0.15) or (best[1] >= 0.9 and margin >= 0.2):
            confidence = 'high'
        elif best[0] >= 0.6 and margin >= 0.1:
            confidence = 'medium'
        elif best[0] >= 0.5 and margin >= 0.1 and best[4].get('neighbourhood') == 1.0:
            confidence = 'medium'  # borderline code evidence inside the link-order interval
        else:
            confidence = 'low'
        record.update({'v212': self.bounds_record(self.new, best[3]),
                       'method': 'call_graph' if best[2] in graph and best[2] not in
                       {row[0] for row in self.candidates(*old_bounds, mask_offsets)} else 'masked_anchor',
                       'scores': {k: round(v, 4) for k, v in best[4].items()},
                       'second_best_composite': round(second, 4), 'margin': round(margin, 4),
                       'identical_bytes': identical, 'relocation_masked_equal': masked_equal,
                       'confidence': confidence})
        self.functions[key] = record
        return record

    @staticmethod
    def bounds_record(image, bounds):
        start, end = bounds
        return {'start': hexa(start), 'end_exclusive': hexa(end), 'bytes': end - start, 'toc': hexa(image.toc(start)),
                'masked_sha256': sha(b''.join(struct.pack('>I', mask_relocations(w)) for w in image.words(start, end)))}

    def align(self, old_bounds, new_bounds):
        """Map v1 instruction addresses to 2.12 ones over register-masked equal runs."""
        left = [mask_registers(w) for w in self.old.words(*old_bounds)]
        right = [mask_registers(w) for w in self.new.words(*new_bounds)]
        mapping = {}
        matcher = difflib.SequenceMatcher(a=left, b=right, autojunk=False)
        for tag, i1, i2, j1, j2 in matcher.get_opcodes():
            if tag == 'equal':
                kind = 'equal'
            elif tag == 'replace' and i2 - i1 == j2 - j1:
                kind = 'replaced'
            else:
                continue
            for offset in range(i2 - i1):
                mapping[old_bounds[0] + 4 * (i1 + offset)] = (new_bounds[0] + 4 * (j1 + offset), kind)
        return mapping

    # -- value-aware block search -------------------------------------------------------

    def semantic(self, image, layout):
        if (image, layout) not in self._semantic:
            parts = []
            for address, values in image.text_words():
                parts.append((address, array('I', semantic_tokens(image, address, values, layout)).tobytes()))
            self._semantic[(image, layout)] = parts
        return self._semantic[(image, layout)]

    def find_block(self, start, end):
        """Search with register masking, then with layout masking; keep the more confident."""
        first = self._find_block(start, end, False)
        if first[0]['confidence'] in ('high', 'medium'):
            return first
        second = self._find_block(start, end, True)
        if CONFIDENCE.index(second[0]['confidence']) < CONFIDENCE.index(first[0]['confidence']):
            second[0]['layout_masked'] = True
            return second
        return first

    def _find_block(self, start, end, layout):
        """Best 2.12 location of the v1 block [start, end) under value-aware register masking.

        Returns (record, mapping) where mapping sends v1 addresses inside the block to 2.12
        addresses over matching runs.
        """
        query = semantic_tokens(self.old, start, self.old.words(start, end), layout)
        length = len(query)
        require(length >= 3, 'Block too short to search')
        votes = {}
        parts = self.semantic(self.new, layout)
        for index in range(length - 2):
            pattern = array('I', query[index:index + 3]).tobytes()
            hits = []
            for address, blob in parts:
                cursor = blob.find(pattern)
                while cursor >= 0 and len(hits) <= 64:
                    if cursor % 4 == 0:
                        hits.append(address + cursor)
                    cursor = blob.find(pattern, cursor + 1)
            if 0 < len(hits) <= 64:
                for hit in hits:
                    estimate = hit - 4 * index
                    votes[estimate] = votes.get(estimate, 0) + 1
        clusters = []
        for estimate, count in sorted(votes.items(), key=lambda row: -row[1])[:12]:
            if any(abs(estimate - other) < 4 * length for other, _, _ in clusters):
                continue
            low, high = estimate - 4 * (length // 2), estimate + 4 * (length + length // 2)
            try:
                region = semantic_tokens(self.new, low, self.new.words(low, high), layout)
            except ValueError:
                continue
            matcher = difflib.SequenceMatcher(a=query, b=region, autojunk=False)
            blocks = matcher.get_matching_blocks()
            coverage = sum(block.size for block in blocks) / length
            mapping = {}
            for block in blocks:
                for offset in range(block.size):
                    mapping[start + 4 * (block.a + offset)] = low + 4 * (block.b + offset)
            clusters.append((estimate, coverage, mapping))
        clusters.sort(key=lambda row: -row[1])
        if not clusters:
            return {'v1_block': [hexa(start), hexa(end)], 'confidence': 'none'}, {}
        best = clusters[0]
        second = clusters[1][1] if len(clusters) > 1 else 0.0
        mapped = sorted(best[2].values())
        margin = best[1] - second
        confidence = ('high' if best[1] >= 0.9 and margin >= 0.25 else
                      'medium' if best[1] >= 0.7 and margin >= 0.15 else 'low')
        record = {'v1_block': [hexa(start), hexa(end)], 'v212_block': [hexa(mapped[0]), hexa(mapped[-1] + 4)],
                  'v212_function': hexa(self.new.function(mapped[0])[0]),
                  'coverage': round(best[1], 4), 'second_best_coverage': round(second, 4),
                  'margin': round(margin, 4), 'confidence': confidence}
        # Equally good clusters (twin code, such as sibling constructors) are kept so a
        # caller can accept them when they all resolve the reference to the same place.
        record['_ties'] = [mapping for _, coverage, mapping in clusters[1:] if coverage >= best[1] - 1e-9]
        return record, best[2]

    # -- references ----------------------------------------------------------------------

    def role_holds(self, image, address, role):
        """Check a reference's semantic role in `image` (see `guard`)."""
        return guard(image, address, role)

    def role_search(self, bounds, old_address, role):
        """Unique 2.12 instruction in `bounds` with the v1 instruction's shape and role.

        A role with `"search": "image"` (identity roles only: `loads_string`, `follows_string`,
        `near_string`)
        is searched over the whole 2.12 text when `bounds` is unknown or holds no match, so a string identity
        can place code whose function the code similarity cannot single out.
        """
        shape = mask_offsets(self.old.word(old_address))
        found = [] if bounds is None else [
            address for address in range(bounds[0], bounds[1], 4)
            if mask_offsets(self.new.word(address)) == shape and guard(self.new, address, role)]
        if not found and role.get('search') == 'image':
            require('loads_string' in role or 'follows_string' in role or 'near_string' in role,
                    'Only string identity roles may search the whole image')
            for start, values in self.new.text_words():
                for index, word in enumerate(values):
                    if mask_offsets(word) == shape and guard(self.new, start + 4 * index, role):
                        found.append(start + 4 * index)
        return found

    def reference(self, spec):
        """Map one v1 instruction reference and read its value in both images.

        Order: the function alignment; else a value-aware search for the surrounding block.
        A `role` guard must hold at the mapped instruction; if it does not, the matched
        function is searched for the unique instruction of the same shape whose role holds.
        """
        address = int(spec['v1_instruction'], 16)
        kind, role = spec['kind'], spec.get('role')
        result = {'name': spec['name'], 'kind': kind, 'v1_instruction': hexa(address)}
        old_value, old_target = self.value(self.old, address, kind, spec)
        result['v1_value'] = old_value
        if old_target is not None:
            result['v1_address'] = hexa(old_target)
        if role is not None:
            require(guard(self.old, address, role), f"Role does not hold in v1 for {spec['name']}")
        record = self.match_function(address)
        result['function'] = {'v1': record['v1']['start'], 'v212': record.get('v212', {}).get('start'),
                              'confidence': record['confidence']}
        mapped, how, bounds = None, None, None
        if record.get('v212') and CONFIDENCE.index(record['confidence']) <= CONFIDENCE.index('medium'):
            bounds = (int(record['v212']['start'], 16), int(record['v212']['end_exclusive'], 16))
            old_bounds = (int(record['v1']['start'], 16), int(record['v1']['end_exclusive'], 16))
            aligned = self.align(old_bounds, bounds).get(address)
            if aligned:
                mapped, how = aligned[0], 'function_' + aligned[1]
        if mapped is None and spec.get('scope') in self.resolved and self.resolved[spec['scope']].get('mapped'):
            # Align the block inside the 2.12 function already established by another reference
            # (or its link-order neighbour, with scope_offset).
            scope = self.new.function(int(self.resolved[spec['scope']]['v212_instruction'], 16))
            step = int(spec.get('scope_offset', 0))
            if step:
                scope = self.new.function(self.new.starts[self.new.starts.index(scope[0]) + step])
            bounds = scope
            start, end = (int(spec['block'][0], 16), int(spec['block'][1], 16)) if spec.get('block') else \
                (address - 32, address + 36)
            query = semantic_tokens(self.old, start, self.old.words(start, end), True)
            region = semantic_tokens(self.new, scope[0], self.new.words(*scope), True)
            blocks = difflib.SequenceMatcher(a=query, b=region, autojunk=False).get_matching_blocks()
            coverage = sum(block.size for block in blocks) / len(query)
            result['scoped_block'] = {'scope': spec['scope'], 'v212_function': hexa(scope[0]),
                                      'coverage': round(coverage, 4)}
            index = (address - start) // 4
            for block in blocks:
                if block.a <= index < block.a + block.size and coverage >= 0.8:
                    mapped, how, bounds = scope[0] + 4 * (block.b + index - block.a), 'scoped_block', scope
        if mapped is None:
            old_function = self.old.function(address)
            radius = int(spec.get('block_radius', 8))
            start = int(spec['block'][0], 16) if spec.get('block') else max(old_function[0], address - 4 * radius)
            end = int(spec['block'][1], 16) if spec.get('block') else min(old_function[1], address + 4 * radius + 4)
            block, mapping = self.find_block(start, end)
            ties = block.pop('_ties', [])
            result['block'] = block
            if address in mapping and CONFIDENCE.index(block['confidence']) <= CONFIDENCE.index('medium'):
                mapped, how = mapping[address], 'block'
                bounds = self.new.function(mapped)
            elif address in mapping and ties and block['coverage'] >= 0.7 and kind.startswith('toc_') \
                    and all(address in tie for tie in ties):
                places = {self.new.toc_reference(tie[address]) for tie in ties} | \
                    {self.new.toc_reference(mapping[address])}
                block['tied_clusters'] = len(ties) + 1
                if len(places) == 1 and None not in places:
                    mapped, how = mapping[address], 'block_twins_agree'
                    bounds = self.new.function(mapped)
        if role is not None and (mapped is None or not guard(self.new, mapped, role)) and (
                bounds is not None or role.get('search') == 'image'):
            found = self.role_search(bounds, address, role)
            result['role_candidates'] = [hexa(x) for x in found]
            if role.get('select') == 'last' and found:
                # The effective value is the final store; v1 must agree that the reference is last.
                old_function = self.old.function(address)
                shape = mask_offsets(self.old.word(address))
                old_found = [a for a in range(*old_function, 4)
                             if mask_offsets(self.old.word(a)) == shape and guard(self.old, a, role)]
                require(old_found and old_found[-1] == address,
                        f"v1 reference is not the last role match for {spec['name']}")
                mapped, how = found[-1], 'role_last'
            else:
                mapped, how = (found[0], 'role') if len(found) == 1 else (None, None)
        if mapped is None:
            result.update(mapped=False, reason='no_confident_counterpart')
            return result
        new_value, new_target = self.value(self.new, mapped, kind, spec)
        function_confidence = record['confidence'] if record['confidence'] in ('exact', 'high') else 'medium'
        confidence = {
            'function_equal': function_confidence,
            'function_replaced': 'medium',
            'block': result.get('block', {}).get('confidence'),
            'block_twins_agree': 'medium',
            'scoped_block': 'high' if result.get('scoped_block', {}).get('coverage', 0) >= 0.95 else 'medium',
            'role': 'high', 'role_last': 'high',
        }[how]
        if role is not None:
            result['role'] = role
        result.update({'mapped': True, 'method': how, 'confidence': confidence, 'role_checked': role is not None,
                       'same_shape': mask_offsets(self.old.word(address)) == mask_offsets(self.new.word(mapped)),
                       'v212_instruction': hexa(mapped), 'v212_value': new_value,
                       'changed': new_value != old_value})
        if new_target is not None:
            result['v212_address'] = hexa(new_target)
        self.resolved[spec['name']] = result
        return result

    @staticmethod
    def value(image, address, kind, spec):
        word = image.word(address)
        if kind == 'simm':
            return signed16(word & 0xffff), None
        if kind == 'uimm':
            return word & 0xffff, None
        if kind.startswith('toc_'):
            scalar = kind[4:]
            require((word >> 26) in LOADS[scalar], f'Instruction at {hexa(address)} is not a {scalar} load')
            target = image.toc_reference(address)
            require(target is not None, f'Instruction at {hexa(address)} is not TOC-relative')
            value = image.scalar(target, scalar)
            return (value if scalar not in ('f32', 'f64') else float(value)), target
        if kind == 'f32_const':
            # A float constant behind the TOC, read either straight from a TOC cell or through a
            # pointer a TOC cell holds (a later compile may switch one form for the other). The
            # pointer load must be among the eight instructions just before, with no branch and no
            # other instruction naming the base register in between.
            require(word >> 26 == 48, f'Instruction at {hexa(address)} is not a f32 load')
            base, displacement = (word >> 16) & 31, signed16(word & 0xffff)
            if base == 2:
                target = image.toc_reference(address)
                require(target is not None, f'Instruction at {hexa(address)} is not TOC-relative')
                return float(image.scalar(target, 'f32')), target
            require(base != 0, f'Instruction at {hexa(address)} has no base register')
            for back in range(1, 9):
                site = address - 4 * back
                prior = image.word(site)
                require(prior >> 26 not in (16, 18, 19), f'Branch before the f32 load at {hexa(address)}')
                if (prior >> 21) & 31 != base and (prior >> 16) & 31 != base:
                    continue
                require(prior >> 26 == 32 and (prior >> 21) & 31 == base and (prior >> 16) & 31 == 2,
                        f'Base of the f32 load at {hexa(address)} is not a TOC pointer')
                cell = image.toc_reference(site)
                require(cell is not None, f'Instruction at {hexa(site)} is not TOC-relative')
                target = image.scalar(cell, 'u32') + displacement
                return float(image.scalar(target, 'f32')), target
            raise ValueError(f'No TOC pointer load before the f32 load at {hexa(address)}')
        if kind == 'tocptr_f32x4':
            # The TOC cell holds a pointer to four floats (a vector constant).
            require(word >> 26 == 32, f'Instruction at {hexa(address)} is not a word load')
            cell = image.toc_reference(address)
            require(cell is not None, f'Instruction at {hexa(address)} is not TOC-relative')
            pointer = image.scalar(cell, 'u32')
            return [float(v) for v in struct.unpack('>4f', image.read(pointer, 16))], pointer
        if kind in POINTER_KINDS:
            # The TOC cell holds a pointer (or, for the `2` kinds, a pointer to a pointer) to the value.
            require(word >> 26 == 32, f'Instruction at {hexa(address)} is not a word load')
            cell = image.toc_reference(address)
            require(cell is not None, f'Instruction at {hexa(address)} is not TOC-relative')
            return data_value(image, cell, kind), cell
        raise ValueError('Unknown reference kind ' + kind)

    def data_references(self, data_address, scope=None):
        """Every v1 TOC-relative load of `data_address` (optionally within listed functions)."""
        hits = []
        ranges = [self.old.function(int(a, 16)) for a in scope] if scope else \
            [(a, a + 4 * len(v)) for a, v in self.old.text_words()]
        for start, end in ranges:
            for index, word in enumerate(self.old.words(start, end)):
                op = word >> 26
                if op in D_FORM and (word >> 16) & 31 == 2 and op not in (14, 15):
                    address = start + 4 * index
                    if self.old.toc_reference(address) == data_address:
                        hits.append(address)
        return hits

    # -- 2.12-side places ----------------------------------------------------------------

    def v212_reference(self, spec, functions):
        """Read one place a restructured 2.12 function added, with no v1.0 instruction to align.

        Two forms. A role form names a 2.12 scope (`v212_scope`: a function target of the same
        run, mapped at medium or better, or {"loads_string": S, "indirection": I}: the 2.12
        function holding the image's one load of S) and a `v212_role` (see `v212_role_holds`)
        that exactly one instruction of the scope satisfies; its confidence is the scope's, capped
        at high. A `virtual_const` form names a class by its run-time type name (`rtti_class`) and
        a vtable `displacement`, and reads the constant the slot function returns (exact when the
        name has one typeinfo and one primary vtable). v1.0 values are recorded where v1.0 has
        the same class; nothing is read from v1.0 for the role form.
        """
        kind = spec['kind']
        result = {'name': spec['name'], 'kind': kind, 'v212_only': True}
        if kind == 'virtual_const':
            result.update(rtti_class=spec['rtti_class'], displacement=int(spec['displacement']))
            try:
                result['v1_value'] = virtual_const(self.old, spec['rtti_class'], int(spec['displacement']))[0]
            except ValueError:
                result['v1_value'] = None
            try:
                value, vtable, slot = virtual_const(self.new, spec['rtti_class'], int(spec['displacement']))
            except ValueError as error:
                result.update(mapped=False, reason=str(error))
                return result
            result.update(mapped=True, method='rtti_vtable', confidence='exact', v212_value=value,
                          v212_vtable=hexa(vtable), v212_slot_function=hexa(slot), changed=value != result['v1_value'])
            return result
        scope_spec, role = spec['v212_scope'], spec['v212_role']
        result.update(v1_value=None, v212_scope=scope_spec, v212_role=role)
        if isinstance(scope_spec, str):
            record = next((row for row in functions if row['name'] == scope_spec), None)
            require(record is not None, f"{spec['name']}: unknown 2.12 scope {scope_spec}")
            if not record.get('v212') or CONFIDENCE.index(record['confidence']) > CONFIDENCE.index('medium'):
                result.update(mapped=False, reason='scope_without_confident_counterpart')
                return result
            bounds = (int(record['v212']['start'], 16), int(record['v212']['end_exclusive'], 16))
            confidence = record['confidence'] if record['confidence'] != 'exact' else 'high'
        elif 'rtti_class' in scope_spec:
            # A virtual function of a class the run-time type name identifies; the slot is chosen
            # by the target file (its position, not its code), so the scope is at most medium.
            try:
                bounds = self.new.function(virtual_slot(self.new, scope_spec['rtti_class'],
                                                        int(scope_spec['displacement']))[1])
            except ValueError as error:
                result.update(mapped=False, reason=str(error))
                return result
            confidence = 'medium'
        else:
            bounds = string_scope(self.new, scope_spec)
            if bounds is None:
                result.update(mapped=False, reason='scope_string_not_unique')
                return result
            confidence = 'high'
        result['v212_scope_function'] = hexa(bounds[0])
        found = [address for address in range(bounds[0], bounds[1], 4)
                 if v212_role_holds(self.new, address, role, bounds)]
        result['role_candidates'] = [hexa(address) for address in found]
        if len(found) != 1:
            result.update(mapped=False, reason='role_not_unique' if found else 'role_not_found')
            return result
        value, target = self.value(self.new, found[0], kind, spec)
        result.update(mapped=True, method='v212_role', confidence=confidence, v212_instruction=hexa(found[0]),
                      v212_value=value, changed=True)
        if target is not None:
            result['v212_address'] = hexa(target)
        return result

    def run(self, targets):
        functions, references = [], []
        for spec in targets.get('functions', []):
            record = dict(self.match_function(int(spec['v1_address'], 16)))
            record['name'] = spec['name']
            functions.append(record)
        for spec in targets.get('references', []):
            references.append(self.reference(spec))
        for spec in targets.get('data', []):
            address = int(spec['v1_address'], 16)
            users = self.data_references(address, spec.get('functions'))
            rows = [self.reference({'name': f"{spec['name']}@{hexa(user)}", 'kind': spec['kind'],
                                    'v1_instruction': hexa(user)}) for user in users]
            mapped = sorted({row['v212_address'] for row in rows if row.get('mapped')})
            values = sorted({json.dumps(row['v212_value']) for row in rows if row.get('mapped')})
            references.append({'name': spec['name'], 'kind': spec['kind'], 'v1_address': hexa(address),
                               'v1_value': data_value(self.old, address, spec['kind']),
                               'users': rows, 'v212_addresses': mapped,
                               'mapped': bool(mapped), 'consensus': len(mapped) == 1 and len(values) == 1,
                               'confidence': ('high' if len(mapped) == 1 and len(values) == 1 and any(
                                   row.get('confidence') in ('exact', 'high') for row in rows) else
                                   'medium' if len(mapped) == 1 and len(values) == 1 else 'low'),
                               'v212_value': json.loads(values[0]) if len(values) == 1 else None})
        for spec in targets.get('v212_references', []):
            references.append(self.v212_reference(spec, functions))
        result = {'schema_version': 1, 'format': 'mag_native_function_map',
                  'v1_elf_sha256': self.old.sha256, 'v212_elf_sha256': self.new.sha256,
                'method': 'relocation-masked instruction anchoring; register-masked aligned similarity with '
                          'callee, float-literal and link-order agreement; value-aware block search; '
                          'TOC-relative references through descriptor TOCs; semantic role guards',
                  'functions': functions, 'references': references}
        if targets.get('sections'):
            result['sections'] = targets['sections']
        return result


def data_value(image, address, kind):
    """The value a `toc_*` or pointer kind names at a data place (the TOC cell for pointer kinds)."""
    if kind.startswith('toc_'):
        value = image.scalar(address, kind[4:])
        return float(value) if kind[4:] in ('f32', 'f64') else value
    require(kind in POINTER_KINDS, 'Unknown data kind ' + kind)
    pointer = image.scalar(address, 'u32')
    if kind.startswith('tocptr_u32x'):
        count = int(kind[len('tocptr_u32x'):])
        return list(struct.unpack(f'>{count}I', image.read(pointer, 4 * count)))
    if kind == 'tocptr2_cstring':
        pointer = image.scalar(pointer, 'u32')
    raw = b''
    for size in (STRING_LIMIT, 64, 16, 4, 1):  # the string may end near a segment end
        try:
            raw = image.read(pointer, size)
            break
        except ValueError:
            continue
    end = raw.find(b'\0')
    require(end > 0, f'No bounded C string at {hexa(pointer)}')
    return raw[:end].decode('latin-1')


BCTRL = 0x4e800421


def _follow(image, address, limit=4):
    """Follow unconditional branches (b, no link) from `address`."""
    for _ in range(limit):
        word = image.word(address)
        if word >> 26 != 18 or word & 3:
            return address
        address = branch_target(word, address)
    return address


def predicate_successors(image, bounds, displacement):
    """(true, false) successors of each virtual predicate called through vtable `displacement`.

    Shape: a word load `lwz rT, D(rV)` (rV not r1/r2) of the slot, an indirect call (bctrl)
    within the next six instructions, then within six more a compare of r3 with zero
    (`cmpwi crF, r3, 0`, optionally after masking r3) and a conditional branch on crF's eq bit,
    with no other branch or call in between. Unconditional branches are followed.
    """
    start, end = bounds
    rows = []
    for site in range(start, end, 4):
        word = image.word(site)
        if word >> 26 != 32 or signed16(word & 0xffff) != displacement or (word >> 16) & 31 in (0, 1, 2):
            continue
        call = next((a for a in range(site + 4, min(site + 28, end), 4) if image.word(a) == BCTRL), None)
        if call is None:
            continue
        field = None
        for address in range(call + 4, min(call + 28, end), 4):
            other = image.word(address)
            op = other >> 26
            if op == 11 and (other >> 16) & 31 == 3 and other & 0xffff == 0:
                field = (other >> 23) & 7
                continue
            if op == 16 and field is not None:
                bo, bi = (other >> 21) & 31, (other >> 16) & 31
                if bi != 4 * field + 2 or bo & 0x14 != 0x04:
                    break
                taken, fallthrough = branch_target_conditional(other, address), address + 4
                when_equal = bool(bo & 0x08)  # branch taken when r3 == 0 (the predicate is false)
                true, false = (fallthrough, taken) if when_equal else (taken, fallthrough)
                rows.append((_follow(image, true), _follow(image, false)))
                break
            if op in (16, 18, 19) or other == BCTRL:
                break
    return rows


def string_scope(image, spec):
    """2.12 bounds of the one function holding a TOC load reaching the C string `loads_string`."""
    sites = []
    for start, values in image.text_words():
        for index, word in enumerate(values):
            if word >> 26 == 32 and (word >> 16) & 31 == 2:
                address = start + 4 * index
                if string_at(image, address, int(spec.get('indirection', 1))) == spec['loads_string']:
                    sites.append(address)
    functions = {image.function(address) for address in sites}
    return functions.pop() if len(functions) == 1 else None


def _writes(word, register):
    """Whether an instruction may define general register `register` (conservative)."""
    op = word >> 26
    if op in (24, 25, 26, 27, 28, 29, 21, 20, 23, 30):
        return (word >> 16) & 31 == register
    if op == 31:
        return (word >> 21) & 31 == register or (word >> 16) & 31 == register
    if op in (7, 8, 10, 11, 12, 13, 14, 15, 32, 33, 34, 35, 40, 41, 42, 43, 46, 58):
        return op not in (10, 11) and (word >> 21) & 31 == register
    return False


def v212_role_holds(image, address, role, bounds):
    """Evaluate a 2.12-side role at `address` inside the scope `bounds`.

    Any role may add "opcode": OP (the instruction's primary opcode must be OP); roles not
    listed here are the v1.0-style roles of `guard`.
    role = {"after_predicate": D, "result": true|false}: the first instruction on the path a
    virtual predicate called through vtable displacement D takes when it returns `result`
    (see `predicate_successors`).
    role = {"heap_float_load": true}: a single-precision load whose base is neither the stack
    pointer nor the TOC (a field of an object reached through a pointer).
    role = {"registers_string": S, "indirection": I, "register": R, "within": N}: `li R, value`
    that is the last definition of R before the load of S on the path that reaches it: the
    load's block (back to a terminating instruction) holds no definition of R, the block is
    entered by exactly one branch of the scope (or by falling through), and scanning back at
    most N instructions from that entry, with no call in between, meets this instruction first.
    """
    word = image.word(address)
    if 'opcode' in role and word >> 26 != int(role['opcode']):
        return False
    role = {key: value for key, value in role.items() if key != 'opcode'}
    if 'after_predicate' in role:
        wanted = 0 if role.get('result', True) else 1
        return any(row[wanted] == address for row in predicate_successors(image, bounds, int(role['after_predicate'])))
    if role.get('heap_float_load'):
        return word >> 26 == 48 and (word >> 16) & 31 not in (0, 1, 2)
    if 'registers_string' in role:
        register, within = int(role['register']), int(role.get('within', 16))
        if word >> 26 != 14 or (word >> 16) & 31 != 0 or (word >> 21) & 31 != register:
            return False
        loads = [a for a in range(bounds[0], bounds[1], 4)
                 if string_at(image, a, int(role.get('indirection', 1))) == role['registers_string']]
        if len(loads) != 1:
            return False
        block = loads[0]
        while block > bounds[0] and not Image._terminator(image.word(block - 4)) and \
                image.word(block - 4) >> 26 != 16:
            if _writes(image.word(block - 4), register):
                return False
            block -= 4
        entries = [a for a in range(bounds[0], bounds[1], 4)
                   if image.word(a) >> 26 == 16 and branch_target_conditional(image.word(a), a) == block
                   or image.word(a) >> 26 == 18 and not image.word(a) & 3 and branch_target(image.word(a), a) == block]
        falls = block > bounds[0] and not Image._terminator(image.word(block - 4))
        if len(entries) + int(falls) != 1:
            return False
        cursor = entries[0] if entries else block
        for _ in range(within):
            cursor -= 4
            other = image.word(cursor)
            if other >> 26 == 18 and other & 1 or other == BCTRL:
                return False
            if _writes(other, register):
                return cursor == address
        return False
    return guard(image, address, role)  # the v1.0-style roles (struct_field, stores_to, ...)


def rtti_typeinfo(image, name):
    """Address of the one typeinfo object whose name pointer reaches the C string `name`."""
    encoded = name.encode('ascii') + b'\0'
    strings, offset = [], image.raw.find(encoded)
    while offset >= 0 and len(strings) <= 4:
        strings.append(offset)
        offset = image.raw.find(encoded, offset + 1)
    addresses = set()
    for offset in strings:
        for file_offset, address, size, _ in image.segments:
            if file_offset <= offset < file_offset + size:
                addresses.add(address + offset - file_offset)
    found = []
    for file_offset, address, size, flags in image.segments:
        if flags & 1:
            continue
        for pointer in addresses:
            pattern = struct.pack('>I', pointer)
            cursor = image.raw.find(pattern, file_offset, file_offset + size)
            while cursor >= 0:
                if (cursor - file_offset) % 4 == 0 and cursor - 4 >= file_offset:
                    found.append(address + cursor - file_offset - 4)
                cursor = image.raw.find(pattern, cursor + 1, file_offset + size)
    require(len(found) == 1, f'expected one typeinfo for {name}')
    return found[0]


def virtual_const(image, name, displacement):
    """(constant, vtable, slot function) of the class's primary vtable slot at `displacement`.

    The slot function's code must be `li r3, C; blr`.
    """
    vtable, function = virtual_slot(image, name, displacement)
    first, second = image.words(function, function + 8)
    require(second == 0x4e800020 and first >> 16 == 0x3860, f'{name} slot {displacement} is not a constant')
    return signed16(first & 0xffff), vtable, function


def virtual_slot(image, name, displacement):
    """(vtable, function) of the class's primary vtable slot at `displacement`.

    The primary vtable is the one address point preceded by the typeinfo pointer and a zero
    offset-to-top; the slot holds a function descriptor.
    """
    typeinfo = rtti_typeinfo(image, name)
    points = []
    for file_offset, address, size, flags in image.segments:
        if flags & 1:
            continue
        pattern = struct.pack('>I', typeinfo)
        cursor = image.raw.find(pattern, file_offset, file_offset + size)
        while cursor >= 0:
            at = address + cursor - file_offset
            if (cursor - file_offset) % 4 == 0 and at != typeinfo and cursor - 4 >= file_offset \
                    and image.raw[cursor - 4:cursor] == bytes(4):
                points.append(at + 4)
            cursor = image.raw.find(pattern, cursor + 1, file_offset + size)
    require(len(points) == 1, f'expected one primary vtable for {name}')
    descriptor = image.word(points[0] + displacement)
    function = image.word(descriptor)
    require(function in image.descriptors and image.descriptors[function] == image.word(descriptor + 4),
            f'{name} slot {displacement} is not a function descriptor')
    return points[0], function


def merge_targets(documents):
    """One target specification from several files: names and sections must not collide."""
    require(documents, 'Expected at least one target file')
    merged = {'functions': [], 'references': [], 'data': [], 'v212_references': [], 'sections': {}}
    engines = {(row.get('old_elf_sha256'), row.get('new_elf_sha256')) for row in documents}
    require(len(engines) == 1, 'Target files name different engines')
    seen = set()
    for document in documents:
        require(document.get('format', 'mag_native_match_targets') == 'mag_native_match_targets'
                and document.get('schema_version', 1) == 1, 'Expected a native match target file')
        for key in ('functions', 'references', 'data', 'v212_references'):
            for spec in document.get(key, []):
                require(spec['name'] not in seen, f"Duplicate target {spec['name']}")
                seen.add(spec['name'])
                merged[key].append(spec)
        for section, fields in document.get('sections', {}).items():
            require(section not in merged['sections'], f'Duplicate witness section {section}')
            merged['sections'][section] = fields
    for section, fields in merged['sections'].items():
        require(isinstance(fields, dict) and fields and all(name in seen for name in fields.values()),
                f'Witness section {section} names an unknown target')
    if not merged['sections']:
        del merged['sections']
    if not merged['v212_references']:
        del merged['v212_references']
    return merged


def semantic_tokens(image, start, words, layout=False):
    """Register-masked words where TOC float loads carry the loaded value instead of the cell.

    With `layout`, other displacements and immediates are masked as well.
    """
    tokens = []
    for index, word in enumerate(words):
        op = word >> 26
        token = (mask_offsets if layout else mask_registers)(word)
        if op in (48, 50) and (word >> 16) & 31 == 2:
            try:
                target = image.toc_reference(start + 4 * index)
                raw = image.read(target, 4 if op == 48 else 8)
                token = (token & 0xffff0000) | (int.from_bytes(hashlib.blake2s(raw, digest_size=2).digest(), 'big'))
            except ValueError:
                pass
        tokens.append(token)
    return tokens


def guard(image, address, role):
    """Evaluate a semantic role at an instruction.

    role = {"stores_to": D, "within": N}: an immediate load whose register is stored,
    within N instructions and before being redefined, to displacement D off the stack
    pointer with the same store width as in v1 (`store_opcode`).

    role = {"struct_field": K, "store_opcode": OP, "within": N}: an immediate (li or ori) whose
    result register is stored, within N instructions and before being redefined, to D off the
    stack pointer, where the function also takes the address of a frame structure at D - K
    (addi r, r1, D - K): field K of a structure on the frame, wherever the frame puts it.

    role = {"loads_string": S, "indirection": 1|2}: a TOC word load whose cell holds a pointer
    (or a pointer to a pointer) to the C string S. role = {"follows_string": S, "indirection": I,
    "within": N}: an immediate (li or ori) with such a load among the N instructions before it.
    role = {"near_string": S, "indirection": I, "within": N}: the same with the load among the N
    instructions before or after it (a later compile may schedule the immediate first).

    role = {"compare": "gt"|"le"|"lt"|"ge", "reaches_displacement": D, "within": N} at a TOC
    float load:
    the next fcmpu (within `compare_within` instructions, default 3, with no branch between)
    compares a value with the loaded constant; the path on which "value <compare> constant"
    holds must reach, within N instructions (following unconditional branches, stopping at any
    other branch or call), a non-TOC float load with displacement D, or with "reaches_store": D
    a store to D off the stack pointer.
    """
    within = int(role.get('within', 8))
    if 'loads_string' in role:
        return string_at(image, address, int(role.get('indirection', 1))) == role['loads_string']
    if 'near_string' in role:
        if image.word(address) >> 26 not in (14, 24):
            return False
        indirection = int(role.get('indirection', 1))
        return any(string_at(image, address + 4 * step, indirection) == role['near_string']
                   for step in range(-within, within + 1) if step)
    if 'follows_string' in role:
        if image.word(address) >> 26 not in (14, 24):
            return False
        indirection = int(role.get('indirection', 1))
        return any(string_at(image, address - 4 * step, indirection) == role['follows_string']
                   for step in range(1, within + 1))
    if 'struct_field' in role:
        return struct_field(image, address, int(role['struct_field']), int(role['store_opcode']), within)
    if 'stores_to' in role:
        register = (image.word(address) >> 21) & 31
        for step in range(1, within + 1):
            word = image.word(address + 4 * step)
            op = word >> 26
            if op in (36, 38, 44) and (word >> 21) & 31 == register and (word >> 16) & 31 == 1:
                return signed16(word & 0xffff) == int(role['stores_to']) and op == int(role['store_opcode'])
            if op in (14, 15, 24, 32, 34, 40) and (word >> 21) & 31 == register:
                return False
        return False
    cursor, compare_at = address + 4, None
    for _ in range(int(role.get('compare_within', 3))):
        word = image.word(cursor)
        if word >> 26 == 63 and (word >> 1) & 0x3ff == 0:
            compare_at = cursor
            break
        if word >> 26 in (16, 18, 19):
            return False
        cursor += 4
    if compare_at is None:
        return False
    loaded = (image.word(address) >> 21) & 31
    compare = image.word(compare_at)
    first, second = (compare >> 16) & 31, (compare >> 11) & 31
    if loaded not in (first, second):
        return False
    swapped = loaded == first  # constant on the left: "value > c" is "c < value"
    branch_at = compare_at + 4
    word = image.word(branch_at)
    for _ in range(2):
        if word >> 26 == 16:
            break
        branch_at += 4
        word = image.word(branch_at)
    if word >> 26 != 16:
        return False
    bo, bi = (word >> 21) & 31, (word >> 16) & 3
    taken_when_true = bool(bo & 0x8)
    bit = {0: 'lt', 1: 'gt', 2: 'eq'}.get(bi)
    if bit not in ('lt', 'gt'):
        return False
    wanted = role['compare']
    if swapped:
        wanted = {'gt': 'lt', 'lt': 'gt', 'ge': 'le', 'le': 'ge'}[wanted]
    # gt/lt are the condition bit itself; le/ge are its negation (for finite values).
    if wanted == bit:
        take = taken_when_true
    elif wanted == {'gt': 'le', 'lt': 'ge'}[bit]:
        take = not taken_when_true
    else:
        return False
    cursor = branch_target_conditional(word, branch_at) if take else branch_at + 4
    for _ in range(within):
        word = image.word(cursor)
        op = word >> 26
        if op == 18 and not word & 1:
            cursor = branch_target(word, cursor)
            continue
        if 'reaches_store' in role:
            if op in (36, 38, 44, 52) and (word >> 16) & 31 == 1 and signed16(word & 0xffff) == int(role['reaches_store']):
                return True
        elif op in (48, 50) and (word >> 16) & 31 != 2:
            return signed16(word & 0xffff) == int(role['reaches_displacement'])
        if op in (16, 19) or (op == 18 and word & 1):
            return False  # the decision must be immediate: no further test or call on the path
        cursor += 4
    return False


def string_at(image, address, indirection):
    """The C string a TOC word load at `address` reaches through `indirection` pointers, else None."""
    try:
        word = image.word(address)
        if word >> 26 != 32 or (word >> 16) & 31 != 2:
            return None
        cell = image.toc_reference(address)
        return data_value(image, cell, 'tocptr2_cstring' if indirection == 2 else 'tocptr_cstring')
    except (ValueError, struct.error):
        return None


def struct_field(image, address, field, store_opcode, within):
    """See `guard`: an immediate stored to field `field` of a frame structure."""
    word = image.word(address)
    op = word >> 26
    if op == 14 and (word >> 16) & 31 == 0:      # li rD, value
        register = (word >> 21) & 31
    elif op == 24:                               # ori rA, rS, value
        register = (word >> 16) & 31
    else:
        return False
    for step in range(1, within + 1):
        other = image.word(address + 4 * step)
        code = other >> 26
        if code in (36, 38, 44) and (other >> 21) & 31 == register and (other >> 16) & 31 == 1:
            if code != store_opcode:
                return False
            base = signed16(other & 0xffff) - field
            start, end = image.function(address)
            return any(w >> 26 == 14 and (w >> 16) & 31 == 1 and signed16(w & 0xffff) == base
                       for w in image.words(start, end))
        writes = (other >> 16) & 31 if code in (24, 25, 26, 27, 28, 29, 21, 30, 31) else (other >> 21) & 31
        if code in (14, 15, 24, 25, 26, 27, 28, 29, 21, 30, 32, 34, 40, 42) and writes == register:
            return False
        if code == 31 and (other >> 21) & 31 == register:   # X-form: conservatively a redefinition
            return False
    return False


def branch_target_conditional(word, site):
    return site + signed16(word & 0xfffc)


def witness_section(document, engine_sha256, section):
    """The complete values of one section of a `project-retail-native-witnesses.py` document."""
    require(document.get('format') == 'mag_retail_native_witnesses' and document.get('schema_version') == 1,
            'Expected a native witness document')
    require(document.get('retail_elf_sha256') == engine_sha256, 'Native witnesses name a different engine')
    row = document['sections'][section]
    require(row['status'] == 'complete',
            f"No confident 2.12 counterpart for {section}: {', '.join(row['unmapped'])}")
    return row


def read_bounded(path, limit=ELF_LIMIT):
    with path.open('rb') as stream:
        raw = stream.read(limit + 1)
    require(len(raw) <= limit, f'Input exceeds bound: {path}')
    return raw


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--targets', type=Path, required=True, action='append',
                        help='target specification JSON (repeatable; names must not collide)')
    parser.add_argument('--old-elf', type=Path, required=True, help='the v1.0 retail engine')
    parser.add_argument('--new-elf', type=Path, required=True, help='the 2.12 retail engine')
    parser.add_argument('--old-sha256', required=True)
    parser.add_argument('--new-sha256', required=True)
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    try:
        old, new = Image(read_bounded(args.old_elf)), Image(read_bounded(args.new_elf))
        require(old.sha256 == args.old_sha256 and new.sha256 == args.new_sha256, 'Engine identity mismatch')
        raws = [path.read_bytes() for path in args.targets]
        targets = merge_targets([json.loads(raw) for raw in raws])
        result = Matcher(old, new).run(targets)
        # One file keeps the single-hash form earlier maps record.
        result['targets_sha256'] = sha(raws[0]) if len(raws) == 1 else [sha(raw) for raw in raws]
        with args.output.open('x') as stream:
            stream.write(json.dumps(result, indent=1) + '\n')
    except (OSError, ValueError, KeyError) as error:
        parser.exit(1, f'{parser.prog}: {error}\n')


if __name__ == '__main__':
    main()

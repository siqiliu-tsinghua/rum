"""Preserve the lowered control flow of generated code, even if two macro
expansions have the same direct callees. Source fingerprints independently
keep literals, macro arguments, qualified paths and import spelling.
"""
from collections import defaultdict
from hashlib import sha256
import re

from catalog import signature
from ir import RUNTIME, STDLIB, SYMBOL, require

# Ignore compilation-local allocation, attribute and debug identifiers.
LOCAL = re.compile(r'![0-9]+|#[0-9]+')
BLOCK = re.compile(r' +; preds = .*')


def shapes(graph, selected):
    def operand(hit):
        ref = hit[1]
        if ref in graph.definitions:
            labels = {n.label for n in graph.definitions[ref]}
            require(len(labels) == 1, f'ambiguous linkage {ref}')
            return '@' + next(iter(labels))
        if ref.startswith(('alloc_', 'vtable.')):
            return '@const'
        return '@' + ref

    result = {}
    for path, unit in graph.units.items():
        chosen = {key: node for key, node in unit.items() if node in selected}
        if not chosen:
            continue
        active = None
        with path.open() as stream:
            for line in stream:
                if line.startswith('define '):
                    active = chosen.get(SYMBOL.search(line)[1])
                    if active:
                        code = sha256()
                if active and not line.startswith(';'):
                    text = BLOCK.sub('', LOCAL.sub('#', line))
                    code.update(SYMBOL.sub(operand, text).encode())
                    if line.startswith('}'):
                        result[active] = code.hexdigest()
                        active = None
    require(result.keys() == selected, 'missing IR shape')
    return result


def check_shapes(graph, reach):
    # Include calls, branches and constants, not just the address set.
    items = shapes(graph, {n for n in reach if n.local()})
    print('lowered', len(items), signature(n.label + ' ' + h for n, h in items.items()), sep='\t')


def boundary_nodes(graph, pins):
    """These are the neighbors of the policy cut, not transitive callees
    inside independent VM operations. Resolve incoming edges, too: a new
    direct caller, target passed through a vtable or callback escape matters.
    """
    # Narrow the output only. Rust independently requires the full set
    # of named groups, and verifies which items in each file are covered.
    files = set()
    for row in pins.read_text().splitlines():
        if row.startswith('#'):
            continue
        _, path, _ = row.split('\t')
        prefix, file = path.split('/', 1)
        if prefix != 'D':  # proc macro input is checked separately
            files.add({'S': STDLIB, 'R': RUNTIME, 'B': 'crates/rum-snapshot/src/'}[prefix] + file)
    selected = {n for n in graph.nodes if n.file in files}
    callers = defaultdict(list)
    for caller in graph.nodes:
        for callee in (caller.edges | caller.addresses) & selected:
            callers[callee].append(caller.label)
    for n, ir in shapes(graph, selected).items():
        require(not n.unresolved, f'unresolved boundary {n} {n.unresolved}')
        targets = signature(t.label for t in n.edges | n.addresses)
        print('policy', n.file, n.line, n.label, ir, targets,
              signature(callers[n]), n.indirect, sep='\t')

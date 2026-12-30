"""Read unoptimized single-unit rustc 1.85 IR. Edges come from actual v0
linkage operands, including vtables, constants and function arguments. The
human-readable labels alone cannot establish the target of a method call.
"""
from collections import defaultdict
import re

SYMBOL = re.compile(r'@("[^"]+"|[-a-zA-Z$._0-9]+)')
DEBUG = re.compile(r'!dbg !(\d+)')
SOURCE = re.compile(r'!(\d+) = !DIFile\(filename: "([^"]+)"')
LOCATION = re.compile(r'!(\d+) = distinct !DISubprogram\(.*?, file: !(\d+), line: (\d+),')
INDIRECT = re.compile(r'\b(?:call|invoke)\b[^@]*%[-a-zA-Z$._0-9]+\(')
RUNTIME = 'crates/rum-runtime/src/runtime/'
STDLIB = 'crates/rum-stdlib/src/'
CORE = 'crates/rum-core/src/'
SESSION = '<rum_runtime::runtime::model::session::Session>::'
FEEDBACK = 'rum_stdlib::functional_ops::feedback::'


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


class Node:
    def __init__(self, label, debug):
        self.label = label
        self.debug = debug
        self.file = ''
        self.line = 0
        self.indirect = 0
        self.refs = []
        self.edges = set()
        self.addresses = set()
        self.unresolved = set()
        self.leaves = set()

    def __repr__(self):
        return f'{self.label} at {self.file}:{self.line}'

    def local(self):
        return self.file.startswith('crates/')


class Graph:
    def __init__(self, files):
        self.definitions = defaultdict(list)
        inputs = {path: self.read(path) for path in files}
        self.units = {path: defs for path, (defs, _) in inputs.items()}
        self.nodes = [n for group in self.definitions.values() for n in group]
        for definitions, constants in inputs.values():
            for node in definitions.values():
                # An allocation is NOT automatically inert. We reconcile all
                # such function targets with the actual catalog in catalog.py.
                todo = [(ref, ref.startswith('alloc_')) for ref in node.refs]
                seen = set()
                while todo:
                    ref, table = todo.pop()
                    if (ref, table) in seen:
                        continue
                    seen.add((ref, table))
                    found = node.addresses if table else node.edges
                    if ref in definitions:
                        found.add(definitions[ref])
                    elif ref in self.definitions:
                        found.update(self.definitions[ref])
                    elif ref in constants:
                        todo.extend((r, table) for r in constants[ref])
                    elif 'rum_' in ref:
                        node.unresolved.add(ref)
                    else:
                        node.leaves.add(ref)

    def read(self, path):
        sources, locations, definitions, constants = {}, {}, {}, {}
        label, active = None, None
        with path.open() as stream:
            for line in stream:
                if active is not None:
                    if line.startswith('}'):
                        active = None
                    elif not line.startswith(';'):
                        if '@' in line:
                            active.refs.extend(SYMBOL.findall(line))
                        if (' call ' in line or ' invoke ' in line) and INDIRECT.search(line):
                            active.indirect += 1
                elif line.startswith('!'):
                    if ' = !DIFile(' in line:
                        hit = SOURCE.match(line)
                        if hit:
                            sources[hit[1]] = hit[2]
                    elif ' = distinct !DISubprogram(' in line:
                        hit = LOCATION.match(line)
                        if hit:
                            locations[hit[1]] = (hit[2], int(hit[3]))
                elif line.startswith('@'):
                    name, *refs = SYMBOL.findall(re.sub(r'c"[^"]*"', '', line))
                    constants[name] = refs
                elif line.startswith('; ') and not line.startswith('; Function Attrs:'):
                    label = line[2:].strip()
                elif line.startswith('declare'):
                    # A declaration has no body node; a later comment-less
                    # define (e.g. the __rust_try personality shim) must not
                    # inherit the declared symbol's demangled label.
                    label = None
                elif line.startswith('define '):
                    name = SYMBOL.search(line)[1]
                    hit = DEBUG.search(line)
                    require(name not in definitions, f'duplicate definition {name}')
                    active = Node(label or name, hit and hit[1])
                    definitions[name] = active
                    self.definitions[name].append(active)
                    label = None
        require(active is None and definitions, f'incomplete IR {path}')
        for node in definitions.values():
            if node.debug in locations:
                file_id, node.line = locations[node.debug]
                node.file = sources[file_id]
        return definitions, constants

    def reach(self, roots, stop=lambda n: False):
        """Walk through compiler glue and higher-order calls as well."""
        seen, pending = set(), list(roots)
        while pending:
            node = pending.pop()
            if node in seen:
                continue
            seen.add(node)
            if not stop(node):
                pending.extend(node.edges)
        return seen

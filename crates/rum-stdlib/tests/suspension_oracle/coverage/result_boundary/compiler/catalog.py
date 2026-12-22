"""Join rustc's actual catalog constructors, callback operands and E1.

MIR gives the name -> function relation (two callbacks can have identical
signatures). LLVM independently gives the address sets copied by the installers.
Neither list is seeded with the pilot declarations.
"""
from hashlib import sha256
import re

from ir import FEEDBACK, SESSION, require

REIFY = re.compile(r" +(_\d+) = (.*) as for<.*Session, .*SharedArgs\).*"
                   r"\(PointerCoercion\(ReifyFnPointer, Implicit\)\);")
SPEC = re.compile(r' +_\d+ = (?:metadata::)?BuiltinSpec::(\w+)\(const "([^"]+)", (.*)\) -> ')
ROOTS = {
    'rum_runtime': 'rum_runtime::runtime::builtin_catalog::core_builtin_specs::{closure#0}',
    'rum_stdlib': 'rum_stdlib::install_specs',
}
PREPARED = FEEDBACK + 'prepared::'
COMPOUND = 'rum_stdlib::control_flow::eval_compound_expression'
COMPANION = 'rum_stdlib::control_flow::eval_accounted_compound_expression'


def signature(rows):
    return sha256('\n'.join(sorted(rows)).encode()).hexdigest()


def constructors(crate, path):
    items = {}
    table = None
    pointers = {}
    for line in path.open():
        if not line[0].isspace():
            pointers.clear()
            table = line.split(': ')[0] if line.startswith('const ') else None
        elif table and 'ReifyFnPointer' in line and (m := REIFY.match(line)):
            require(m[1] not in pointers, f'reassigned callback {m[1]}')
            target = m[2]
            if '<impl runtime::model::session::Session>' in target:
                pointers[m[1]] = SESSION + target.split('::')[-1]
            else:
                pointers[m[1]] = f'{crate}::{target}'
        elif 'BuiltinSpec::' in line and (m := SPEC.match(line)):
            kind, name, args = m.groups()
            require(table and name not in items, f'unexpected catalog constructor {name}')
            targets = [pointers[x] for x in re.findall(r'move (_\d+)', args) if x in pointers]
            handler = kind.startswith(('special', 'ordinary'))
            require(len(targets) == int(handler), f'callback operand {name} {targets}')
            items[name] = table, kind, targets[0] if handler else '-'
    return items


def expected(e1, crate, hashed):
    entries = {}
    origin = 'stdlib' if crate == 'rum_stdlib' else 'core'
    for line in e1.read_text().splitlines():
        if line.startswith('#'):
            continue
        row = line.split('\t')
        if row[2] in (origin, 'override-core') and (hashed or row[1] == 'always'):
            name = row[0].removeprefix('System' + chr(96))
            require(name not in entries, f'duplicate spec {name}')
            entries[name] = row[3], row[7]
    return entries


def reconcile(path, crate, e1, hashed):
    entries = expected(e1, crate, hashed)
    installed = constructors(crate, path)
    require(entries.keys() == installed.keys(),
            f'catalog census {crate} {entries.keys() ^ installed.keys()}')
    for name, (_, kind, target) in installed.items():
        dispatch = {'special': 'SpecialForm', 'ordinary': 'Ordinary'}.get(kind.split('_')[0], 'None')
        require((dispatch, target.split('::')[-1]) == entries[name],
                f'catalog target {name} {target} expected {entries[name]}')
    return installed


def catalog(graph, units, e1, hashed):
    installed = {}
    # Function pointers in constant arrays are data only in these two
    # bodies. In particular the synchronous message path may copy core
    # metadata. It may never use those pointers to dispatch guest work.
    data = {}
    for node in graph.nodes:
        for target in node.addresses:
            if target.local():
                data.setdefault(node.label, set()).add(target.label)
    require(set(data) == set(ROOTS.values()), f'new code pointer storage {set(data)}')
    for crate, installer in ROOTS.items():
        items = reconcile(units[crate].with_suffix('.mir'), crate, e1, hashed)
        handlers = {t for _, _, t in items.values() if t != '-'}
        require(data[installer] == handlers, f'address census {crate} {data[installer] ^ handlers}')
        installed[crate] = items
    core, lib = installed.values()
    require(len(core) == 185 and len(lib) == (476 if hashed else 470)
            and len(core.keys() & lib.keys()) == 18, 'catalog cardinality')
    owners = {name: row for name, row in lib.items()
              if row[2].startswith(PREPARED) or row[2] == COMPOUND}
    require(len(owners) == 13, f'pilot owners {owners}')
    for name, (table, kind, target) in sorted(owners.items()):
        family, form = ('CONTROL', 'ordinary_with_hold') if target == COMPOUND else (
            'FUNCTIONAL', 'ordinary')
        require((table, kind) == (f'const {family}_BUILTINS::promoted[0]', form),
                f'pilot constructor {name} {table} {kind}')
        print('binding', name, target, sep='\t')
    rows = ('\t'.join([crate, name, *row]) for crate, items in installed.items()
            for name, row in items.items())
    print('catalog', signature(rows), sep='\t')
    return {row[2] for row in owners.values()}

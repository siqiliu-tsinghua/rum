"""Inspect the actual downstream crate against the ordinary runtime rlib."""
from pathlib import Path
import subprocess

from ir import Graph, RUNTIME, require

REG = 'vm/routes/registrations.rs'
CODEC = 'session/binary_snapshot/mod.rs'
WORKERS = {
    'capture': (REG, 'capture', 'capture_version'),
    'apply': (REG, 'apply', 'apply_version'),
    'encode': (CODEC, 'encode_binary_snapshot', 'encode'),
    'import': (CODEC, 'import_binary_snapshot', 'import'),
}


def present(unit, production):
    # Require a real definition for both ends inside this unit. In
    # particular, a declaration resolved through another crate is a leak.
    definitions = set(unit.values())
    wrappers = {node.label: node for node in definitions
                if node.file == 'crates/rum-snapshot/src/lib.rs'}
    found = set()
    for name, (file, method, worker) in WORKERS.items():
        wrapper = wrappers.get('rum_snapshot::' + name)
        for shell in definitions:
            if shell.file != RUNTIME + file or not shell.label.endswith('::' + method):
                continue
            if production and (wrapper is None or shell not in wrapper.edges):
                continue
            if any(target.file == shell.file and target.label.endswith('::' + worker + '::<1>')
                   for target in shell.edges & definitions):
                found.add(name)
    return found


def check_snapshots(unit):
    found = present(unit, True)
    require(found == WORKERS.keys(), f'missing snapshot workers {WORKERS.keys() - found}')


def check_upstream(unit):
    # The pre-existing Drop impl is the only concrete definition here.
    # A complete bridge can still call a non-inlined private leaf in runtime.
    paths = (RUNTIME + 'session/binary_snapshot/', RUNTIME + REG,
             RUNTIME + 'vm/routes/registrations/')
    bodies = sorted(n.label for n in unit.values() if n.file.startswith(paths))
    cleanup = ('<rum_runtime::runtime::session::binary_snapshot::teardown::Cleanup '
               'as core::ops::drop::Drop>::drop')
    require(bodies == [cleanup], f'unexpected snapshot bodies in runtime: {bodies}')


def check_isolation(runtime, witness):
    check_snapshots(witness)
    check_upstream(runtime)
    # Move a real compiled worker into the observed runtime set for each root.
    for file, _, worker in WORKERS.values():
        leaf, = (n for n in witness.values() if n.file == RUNTIME + file
                 and n.label.endswith('::' + worker + '::<1>'))
        try:
            check_upstream({**runtime, leaf.label: leaf})
        except ValueError as error:
            require(leaf.label in str(error), f'wrong upstream rejection for {leaf.label}')
        else:
            raise ValueError(f'accepted upstream snapshot worker {leaf.label}')


def snapshot_witness(runtime, oracle, flags):
    lib = runtime.with_name('lib' + runtime.stem + '.rlib')

    def compile_unit(source, name, *options):
        out = Path('build')
        cmd = ['rustc', '+1.85.0', '--edition=2024', '--crate-type=lib', source,
               '--crate-name', name, '--extern', f'rum_runtime={lib}',
               '-L', f'dependency={lib.parent}', '-Cdebuginfo=1',
               *flags.split(), '--out-dir', str(out), *options]
        result = subprocess.run(cmd, capture_output=True, text=True, stdin=subprocess.DEVNULL)
        require(result.returncode == 0, result.stderr)
        return out / (name + '.ll')

    fixture = oracle + 'coverage/result_boundary/compiler/registrations.rs'
    for pair, options in [({'capture', 'apply'}, []), ({'encode', 'import'}, ['--cfg=codec_only'])]:
        path = compile_unit(fixture, 'incomplete', *options)
        found = present(Graph([path]).units[path], False)
        require(found == pair, f'snapshot omission control {pair} produced {found}')
    return compile_unit('crates/rum-snapshot/src/lib.rs', 'rum_snapshot')

"""Called by the integration test inside one bounded process group.

Build only in private copies. No hooks, downloads, toolchain components,
production features or changes to the outer Cargo target are needed.
"""
import contextlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from catalog import catalog
from challenges import compile_controls
from closure import certify
from ir import Graph, require
from snapshot import check_isolation, snapshot_witness
from mir import check_mir
from shape import boundary_nodes
from falsify import controls

LIB = 'rum_stdlib'
UNITS = {'rum_core', 'rum_syntax', 'rum_runtime', LIB}
FLAGS = ('-Csymbol-mangling-version=v0 --emit=llvm-ir,mir '
         '-Ccodegen-units=1 -Cno-prepopulate-passes')
ORACLE = 'crates/rum-stdlib/tests/suspension_oracle/'


def workspace(source, root):
    for name in ('Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml'):
        shutil.copyfile(source / name, root / name)
    shutil.copytree(source / 'crates', root / 'crates',
                    ignore=shutil.ignore_patterns('target', '__pycache__'))
    (root / 'tmp').mkdir()
    os.chdir(root)
    os.environ.update(CARGO_NET_OFFLINE='true', CARGO_INCREMENTAL='0',
                      CARGO_TARGET_DIR=str(root / 'build'), TMPDIR=str(root / 'tmp'),
                      CARGO_PROFILE_DEV_DEBUG='1', CARGO_PROFILE_TEST_DEBUG='0',
                      CARGO_TERM_COLOR='never', RUSTFLAGS=FLAGS)
    for name in ('CARGO_ENCODED_RUSTFLAGS', 'CARGO_MAKEFLAGS', 'MAKEFLAGS'):
        os.environ.pop(name, None)
    version = subprocess.check_output(['rustc', '+1.85.0', '-V'], text=True)
    require(version.startswith('rustc 1.85.0 '), version)


def cargo(mode, *options):
    cmd = ['cargo', '+1.85.0', mode, '--locked', '--offline', '-j8',
           '-p', 'rum-stdlib', *options]
    return subprocess.run(cmd, capture_output=True, text=True, stdin=subprocess.DEVNULL)


def build(hashed):
    flags = [] if hashed else ['--no-default-features']
    result = cargo('build', '--lib', '--message-format=json', *flags)
    require(result.returncode == 0, result.stderr + result.stdout[-4000:])
    units = {}
    for line in result.stdout.splitlines():
        record = json.loads(line)
        if record['reason'] != 'compiler-artifact':
            continue
        name = record['target']['name']
        if name not in UNITS:
            continue
        require(name not in units, f'duplicate crate {name}')
        if name == LIB:
            expected = {'default', 'hash'} if hashed else set()
            require(set(record['features']) == expected, f'features {record["features"]}')
        else:
            require(not record['features'], f'production features {name} {record["features"]}')
        path, = [Path(p) for p in record['filenames'] if p.endswith('.rlib')]
        if path.parent.name != 'deps':
            # The artifact for the primary package is its unhashed hardlink.
            path, = [p for p in (path.parent / 'deps').glob(f'lib{name}-*.rlib')
                     if p.samefile(path)]
        units[name] = path.with_name(path.stem[3:] + '.ll')
    require(units.keys() == UNITS, f'incomplete artifacts {units}')
    return units


@contextlib.contextmanager
def mutant(file, old, new):
    path = Path(file)
    original = path.read_text()
    require(original.count(old) == 1, f'mutation site {file} {old}')
    try:
        path.write_text(original.replace(old, new))
        yield
    finally:
        path.write_text(original)


def proof():
    e1 = Path(ORACLE + 'inventory/catalog.tsv')
    for hashed in (True, False):
        print('feature', 'hash' if hashed else 'no-hash', sep='\t')
        units = build(hashed)
        witness = snapshot_witness(units['rum_runtime'], ORACLE, FLAGS)
        graph = Graph([*units.values(), witness])
        check_isolation(graph.units[units['rum_runtime']], graph.units[witness])
        handlers = catalog(graph, units, e1, hashed)
        certify(graph, handlers)
        check_mir(units, handlers)
        boundary_nodes(graph, Path(ORACLE + "coverage/result_boundary/proof/policy/policies.tsv"))
        del graph
    compile_controls(build, mutant, e1, handlers)
    controls(cargo, mutant)


if __name__ == '__main__':
    source, scratch = map(Path, sys.argv[1:])
    with tempfile.TemporaryDirectory(dir=scratch, prefix='e2-') as directory:
        try:
            workspace(source, Path(directory))
            proof()
        finally:
            os.chdir(source)

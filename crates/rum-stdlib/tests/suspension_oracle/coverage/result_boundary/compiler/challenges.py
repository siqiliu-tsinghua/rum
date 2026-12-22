"""Compiler controls must build, then hit the named gate and no substitute.

Run each in the private copy on the no-hash route. Restore the actual files,
rebuild, and check the same predicates again on the control.
"""
import shutil
from contextlib import contextmanager
from pathlib import Path

from catalog import PREPARED, reconcile
from closure import incoming, synchronous
from ir import FEEDBACK, RUNTIME, STDLIB, Graph, SESSION, require
from transitions import transitions
from mir import bodies, initializers, sequence

LIB = 'rum_stdlib'
DIRECTORY = Path(STDLIB) / 'functional_ops/feedback'
START = 'let mut secondary = None;'
INSTALL = 'pub fn install_core(session: &mut Session) {'
LEAK = '''pub fn leak() -> rum_runtime::BuiltinFn {
    functional_ops::feedback::prepared::fold
}
'''


@contextmanager
def rejected(label, prefix, detail):
    try:
        yield
    except ValueError as error:
        if not (str(error).startswith(prefix) and detail in str(error)):
            raise
        print('rejected', label, error, sep='\t')
    else:
        raise ValueError(f'accepted {label}')


def check_insert(units):
    path = units['rum_runtime'].with_suffix('.mir')
    owner, = (lines for lines in bodies(path) if 'accounting_mode/continuation.rs:' in lines[0]
              and '::compound_from(' in lines[0])
    sequence(''.join(owner))


def legal_helper(build, mutant):
    # An actual, newly linked leaf. Prove it is part of the synchronous
    # closure and let the Rust checker reconcile the new item's proof
    # separately. Never change the production pins to run this control.
    source = DIRECTORY / 'reviewed.rs'
    require(not source.exists(), f'control collides with {source}')
    source.write_text('pub(super) fn initial_width() -> usize { 1 }')
    try:
        with mutant(DIRECTORY / 'mod.rs', 'mod folds;', 'mod folds;\nmod reviewed;'), \
                mutant(DIRECTORY / 'folds.rs', 'let mut width = 1;',
                       'let mut width = super::reviewed::initial_width();'):
            graph = Graph(build(False).values())
            reach = synchronous(graph)
            leaf, = (n for n in reach if n.label == FEEDBACK + 'reviewed::initial_width')
            start, = (n for n in reach if n.label == FEEDBACK + 'folds::start')
            require(leaf in start.edges and not leaf.edges and not leaf.leaves
                    and not leaf.unresolved and not leaf.addresses, f'not a leaf {leaf}')
            print('declared', source.read_text(), 'body', 'sync', leaf.file, leaf.line,
                  leaf.label, sep='\t')
    finally:
        source.unlink()


def compile_controls(build, mutant, e1, handlers):
    def check_catalog(units):
        reconcile(units[LIB].with_suffix('.mir'), LIB, e1, False)

    # Same ABI and names, changed registration.
    with mutant(STDLIB + 'catalog/functional.rs',
                'feedback::prepared::fold,', 'feedback::prepared::nest,'):
        units = build(False)
        with rejected('swap', 'catalog target Fold ', PREPARED + 'nest '):
            check_catalog(units)

    # Identical expressions and signatures at the call sites. Only a glob
    # import is shadowed, redirecting the calls to a different module.
    alias = DIRECTORY / 'substitute.rs'
    require(not alias.exists(), f'control collides with {alias}')
    shutil.copyfile(DIRECTORY / 'folds.rs', alias)
    with mutant(DIRECTORY / 'mod.rs', 'mod folds;', 'mod folds;\nmod substitute;'), \
            mutant(DIRECTORY / 'prepared.rs', 'use super::*;',
                   'use super::*; use super::substitute as folds;'):
        graph = Graph(build(False).values())
        with rejected('alias', f'missing binding {PREPARED}invoke -> {FEEDBACK}folds::start ',
                      FEEDBACK + 'substitute::start'):
            transitions(graph, handlers)
        del graph
    alias.unlink()

    with mutant(DIRECTORY / 'folds.rs', START,
                START + ' if name.name()=="Accumulate" { let _ = s.evaluate(system_expr("Null"))?; }'):
        graph = Graph(build(False).values())
        with rejected('hidden', 'effect or indirect call in synchronous stage ', SESSION + 'evaluate'):
            synchronous(graph)
        del graph

    with mutant(STDLIB + 'lib.rs', INSTALL, LEAK + INSTALL):
        graph = Graph(build(False).values())
        with rejected('escape', 'callback escape ' + PREPARED + 'fold ', 'rum_stdlib::leak'):
            incoming(graph, handlers)
        del graph

    export = 'pub const SAVED: rum_runtime::BuiltinFn = functional_ops::feedback::prepared::fold;'
    with mutant(STDLIB + 'lib.rs', INSTALL, export + '\n' + INSTALL):
        units = build(False)
        with rejected('stored', 'callback initializer const SAVED ', LIB):
            initializers(units)

    # The call and the constructed payload stay intact in the source.
    # Only the expansion loses the publication.
    with mutant(RUNTIME + 'suspension/core.rs',
                '{{ $session.insert_suspension_frame($frame) }}', '{{ drop($frame) }}'):
        units = build(False)
        with rejected('expansion', 'expansion resume_or_suspend!:', 'found 0'):
            check_insert(units)

    legal_helper(build, mutant)
    units = build(False)
    check_catalog(units)
    check_insert(units)
    initializers(units)
    graph = Graph(units.values())
    transitions(graph, handlers)
    synchronous(graph)
    incoming(graph, handlers)
    print('restored', 'swap', 'alias', 'hidden', 'escape', 'stored', 'expansion', sep='\t')

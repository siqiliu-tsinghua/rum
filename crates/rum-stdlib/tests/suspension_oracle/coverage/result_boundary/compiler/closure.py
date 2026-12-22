"""Resolve the pilot in both directions, including implicit Rust calls."""
from shape import check_shapes
from library import library
from transitions import ACCOUNTING, transitions
from catalog import COMPANION, PREPARED, ROOTS, signature
from ir import CORE, FEEDBACK, RUNTIME, SESSION, STDLIB, require

# Stop only at the machine entry and storage operations. The policy check
# covers these bodies separately, including their consumers on wake/abandon.
PORTS = {SESSION + name for name in (
    'evaluate', 'insert_typed_erased_frame', 'append_value_slot',
    'reserve_vm_child', 'resume_context',
)}
SYNC = {FEEDBACK + 'folds::start', FEEDBACK + 'iteration::start', f'<{PREPARED}Prepared>::next'}
ORIGINS = {STDLIB + 'functional_ops/feedback/prepared.rs',
           RUNTIME + 'accounting_mode/continuation.rs'}


def visitors():
    trace = 'rum_runtime::runtime::suspension::trace::FrameRootTrace'
    types = ['rum_core::expr::' + t for t in ('Expr', 'SharedArgs', 'Symbol')]
    return {f'<{t} as {trace}>::trace_roots': count
            for t, count in zip(types + [PREPARED + 'Prepared'], [1, 1, 1, 3])}


def owner_nodes(graph):
    roots = {n for n in graph.nodes if n.file in ORIGINS or n.label == COMPANION}
    require(len(roots) == 25, f'owner population {sorted(map(str, roots))}')
    return roots


def incoming(graph, handlers):
    roots = owner_nodes(graph)
    driver = FEEDBACK + 'advance'
    public = {ACCOUNTING + n for n in ('evaluate', 'compound_from', 'compound_expression')}
    public.update({driver, 'rum_stdlib::install_core', ROOTS['rum_stdlib']})
    uses = set()
    for caller in graph.nodes:
        for child in caller.edges | caller.addresses:
            if child in roots or child.label in handlers | public:
                uses.add((child.label, caller.label))
    for target in sorted(handlers | {COMPANION, driver}):
        callers = {c for t, c in uses if t == target}
        owner = 'rum_stdlib::install_core' if target == driver else ROOTS['rum_stdlib']
        require(callers == {owner}, f'callback escape {target} {callers}')
    return uses


def trace_targets(graph):
    # Resolve the visitor ports against *every* compiled implementation.
    # All three receive only a borrowed root or capacity. The GC traversal
    # uses a local dyn FnMut whose exact closure is in its caller's vtable.
    trait = ' as rum_runtime::runtime::suspension::trace::FrameRootVisitor>::'
    impls = {n for n in graph.nodes if n.local() and trait in n.label}
    methods = [n for n in impls if '::{closure' not in n.label]
    receivers = {n.label.split(trait)[0] for n in methods}
    require(len(receivers) == 3 and len(methods) == 12, f'visitor targets {impls}')
    reach = graph.reach(impls)
    gc = 'rum_runtime::runtime::scoping::gensym_gc::'
    calls = {n.label: n.indirect for n in reach if n.local() and n.indirect}
    require(calls == {gc + 'for_each_symbol_in_expr': 1}, f'visitor calls {calls}')
    require(any(n.label == gc + 'seed_live_gensyms_from_expr::{closure#0}' for n in reach),
            'unresolved GC visitor')
    require(not any(n.label.startswith(SESSION) for n in reach), 'effectful visitor')
    return reach


def disposition(node, sync, trace):
    if node in sync:
        return 'sync'
    if node in trace:
        return 'trace'
    if node.label in PORTS:
        return 'port'
    if node.file in ORIGINS or node.label == COMPANION:
        return 'owner'
    return 'bridge'


def synchronous(graph):
    sync_roots = {n for n in graph.nodes if n.label in SYNC}
    require({n.label for n in sync_roots} == SYNC, 'missing synchronous cursor')
    sync = graph.reach(sync_roots, lambda n: n.label in PORTS)
    effects = {n.label for n in sync if n.label in PORTS or (n.local() and n.indirect)}
    require(not effects, f'effect or indirect call in synchronous stage {sorted(effects)}')
    return sync


def certify(graph, handlers):
    roots = owner_nodes(graph)
    uses = incoming(graph, handlers)
    print('inlets', len(uses), signature(f'{t} <- {c}' for t, c in uses), sep='\t')
    transitions(graph, handlers)
    sync = synchronous(graph)
    reach = graph.reach(roots, lambda n: n.label in PORTS)
    require(sync <= reach, 'detached synchronous stage')
    require({n.label for n in reach} & PORTS == PORTS, 'missing machine or storage boundary')

    trace = trace_targets(graph) - reach
    reach.update(trace)
    dynamic = visitors()
    dynamic['rum_runtime::runtime::scoping::gensym_gc::for_each_symbol_in_expr'] = 1
    edges = []
    for n in sorted(reach, key=lambda n: n.label):
        if n.label not in PORTS:
            require(not n.unresolved, f'unresolved edge {n} {n.unresolved}')
            edges.extend(f'{n.label} -> {t.label}' for t in n.edges)
        if n.indirect:
            edges.append(f'{n.label} indirect {n.indirect}')
        if n.local():
            require(n.file.startswith((CORE, RUNTIME, STDLIB)), f'foreign helper {n}')
            require(n.indirect == dynamic.pop(n.label, 0), f'unclassified dynamic call {n}')
            print('body', disposition(n, sync, trace), n.file, n.line, n.label, sep='\t')
        else:
            # Non-project glue is transparent. Walk its operands too, e.g.
            # Option::map -> closure, derive -> field operator, Arc -> Drop.
            require(n.file and not n.file.endswith(tuple(ORIGINS)), f'missing origin {n}')
    require(not dynamic, f'missing visitor {dynamic}')
    library(reach, sync, PORTS)
    check_shapes(graph, reach)
    print('graph', len(reach), len(sync), len(edges), signature(edges), sep='\t')

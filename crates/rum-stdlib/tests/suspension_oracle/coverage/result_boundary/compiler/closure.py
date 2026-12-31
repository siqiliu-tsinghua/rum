"""Resolve the pilot in both directions, including implicit Rust calls."""
from shape import check_shapes
from library import library
from transitions import ACCOUNTING, transitions
from catalog import COMPANION, PREPARED, ROOTS, signature
from ir import CORE, FEEDBACK, RUNTIME, SESSION, STDLIB, require

# Stop only at the machine entry and storage operations. The policy check
# covers these bodies separately, including their consumers on wake/abandon.
MACHINE_PORTS = {SESSION + name for name in (
    'evaluate', 'insert_typed_erased_frame', 'append_value_slot',
    'reserve_vm_child', 'resume_context',
)}
# The retained-cursor admission and transfer operations are Session-side
# transitions of the same kind: the saved route's stages stop at them
# instead of walking their root-trace visitors, and their bodies are pinned
# by the Retain policies over the cursor module. The generic ops appear at
# their single saved-FoldList instantiations.
RETAINED_PORTS = {
    SESSION + 'adopt_fold_list_step',
    SESSION + 'take_fold_list_result',
    SESSION + f'freeze_retained_cursor::<{PREPARED}Prepared, {PREPARED}FeedbackAnswer>',
    SESSION + f'reestablish_retained_cursor::<{PREPARED}Prepared>',
    SESSION + f'transfer_retained_cursor::<{PREPARED}Prepared, {PREPARED}FeedbackAnswer, '
              f'<{PREPARED}FeedbackAnswer>::new>',
    SESSION + f'with_retained_cursor::<{PREPARED}Prepared, rum_core::expr::Expr, '
              f'rum_runtime::runtime::session::session_state::EvalError, '
              f'<{PREPARED}Prepared>::drive_saved_fold_list>',
}
# The only admission ports a synchronous step may touch: the saved route's
# per-step adoption and completion. The freeze, re-establishment, successor
# transfer and the drive scope live at real owner boundaries instead.
STEP_PORTS = {SESSION + 'adopt_fold_list_step', SESSION + 'take_fold_list_result'}
PORTS = MACHINE_PORTS | RETAINED_PORTS
SYNC = {FEEDBACK + 'folds::start', FEEDBACK + 'iteration::start', f'<{PREPARED}Prepared>::next'}
ORIGINS = {STDLIB + 'functional_ops/feedback/prepared.rs',
           RUNTIME + 'accounting_mode/continuation.rs'}


def visitors():
    trace = 'rum_runtime::runtime::suspension::trace::FrameRootTrace'
    types = ['rum_core::expr::' + t for t in ('Expr', 'SharedArgs', 'Symbol')]
    # The saved FoldList bytes owner counts the Arc<Prepared> heap shell in
    # Prepared's own trace, so its reviewed indirect-call count is 4: the
    # two argument backings, the history capacity and the shell.
    return {f'<{t} as {trace}>::trace_roots': count
            for t, count in zip(types + [PREPARED + 'Prepared'], [1, 1, 1, 4])}


# The root-lending publication of a drain's popped suffix frames walks the
# parked-frame population through Box<dyn SuspensionFrame>::trace_roots, so
# the reach now contains every frame's trace_roots chain and the
# visitor-port dispatches its fields make. Each entry is the reviewed
# indirect-call count of one such body; any new body or changed count
# fails classification loudly instead of passing silently.
SUFFIX_TRACE_CALLS = {
    '<alloc::boxed::Box<dyn rum_runtime::runtime::vm::reconstruct::library::Cursor> as rum_runtime::runtime::suspension::trace::FrameRootTrace>::trace_roots': 1,
    '<rum_core::expr::SharedExpr as rum_runtime::runtime::suspension::trace::FrameRootTrace>::trace_roots': 1,
    '<rum_runtime::runtime::builtins_context_loader::vm::Loader>::visit_capacity': 4,
    '<rum_runtime::runtime::debug_tools::monitor::vm::Monitor>::visit_capacity': 2,
    '<rum_runtime::runtime::debug_tools::test_report::vm::ReportPhase>::visit_capacity': 3,
    '<rum_runtime::runtime::definitions::definition_updates::vm::VmHeldUpdate>::visit_capacity': 3,
    '<rum_runtime::runtime::definitions::part_assignment::held::HeldPart>::visit_capacity': 2,
    '<rum_runtime::runtime::definitions::value_table_assignment::VmValueTable>::visit_capacity': 3,
    '<rum_runtime::runtime::kernel_data::control_data::branching_loops::iteration::vm::Iteration>::visit_capacity': 5,
    '<rum_runtime::runtime::kernel_data::control_data::confirmation::vm::VmConfirmation>::visit_capacity': 1,
    '<rum_runtime::runtime::kernel_data::control_data::exceptions::vm::HandlerPhase>::visit_capacity': 4,
    '<rum_runtime::runtime::kernel_data::control_data::status::vm::VmStatus>::visit_capacity': 2,
    '<rum_runtime::runtime::kernel_data::rewrite_data::cases::delete::iterative::vm::VmDelete>::visit_capacity': 5,
    '<rum_runtime::runtime::kernel_data::structure_data::replace::vm::Part>::visit_capacity': 12,
    '<rum_runtime::runtime::options::builtins::vm::VmOptions>::visit_capacity': 1,
    '<rum_runtime::runtime::scoping::packages::PackageInstallPlan>::visit_capacity': 3,
    '<rum_runtime::runtime::session::guest_loading::file::GuestFileTransaction>::visit_vm_capacity': 2,
    '<rum_runtime::runtime::session::guest_loading::scope::GuestCallerStack>::visit_vm_capacity': 2,
    '<rum_runtime::runtime::session::guest_loading::script::vm::FileCursor>::visit_capacity': 6,
    '<rum_runtime::runtime::session::session_helpers::EvaluationRollbackSnapshot>::visit_vm_capacity': 10,
    '<rum_runtime::runtime::session::session_helpers::vm_capacity::LoaderTags as rum_runtime::runtime::suspension::trace::FrameRootTrace>::trace_roots': 1,
    '<rum_runtime::runtime::session::session_state::LoaderSnapshot>::native_key_bytes::{closure#0}': 2,
    '<rum_runtime::runtime::session::session_state::LoaderSnapshot>::visit_vm_capacity': 7,
    '<rum_runtime::runtime::suspension::typed::entry::EntryRef>::allocation_bytes': 1,
    '<rum_runtime::runtime::suspension::typed::entry::EntryRef>::trace_roots': 2,
    '<rum_runtime::runtime::tree_walkers::post_order::PostOrderPathTraversal>::vm_visit_capacity': 3,
    '<rum_runtime::runtime::vm::boundary::Receiver as rum_runtime::runtime::suspension::trace::FrameRootTrace>::trace_roots': 1,
    '<rum_runtime::runtime::vm::bytecode::Program>::visit_template_capacity': 2,
    '<rum_runtime::runtime::vm::bytecode::guards::Guards>::visit_capacity': 2,
    '<rum_runtime::runtime::vm::cycles::Active>::visit_capacity': 3,
    '<rum_runtime::runtime::vm::feedback::Feedback>::visit_capacity': 1,
    '<rum_runtime::runtime::vm::feedback::Feedback>::visit_capacity::vector::<rum_core::expr::Expr>': 1,
    '<rum_runtime::runtime::vm::feedback::Feedback>::visit_capacity::vector::<usize>': 1,
    '<rum_runtime::runtime::vm::guest::Op>::visit_capacity': 3,
    '<rum_runtime::runtime::vm::machine::Machine>::visit_payload': 3,
    '<rum_runtime::runtime::vm::machine::Machine>::visit_payload::vector::<(usize, usize, rum_core::expr::Expr)>': 1,
    '<rum_runtime::runtime::vm::machine::Machine>::visit_payload::vector::<(usize, usize, rum_runtime::runtime::vm::control::Held)>': 1,
    '<rum_runtime::runtime::vm::machine::Machine>::visit_payload::vector::<(usize, usize, usize)>': 1,
    '<rum_runtime::runtime::vm::machine::Machine>::visit_payload::vector::<rum_core::expr::Expr>': 1,
    '<rum_runtime::runtime::vm::machine::Machine>::visit_payload::vector::<rum_runtime::runtime::vm::bytecode::Block>': 1,
    '<rum_runtime::runtime::vm::machine::Machine>::visit_payload::vector::<rum_runtime::runtime::vm::bytecode::Definition>': 1,
    '<rum_runtime::runtime::vm::machine::Machine>::visit_payload::vector::<rum_runtime::runtime::vm::bytecode::Instruction>': 1,
    '<rum_runtime::runtime::vm::machine::Machine>::visit_payload::vector::<rum_runtime::runtime::vm::bytecode::Parameter>': 1,
    '<rum_runtime::runtime::vm::machine::Machine>::visit_payload::vector::<rum_runtime::runtime::vm::frames::Frame>': 1,
    '<rum_runtime::runtime::vm::machine::Machine>::visit_payload::vector::<rum_runtime::runtime::vm::machine::levels::Return>': 1,
    '<rum_runtime::runtime::vm::machine::Machine>::visit_payload::vector::<usize>': 1,
    '<rum_runtime::runtime::vm::machine::meter::Meter>::visit_capacity': 1,
    '<rum_runtime::runtime::vm::machine::settled::Settled>::visit_capacity': 3,
    '<rum_runtime::runtime::vm::machine::settled::dependencies::Proof>::visit_capacity': 2,
    '<rum_runtime::runtime::vm::prepared::Prepared>::visit_capacity': 3,
    '<rum_runtime::runtime::vm::profile::Parked as rum_runtime::runtime::suspension::trace::FrameRootTrace>::trace_roots': 2,
    '<rum_runtime::runtime::vm::profile::plan::Plan>::visit_capacity': 3,
    '<rum_runtime::runtime::vm::reconstruct::Reconstruction>::visit_capacity': 5,
    '<rum_runtime::runtime::vm::reconstruct::all_matches::Collection>::visit_capacity': 6,
    '<rum_runtime::runtime::vm::reconstruct::choices::Branches>::visit_capacity': 3,
    '<rum_runtime::runtime::vm::reconstruct::collect::Collect>::visit_capacity': 2,
    '<rum_runtime::runtime::vm::reconstruct::definitions::Matched>::visit_capacity': 1,
    '<rum_runtime::runtime::vm::reconstruct::definitions::Scan>::visit_capacity': 2,
    '<rum_runtime::runtime::vm::reconstruct::keys::Keys>::visit_capacity': 6,
    '<rum_runtime::runtime::vm::reconstruct::library::LibraryCall>::visit_capacity': 1,
    '<rum_runtime::runtime::vm::reconstruct::matching::Test>::visit_capacity': 7,
    '<rum_runtime::runtime::vm::reconstruct::partitions::Partitions>::visit_capacity': 2,
    '<rum_runtime::runtime::vm::reconstruct::rewrite::Rewrite>::visit_capacity': 4,
    '<rum_runtime::runtime::vm::reconstruct::rewrite::Task>::visit_capacity': 1,
    '<rum_runtime::runtime::vm::reconstruct::rewrite::scan::Plan>::visit_capacity': 3,
    '<rum_runtime::runtime::vm::retirement::Trial as rum_runtime::runtime::suspension::trace::FrameRootTrace>::trace_roots': 2,
    '<rum_runtime::runtime::vm::retirement::Trial>::visit_capacity': 1,
    '<rum_runtime::runtime::vm::scope::Scope>::visit_capacity': 5,
    '<rum_runtime::runtime::vm::scope::bindings::Bindings>::visit_capacity': 3,
    '<rum_runtime::runtime::vm::scope::bindings::Restore>::visit_capacity': 2,
    'rum_runtime::runtime::session::session_helpers::vm_capacity::messages::<&alloc::vec::Vec<rum_runtime::runtime::model::messages::RuntimeMessage>>': 3,
    'rum_runtime::runtime::session::session_helpers::vm_capacity::messages::<core::iter::adapters::map::Map<core::slice::iter::Iter<(rum_runtime::runtime::model::output_log::OutputStamp, rum_runtime::runtime::model::messages::RuntimeMessage)>, <rum_runtime::runtime::model::output_log::OutputLog<rum_runtime::runtime::model::messages::RuntimeMessage>>::iter::{closure#0}>>': 3,
    'rum_runtime::runtime::session::session_helpers::vm_capacity::output::<(rum_runtime::runtime::model::messages::TraceEvent, usize)>': 1,
    'rum_runtime::runtime::session::session_helpers::vm_capacity::output::<alloc::string::String>': 1,
    'rum_runtime::runtime::session::session_helpers::vm_capacity::output::<rum_runtime::runtime::model::messages::RuntimeMessage>': 1,
    'rum_runtime::runtime::session::session_helpers::vm_capacity::strings': 1,
    'rum_runtime::runtime::vm::bytecode::module_template::visit_block_capacity': 1,
    'rum_runtime::runtime::vm::bytecode::module_template::visit_block_capacity::vector::<(usize, usize, rum_core::expr::Expr)>': 1,
    'rum_runtime::runtime::vm::bytecode::module_template::visit_block_capacity::vector::<(usize, usize, rum_runtime::runtime::vm::control::Held)>': 1,
    'rum_runtime::runtime::vm::bytecode::module_template::visit_block_capacity::vector::<rum_runtime::runtime::vm::bytecode::Instruction>': 1,
    'rum_runtime::runtime::vm::bytecode::module_template::visit_block_capacity::vector::<rum_runtime::runtime::vm::bytecode::Parameter>': 1,
    'rum_runtime::runtime::vm::bytecode::module_template::visit_block_capacity::vector::<usize>': 1,
    'rum_runtime::runtime::vm::machine::settled::dependencies::guards::visit_capacity': 3,
    'rum_runtime::runtime::vm::reconstruct::choices::visit_tests': 1,
    'rum_runtime::runtime::vm::reconstruct::library::visit': 2,
    'rum_runtime::runtime::vm::reconstruct::matching::visit_arg_storage::<alloc::collections::vec_deque::iter::Iter<rum_runtime::runtime::session::session_state::MatcherArg>>': 1,
    'rum_runtime::runtime::vm::reconstruct::matching::visit_arg_storage::<core::slice::iter::Iter<rum_runtime::runtime::session::session_state::MatcherArg>>': 1,
    'rum_runtime::runtime::vm::reconstruct::matching::visit_parts': 11,
    'rum_runtime::runtime::vm::resources::visit_args': 2,
    'rum_runtime::runtime::vm::scope::visit_selectors': 2,
    'rum_runtime::runtime::vm::scope::visit_vec::<(alloc::string::String, rum_core::expr::Expr)>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<(rum_core::expr::Expr, rum_core::expr::Expr)>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<(rum_core::expr::Expr, rum_core::expr::Symbol)>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<(usize, usize)>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<alloc::string::String>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<rum_core::expr::Expr>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<rum_core::expr::Symbol>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<rum_runtime::runtime::debug_tools::trace::filter::state::TraceFilterLevel>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<rum_runtime::runtime::kernel_data::control_data::exceptions::ExceptionHandler>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<rum_runtime::runtime::model::definitions::DownValue>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<rum_runtime::runtime::model::definitions::SubValue>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<rum_runtime::runtime::model::definitions::UpValue>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<rum_runtime::runtime::model::messages::RuntimeMessage>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<rum_runtime::runtime::model::messages::TraceEvent>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<rum_runtime::runtime::model::ordered::Occurrence>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<rum_runtime::runtime::model::session::EvaluationStackEntry>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<rum_runtime::runtime::model::session::ModuleActivation>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<rum_runtime::runtime::options::OptionValueScope>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<rum_runtime::runtime::scoping::packages::SourceUnit>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<rum_runtime::runtime::session::session_state::ContextFrame>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<rum_runtime::runtime::session::session_state::MonitorScope>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<rum_runtime::runtime::session::session_state::ReapBucket>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<rum_runtime::runtime::session::session_state::ReapBucketGroup>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<rum_runtime::runtime::session::session_state::ReapScope>': 1,
    'rum_runtime::runtime::vm::scope::visit_vec::<std::path::PathBuf>': 1,
}


def owner_nodes(graph):
    roots = {n for n in graph.nodes if n.file in ORIGINS or n.label == COMPANION}
    # The Q3 root-lending fix added drive's synchronous guest-call closure.
    # The saved FoldList adds its driver and lending closure. Transfer
    # uses the existing named FeedbackAnswer constructor directly.
    require(len(roots) == 28, f'owner population {sorted(map(str, roots))}')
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
    effects = {n.label for n in sync
               if n.label in MACHINE_PORTS or (n.local() and n.indirect)}
    require(not effects, f'effect or indirect call in synchronous stage {sorted(effects)}')
    # A synchronous step may touch the retained-cursor admission ports only
    # through the two step ops. The freeze, re-establishment, successor
    # transfer and the drive scope sit at real owner boundaries instead,
    # so reaching any of them from a step is an escape.
    reached = {n.label for n in sync} & RETAINED_PORTS
    require(reached <= STEP_PORTS, f'admission port in synchronous stage {reached}')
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
    dynamic.update(SUFFIX_TRACE_CALLS)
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
            # __rust_try is the compiler-generated personality shim behind
            # the lending publication's catch_unwind boundary; it has no
            # source location. The Screen keeps every pinned item free of
            # catch_unwind, so the shim is reachable only through the
            # publication helper itself.
            require((n.file and not n.file.endswith(tuple(ORIGINS)))
                    or n.label == '__rust_try', f'missing origin {n}')
    require(not dynamic, f'missing visitor {dynamic}')
    library(reach, sync, PORTS)
    check_shapes(graph, reach)
    print('graph', len(reach), len(sync), len(edges), signature(edges), sep='\t')

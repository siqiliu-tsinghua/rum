"""Resolve every owner rule's effectful operand and concrete slot adapter.

A matching identifier in a syntax tree does not prove its binding. Require
these edges in addition to equality of the complete lowered call graph.
"""
from collections import defaultdict
from catalog import COMPANION, PREPARED
from ir import FEEDBACK, SESSION, require

ACCOUNTING = '<rum_runtime::runtime::accounting_mode::AccountingContext>::'
FRAME = 'rum_runtime::runtime::accounting_mode::continuation::AccountedCompoundFrame'
SUSP = 'rum_runtime::runtime::suspension::'
TYPED = SUSP + 'typed::'
EXPR = 'rum_core::expr::Expr'
ANSWER = PREPARED + 'FeedbackAnswer'
CURSOR = f'<{PREPARED}Prepared>::'


def transitions(graph, handlers):
    edges = defaultdict(set)
    for node in graph.nodes:
        if node.local():
            edges[node.label].update(t.label for t in node.edges if t.local())

    def bind(caller, *targets):
        for callee in targets:
            require(callee in edges[caller],
                    f'missing binding {caller} -> {callee} among {sorted(edges[caller])}')

    # Tail through the companion and context, Continue at compound_from.
    insert = SESSION + f'insert_suspension_frame::<{FRAME}>'
    resume = f'<{FRAME} as {SUSP}core::SuspensionFrame>::resume'
    bind(COMPANION, ACCOUNTING + 'compound_expression')
    bind(ACCOUNTING + 'compound_expression', ACCOUNTING + 'compound_from')
    bind(ACCOUNTING + 'compound_from', ACCOUNTING + 'evaluate', insert)
    bind(ACCOUNTING + 'evaluate', SESSION + 'evaluate')
    bind(insert, resume, SESSION + 'reserve_vm_child', SESSION + 'append_value_slot',
         SESSION + 'resume_context')
    bind(resume, ACCOUNTING + 'compound_from', f'<{SUSP}core::FrameAction>::complete')

    # All ordinary saved entries Tail to invoke; its Run(Fold) arm Tails
    # to drive only after the synchronous preparation succeeds.
    for handler in handlers:
        if handler.startswith(PREPARED):
            bind(handler, PREPARED + 'invoke')
    bind(PREPARED + 'invoke', FEEDBACK + 'folds::start',
         FEEDBACK + 'iteration::start', CURSOR + 'drive')
    bind(CURSOR + 'next', FEEDBACK + 'folds::advance', FEEDBACK + 'iteration::advance',
         SESSION + 'adopt_fold_list_step', SESSION + 'take_fold_list_result')

    # Continue with the *same* concrete witness, erased codec and receiver.
    suspend = f'<{TYPED}witness::SlotWitness<{EXPR}>>::suspend::<{ANSWER}>'
    store = SESSION + f'insert_typed_suspension_frame::<{ANSWER}>'
    erase = TYPED + f'adapter::erase::<{ANSWER}>'
    adapter = TYPED + 'adapter::'
    receive = f'<{adapter}TypedAdapter<{ANSWER}> as {adapter}ErasedFrame>::resume'
    answer = f'<{ANSWER} as {TYPED}TypedFrame>::resume'
    action = f'<{TYPED}action::TypedAction<{EXPR}>>::'
    # The root-lending fix publishes the cursor's traced roots across the one
    # synchronous child evaluation: drive binds to the lending call, and its
    # closure carries the evaluation itself.
    error = 'rum_runtime::runtime::session::session_state::EvalError'
    lend = (SESSION + f'with_lent_frame_roots::<core::result::Result<{EXPR}, {error}>, '
            f'{PREPARED}Prepared, {CURSOR}drive::{{closure#0}}>')
    bind(CURSOR + 'drive', CURSOR + 'next', lend,
         TYPED + f'witness::slot_witness::<{EXPR}>', suspend)
    bind(CURSOR + 'drive::{closure#0}', SESSION + 'evaluate')
    saved = CURSOR + 'drive_saved_fold_list'
    state = PREPARED + 'Prepared'
    bind(PREPARED + 'invoke',
         SESSION + f'with_retained_cursor::<{state}, {EXPR}, {error}, {saved}>')
    bind(saved, CURSOR + 'next', lend.replace(CURSOR + 'drive', saved), suspend,
         TYPED + f'witness::slot_witness::<{EXPR}>',
         SESSION + f'freeze_retained_cursor::<{state}, {ANSWER}>')
    bind(saved + '::{closure#0}', SESSION + 'evaluate')
    bind(answer, SESSION + f'reestablish_retained_cursor::<{state}>',
         SESSION + f'transfer_retained_cursor::<{state}, {ANSWER}, <{ANSWER}>::new>')
    bind(suspend, store)
    bind(store, erase, SESSION + 'insert_typed_erased_frame')
    bind(erase, receive)
    bind(receive, TYPED + f'channel::decode::<{EXPR}>', answer)
    bind(answer, CURSOR + 'next', action + f'evaluate::<{ANSWER}>', action + 'complete')

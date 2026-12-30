"""Inject two type-correct lost continuations behind the source gate.
Require BOTH the frozen E1 witness and a real second-prompt failure.
Run only these four tests in the copy. Never recursively run this gate.
"""
import os
from ir import RUNTIME, STDLIB, require

PREFIX = 'oracle::coverage::result_boundary::'
REPLAY = 'replay::e1_variants_and_abandonment_on_native_routes'
SEQUENCE = 'routes::accounted_sequence_keeps_the_suffix'
FOLD = 'routes::saved_fold_keeps_the_suffix'
PREDICATE = 'routes::saved_nest_while_list_predicate_keeps_the_history'
TESTS = (SEQUENCE, FOLD, PREDICATE, REPLAY)
SAVE = '''crate::resume_or_suspend!(insert self.session, AccountedCompoundFrame {
                        args: args.clone(),
                        index,
                        shadow: self.shadow.clone(),
                    });'''


def observe(cargo, label, failed=(), symptoms=()):
    result = cargo('test', '--no-fail-fast', '--test', 'suspension_oracle',
                   '--', '--exact', *(PREFIX + t for t in TESTS))
    transcript = result.stderr + '\n' + result.stdout
    expect = 'FAILED' if failed else 'ok'
    verdict = f'test result: {expect}. {4-len(failed)} passed; {len(failed)} failed; 0 ignored'
    require(result.returncode == (101 if failed else 0) and verdict in transcript, transcript)
    for t in TESTS:
        status = 'FAILED' if t in failed else 'ok'
        require(f'test {PREFIX}{t} ... {status}' in transcript, transcript)
    for message in symptoms:
        require(message in transcript, transcript)
        line = next(l for l in transcript.splitlines() if message in l)
        print('witness', label, line.split('\t')[0], sep='\t')
    print('semantic', label, verdict, sep='\t')


def controls(cargo, mutant):
    os.environ['RUSTFLAGS'] = ''
    # With one thread, streaming splits the test name from its status.
    # Let libtest capture output and replay the failed assertions below.
    os.environ.pop('RUST_TEST_NOCAPTURE', None)
    observe(cargo, 'control')
    with mutant(RUNTIME + 'accounting_mode/continuation.rs', SAVE, ''):
        observe(cargo, 'sequence', (SEQUENCE, REPLAY), (
            'E2 CompoundExpression lost second wait in Demand',
            'D1 transcript mismatch CompoundExpression.sequence',
        ))
    with mutant(STDLIB + 'functional_ops/feedback/prepared.rs',
                'return witness.suspend(s, request, FeedbackAnswer::new(cursor));',
                'let _ = witness; return Err(EvalError::InputRequired { request });'):
        observe(cargo, 'feedback', (FOLD, PREDICATE, REPLAY), (
            'E2 Fold lost second wait in Demand',
            'E2 NestWhileList lost second wait in Demand',
            'D1 transcript mismatch Fold.callback',
        ))
    observe(cargo, 'restored')

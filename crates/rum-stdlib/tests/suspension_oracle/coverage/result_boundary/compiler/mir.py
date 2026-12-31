"""Independent MIR witnesses for callback flow and macro expansions.

The call graph follows concrete instances. MIR also retains a generic function
with no current monomorphizations, and shows the actual Rust slot types,
pattern arms and assignments after expansion.
"""
import re

from catalog import PREPARED, constructors, signature
from ir import require

# Positions and allocation numbers are compilation-local. Preserve types,
# locals, branch targets, operands, constants, drops and unwind paths.
SPAN = re.compile(r'\.rs:\d+:\d+(?:: \d+:\d+)?')
ALLOC = re.compile(r'\balloc\d+\b')
ABI = re.compile(r"for<[^>]+> fn\(&'\w+ mut [\w:]*(?:Session|AccountingContext)"
                 r"[^)]*SharedArgs[^)]*\) -> [^;\n]*EvalError")
PREP = 'functional_ops::feedback::'
FOLDS = PREP + 'folds::'
ITER = PREP + 'iteration::'


def bodies(path):
    lines = None
    with path.open() as stream:
        for line in stream:
            if line.startswith(('fn ', 'static ', 'const ')):
                lines = [line]
            elif lines is not None:
                lines.append(line)
                if line.startswith('}'):
                    yield lines
                    lines = None


def normalize(code):
    return ALLOC.sub('alloc#', SPAN.sub('.rs', code))


def single(code, pattern, name):
    matches = re.findall(pattern, code)
    require(len(matches) == 1, f'expansion {name}: {pattern} found {len(matches)}')
    return matches[0]


def sequence(code):
    actual = single(code, r"(_\d+) = accounting_mode::AccountingContext::<'_>::evaluate\(", 'child')
    require(f'discriminant({actual})' in code and f'{actual} as Err' in code, 'sequence result')
    frame = single(code, r"(_\d+) = AccountedCompoundFrame \{ args: move _\d+, "
                   r"index: copy _\d+, shadow: move _\d+ \};", 'sequence payload')
    saved = single(code, r"::insert_suspension_frame::<AccountedCompoundFrame>"
                   r"\(copy _\d+, move (_\d+)\)", 'resume_or_suspend!')
    require(frame == saved, 'sequence wrong frame')


def drive(code):
    # The child evaluation is published through the lending call: the cursor
    # Arc is lent, the closure captures only the guest expression, and the
    # witness borrows the produced result exactly as before.
    actual = single(code, r"(_\d+) = .*Session>::with_lent_frame_roots::<"
                      r"Result<rum_core::Expr, rum_runtime::EvalError>, "
                      r"Prepared, \{closure@crates/rum-stdlib/src/"
                      r"functional_ops/feedback/prepared\.rs\}>\(", 'prepared child')
    single(code, r"\{closure@crates/rum-stdlib/src/functional_ops/feedback/"
                r"prepared\.rs\} \{ expr: move _\d+ \};", 'lending closure')
    witness = single(code, r"slot_witness::<rum_core::Expr>\(copy (_\d+)\)", 'produced witness')
    require(f'{witness} = &{actual};' in code and f'discriminant({actual})' in code,
            'detached witness')
    single(code, r"SlotWitness::<rum_core::Expr>::suspend::<FeedbackAnswer>\(", 'feedback slot')


def cursor(code):
    # Start has a dynamic Batch variant. Both reachable starts can only
    # construct Done or Run(Fold). No indirect batch driver or drop is used.
    fold = single(code, r"(_\d+) = .*Cursor::Fold\(move _\d+\);", 'cursor')
    run = single(code, r"::Start::Run\(move (_\d+)\);", 'start')
    require(fold == run, 'feedback cursor target')


def initializers(units):
    # Unused constants and statics need not have any LLVM caller. Permit
    # only the promoted spec arrays and the constants borrowing those arrays.
    values = []
    for crate in ('rum_runtime', 'rum_stdlib'):
        path = units[crate].with_suffix('.mir')
        tables = {table for table, _, _ in constructors(crate, path).values()}
        tables.update(t.split('::promoted')[0] for t in list(tables))
        for lines in bodies(path):
            if lines[0].startswith('fn '):
                continue
            if any('fn(' in line and ABI.search(line) for line in lines):
                table = lines[0].split(': ')[0]
                require(table in tables, f'callback initializer {table} in {crate}')
                values.append(normalize(crate + ' ' + ''.join(lines)))
    return values


def check_mir(units, handlers):
    constants = initializers(units)
    print('initializers', len(constants), signature(constants), sep='\t')
    expansions, callbacks, watched = [], [], []
    wrappers = {p.split('::')[-1] for p in handlers if p.startswith(PREPARED)}
    for crate in ('rum_runtime', 'rum_stdlib'):
        for lines in bodies(units[crate].with_suffix('.mir')):
            header = lines[0]
            name = header.split('(')[0]
            if header.startswith('fn '):
                # Include consumption as well as declarations. Changing
                # what a site does with its pointer need not change its type.
                if any('fn(' in line and ABI.search(line) for line in lines):
                    callbacks.append(normalize(crate + ' ' + ''.join(lines)))
            # Check generated abandon and tracing implementations as well
            # as the input expressions, wrappers, both starts and resumes.
            if crate == 'rum_runtime':
                selected = ('accounting_mode/continuation.rs:' in name or
                            'accounting_mode/mod.rs:' in name and
                            name.endswith(('::evaluate', '::compound_expression')))
            else:
                selected = (
                    'feedback/prepared.rs:' in name or
                    name.removeprefix('fn ').split('::')[-1] in wrappers or
                    name in ('fn invoke', 'fn eval_accounted_compound_expression') or
                    name.startswith(('fn ' + FOLDS, 'fn ' + ITER, 'fn ' + PREP + 'advance')))
            if not selected:
                continue
            code = normalize(''.join(lines))
            expansions.append(code)
            if name.endswith('::compound_from'):
                sequence(code)
                watched.append('sequence')
            elif name.endswith('::drive'):
                drive(code)
                watched.append('drive')
            elif name.endswith('::drive_saved_fold_list'):
                drive(code)
                single(code, r"::freeze_retained_cursor::<Prepared, FeedbackAnswer>\(", 'freeze')
                watched.append('saved-drive')
            elif 'feedback/prepared.rs:' in name and name.endswith('::resume'):
                single(code, r"Option::<std::sync::Arc<Prepared>>::take\(", 'one-shot')
                single(code, r"TypedAction::<rum_core::Expr>::evaluate::<FeedbackAnswer>\(",
                       'feedback successor')
                watched.append('resume')
            elif name in ('fn ' + FOLDS + 'start', 'fn ' + ITER + 'start'):
                cursor(code)
                watched.append('cursor')
    require(sorted(watched) == ['cursor', 'cursor', 'drive', 'resume', 'saved-drive', 'sequence'],
            f'MIR root census {watched}')
    print('expanded', len(expansions), signature(expansions), sep='\t')
    print('callbacks', len(callbacks), signature(callbacks), sep='\t')

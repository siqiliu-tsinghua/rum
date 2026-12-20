# Rust file sizes and split plans — 2026-12-20

This is the cleanup queue behind [TODO.md](../../TODO.md), not a record of
completed splits. Apply the [organization guidelines](../code-organization-guidelines.md):
test debt first, then the seven non-test files below; assess the remaining
20–35k implementation files on touch.

## Working-tree snapshot

At `2a72518f`, **1,774 Rust files / 453,712 lines**. Of those files, 547 are
≥10k characters, 147 are ≥20k and 12 are >35k (seven non-test, five test-like).
Of **853 test-like files**, 109 are ≥15k, 18 are ≥25k and three are >45k.
Counts are cumulative; 1k = 1,000 Unicode characters, not bytes.

The clean checkout is the proxy for tracked `.rs` files: enumerate from the
repository root, pruning `.git`, `.temp` and `target` at every depth. This is
not an index query; extra source files outside those directories would count.
Count LF characters for lines and whole files for the census. “Test-like” is
only a path heuristic: a `tests/` component or lowercase `test` anywhere in
the filename. It includes support files and doesn't detect inline tests.
Reproduce with:

```sh
python3 - <<'PY'
import os
from pathlib import Path

rows = []
for root, dirs, files in os.walk('.'):
    dirs[:] = [d for d in dirs if d not in {'.git', '.temp', 'target'}]
    for name in files:
        if name.endswith('.rs'):
            p = Path(root, name)
            text = p.read_bytes().decode('utf-8')
            test = 'tests' in p.parts or 'test' in name
            rows.append((len(text), text.count('\n'), str(p), test))
print('files, lines:', len(rows), sum(r[1] for r in rows))
print('>=10k, >=20k, >35k:', *(sum(r[0] >= n for r in rows) for n in (10000, 20000, 35001)))
tests = [r for r in rows if r[3]]
print('test-like, >=15k, >=25k, >45k:', len(tests),
      *(sum(r[0] >= n for r in tests) for n in (15000, 25000, 45001)))
for chars, lines, path, test in sorted(rows, reverse=True):
    if chars > 35000:
        print(chars, lines, 'test-like' if test else 'non-test', path)
PY
```

## Rules for every split

“Immediate” means the next dedicated cleanup, not a change to the v0.4.1
release candidate. Sizes below estimate the current text assigned to each
target, before import and visibility adjustments. Keep a cohesive decision
table or loop together rather than cutting it at 10k.

- Move whole bodies **verbatim**. No renames, signature edits, new wrappers or
  behavior changes. Use Rust modules and re-export the old surface from the
  facade. Preserve effective visibility with the narrowest necessary scope
  (`pub(super)` first). Keep the new module dependencies acyclic (a DAG);
  arrows below mean “depends on”.
- Compare test lists before and after (`cargo test -- --list` for the affected
  packages, identical names modulo module prefixes). Pair moved source sites
  with their original ownership, retention, typed-slot and profiler evidence;
  a path change must not take a body out of coverage.
- Gate hot-path moves with a base/candidate `scripts/core-language-microbench.sh`
  A/B, comparing every `timings.tsv` label, including same-tier neighbors.
  Check stack depth, pause/resume and observer behavior independently of timing.

## Test-like files over 45k

- [frame_root_trace/derived_inventory.rs](../../crates/rum-runtime/src/runtime/tests/frame_root_trace/derived_inventory.rs)
  (178,973 chars / 1,692 lines) — **data exception**. These are expected
  arrays, not test bodies. Keep the globally sorted trace and pure-abandon
  populations intact for exact comparison with discovery. At the next inventory
  format change separate those two inventories from fixture and VM retirement
  lists; prove sorted row identity, not just test-name identity.
- [retention_closure/census/tests.rs](../../crates/rum-stdlib/src/tests/retention_closure/census/tests.rs)
  (66,698 / 1,294) — keep the production rejection test and its option-route
  baseline together. Split unresolved/ambiguous roots, prepared targets,
  dynamic scope, reconstruction/comparison, loops/lazy and package/retirement
  edge checks by family. Keep the baseline test's full path used by `TODO.md`.
- [profiling/tests/evaluator.rs](../../crates/rum-runtime/src/runtime/profiling/tests/evaluator.rs)
  (50,257 / 1,439) — separate leaf/argument closure and site-table checks,
  context ownership/reentrancy, host entry routes, nested callback handoff,
  and paused-carrier reset/rollover under a cap. Share session factories and
  row assertions in local support, not across unrelated suites.

Watch [profiling/tests/control.rs](../../crates/rum-runtime/src/runtime/profiling/tests/control.rs)
(37,094 / 1,219) and [tests/frame_root_trace.rs](../../crates/rum-runtime/src/runtime/tests/frame_root_trace.rs)
(36,879 / 871); neither crosses the test debt threshold.

## Non-test split maps

### [vm/machine/run.rs](../../crates/rum-runtime/src/runtime/vm/machine/run.rs) — 67,202 chars / 1,303 lines

**Temporary exception until the next dispatch design.** Apart from
`literal_stable`, this is one hot method, `Machine::run`. Its instruction
arms share a borrowed code frame, labeled turn exits and a common push
site for `next_frame`. They are not movable functions. Review and measure
an in-place extraction separately: preserve the distinction between continuing
a simple run, starting a checked turn, pushing a frame and returning to the
caller. Only then move those helpers verbatim. Keep both `finish_levels` calls in `run.rs`
(the source-order check in `resume_evaluation_context.rs`) and verify the
bounded run, poll count and typed-slot successors. The driver calls the
handlers; handlers must not recursively enter `run`.

| Target | Responsibility | Approx. |
| --- | --- | ---: |
| `run.rs` | Wake/turn checks, completion and redirect, simple issue including literal/finish fast paths, shared push and return | 19.6k |
| `run/returns.rs` | Literal, Each, native return and Feedback/Prepared/Reconstruct/Library cursor turns | 10.0k |
| `run/scope_turn.rs` | Hosted delivery, own-value recheck, counted/named iterator rearm and scope resume | 11.1k |
| `run/guest_ops.rs` | Guest arms that always call `issue_cold`, from Function through DispatchPrepared | 13.4k |
| `run/checked_ops.rs` | Non-batched instructions from List through Reject: calls, guards, residuals and tracing | 13.1k |

### [vm/guest/mod.rs](../../crates/rum-runtime/src/runtime/vm/guest/mod.rs) — 58,592 chars / 1,535 lines

**Immediate, tests first.** Moving the inline test module removes 14,097
characters, leaving 44,495 before the module declaration. The hot file still
mixes stability proofs, frame creation and route execution. Keep `Op` at its
inventoried path. Issue → arguments; issue and completion → expression entry
→ literals → stability. Extend the dynamic-scope census's explicit
`/vm/guest/mod.rs` selection to follow the moved bodies before comparing it.

| Target | Responsibility | Approx. |
| --- | --- | ---: |
| `tests.rs` | System identity, canonical association, Pattern/Blank stability and numeric-call tests | 14.1k |
| `mod.rs` | `Op` and capacity, exports, rule/expression and call-stage pushes, user calls and parsed replies | 8.7k |
| `stability.rs` | Shallow and iterative `stable_data`, attribute checks and symbol-free `closed_data` | 8.3k |
| `literals.rs` | Hostable shapes and delivery checks, canonical association and plain-list predicates | 7.8k |
| `arguments.rs` | `Code` methods for fold, feedback and argument frames; System head admission, normalization and splicing | 7.8k |
| `issue.rs` | Primitive and prepared dispatch, including direct association vs feedback | 8.2k |
| `completion.rs` | Pass counting, flat-scalar proof and `finish_call` trace/re-evaluation decision | 3.6k |

### [profiling/logical/mod.rs](../../crates/rum-runtime/src/runtime/profiling/logical/mod.rs) — 50,353 chars / 1,532 lines

**Temporary exception through the LP/typed-slot trim review or next phase
change, whichever comes first.** The established phase catalog shares a
file with feature-gated probes and hot entry gates. Separate retained code
from probes before adding phases; don't delete evidence as part of a move.
Use one `lifecycle/` subtree (already 19 children under `logical/`). The stack
uses the key table and timing adapters; timing → results → call → boundary.
Keep the `resume_profile_configured` gate shape and remeasure `drive_input_request`.

| Target | Responsibility | Approx. |
| --- | --- | ---: |
| `mod.rs` | Facade, shared `CallInner` and phase TLS for sibling users, Frontier, resume gates and test module wiring | 4.4k |
| `lifecycle/mod.rs` | `ProfileBoundary` storage, ownership/policy, completion, abandonment, Drop and VM segment restoration | 7.8k |
| `lifecycle/call.rs` | Call start and owner selection, segment finish, pause/retain, VM park and Drop | 4.4k |
| `lifecycle/keys.rs` | Keep the 50 `PhaseKey` variants, ordered table, name round-trip and adopted-site policies together | 10.7k |
| `lifecycle/timing.rs` | Session phase entry and adopted definition-rule timing token creation/recording | 4.0k |
| `lifecycle/results.rs` | `PhaseCompletion`, typed result finishes and raw `Slot` observation | 7.8k |
| `lifecycle/stack.rs` | Open/take/complete the phase LIFO, stash paused boundaries and publish at the consumer | 5.4k |
| `lifecycle/test_api.rs` | Lease, span, row, reason and pause accessors under their existing test **and feature** gates | 6.0k |

### [profiling/logical/epoch.rs](../../crates/rum-runtime/src/runtime/profiling/logical/epoch.rs) — 42,242 chars / 1,407 lines

**Immediate.** The process-wide current slot and reset protocol are distinct
from per-epoch record and event indexes. Keep each admission wrapper with
its `_admitted` implementation. Retention → records → retirement; current
and events also use retirement. Preserve the explicit data-lock drops before
fault/retire and the record-state unlock before `input_required_admitted`.

| Target | Responsibility | Approx. |
| --- | --- | ---: |
| `epoch.rs` | `Epoch`/`Data`, IDs, construction, validity, budget claims and existing `snapshot` wiring | 6.1k |
| `epoch/current.rs` | Current slot, sticky creation failure, publication identity, reset/lease drain, session drop and summary | 10.3k |
| `epoch/events.rs` | Check event birth, accumulate synchronous deltas and copy rows for publication/tests | 4.7k |
| `epoch/records.rs` | Open/close and settle records, validate parent ownership, inspect and fetch paths | 8.4k |
| `epoch/retention.rs` | Input/pause accounting, silent retention and deferred-definition handoff by owner and generation | 7.2k |
| `epoch/retirement.rs` | Epoch invalidation, instrumentation faults and owner-specific abandonment | 5.5k |

### [session/session_requests.rs](../../crates/rum-runtime/src/runtime/session/session_requests.rs) — 36,491 chars / 947 lines

**Immediate: ticket/checkpoint boundary.** One `Session` impl currently
interleaves cancellation authority and output accounting with the drivers.
Drivers → tickets → checkpoint. Only an installed or promoted generation
confers admission ownership; moving a pending report must not finish a
foreign ticket. Keep the published prefix before abandonment, and keep
`Batch` parked when only `Resumable` can wake. Recheck the host payload
ledger's input and file API sites as well as cancellation and output tests.

| Target | Responsibility | Approx. |
| --- | --- | ---: |
| `session_requests.rs` | Facade, completion, syntax/lowering, indentation and inspection requests | 3.4k |
| `session_requests/checkpoint.rs` | Output marks, pending report take/store, channel publication, message-list cuts and response assembly | 9.1k |
| `session_requests/tickets.rs` | Admission owner, overlap, accepted finishes, value vs file cancellation and terminal owner assertions | 9.8k |
| `session_requests/eval.rs` | Source and expression entry, including accepted tickets and VM evaluation from a checkpoint | 5.2k |
| `session_requests/resume.rs` | Input vs instruction wake, cancellation races, re-suspension and finalization | 4.8k |
| `session_requests/batch.rs` | Script/file entry, retained output and source-aware failures | 4.3k |

### [vm/scope/mod.rs](../../crates/rum-runtime/src/runtime/vm/scope/mod.rs) — 36,244 chars / 949 lines

**Immediate, with hot-path A/B.** The scope protocol, phase dispatch and
machine unwinder have different reasons to change. Keep `Retirement` and
its exhaustive `restore` together in `mod.rs`: `frame_root_trace/vm_protocol.rs`
reads both there. Unwind → resume and entry; resume → ownership. Keep
`scope_step` and `start_load` together because each can call the other.
Trace the LP01 producer rows to the new `profile_child` site.

| Target | Responsibility | Approx. |
| --- | --- | ---: |
| `mod.rs` | `Next`, `Scope`, `Phase`, `Retirement`, output boundary/restore, exports and test accessors | 8.7k |
| `routes.rs` | Family/support tables, status check and `start` delegation to the existing family modules | 4.1k |
| `ownership.rs` | Capacity visitors and `Phase::retirement` guard selection | 4.6k |
| `resume.rs` | Iterator block transfer/release, GC caller roots, result/fault routing, own-value decline and child profile key | 8.3k |
| `entry.rs` | `scope_step`, hosted vs compiled children, Module templates, iterator code and loader entry | 6.8k |
| `unwind.rs` | `Machine::raise`: level and frame unwinding, return interception and scope recovery | 3.9k |

### [structure_ops/ordering_sets.rs](../../crates/rum-stdlib/src/structure_ops/ordering_sets.rs) — 35,994 chars / 1,145 lines

**Immediate.** Structural order is shared by sorting and sets, but collecting
sort keys and scanning a `SameTest` candidate have separate continuations.
Keep the existing `vm.rs`, `vm_set.rs` and `suspended.rs` consumers. Sort and
sets → common input/order helpers; sets → SameTest scan. Put the frozen
SortBy loops with the frames that call them, not back in the fresh driver.
Check the seven `resume_or_suspend!` sites (M0192–M0198) after the move.

| Target | Responsibility | Approx. |
| --- | --- | ---: |
| `ordering_sets.rs` | Facade, shared entry/completion and set-state types, trace assertions and exports | 2.3k |
| `ordering_sets/order.rs` | Structural atom/call/slice comparison and sorted uniqueness | 2.1k |
| `ordering_sets/inputs.rs` | Head/shape diagnostics, Union memory projection, SameTest options and SortBy key forms | 5.5k |
| `ordering_sets/sets.rs` | Union/Intersection/Complement drivers and adaptive memo/index membership | 8.6k |
| `ordering_sets/same_test.rs` | Scan, deduplicate and advance membership phases shared with the VM cursor | 7.4k |
| `ordering_sets/sort.rs` | Sort/SortBy entry, normal ordering and fresh key loops with or without a comparator | 5.9k |
| `ordering_sets/resume_frames.rs` | Add frozen/persistent SortBy key resumption to the existing frame callbacks | +4.1k (10.3k total) |

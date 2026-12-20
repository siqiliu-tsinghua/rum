# Run consecutive bytecodes in one VM frame

> **Status 2026-12-10.** Drafted by cdx, reviewed by the director against
> source and the archived profiles, confirmed by the user (the 2026-12-02
> plan flow). Rulings: the polling-granularity move is **accepted** —
> on-demand pause stays per instruction, and host cancel/deadline, guest
> time/memory, stack and tracing/monitor checks move to a **bounded**
> simple-run boundary; the scope is **accepted** (200-400 VM lines plus
> falsifiers, safe Rust under the VM cfg, rollback point `d36b0be2`,
> default CLI byte-identical); and it is **confirmed** that this lever
> does not close the 2x bar by itself, so the D line continues after it.
> The user also expects a further performance round after the current VM
> line, seeded by the named residuals.
>
> Director's review: every cited path and line was checked in place; the
> callgrind totals and self Ir (23.14% mq-small, 11.46% rule-rhs-deep,
> 15.33% do) and the 35.70M clone edge reproduce exactly; the 11.57% and
> 28/34/48% arithmetic is correct; the walker cadence (`INTERRUPT_POLL_MASK`
> 1023, stack stride 4) is as cited. Required additions are adopted into
> this design: (1) bound the simple run — a live interrupt/deadline poll at
> the run boundary and a cap of at most 1,024 consecutive simple
> instructions (or a poll at every jump/branch), with the mid-run
> cancel/expiry falsifier; (2) the projection is stated: a full halving of
> `Machine::run` self is -11.57% total Ir on mq-small, the >2x labels need
> 28-48% time cuts, and `do-count-null` is scope-resume-bound and is not
> expected to move here.
>
> Expected against the bar: bounded by the measured `Machine::run` self
> share, not a promise to cross 2x. No semantic result cache, no new
> engine, no observable instruction-behavior change.
>
> **Measured outcome 2026-12-10: reverted.** The design was implemented as
> ruled (14 new tests; 16 named mutants red then restored; forced oracle
> 507/507 in both hash configurations; default CLI `.text`/`.rodata`
> byte-identical to C8) and measured against this gate. Callgrind:
> mq-small total Ir 1,061,689,803 → 1,029,009,188 (−3.08%), rule-rhs-deep
> 1,418,842,597 → 1,438,741,348 (+1.40%), Do 26,769,697 → 26,968,333
> (+0.74%); issued bytecodes equal (400,009 / 300,018 / 9), and the bare
> `Push, Discard, Push` calibration reports 3 issues in both arms (4
> original turns old, 2 new). `Code::run_instructions` inlined into
> `Machine::run`, so the required summed self Ir is the new run self:
> 259.2M mq-small (+5.58%), 190.4M rule-rhs-deep (+17.1%), 4.30M Do
> (+4.89%); per issued bytecode 648.0 / 634.6, and per original turn for
> Do 1,347.1 vs 1,337.2. Isolated 4-pair old/new VM panel: overall median
> −0.05% (39 labels >1% slower, 37 >1% faster; 20 slower in 4/4, 25 faster
> in 4/4); matchq −5.9..6.2%, matcher-single −4.2..4.7% and block-init
> −5.6..6.2% all 0/4, but list, symbol-ownvalue and association helpers
> +3.0..4.9% in 4/4 and rule-rhs-deep-small +2.6% (3/4). Walker-referenced
> 4-pair panel: median +9.67% (from +9.86%), 18 labels >2x (from 17; the
> crossing label `sort-default-wide` is unstable across rounds). Aggregate
> net gain is absent, so the note's own rule applies. The implementation is
> archived at `.temp/vm-c9/reverted/` (tracked patch and untracked tarball);
> the tree is back at `c0bf0163`.

Run consecutive simple bytecodes against one borrowed frame in the existing suspension VM. Preserve instruction semantics. Semantic result caching is outside scope. `d36b0be2`, including iterator-body compilation, is the rollback point. Its walker-referenced median is +9.86%, with 17/120 labels above 2× in all four pairs. [Route-B D-bar status after `d36b0be2`](./suspension-vm-route-b-line.md)

| Archived iterator probe | Total Ir | `Machine::run` self Ir | Self share | Inclusive share |
| --- | ---: | ---: | ---: | ---: |
| mq-small (`.temp/vm-c9/cg2/cg-iterator-mq-small-new.out`) | 1,060,986,718 | 245,502,913 | 23.14% | 99.55% |
| rule-rhs-deep (`.temp/vm-c9/cg2/cg-iterator-rule-rhs-deep-new.out`) | 1,419,326,003 | 162,588,804 | 11.46% | 99.52% |
| do (`.temp/vm-c9/cg2/cg-iterator-do-new.out`) | 26,770,016 | 4,102,913 | 15.33% | 82.25% |

Iterator profiles attribute `run` to line 0. An earlier MatchQ line profile assigns 15.00M Ir to frame selection and 4.40M to opcode selection. Iterator MatchQ spends 35.70M Ir on 400,008 guest-op clones. The archived 62.48% inclusive figure covers a list literal and includes its handlers. Frame match `.temp/vm-c9/cg2/ann-mq-lines-auto.txt:10341` · opcode match `.temp/vm-c9/cg2/ann-mq-lines-auto.txt:10515` · clone edge `.temp/vm-c9/cg2/cg-iterator-mq-small-new.out:5256` · list-literal profile `.temp/vm-c9/panel/annotate-ll-incl.txt:43`

Halving MatchQ self Ir saves 11.57% of total Ir with callees fixed. Reaching 2× requires **time** cuts of 28% for `do-count-null`, 34% for `matcher-single-tiny` and 48% for `replaceall-simple`. Gains on these and the wide scans require panel evidence. Walker pairs `.temp/vm-c9/cg2/measure-summary-iterator-walkerbase.tsv`

## Dispatch and operand handling

Borrow `Code`, its block and the value vector separately. Cache the base and next completion end, retesting on jumps. Match scalar `Push`, `Local`, `Discard`, branches, empty-locals `Guest(Literal)` and scalar `FinishCall` directly. This saves frame matches and guest-op clones. Leave symbolic branch conditions in place. Short-circuiting `LogicOperand` can check the base then truncate its tail, saving a `split_off` allocation. [frames.rs:22](../../crates/rum-runtime/src/runtime/vm/frames.rs#L22) · [machine.rs:232](../../crates/rum-runtime/src/runtime/vm/machine.rs#L232) · [machine.rs:439](../../crates/rum-runtime/src/runtime/vm/machine.rs#L439) · [machine.rs:630](../../crates/rum-runtime/src/runtime/vm/machine.rs#L630) · [machine.rs:690](../../crates/rum-runtime/src/runtime/vm/machine.rs#L690)

Keep `pc`, `last_pc` and `next_completion` in the frame. Return a cold opcode’s (block ID, issued PC), end the borrows and run its handler **in the same turn**. Reacquire after calls or program mutation. Preserve live symbol and capability checks. Keep pending-scope delivery direct. `Do[Null]` takes 20,002 scope-resume calls and offers little consecutive bytecode. Keep `Vec<Instruction>`. Packed tags could shrink the fetch stride, but a payload pool adds indirection and changes charged capacities. [guest/mod.rs:222](../../crates/rum-runtime/src/runtime/vm/guest/mod.rs#L222) · [control.rs:31](../../crates/rum-runtime/src/runtime/vm/control.rs#L31) · [dispatch.rs:213](../../crates/rum-runtime/src/runtime/vm/dispatch.rs#L213) · [bytecode.rs:69](../../crates/rum-runtime/src/runtime/vm/bytecode.rs#L69) · Do scope edge `.temp/vm-c9/cg2/cg-iterator-do-new.out:6490`

## Observable boundaries

- **Walker polls.** Guest time and memory are checked at fixed-point pass entry and successful unstable return. Stable literals can return on the first pass. Unstable entry checks recursion and samples physical stack every four new depth levels. Resumed frames check physical stack again. Armed unstable entries and loop polls sample host cancel/deadline every 1,024 poll calls. [resolution.rs:361](../../crates/rum-runtime/src/runtime/resolution.rs#L361) · [eval_core/mod.rs:35](../../crates/rum-runtime/src/runtime/eval_core/mod.rs#L35) · [host poll:122](../../crates/rum-runtime/src/runtime/eval_core/mod.rs#L122) · [loop poll:150](../../crates/rum-runtime/src/runtime/kernel_data/control_data/branching_loops.rs#L150) · [resume poll:59](../../crates/rum-runtime/src/runtime/suspension/core/evaluation_context.rs#L59)
- **VM polls.** Every original turn, including completion and return, checks host cancel, host deadline, guest deadline, stack, armed memory and monitor delivery in order. Keep live interrupt polls there and at entry, `InputString` and wake. Test for absent guest time/memory limits, tracing and lexical profiling once per simple run. Otherwise take the fully checked path. The VM estimates native bytes from rounded frame depth. Reuse a successful stack check only at fixed depth and limits with empty `operand_depths` in this block. Logical recursion can depend on `last_pc`. Reclassify after cold work, frame changes and wake. Preserve physical probes at emission. [machine.rs:21](../../crates/rum-runtime/src/runtime/vm/machine.rs#L21) · [machine.rs:217](../../crates/rum-runtime/src/runtime/vm/machine.rs#L217) · [resources.rs:12](../../crates/rum-runtime/src/runtime/vm/resources.rs#L12) · [resources.rs:103](../../crates/rum-runtime/src/runtime/vm/resources.rs#L103) · [stack.rs:31](../../crates/rum-runtime/src/runtime/vm/stack.rs#L31) · [emission poll:127](../../crates/rum-runtime/src/runtime/vm/bytecode/reads.rs#L127) · [scope limit changes:90](../../crates/rum-runtime/src/runtime/vm/scope/observe.rs#L90)
- **Steps.** Consume one due completion per turn, including skipped and coincident ends. Check stability/trace only at the end PC with `start ≤ last_pc < end`. Block return requires one value and releases the block. At each opcode, check pause, record its lexical site, set `last_pc`, advance `pc`, then execute. Also check pause before occupied `Literal`, pending `Scope` and each Feedback/Prepared/Reconstruct/Library advance. `Each`, empty literal, ordinary scope return, completion and block return consume zero steps. Preserve native step suppression and post-pause stability checks. [machine.rs:234](../../crates/rum-runtime/src/runtime/vm/machine.rs#L234) · [machine.rs:393](../../crates/rum-runtime/src/runtime/vm/machine.rs#L393) · [pause.rs:81](../../crates/rum-runtime/src/runtime/vm/pause.rs#L81) · [scope/mod.rs:130](../../crates/rum-runtime/src/runtime/vm/scope/mod.rs#L130)
- **Input and retirement.** `InputRequired` leaves operands consumed and PC advanced. The nearest trial or retiring monitor retires only its child. Otherwise park one machine followed by inner-first scope guards, as for a debugger pause. Wake consumes the owner once, polls on success and pushes a value only for input. Errors unwind. Preserve per-cleanup interrupt polls, skipped counts and scope restoration on abandonment. [machine.rs:99](../../crates/rum-runtime/src/runtime/vm/machine.rs#L99) · [machine.rs:179](../../crates/rum-runtime/src/runtime/vm/machine.rs#L179) · [machine.rs:611](../../crates/rum-runtime/src/runtime/vm/machine.rs#L611) · [retirement.rs:96](../../crates/rum-runtime/src/runtime/vm/retirement.rs#L96) · [boundary.rs:49](../../crates/rum-runtime/src/runtime/vm/boundary.rs#L49) · [abandon.rs:106](../../crates/rum-runtime/src/runtime/suspension/core/abandon.rs#L106)
- **Accounting and observation.** Each memory-armed turn charges enclosing bytes, machine size, roots and capacities to `VmExecution` and enforces the limit even if the charge is unchanged. A push into spare capacity changes roots. Preserve capacities of values, frames, cursors and program storage. Restore enclosing bytes on exit or panic. Parked roots transfer to pending/resuming suspension. Preserve lexical (block, PC, depth) ranges, return/park/resume/retire outcomes, source paths, `TracePass` and monitor order. [resources.rs:38](../../crates/rum-runtime/src/runtime/vm/resources.rs#L38) · [resources.rs:92](../../crates/rum-runtime/src/runtime/vm/resources.rs#L92) · [machine.rs:79](../../crates/rum-runtime/src/runtime/vm/machine.rs#L79) · [profile.rs:116](../../crates/rum-runtime/src/runtime/vm/profile.rs#L116) · [machine.rs:716](../../crates/rum-runtime/src/runtime/vm/machine.rs#L716)

## Director’s gates

1. Callgrind both release VMs on `cg2/mq-small.rum`, `cg2/rule-rhs-deep.rum` and `panel/do.rum` under `.temp/vm-c9/`. Report total Ir, `run` self Ir and summed self Ir of `run` and extracted dispatch helpers per issued bytecode. Also normalize by original turns for Do. Use separate counting builds with trace/profile off. Calibrate a bare `Push, Discard, Push` block at three issues and four turns. Require equal old/new counts.
2. Run four isolated, alternating old/new VM pairs with `scripts/core-language-microbench.sh`. Report median paired `new/old − 1` and all four signs for every `timings.tsv` label. Fix or report hot and same-tier regressions. Recheck D separately against the walker. Require zero labels above 2× and median overhead across label medians ≤10%.
3. Force consecutive fast instructions. Compare stepped (block, PC, phase), prompts and effects across jumps, coincident completions and input. Skipping one pause must miss a stop. Replaying `InputString[]` must repeat its prompt. Inject cancel/expiry at a chosen inner turn and wake. Check error priority and the unused queued reply. Retire a `ValueQ` child and cancel again during nested `WithCleanup` abandonment. Compare caller bindings, cleanup order/skips and live/parked/released bytes.
4. Record a failing mutant and restored pass for each hoist. Reuse a stack check across a frame push or inline-depth change to miss a limit. Carry an unarmed verdict into a zero-time scope or past a memory peak before `Discard` to miss a fallback. Bypass observer guards and compare monitor events and lexical outcomes. [Stop fixtures](../../crates/rum-stdlib/tests/suspension_vm/resources.rs#L89) · [retirement fixtures](../../crates/rum-runtime/src/runtime/tests/suspension_vm/iterator_body/lifetime.rs#L103)

Estimate 200–400 VM lines plus falsifiers, all safe Rust under `cfg(any(test, feature = "suspension-vm"))`. Require byte-for-byte `cmp` equality of reproducible default walker CLI builds. Revert on semantic drift or absent measured gains. Source and archived profiles were inspected. Builds, tests, mutant reds, candidate Ir/timings and binary identity await the director. [vm/mod.rs:2](../../crates/rum-runtime/src/runtime/vm/mod.rs#L2)

# Staged plan for the v0.4 suspension VM

Route B requires an explicit-stack bytecode VM, on-demand pause/step and later cross-process continuation
(Layer C). The route ruling sizes the port in months; stage 0's guard was ruled out on 2026-12-02 (see
Stages). [Route decision](./suspension-route-decision-2026-12-01.md)

**2026-12-21 update:** the user revoked the Layer C / Stage E goal
([revocation record](./stage-e-revocation-2026-12-21.md)); stages A–D and
on-demand pause/step remain delivered, and no Stage E work is authorized.

## What stage A measured

The director reproduced the spike's 13 passing tests. Queued and paused VM runs agreed at all 15
`compare` call sites covering unary definitions, `Map`/`Scan` and `InputString`. The nested
fixture used 4 blocks, 23 instructions and all 9 instruction kinds. It paused with 5 live frames and
the completed `Map` prefix on the operand stack. The 2 frame kinds were `Code` (instruction pointer,
base, locals) and `Each` (cursor, captures). Inline sizes on x86-64 were 64 B per instruction or frame
slot, 48 B per `Code`, 64 B per `Each` and 32 B per `Expr`. [Spike and tests at `01d97ae0`](https://github.com/siqiliu-tsinghua/rum/tree/01d97ae0147f6cf0e1645ba67cfbfd4e7f10d9ff/spikes/vm-stage-a)

The census classified 235 guest-callback rows covering 436 phases. It assigned 8 rows to instructions,
40 to generic frames, 37 to synchronous Rust and 150 to proposed new frame kinds. [Executable census at the last runnable revision](https://github.com/siqiliu-tsinghua/rum/blob/ea192f7aee4b9204852343f17a55bb7448801004/spikes/vm-stage-a/census.rs)

## Gates and stop rules

- Every implementation stage requires `cargo fmt --check` and the bounded 14G workspace suite
  (`RUST_TEST_THREADS=8 cargo test --workspace --no-fail-fast -j8`). Require zero new failures **by name**
  against 4,240 passed / 0 failed / 67 ignored. Reproduce new failures with `--test-threads=1`. [Baseline](../../TODO.md)
- Run `scripts/check-suspension-oracle.sh`. It runs the full `suspension_oracle` target with default
  features and again with `--no-default-features`. The target uses 133 fixture files and currently runs
  303 module tests plus 2 target-level tests (305 total). Keep existing direct-vs-paused fixtures unchanged.
  In B/C run the full oracle on the walker. Compare each admitted fixture across engines in fresh sessions,
  prequeued and paused on each. Match typed outcomes, prompt order, output/trace prefixes, effects and
  session state. [Oracle contract](../testing-strategy.md)
- For each hot-path change, run a rum-vs-rum A/B with `scripts/core-language-microbench.sh` on an idle
  host, one codegen unit per release build. Compare `AbsoluteTiming` rows in the base and candidate
  `timings.tsv` files for each hot label and same-tier neighbor.
  In B/C time admitted labels on the VM and check shared default paths. A reproducible regression blocks the stage.
- Estimate files and steps before each stage and C family. Stop at its rollback point if work exceeds
  3× that estimate, repeated fixes fail to narrow an oracle failure, or documented behavior drifts.

## Stages

**Stage 0 (skipped, user ruling 2026-12-02).** The guard needs caller evidence: a genuine tail return
and an omitted non-tail frame leave the same queued-frame shape, so a frame-count guard refuses
legitimate tail calls. A sound guard would add a tail/frame declaration to the dispatch and review ~302
`resume_or_suspend!` sites — the per-site coverage work the VM replaces. The current frame layer stays
as-is; G13 remains frozen. The interim gap is recorded in `TODO.md`: a real handler that omits a frame
can resume to a wrong value instead of failing early. The probe falsifier is in `.temp/stage0-guard/`
(scratch). Rollback point: the pre-B walker.

**Stage B. Build the opt-in production VM core.** Compile lowered `Expr` in `rum-runtime`. Use operand
and call stacks, session definitions and capability-checked stdlib dispatch. Port the 8 instruction rows,
the generic-frame rows for `Map`/`Scan` and the synchronous-Rust tail return for `Total`. Validate each
row against the walker with prequeued and paused runs. Port the 11 behavior cases in
`spikes/vm-stage-a/tests.rs` as production VM regressions.
Put bytecode and frame checks in `crates/rum-runtime/src/runtime/tests/suspension_vm.rs`. Session and
trace cases go in `crates/rum-stdlib/tests/suspension_vm.rs`. The one-time census sizing test stays in
`spikes/vm-stage-a`. Keep the spike runnable as the independent record through C and D.
Pin sessions and resumes to one engine. Production uses the walker through C. Unsupported VM work fails
explicitly. Test nested `Map`/`Scan`, a multi-pause `Fold`, a suspending `SetDelayed` target and cancelled
`WithCleanup` for order and exactly-once effects. Exercise the resource checks below and a distinct
on-demand pause that steps one instruction without input. Decide in B whether the host pause trigger
requires `Capability::Interactive` and test that policy. Defer the remaining ports to C. Roll back to stage 0.

**Stage C. Port one family at a time.** Add fixed-point evaluation, attributes, full definitions,
matching, rewriting and cache invalidation as needed. The table orders the 150 rows needing new frame kinds.
After B, 38 generic-frame rows and 36 synchronous-Rust rows remain. Port each with the first family that
can run it. Preserve option and tail evaluation order. After each family port, the full `suspension_oracle`
target must pass with cross-engine checks for every ported family. Include abandonment in those checks.
Track ported rows in the census. Proposed frame sharing is an estimate.

Before C starts, measure which guest rows the current oracle exercises and list the uncovered rows by
name. Estimate fixture work for those rows separately in files and steps. Add fixtures only for the
listed rows and stop that work if it exceeds 3× its estimate.

| Proposed order (census rows) | Shared state and dependency |
|---|---|
| First complete feedback/early exit (25), prepared target (24), dynamic scope (29) | Extend B's feedback, commit and unwind probes. Folds share an accumulator/cursor, assignments a pending store, and scopes an unwind frame. |
| Match/reconstruction (27), comparison cursor (21) | Matching adds a rebuild path to target bindings. Comparisons share pair cursors and partial ordering, including the comparator after key extraction in `SortBy` and `KeySortBy`. |
| Loop (7), lazy (10) | Loops reuse feedback and scope frames for bindings and exits. Lazy producers and consumers share a cursor that advances on demand. |
| Package (4), input retirement (3) | Both depend on unwind. Loaders add a file-form cursor and rollback. `Monitor`, `RestoreSealedReferences` and `ValueQ` share a boundary action that retires nested input. |

Close C when the census records all 235 guest rows as ported and each family has passed the oracle gate.
Roll back to the last accepted family. Cutover and deletion belong to D.

**Stage D. Cut over, then delete.** Force the VM for all catalog and shared guest phases, the named
workspace gate and the full performance panel. The **pre-deletion cross-engine oracle gate** requires
the full `suspension_oracle` target to pass on the walker and the forced VM, with matching observations
across engines for both prequeued and paused runs. Verify host, CLI and Jupyter resume/cleanup plus
host-driven pause/step without input. Flip the default and rerun the gates before deleting the recursive
evaluator, 568 named frames and 302 `resume_or_suspend!` seams. Transfer rooting and abandonment assertions
to VM frames and gate again. The **post-deletion oracle gate** keeps running the full suite as a VM
direct-vs-paused self-consistency check. This weaker gate can miss defects shared by both runs.
Roll back the selector before walker deletion or restore the last green dual-evaluator revision afterward.
At D exit, archive or delete `spikes/vm-stage-a` only after the **spike retirement gate** confirms that
every behavior case from the spike passes in the production VM regression suite. Persistence belongs to E.

**Stage E. Defer Layer C to a separate ruling.** Serialization, format versioning and restore are outside
this port. A future E must match uninterrupted execution after a fresh-process restore, including symbol
identity and sharing. D is the stopping and rollback point. [Durable suspension design](./durable-suspension-design.md)

## Three risks that can block cutover

- **Semantic drift.** At depth 2,048 the spike parked 2,050 frames and returned 2048. The walker returned
  `TerminatedEvaluation["StackLimit"]`. Calibrate a VM stack budget against `native_stack_limit` across
  depths, host budgets and build profiles. Require shallow successes and the same typed termination and
  `General::reslim` on exhaustion. Preserve that budget across pauses, the separate `recursion_limit`,
  and native guards wherever Rust recurses. [Stack contract](../guide/resource-limits-and-sandbox.md)
- **Growth in retained state.** Measure frame kinds and port steps per family. Reassess if each builtin
  needs its own kind. In v0.3.0 whole-session accounting, charge bytecode, stack capacities, locals,
  captures and retained expression occurrences to the active owner. Move continuation charges to
  `MemoryOwner::PendingSuspension` at pause. Compare maintained totals with a full walk through resume,
  abandonment and release. Force a request-level `MemoryLimit` with live frames. [Memory model](../guide/resource-limits-and-sandbox.md)
- **Dispatch cost and interrupt latency.** Poll at instruction boundaries. Preserve the absolute deadline
  across waits and check cancellation before consuming input. Long native operations need internal polls
  or resumable chunks. Select the cadence by comparing worst observed interrupt latency and idle hot-label
  timings with the walker, including C's longest operations. [Host timeout tests](../../crates/rum-host/tests/suspended_timeout_contract.rs)

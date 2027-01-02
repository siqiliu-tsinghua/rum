# Incremental construction and retention

On 2026-12-25 the project adopted Route B. Review growth **during
construction** separately from [retention across guest calls](retention-closure-design.md).
An accumulator can grow and disappear between checkpoints without calling
guest code. A later refusal, a small result or a retained frame tells us
little about that peak. The [user guide](../guide/resource-limits-and-sandbox.md#what-the-ceiling-does-not-see)
describes the current guarantee.

## What must be shown

Review each interval from growth through transfer, publication or discard.
Strict admission requires a timely check of the right owner and amount,
including simultaneous live copies and modeled spare capacity. Show checked
arithmetic, a valid baseline and correct release on error, suspension and
abandonment. Credit existing session (S) or leased local (R) accounting only
for the interval it actually covers. A trace, a projection counter change
or a retention certificate alone cannot prove admission.

A **P** disposition is explicitly weaker. Prove a uniform factor against a
source that stays live and charged for the whole interval. Include capacity,
fixed overhead and overlapping copies. A declaration may close with that
qualification only when all its other obligations are resolved. P never
counts as strict admission. Failed, unresolved and unproved obligations
remain pending.

Review canonical installed guest calls and supported in-tree native reentry,
continuations and fallbacks, both with and without `hash`. Exercise actual
installation grants, withdrawal, replacements and capability denial. Custom
host handlers and direct raw function-pointer calls are separate. Keep the
transfer of returned owned data in scope. Provider scratch, parsing and
lowering in `ToExpression`, formatting in `Short` and optional global
profiling data in `RumProfileSnapshot` still need explicit scope decisions.

## Step 0 inventory

The installed catalog contains 643 names by default and 637 without `hash`.
The delta is `Hash` (`NonAmplifying`) and `Crc32`, `Md5`, `Sha1`, `Sha256`,
`Sha512` (`Preflight`). Both builds have **166 `Incremental` declarations**
(69 core and 97 stdlib). Q4 commit `3435efb0` moved `ReleaseHold` from
`Delegated`, explaining the historical 165.

The [construction index](../../crates/rum-stdlib/src/tests/incremental/inventory)
has one row per name. **All 166 are pending and zero are certified end to
end.** Each finding records one reason for review.

| Finding | Names | Evidence still needed |
| --- | ---: | --- |
| G | 64 | Close an identified gap in charging growth. |
| V? | 57 | Check the full lifetime around observed VM or session accounting. |
| T? | 14 | Determine what an existing targeted budget misses. |
| B? | 26 | Prove a live-source bound or provide admission. |
| D? | 2 | Account for held `Public` and `PackageScope` markers separately from direct adapter calls. |
| Q? | 3 | Resolve the scope questions above and inspect remaining growth. |

Of 160 VM descriptors, 36 use Build, 83 use a named Issue and 41 have a
specialized calling convention. Ten also name an opcode. Only `Print` is
a primitive here. The remaining six names are the two markers and four
handlerless symbols. Static ownership does not confer a session grant.
The [tests](../../crates/rum-stdlib/src/tests/incremental) check raw and
compiled catalogs, run the private descriptor computation from production
source, and exercise installed requests. Each row pins a source line and
its enclosing function. Separate pins track shared dispatch branches. These
checks flag changes for review without establishing complete path coverage.

The independent retention join gives 147 `Unsplit`, 3 `Unsettled` and 16
`ProjectablePending`, with no N entries. C01 and C02 cover only declared
instances of two option bodies. Step 0 leaves all retention classes intact.

## First production slice for Extract

With a memory limit active, the kernel now checks construction for
`Extract[list, {{i}, …}]` on an ordinary System `List`. The outer list may
be empty. Each path must itself be a System `List` containing one positive
integer recognized by the Part parser. Keys, spans, multiple components,
custom heads and a third argument still go through the original handler.
**Extract remains G, Pending**, including its unresolved retention work.
The earlier pilot measurements below describe the test installation.

The runtime marks the Extract slot only after its private loop registers
and attests all 185 kernel specs. `Session::default`, `Session::new` and
`Session::new_suspension_vm` do this at construction. `with_config` and
its VM alias start empty. On a first standard install, `rum_stdlib::install_core`
installs the option domain, then calls the hidden `Session::prepare_standard_core`.
It can install the kernel on a fresh empty session or reuse untouched stock.
The stdlib then attests only its own writes, including the 18 overlapping
names and the paired `CompoundExpression` handler.

Preparation requires an idle session with no prior request admission or
user state, the first domain with no extra reentries or adapters, and an
evaluation epoch matching the number of distinct registrations. Empty
sessions must have no VM writes. Stock reuse requires the live mark, exact
kernel count and current slot stamp. Configuration and providers alone
do not prevent preparation. A false return leaves the session untouched.
The installer then writes the kernel and stdlib together, clearing origin.
Private generation numbers can differ between these paths. A suspended
head still expires when its binding or a driver it depends on changes.

The text, expression, script and file request drivers record admission
after retiring cancellations, rejecting overlaps and checking any pending
ticket, before parsing or guest entry. Ordered requests and text restore
use those same drivers. The private bit follows the session through moves,
waits, rollback, cancellation and unwinding. Even a syntax error counts
once admitted. Raw evaluation, lowering and rejected requests do not set
the bit. Reserving a ticket independently rules out preparation even if
the ticket is dropped. Admission leaves the existing Extract mark intact.
It affects the next installation decision.

| Construction or event | Coverage of the restricted call |
| --- | --- |
| Fresh standard install, including default or scripting `HostSession`, CLI and reset with core enabled | Checked |
| Core disabled | Absent until installed. A manual first install on the fresh session qualifies |
| Prior request admission, ticket reservation, unrelated registration before install, or a second install | Ordinary handler after installation |
| Unrelated registration, driver, domain or config change after installation | Existing origin preserved |
| Any Extract write, even a copy or metadata overlay | Origin cleared before merge. VM attestation cannot restore it |
| Captured registration replay or binary import | Origin cleared even without an Extract write. Successful host restore keeps it clear |
| Failed host restore | Live session and origin unchanged |
| Text restore | Ordinary write rules for the live mark. Request admission prevents a later fresh install |

After fresh resolution, VM admission and capability checks, `finish_build`
passes a one-use proof through the direct or profiled call. This also
applies to resumed definition misses and native reentry through Build.
An accounting companion wins first. Otherwise an ordinary armed call records
one fallback and zero callbacks. An interned-id mismatch rejects unrelated
heads cheaply. A matching id can include a generated symbol. Only a
still-marked, canonical, identity-free System `Extract` can enter the
[restricted handler](../../crates/rum-runtime/src/runtime/kernel_data/structure_data/selectors/accounted/selected.rs).
The test companion exercises that handler independently. Generic dispatch
and direct function-pointer calls retain the ordinary implementation.

Validation borrows the entire shape before checking bounds in order. A
malformed path after a bad index still invokes the ordinary parser. For a
valid shape with a bad index, a stack singleton diagnoses the first failure
without reserving a plan or building a prefix. The residual and its unarmed
retry keep both `Extract::partw` messages. Diagnostic and retry allocations
remain outside the checked interval.

Each phase checks `S + R + X` against the active minimum. S is the current
session charge and R covers enclosing retained locals. X is the full local
peak for this phase. On the measured x86-64 builds the outer slots take
24 bytes each and each singleton owns another 40. For n paths the live plan
costs B = 64n. Each reserve starts empty and must return exactly the requested
capacity. Overflow, reserve failure and excess capacity use the existing
memory refusal. These are structural bytes, with no allocator or RSS bound.

| Phase | Local offer X in bytes | Three selections of the same 4,096-byte string |
| --- | --- | --- |
| Outer reserve, then singleton i from 1 to n | 24n, then 24n + 40i | 72, 112, 152, 192 |
| Result reserve | B + 32n | 288 |
| Selection after k pushes | B + O(k) + 32(n − k) + 2w(k + 1) | 8,544, 12,640, 16,736 |
| Publication with plan live | B + O(n) + 32 + weight(List) | 12,651 |

Here w counts one selected source occurrence including spare capacity.
O(k) sums the first k weights, even for repeated or shared children. The
two live copies come from Part selection and its recursive base case.
Publication moves the result buffer once and releases the plan before guest
execution resumes. The empty case offers 0 and 75. One small integer offers
24, 64, 96, 160 and 171.

In the first kernel-only release, selecting one 4,096-byte string three
times under a seven-digit limit moved the first successful limit from
92,220 to 101,064 bytes in both feature configurations. A limit one byte
below the new boundary took the fallback. The four unarmed Extract workloads
showed no increase in identified dispatch and handler instructions. Each
binding overwrite added one instruction to clear the private flag.

The thresholds depend on session contents and build layout. The standard
installation tests select one 65,536-byte string three times. At 850,000
bytes the fresh session takes the fallback and an identically reattested
handler returns all three strings. At 8,388,608 bytes and without a limit
both return all three.

### Measured cost of standard installation

Against the kernel-only release on x86-64, with and without `hash` and with
one and 16 codegen units, Callgrind showed no added identified dispatch
instructions on unarmed calls or unrelated armed heads. The two unarmed
CLI cases with allocator differences measured +2.93 and −6.2167 inclusive
instructions per iteration. A paired callback differed by +161 instructions
over 200 iterations. Allocator entries per iteration stayed unchanged.
Armed Extract on the stock kernel or after reattestation, reinstallation
or restore added two dispatch instructions for the matching id. Newly
covered calls pay for eligibility, validation and admitted construction.
The selected frame stayed at 824 or 840 bytes. Empty positions gave the
largest observed increases in transient stack depth, 1,120 bytes in the
CLI and 968 in the embedding probe.

Recording admission adds one instruction at session initialization and
one store per admitted request. The flag fits in the existing session
layout (2,336 bytes, or 2,384 in the instrumented tests). Relative to the
installer without that flag, preparation took three more instructions
on fresh, stock and dirty sessions. The early return for an admitted
session took 23 instructions in the preparation function itself.

The extra attestation on a fresh configured install added two reallocations
and 9,073–9,572 instructions on the first measured install. Subsequent
fresh installs averaged 8,910–8,966.5 extra instructions. The CLI's
`configured_session` added 36,304–37,445 instructions. Depth at the first
registration increased by 160 bytes, and at the deepest registration by
96 bytes (112 for a dirty or repeated install). Reusing untouched stock
skipped 185 writes. These one-time costs and the measured exceptions above
were accepted for this slice. All 166 declarations remain Pending.

## Step 1 test observations

Step 1 (2026-12-25) added test-only observation for the approved routes. The
private recorder in `runtime/vm/oracle/growth` (available only under
`cfg(test)`, with no observer code in ordinary builds) logs handler activation,
owner and phase, real projection and admission events, attempts, changed
collection state, abandonment, transfer and release for `Extract`, the
constant `Table` path and the retained lease. A separate stdlib witness records
the discarded `TakeList` chunks; `FoldList` and cursor `Table` controls read
the installed `MemoryInUse` and retention snapshot. A coverage check requires
one adjacent successful projection and admission for the same owner and phase
and compares the offered amount with the post-state, including spare capacity
and repeated occurrences.

The 28 new tests run in both feature configurations. The 30 Step 0 drift
controls remain, with 11 self-contained tripwire failures plus calibration,
retained-lease, `Extract`, `Table` and S/R balance controls. Copied negative
controls confirm that wrong timing, wrong owner and wrong amount each turn the
intended control red and restore green. Three Step 0 witness rows changed
their line and pin (`Extract`, `TakeList`, `Table`), and dependent consumer,
suspension-policy and local/promoted certificate hash fields were refreshed;
statuses and all other fields are unchanged. The recorder reads modeled
collection state only: it cannot see allocator overhead, uninstrumented
temporaries or a universal peak. All 166 declarations remain pending and zero
are certified; step 2 pilots construction accounting on `Extract`.

## Step 2 private Extract pilot

Step 2 (2026-12-25/26) built a private checked occurrence experiment for the
plain multiple positive position case of `Extract` (system-`List` source, two
arguments, one-component positive integer paths). That pilot used one
const-generic `eval_extract_positions::<ARMED>` body in
`kernel_data/structure_data/selectors.rs`. The `false` instantiation kept
the registered handler's base statement sequence. Monomorphization dropped
the `if ARMED` blocks. A `#[cfg(test)]` companion registered through
`register_accounting_builtin` checked handler pointer equality and catalog
grant before calling the `true` instantiation. At that point there was no
production installation. The pilot planned the restricted selector
list before materialization and admitted the reserved result slots, each
selection's two live child copies plus the occupied prefix and spare slots,
and publication before transfer. After `reserve_exact` it reconciled the
real capacity and refused an allocator excess. An invalid final index
abandoned an empty prefix without materializing. Every other shape ran
the original algorithm. High-limit values and messages matched
the uninstrumented handler. Under the test-only installation the tight-limit
window `[118083, 140829]` changes blocked to full for
`Extract[{"x"*4096}, {{1},{1},{1}}]`.

Fourteen pilot tests (split across `pilot/{boundaries,routing,lifecycle}.rs`)
cover exact hand-derived admissions, one-byte boundaries, the invalid last
index, the empty plan, metered refusal and cleanup, routing/attestation,
re-registration/replacement/capability/direct calls, suspension resume, an
unarmed prefix meeting a constrained child, host requests and nested minima.
Ten copied negative controls (including the induced over-reserve
reconciliation pair) turn red at the intended checks and restore green in
both feature configurations. Renewed derived records: 68 local-contract
fingerprints, C01/C02 certificates, ownership inventory (+13 new
`observe_growth!` sites), the Extract witness pin, and the suspension-oracle
policy/frame/resolved/compiled digests. A director Callgrind A/B on fresh
release binaries showed no unarmed instruction cost (two Extract workloads:
−0.05% and −0.03% Ir/iteration). Charging in that pilot started at the result
reserve. The earlier position plan was uncharged. An invalid residual's
request-level re-evaluation ran the legacy algorithm after the limit was
restored. The first tranche left the production origin check open.

## Step 3 pilot measurement status and reprice

Step 3 (2026-12-26) independently reproduced the step-2 pilot from the
committed tree (`cce2bc7e`). Both-configuration focused suites were green
(growth 47/47, incremental 39/39, retention proof 7/7 each), the full gate
`incremental-step2 --oracle` passed (workspace 5,321/0/65 across 79 outer
targets, including the stdlib guest Extract abandonment test; oracle 590/590
in both modes), and director negative controls (8 classes × 2 configs)
turned red at the intended checks and restored green. Two-mode proof deltas
are confined to the feature-specific certificate and neighbors rows; policy,
frame and contract records are shared. Fresh release binaries showed no
measured unarmed instruction cost on four Extract workloads (Callgrind
Ir/iteration −0.05%, −0.04%, −0.07%, −0.11%).

Measured status of the covered intervals (test-only pilot):

| Interval | Status |
| --- | --- |
| Reserved result slots (before allocation) | Admitted on the restricted shape; exact boundary and one-byte controls; allocator excess refusal/reconciliation covered by mutant pair (not inducible on this host) |
| Each selection (two live child copies, occupied prefix, spare slots) | Admitted on the restricted shape; hand-derived exact amounts, repeated/shared child and abandon on refusal tested |
| Publication (list head + slot) | Admitted before transfer; exact boundary tested |
| Invalid final index | Pure validation avoids the eliminated prefix; residual messages match; residual re-evaluation remains unarmed/legacy |
| Empty plan | Admitted zero reserve + publication; value and messages match |
| Position plan allocation | Not charged (allocated before reserve); pending step-3 scope decision |
| Outside the restricted shape / direct calls / denied capability / unarmed | Original handler; no pilot admission; pending |
| Production armed route | Not installed; production selector needs an origin marker (new storage or an enum variant), outside the approved tranche |
| Default/unarmed cost | MIR/symbol specialization and Callgrind A/B show no measured penalty |

Red-then-restored example: director mutation `omitted-live-copy` (drop one
child copy from `restricted_peak`) failed the hand-derived admission amounts
(`4224` vs `8352`) and restored green; the capacity pair
(`capacity-excess-refused`, `capacity-excess-unreconciled`) and six other
classes likewise red and restored in both configurations.

The first tranche closed at the private test-only pilot. The 2027-01-01
decision approved a separate production selector and charging the position
plan for the restricted case above. All 166 declarations remain pending.

## Approved first tranche

0. Pin the census, routes, pending work and drift controls. This step changes
   tests and documentation only.
1. Add restricted test observations for `TakeList`, `Extract`, `FoldList`,
   `Table` and S and R controls. Show that wrong timing, owner and amount
   each fail, including discarded prefixes. Preserve high-limit results.
2. Pilot a private `Extract` path with checked occurrence accounting. Check
   capacity, overlap, invalid totals, unwind and removal of inactive work.
3. Reproduce independently across both configurations. Review proof changes,
   run cross-crate tests and compare base and candidate microbenchmarks
   before deciding whether to expand.

This tranche authorizes no public API, catalog ABI, contract, strategy or
language-result change. It promises no whole-declaration certification.

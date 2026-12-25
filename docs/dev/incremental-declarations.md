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
arguments, one-component positive integer paths). The production handler is
restructured into one const-generic `eval_extract_positions::<ARMED>` body in
`kernel_data/structure_data/selectors.rs`: the `false` instantiation is the
registered handler and keeps the base statement sequence, while every armed
operation sits inside `if ARMED` blocks dropped at monomorphization. A
`#[cfg(test)]` companion registered through the existing
`register_accounting_builtin` mechanism attests the canonical route (handler
pointer equality and catalog grant) before calling the `true` instantiation;
no production installation exists. The pilot plans the restricted selector
list before materialization, admits the reserved result slots, each
selection's two live child copies plus the occupied prefix and spare slots,
and the publication before transfer. After `reserve_exact` it reconciles the
real capacity and refuses an allocator excess; an invalid final index
abandons an empty prefix without materializing. Every other shape stays
pending and runs the original algorithm. High-limit values and messages match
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
−0.05% and −0.03% Ir/iteration). The pilot charges starting at the reserve
phase: the parsed position plan is allocated earlier and is not yet in the
armed accounting, and an invalid residual's request-level re-evaluation runs
the legacy algorithm after the limit is restored. The production selector
remains open: proving origin needs new storage or an enum variant, both
outside this tranche. All 166 declarations remain pending and zero are
certified.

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

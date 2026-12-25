# TODO

Active work only; history is in git. The 2026-11-30 overhaul replaced the
brief/gate process with a direct workflow (`docs/dev/overhaul-plan-2026-11-30.md`).
v0.3.0 was tagged 2026-12-01 at `72b3e5d3`, v0.4.0 on 2026-12-16 at `907c67e6`,
and v0.4.1 on 2026-12-20 at `93bad890`;
release notes are in `CHANGELOG.md`. See the
[route-B VM record](./docs/dev/suspension-vm-route-b-line.md) and the
[post-VM performance record](./docs/dev/post-vm-performance-line.md) for the
completed port, performance line and v0.4.1 gates.

## Current state (2026-12-21)

No active line is selected. The post-VM performance line closed with v0.4.1
(PVM1–PVM32; the two remaining positive panel labels are layout and
allocator/GC noise). After the tag, the complexity-audit performance waves and
the control-scoping fix `e5e0ec78` landed on `main` without a new tag.

**Stage E (durable suspension / Layer C) is revoked by user ruling
2026-12-21.** The E0 feasibility investigation at `34b7351f` returned NO-GO
retain D; the planned goal was much stronger than the original 2026-09-02
need and was ruled unimplementable. Record:
[stage-e-revocation-2026-12-21.md](./docs/dev/stage-e-revocation-2026-12-21.md).
No E1–E6 work or public wire/format allocation is authorized. D remains the
stopping point, and on-demand pause/step remains delivered by the VM.

## Open work

### Security and memory accounting

- Process-level symbol table and the binary snapshot format (security audit
  HIGH; user ruling 2026-09-22). Separate from the revoked Stage E: this is
  the definitions/session image and interner identity, not continuation
  transfer.
- Incremental construction track: user ruled 2026-12-25 for Route B
  (separate from retention; canonical guest + supported in-tree native
  reentry; proven live-source P only as an explicitly weaker disposition).
  Step 0 fixed 2026-12-25: 166 `Incremental` declarations (69 core + 97
  stdlib; 643/637 installs; G 64 / V? 57 / T? 14 / B? 26 / D? 2 / Q? 3),
  all pending, zero certified; index, 160 descriptors, 83 dispatch pins,
  30 negative controls, route/grant/reentry probes. Step 1 fixed
  2026-12-25: private growth observer and coverage checker for `Extract`,
  constant `Table` and retained lease; `TakeList` discard witness;
  `FoldList`/cursor `Table` S/R balance; 28 tests, 11 tripwires, wrong
  timing/owner/amount red-restored. Step 2 fixed 2026-12-26: production
  shared `eval_extract_positions::<ARMED>` + test-only companion;
  restricted multiple positive position shape; plan/materialization split,
  two live copies plus spare, capacity reconciliation; 14 split tests, 10
  negative controls, high-limit parity, tight-limit window [118083,140829],
  unarmed Callgrind A/B clean; contracts, C01/C02, ownership, Extract pin
  and oracle records renewed. Step 3 fixed 2026-12-26: reproduction
  and two-mode proof deltas green (47/47 growth, 39/39 incremental, 7/7
  proof each, workspace 5,321/0/65, oracle 590/590 both); first tranche
  complete, no expansion authorized; measured status in the dev record.
  No production charging, contract, ABI or public API change; all 166
  pending, zero certified. Next queue: process-level symbol table and
  binary snapshot; production selector/full coverage await a ruling and
  retention alignment.

### Suspension, retention and profiler follow-ups

- Retention line: E0 settled (two SameTest borrows and two live-source P
  bounds) and the local fingerprint certification layer restored; Q2 settled
  2026-12-23, Q4, Q5 and Q1 settled 2026-12-24; joint review completed
  2026-12-24 (`05979ea0`, gate `cleanup-batch15-r2`, independent Q1/Q2/Q4/Q5
  mutation reruns restored, cross-feature probes and CHANGELOG complete, no
  new defect; Q3 stays with the retention main body); 13 regions / 195
  declarations.
- Q5 follow-ups: the held-update Association positional `Part` defect
  (`owner:28`) is fixed 2026-12-24 (batch 16: all eleven assignment-style
  update heads preserve Association rules, support groups and mixed paths,
  and refuse missing keys with `Set::kval`). Wide shared-value Part
  assignment still falls back to a checked rebuild (about +117% List and
  +31% Key instructions at 1,024 entries vs the old uninstrumented copy) and
  may get a bounded bulk copy.
- `ReplacePart` positional Association replacement fixed 2026-12-25 (batch
  17: exact/negative/Key/Span/mixed/pattern positions act on insertion-order
  values, preserve keys/order/delays and aliases, share one guard claim
  between keyed and positional rivals, and document positive list steps on
  mixed paths).
- `ReplaceAt` positional Association replacement fixed 2026-12-25 (batch
  18: signed/Key/Span/`All`/mixed/pattern positions rewrite insertion-order
  values in selector order, keep keys/order and each entry's `Rule`/
  `RuleDelayed` head, and leave the shared helpers and MapAt unchanged).
  Follow-up: conservative per-visit validation makes a rejecting overlap
  (`{{1},{1,All}}`) quadratic (0.276→9.48 ms at 1,024 entries, 34×),
  positional misses/rejects about +117–131%, last-element List writes about
  +49% at 1,024, while large keyed selections fall 41–64%. Cache the
  canonical view across visits with safe invalidation on actual owner edits
  and accounting, including suspension/resume.
- `MapAt` still selects stored association rules at positional steps.
  `MapAt[f, <|x->1,y->2|>, 1]` gives `Association[f[Rule[x, 1]], Rule[y, 2]]`.
  Review positional and `All` selectors separately from keyed paths and
  preserve the shared helpers' held-update callers.
- Q1 follow-ups: the CLI default stays unchanged (`--ordered-output` is
  opt-in); a default switch still needs streaming/latency/broken-pipe/
  bounded-retention acceptance. Residuals: layout-sensitive timing deltas
  (wide sorts swing ±5–8% by build path; set-part neighbors +1–3% at
  ≤0.2% instructions; maximum 129-label screen Ir residual +0.69%).

### Tooling, hygiene and maintenance

- Incremental compilation: carried as next-tag work; no scope or design note
  is recorded yet.
- Code hygiene (2026-12-20): 1,774 `.rs` files / 453,712 lines; 547 ≥10k,
  147 ≥20k, 12 >35k characters (7 non-test, 5 test-like). Of 853 test-like
  files, 109 ≥15k, 18 ≥25k, 3 >45k. Follow the
  [split plans and exceptions](./docs/dev/code-hygiene-split-plans.md):
  tests first, then the seven non-test files; assess 20–35k on touch.
- The trusted-leaf fingerprint in `retention_closure/inventory/leaves.tsv`
  includes `Cargo.lock`; a workspace version bump refreshes five rows.

## Work estimates (2026-12-21)

Rough active-day ranges for director plus worker time, excluding quota
interruptions; overlapping ranges are ordered by midpoint. The historical
measurements behind the larger lines are in git history at `d676c334`
(`docs/dev/security-hardening-progress.md`); a line with no design yet may
grow, and historical discovery ran 1.5-3x planned work.

- Trusted-leaf five-row refresh in `retention_closure/inventory/leaves.tsv`:
  0.05 day; only on a workspace version bump.
- The 166 `Incremental` construction declarations: first tranche (steps
  0-3) 5-15 days; steps 0-2 and step-3 measurement complete 2026-12-25/26
  (~1 focused day observed); no expansion authorized; full line awaits the
  origin-marker ruling and retention alignment (not repriced yet).
- Process-level symbol table and binary snapshot format: 8-18 days.
- Code hygiene immediate splits (seven targets): 10-18 days.
- Retention main body (H, 101-row disposition, K/A, seven protocol surfaces,
  13 regions / 195 declarations; Q3 designed alongside): 40-80 planned days,
  about 80-160 expected after the historical 1.5-3x discovery factor.
- Incremental compilation: unscoped; 2-4 days for scope and design first,
  implementation not yet priced.

## Standing engineering debt

- Deep `Expr` trees constructed directly through the Rust API can overflow the native stack on drop.
  Three iterative `Drop` designs regressed the hot path by
  20-50% and were rejected. Keep the host limitation documented in
  [docs/host-embedding-and-hardening.md](./docs/host-embedding-and-hardening.md).

## Known environment-dependent test failures

Baseline measured 2026-12-04 (this host, `RUST_TEST_THREADS=8`, `-j8`):
**4,297 passed / 0 failed / 67 ignored**. The six `retention_closure` entries
excluded from that baseline now pass in the `cleanup-batch5` gate workspace:
the local fingerprint layer and its pinned `rustc +1.85.0` compiler oracles
were restored on 2026-12-22. No environment-dependent failure is currently
known. Compare by test name, not by count.

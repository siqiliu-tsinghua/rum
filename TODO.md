# TODO

Active work only; history is in git. The 2026-11-30 overhaul replaced the
brief/gate process with a direct workflow (`docs/dev/overhaul-plan-2026-11-30.md`).
v0.3.0 was tagged 2026-12-01 at `72b3e5d3`, v0.4.0 on 2026-12-16 at `907c67e6`,
and v0.4.1 on 2026-12-20 at `93bad890`; release notes are in `CHANGELOG.md`.
See the [route-B VM record](./docs/dev/suspension-vm-route-b-line.md) and the
[post-VM performance record](./docs/dev/post-vm-performance-line.md) for the
completed port, performance line and v0.4.1 gates. Since v0.4.1, more than
fifty commits have landed on `main` without a new tag.

## Current state (2027-01-01)

Active line: retention triage under the user-approved named-route scope
(per-route ownership rule, local contracts on each changed boundary; no
seven-protocol program and no 195-closure commitment). Triage landed
`e14843e8`; Q3 narrow correction and lent roots landed `9c59a8d6`; saved
native `FoldList` history bytes owner landed `4d6b38b8` (CHANGELOG
`41513a80`); Get saved/displaced guest message-list accounting landed
`156468b8`; SameTest matrix/driver accounting landed `a332c12c`; Frequency
default-watermark investigation answered 2027-01-01 (no code change). All
commits are pushed to `origin/main` and the tree is clean.
The retention tail continues below; expansion needs a fresh ruling.

Q1, Q2, Q4 and Q5 are settled (`fe928183`, `3435efb0`, `d53ca9e9`); Q3 was
fixed narrowly together with the remaining discriminating tests (`9c59a8d6`).

## Open work

### Retention and memory-accounting follow-ups (active)

- Retention tail, in order:
  1. (done 2026-12-31, `156468b8`) Parked-Block detached tags were refuted on
     base: the VM capacity visit already prices them while parked. The `Get`
     wake displaced owner was confirmed and fixed: saved guest-form message
     and handled-error lists are counted in S and the occurrence oracle, and
     displaced enclosing lists stay charged through wake and repair. Five
     two-wait tests cover both configs.
  2. (done 2026-12-31, `a332c12c`) Native and VM `SameTest` drivers admit
     matrix/copy/call storage before allocation, keep native rows in S
     across waits, and drop the per-reply trace chain (2 MiB stack fixed);
     option backing and delayed receipts are charged without double counting.
     32 new tests. Armed timing and core label shifts stay open for the
     post-tail ruling: armed median +5.86%, saved 8×8 +18.90%, five core
     labels slower in all 12 blocks, Session +16 bytes; ordinary SameTest
     −2.23%.
  3. (done 2027-01-01, investigation) `Frequency` at default watermark 200,000
     is reachable (~0.3 s, ~227 MiB, one escaped 200,000-local `Module`);
     fixed classes hold; no new internal owner confirmed; native loops unwalked.
  4. Host-boundary contract (awaiting ruling): a returned `Expr` held only by
     the caller is not a gensym-GC root (`ReleaseHold` gives bare `x$199999`
     after a default sweep; control `711`); sentence hours, pin API ~1 d if ruled.
  5. Loader snapshot key pricing (from the Get review): the `LoaderSnapshot`
     copy of `message_definitions` clones definition-key strings the capacity
     visitor omits during `Get`, even without `Block`; own contract/reproducer.
  6. After the tail: re-estimate remaining owners and stop for a ruling;
     the seven-protocol program and catalog certification stay untouched.
- Saved native `FoldList` retained cursor (`4d6b38b8`): scope is saved-native
  FoldList only; rev7 waivers stand (initial P0 construction, freeze
  insertion transaction, resuming-queue append, per-step request operand
  transients, other eleven prepared handlers, displaced-caller gap). Hidden
  retained-cursor APIs remain a trusted in-tree driver boundary.
- Local-contract/inventory discipline: any `.rs` or oracle edit stales the 68
  local-contract fingerprints (context covers all `crates/**`). Refresh order:
  all `.rs`/oracle edits -> regenerate local contracts LAST -> promoted
  certificates in both feature modes -> verified incremental pins.
- Q1 residuals: CLI default stays unchanged (`--ordered-output` opt-in); a
  default switch still needs streaming/latency/broken-pipe/bounded-retention
  acceptance. Layout-sensitive timing deltas remain disclosed (wide sorts
  ±5–8% by build path; set-part neighbors +1–3%; maximum 129-label screen Ir
  residual +0.69%).

### Small performance follow-ups (awaiting ruling)

All three candidates were implemented and archived after failing the
deterministic unchanged-work instruction gate; they remain open until the user
chooses waiver, redesign, defer or abandon:

- Q5 wide shared-value `Part` assignment bounded bulk copy (wide List
  −33.89% Ir / −44% time, Key −55.11% / −46.6%; `alias-list-128` +3.34% Ir
  normal / +2.92% one-CGU).
- `ReplaceAt` canonical-view cache (quadratic rejecting overlap −98% Ir;
  same-tier neighbor regressions and flat `{1,All}` +2.31% release / +4.75%
  one-CGU).
- `MapAt` positional/`All` Association selection still wraps stored rules
  (functional bug; candidate blocked on `map-miss-1024` +8.62% Ir and
  same-tier neighbors). `SubsetMap` positional Association was fixed
  `ed5b9b2c` under a user waiver; disclosed changed-work held costs
  +57.5/+79.8% Ir and 74/124 unchanged positive rows stand.

### Security, construction and maintenance

- Binary v1 snapshots landed (`434bfebc`, slices 1–5 through `12f19d36` and
  host cutover/installer isolation); C generator deferred/abandoned by user
  ruling 2026-12-27 (Module/Enclose keep text interning). Archive:
  `.temp/cleanup/c-generator-archive/`.
- Incremental construction track: user ruled Route B 2026-12-25; first
  tranche steps 0–3 settled (`0420cbe4`, `0e5b5545`, `cce2bc7e`, `054afc9f`),
  test-only; all 166 `Incremental` declarations remain Pending, zero
  certified; no production charging, contract, ABI or public API change.
  Expansion awaits the origin-marker ruling and retention alignment; see
  `docs/dev/incremental-declarations.md`.
- Incremental compilation: carried as next-tag work; no scope or design note
  recorded yet; 2–4 days for scope and design first.
- Code hygiene (2026-12-20; updated 2026-12-28): tests, epoch and
  session_requests splits landed (`018d6221`, `1589f8e9`, `efd82dde`); guest
  production, logical/mod.rs, vm/scope and ordering_sets were blocked on
  normal-release CGU/perf and deferred; `vm/machine/run.rs` remains the
  temporary exception. Assess 20–35k files on touch; see
  [split plans](./docs/dev/code-hygiene-split-plans.md).
- Trusted-leaf fingerprint in `retention_closure/inventory/leaves.tsv`
  includes `Cargo.lock`; a workspace version bump refreshes five rows.

## Work estimates (2027-01-01)

Rough active-day ranges for director plus worker time, excluding quota
interruptions. Historical measurements are in git history at `d676c334`.

- Retention tail: SameTest landed (`a332c12c`); `Frequency` done 2027-01-01
  (host contract hours; pin API ~1 d if ruled); loader key pricing unpriced.
- Retention expansion (second shape, seven protocols, 195 closure) unpriced
  and deferred pending the post-tail re-estimate; earlier 40–80 planned days
  are historical only.
- Small perf follow-ups (Q5 wide / ReplaceAt cache / MapAt): already
  attempted and archived; any new design attempt unpriced pending ruling.
- Incremental compilation: unscoped; 2–4 days for scope and design first.
- Code hygiene remaining production splits: deferred on performance; no
  active estimate.
- Binary snapshot C generator: abandoned; no active estimate.
- Trusted-leaf five-row refresh: 0.05 day; only on a workspace version bump.
- Incremental construction expansion: first tranche done; full coverage
  awaits the origin-marker ruling and retention alignment, not repriced.

## Standing engineering debt

- Deep `Expr` trees constructed directly through the Rust API can overflow the native stack on drop.
  Three iterative `Drop` designs regressed the hot path by
  20-50% and were rejected. Keep the host limitation documented in
  [docs/host-embedding-and-hardening.md](./docs/host-embedding-and-hardening.md).

## Known environment-dependent test failures

Baseline measured 2026-12-04 (this host, `RUST_TEST_THREADS=8`, `-j8`):
**4,297 passed / 0 failed / 67 ignored**. The six `retention_closure` entries
excluded from that baseline now pass. Latest full suite 2026-12-31:
**5,625 passed / 0 failed / 65 ignored** (split workspace + serial compiler
oracles; see `.temp/cleanup/director-retention-sametest-ruling.md`). No
environment-dependent failure is currently known. Compare by test name, not
by count.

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
`e14843e8`; Q3 correction `9c59a8d6`; FoldList history `4d6b38b8`; Get
message lists `156468b8`; SameTest `a332c12c` (timing waived); loader
snapshot tags `4f2eabb9`; host contract `3b39c69f`; Frequency probes
queued one host-alias class. All pushed; tree clean; tail done; closing
awaits that ruling; expansion needs a ruling.

Q1, Q2, Q4, Q5 settled (`fe928183`, `3435efb0`, `d53ca9e9`); Q3 fixed narrowly (`9c59a8d6`).

## Open work

### Retention and memory-accounting follow-ups (active)

- Retention tail (done; history in git):
  1. (2026-12-31, `156468b8`) Parked-Block detached tags refuted on base;
     the `Get` wake displaced owner fixed: saved guest-form message and
     handled-error lists counted in S and the occurrence oracle, displaced
     enclosing lists charged through wake and repair; five two-wait tests.
  2. (2026-12-31, `a332c12c`) Native and VM `SameTest` drivers admit
     matrix/copy/call storage before allocation, keep native rows in S
     across waits, and drop the per-reply trace chain (2 MiB stack fixed);
     32 new tests. Timing decided 2027-01-01 (waived): armed median
     +4.87–5.86%, saved 8×8 +17.39–18.90%, five core labels 0.5–3.4%
     slower, Session +16 B; ordinary SameTest −3.35% to −2.23%, core
     median ≈0 (`.temp/cleanup/director-sametest-timing-decision.md`).
  3. (2027-01-01, investigation + probes) `Frequency` default watermark
     200,000 reachable (~0.3 s, ~227 MiB, one escaped 200,000-local
     `Module`); fixed classes hold; probes found no guest retention defect:
     cursors, eleven prepared handlers, SortBy/Map/GroupBy and patterns keep
     the Hold; non-empty import unreachable. Host-registered spec aliases
     lose a Hold in seven native loops (BlockMap, Array, Outer, MapAt,
     SortBy, KeySortBy, GroupBy; queued, hours to lend; ruling pending: fix
     or close with residual). Unwalked list in
     `.temp/cleanup/retention-frequency-probes-report.md`.
  4. (2027-01-01, `3b39c69f`) Host-boundary contract docs: a returned `Expr`
     or host-derived copy is not a gensym-GC root; default sweep 200,000;
     `ReleaseHold` yields bare `x$199999`. Pin API not ruled.
  5. (2027-01-01, `4f2eabb9`) Loader snapshot tags charged once from capture
     through commit/rollback; native-held symbols/tags priced; rearm on limit end.
  - Post-tail re-estimate written; user chose B follow-ups; closing ruling
    pending the host-alias item; seven-protocol/catalog untouched.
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

- Retention tail: SameTest (`a332c12c`), `Frequency`, LoaderSnapshot
  (`4f2eabb9`), host contract (`3b39c69f`) and probes done; SameTest timing
  waived; host-alias loop fix hours + gate if ruled; closing pending ruling.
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
excluded from that baseline now pass. Latest full suite 2027-01-01:
**5,637 passed / 0 failed / 65 ignored** (split workspace + serial compiler
oracles; see `.temp/cleanup/director-retention-loader-snapshot-ruling.md`). No
environment-dependent failure is currently known. Compare by test name, not
by count.

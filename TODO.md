# TODO

Active work only; history is in git. The 2026-11-30 overhaul replaced the
brief/gate process with a direct workflow (`docs/dev/overhaul-plan-2026-11-30.md`).
v0.3.0 was tagged 2026-12-01 at `72b3e5d3`, v0.4.0 on 2026-12-16 at `907c67e6`,
and v0.4.1 on 2026-12-20 at `93bad890`; release notes are in `CHANGELOG.md`.
See the [route-B VM record](./docs/dev/suspension-vm-route-b-line.md) and the
[post-VM performance record](./docs/dev/post-vm-performance-line.md) for the
completed port, performance line and v0.4.1 gates. Since v0.4.1, more than
fifty commits have landed on `main` without a new tag.

## Current state (2027-01-02)

Retention line closed 2027-01-01 under the user-approved named-route scope
(per-route ownership rule, local contracts on each changed boundary).
Triage ruling 2027-01-01: retention expansion and seven-protocol/catalog
certification closed; optional host pin API deferred pending a concrete host
need; Q5 wide shared-value `Part` copy archived and closed, `ReplaceAt`
canonical-view cache archived and deferred; Q1 CLI default switch closed (CLI
default stays unchanged, `--ordered-output` opt-in); remaining code-hygiene
production splits closed (`vm/machine/run.rs` stays the temporary exception);
binary v1 snapshots landed, C generator abandoned and trusted-leaf
version-bump refresh closed as no action. MapAt positional/`All` Association
values fixed `b8f0e4d1` under the user's 2027-01-01 waiver (ruling
`.temp/cleanup/director-mapat-round3-ruling.md`). Task D's first production
slice landed `4d262528` under the 2027-01-01 design/rulings (registration bool
clear and release 16-CGU partition drift waived; kernel-only scope,
HostSession/stdlib legacy). Standard-installation coverage landed `b19a73c5`
under the 2027-01-02 design/rulings and unified waivers (one-time construction
costs, admission store, matching-id and allocator-only residuals; fresh
standard installs armed, dirty/replay/restore legacy; independent gate
workspace 5,724/0/65 each mode, no-default oracle 596/0, no-default stdlib
1,407/0/53; all 166 Pending/zero certified). Incremental compilation (E) is
queued for a later ruling.

## Open work

### Task D — Incremental construction expansion

- Route B approved 2026-12-25: split growth during construction from
  cross-guest retention; a proven P live-source bound is a weaker disposition,
  not strict admission. Trust boundary is canonical installed guest routes
  plus supported in-tree native reentry; arbitrary direct host calls separate.
- First tranche steps 0-3 settled test-only (`0420cbe4`, `0e5b5545`,
  `cce2bc7e`, `054afc9f`): 166-row construction index (G 64, V? 57, T? 14,
  B? 26, D? 2, Q? 3), test-only growth recorder and negative controls, and a
  private `Extract` const-generic pilot.
- First production slice landed `4d262528` (2027-01-01 design/rulings):
  checks the position plan, live result and transfer for armed two-argument
  `Extract` on a plain list with singleton positive paths or an empty list.
  Only fresh VM Build calls with the untouched kernel registration qualify.
- Standard-installation coverage landed `b19a73c5` (2027-01-02 design/rulings):
  first fresh standard install on `Session::with_config`, HostSession/CLI
  build and reset with core enabled, and untouched stock qualifies; prior
  admitted or ticketed requests, dirty or repeated installs, Extract writes,
  registration replay and binary import/restore keep legacy. The sole new
  hidden method is `prepare_standard_core`; private `request_admitted` fits
  existing Session padding (2,336 B); an interned-id veto handles unrelated
  armed heads. See [measured scope](docs/dev/incremental-declarations.md#first-production-slice-for-extract).
  Independent gate 2027-01-02: workspace both modes 5,724/0/65 each +
  no-default oracle 596/0 + no-default stdlib 1,407/0/53; focused tests
  82/mode; deterministic cost/stack tables verified.
- All 166 `Incremental` declarations remain Pending, zero certified.
  Other shapes, diagnostics and retries remain open; broader coverage beyond
  the first standard installation remains unscoped. The retention inventory
  and ownership boundaries are unchanged.
- Local-contract/inventory discipline: any `.rs` or oracle edit stales the 68
  local-contract fingerprints (context covers all `crates/**`). Refresh order:
  all `.rs`/oracle edits -> regenerate local contracts LAST -> promoted
  certificates in both feature modes -> verified incremental pins.

### Closed-line constraints (no active work)

- Saved native `FoldList` retained-cursor scope (`4d6b38b8`) stands; rev7
  waivers stand (initial P0 construction, freeze insertion transaction,
  resuming-queue append, per-step request operand transients, other eleven
  prepared handlers, displaced-caller gap); hidden retained-cursor APIs
  remain a trusted in-tree driver boundary.

### Queued after D

- Incremental compilation: carried as next-tag work; no scope or design note
  recorded yet; 2-4 days for scope and design first.

## Work estimates (2027-01-01)

Rough active-day ranges for director plus worker time, excluding quota
interruptions. Historical measurements are in git history at `d676c334`.

- Task D expansion: first tranche, first production slice and
  standard-installation coverage done; remaining shapes/declarations remain
  unscoped; the design report's route groups total 48-88 review units,
  overlapping retention and not repriced.
- Incremental compilation: unscoped; 2-4 days for scope and design first.

## Standing engineering debt

- Deep `Expr` trees constructed directly through the Rust API can overflow the native stack on drop.
  Three iterative `Drop` designs regressed the hot path by
  20-50% and were rejected. Keep the host limitation documented in
  [docs/host-embedding-and-hardening.md](./docs/host-embedding-and-hardening.md).

## Known environment-dependent test failures

Baseline measured 2026-12-04 (this host, `RUST_TEST_THREADS=8`, `-j8`):
**4,297 passed / 0 failed / 67 ignored**. The six `retention_closure` entries
excluded from that baseline now pass. Latest full suite 2027-01-02
(standard-installation coverage `b19a73c5`): **5,724 passed / 0 failed /
65 ignored** in each `--workspace` mode (82 targets; one nested child
excluded), standalone no-default oracle **596/0**, standalone no-default
stdlib **1,407/0/53** (ruling
`.temp/cleanup/director-incremental-standard-install-ruling.md`). No
environment-dependent failure is currently known. Compare by test name, not
by count.

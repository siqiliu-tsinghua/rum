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
`.temp/cleanup/director-mapat-round3-ruling.md`). Next: task D — Incremental
construction expansion, introduced and awaiting the user's scope/origin-marker
ruling before dispatch. Incremental compilation (E) queued for a later ruling.
All pushed; tree clean.

## Open work

### Task D — Incremental construction expansion (next; awaiting ruling)

- Route B approved 2026-12-25: split growth during construction from
  cross-guest retention; a proven P live-source bound is a weaker disposition,
  not strict admission. Trust boundary is canonical installed guest routes
  plus supported in-tree native reentry; arbitrary direct host calls separate.
- First tranche steps 0-3 settled test-only (`0420cbe4`, `0e5b5545`,
  `cce2bc7e`, `054afc9f`): 166-row construction index (G 64, V? 57, T? 14,
  B? 26, D? 2, Q? 3), test-only growth recorder and negative controls, and a
  private `Extract` const-generic pilot. All 166 `Incremental` declarations
  remain Pending, zero certified; no production charging, contract, ABI or
  public API change.
- Expansion needs a ruling on the origin-marker mechanism: a production
  selector must attest original initial-kernel registration and reject
  replacement or copied handlers; this needs new private storage or an enum
  variant (outside the approved tranche), must not confer VM permission or
  change generations, and must have zero default cost. Also pending: whether
  the pilot's position-plan allocation (allocated before reserve, not charged)
  is in scope, and retention alignment. See
  `docs/dev/incremental-declarations.md`,
  `.temp/cleanup/incremental-declarations-report.md` and
  `.temp/cleanup/incremental-declarations-review.md`.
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

- Task D expansion: first tranche done; origin-marker design and a first
  production slice need scoping after the ruling; the design report's route
  groups total 48-88 review units, overlapping retention and not repriced.
- Incremental compilation: unscoped; 2-4 days for scope and design first.

## Standing engineering debt

- Deep `Expr` trees constructed directly through the Rust API can overflow the native stack on drop.
  Three iterative `Drop` designs regressed the hot path by
  20-50% and were rejected. Keep the host limitation documented in
  [docs/host-embedding-and-hardening.md](./docs/host-embedding-and-hardening.md).

## Known environment-dependent test failures

Baseline measured 2026-12-04 (this host, `RUST_TEST_THREADS=8`, `-j8`):
**4,297 passed / 0 failed / 67 ignored**. The six `retention_closure` entries
excluded from that baseline now pass. Latest full suite 2027-01-01 (MapAt
`b8f0e4d1`): **5,639 passed / 0 failed / 65 ignored** (workspace 83 result
lines 5,626/0/65 + serial 12+1+1, no-default oracle 593/0, no-default stdlib
1,375/0/53; ruling `.temp/cleanup/director-mapat-round3-ruling.md`). No
environment-dependent failure is currently known. Compare by test name, not
by count.

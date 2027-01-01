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
version-bump refresh closed as no action. Active task: MapAt positional/`All`
Association values. Incremental construction expansion and incremental
compilation are queued for a later ruling. All pushed; tree clean.

## Open work

### MapAt positional/All Association (active)

- Defect: positional/`All` Association selections wrap the stored `Rule`
  instead of mapping values: `MapAt[f, <|x->1, y->2|>, 1]` must give
  `<|x->f[1], y->2|>`, and `All` maps values while keeping `RuleDelayed`
  bodies and callbacks inert. Keyed/List/held-update controls stay unchanged.
- Prior candidates archived: round 1
  (`.temp/cleanup/small-followup-mapat-assoc-archive/`, 27 files, patch
  `b3623ded…`) fixed semantics and targets but regressed unchanged
  `map-miss-1024` +8.62%/+8.13% Ir (1,024 extra canonical hash calls) and
  same-tier neighbors; round 2
  (`.temp/cleanup/mapat-association-redesign-archive/`, 29 files, patch
  `d8e5d129…`) stopped before measurement at release `.text` +64,512 B
  (> 60,000 B / 60 KiB limit).
- Bounded redesign: no extra canonical hash work on unchanged misses;
  release `.text` growth <= 60,000 B (3x ~20 KiB estimate); no default-path
  cost, new module, dependency, unsafe, forced layout or tuning; stop for a
  waiver ruling if the instruction gate still fails.
- Local-contract/inventory discipline: any `.rs` or oracle edit stales the
  68 local-contract fingerprints (context covers all `crates/**`). Refresh
  order: all `.rs`/oracle edits -> regenerate local contracts LAST ->
  promoted certificates in both feature modes -> verified incremental pins.

### Closed-line constraints (no active work)

- Saved native `FoldList` retained-cursor scope (`4d6b38b8`) stands; rev7
  waivers stand (initial P0 construction, freeze insertion transaction,
  resuming-queue append, per-step request operand transients, other eleven
  prepared handlers, displaced-caller gap); hidden retained-cursor APIs
  remain a trusted in-tree driver boundary.

### Queued for a later ruling

- Incremental construction expansion: first tranche steps 0-3 settled
  (`0420cbe4`, `0e5b5545`, `cce2bc7e`, `054afc9f`), test-only; all 166
  `Incremental` declarations remain Pending, zero certified; no production
  charging, contract, ABI or public API change. Expansion awaits the
  origin-marker ruling and retention alignment; see
  `docs/dev/incremental-declarations.md`.
- Incremental compilation: carried as next-tag work; no scope or design note
  recorded yet; 2-4 days for scope and design first.

## Work estimates (2027-01-01)

Rough active-day ranges for director plus worker time, excluding quota
interruptions. Historical measurements are in git history at `d676c334`.

- MapAt bounded redesign: 1-3 active days for the design round, tests and
  gate; stop at size or instruction limits without tuning.
- Incremental construction expansion: first tranche done; full coverage
  awaits the origin-marker ruling and retention alignment, not repriced.
- Incremental compilation: unscoped; 2-4 days for scope and design first.

## Standing engineering debt

- Deep `Expr` trees constructed directly through the Rust API can overflow the native stack on drop.
  Three iterative `Drop` designs regressed the hot path by
  20-50% and were rejected. Keep the host limitation documented in
  [docs/host-embedding-and-hardening.md](./docs/host-embedding-and-hardening.md).

## Known environment-dependent test failures

Baseline measured 2026-12-04 (this host, `RUST_TEST_THREADS=8`, `-j8`):
**4,297 passed / 0 failed / 67 ignored**. The six `retention_closure` entries
excluded from that baseline now pass. Latest full suite 2027-01-01:
**5,639 passed / 0 failed / 65 ignored** (split workspace + serial compiler
oracles; see `.temp/cleanup/director-host-alias-lend-ruling.md`). No
environment-dependent failure is currently known. Compare by test name, not
by count.

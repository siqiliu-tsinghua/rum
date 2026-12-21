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
- Remaining audit-adjacent details: the 165 `Incremental` declarations, the
  call-cache count-vs-bytes bound, the 1,668 unattributed bytes, and the
  doc/code inconsistencies.
- Phase 2.4: remove the tests' dependency on untracked `.temp/` artifacts
  (the reproducibility debt behind most baseline reds).

### Suspension, retention and profiler follow-ups

- E2 remains open after the route-B VM port; G13's remaining per-frame steps
  (S10–S54, F1–F23, R) are superseded by that port.
- Retention line: resume at E0, then Q3, Q1/Q2/Q4/Q5; 13 regions / 195
  declarations. The fingerprint certification layer was removed on
  2026-11-30; rebuild it from git when the line resumes.
- LP655/LP656: the direct test entries do not start a root logical call; the
  production host path is covered by lp03–lp05. Re-enable after the profiler
  root-context fix.

### Tooling, hygiene and maintenance

- LP/typed-slot meta-layer (~7 MiB): user ruling 2026-12-01 — keep until after
  v0.4.0; the trim is now due (v0.4.0 and v0.4.1 have shipped), keeping the E1
  oracle core.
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
- Doc/code inconsistencies: 0.5-1 day.
- Phase 2.4 `.temp/` test dependency removal: 0.5-2 days.
- LP655/LP656 root-context fix: 1-2 days.
- The 1,668 unattributed bytes: 1-2 days.
- Call-cache count-vs-bytes bound: 1-3 days.
- Retention startup (E0 copies plus fingerprint-layer rebuild from git):
  2-4 days.
- LP/typed-slot meta-layer trim (~7 MiB, keep the E1 oracle core): 3-7 days.
- E2 typed result boundary: 3-8 days.
- Q1/Q2/Q4/Q5: 4-8 days.
- The 165 `Incremental` declarations: 5-15 days.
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
depend on uncommitted `.temp/` artifacts, profiler environment variables, or a
rustc oracle; do not chase them unless the task is about them. Compare by test
name, not by count.

- `rum-stdlib` lib: `tests::retention_closure::census::tests::production_rejection_census_is_complete`, `tests::retention_closure::compiler_oracle::compiler_oracle_agrees_with_resolution_claims`, `tests::retention_closure::compiler_oracle::corpus::census_constructor_resolutions_are_compiler_observed`, `tests::retention_closure::compiler_oracle::exact::exact_types_and_constructor_claims_match_rustc`, `tests::retention_closure::compiler_oracle::methods::inherent_method_claims_match_rustc`, `tests::retention_closure::production_obligations_are_exact`

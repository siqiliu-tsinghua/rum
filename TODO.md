# TODO

Active work only; history is in git. The 2026-11-30 overhaul replaced the
brief/gate process with a direct workflow (`docs/dev/overhaul-plan-2026-11-30.md`).
v0.3.0 was tagged 2026-12-01 at `72b3e5d3`, v0.4.0 on 2026-12-16 at `907c67e6`,
and v0.4.1 on 2026-12-20 at `93bad890`;
release notes are in `CHANGELOG.md`. See the
[route-B VM record](./docs/dev/suspension-vm-route-b-line.md) for the port
and v0.4.0 release gate.

## Active line — post-VM performance line (ruled 2026-12-17, target v0.4.1)

PVM1–PVM32 landed. All real walker-referenced regressions are closed.
Only two labels remained persistently positive in the final walker panel:
`table-iterator-pair-list` (+3.56%, paired Ir −4.74%, layout) and
`module-retained-gensym-gc-batch` (+0.12%, GC/allocator noise). The
[post-VM performance record](./docs/dev/post-vm-performance-line.md) has the
full per-PVM history, final gate and measurements.

v0.4.1 was tagged (annotated, pushed) at `93bad890` on 2026-12-20.
Release prep: workspace version 0.4.1 (`Cargo.toml`, ten workspace crate
version lines in `Cargo.lock`), `CHANGELOG.md` 0.4.1 entry, and five updated
substrate fingerprint cells in `retention_closure/inventory/leaves.tsv`
(`fnv1a64:6310f2a19c15de82` -> `fnv1a64:56725a5cf03cedae`).
Release gate REL041 (20 min 16 s): `cargo fmt --check` and
`cargo check --locked --offline --workspace --all-targets` green with no
warnings; workspace 4,789/0/67 (74 targets, 9 native ZeroMQ tests) with
name review clean against gate32. Full oracle 532/0/0; pinned obligations,
leaves and inventory tests green. No OOM or signal. Stage E, snapshot
format and incremental compilation remain next-tag work; the LP/typed-slot
meta-layer trim follows v0.4.0 per the 2026-12-01 ruling.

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

## Later (v0.4+)

- G13's remaining per-frame steps (S10–S54, F1–F23, R) are superseded by the
  route-B VM port (user ruling 2026-12-01); E2 remains open.
- Retention line: resume at E0, then Q3, Q1/Q2/Q4/Q5; 13 regions / 195
  declarations. The fingerprint certification layer was removed on
  2026-11-30; rebuild it from git when the line resumes.
- Process-level symbol table and the binary snapshot format.
- Phase 2.4: remove the tests' dependency on untracked `.temp/` artifacts
  (the reproducibility debt behind most baseline reds).
- Remaining audit-adjacent details: the 165 `Incremental` declarations, the
  call-cache count-vs-bytes bound, the 1,668 unattributed bytes, and the
  doc/code inconsistencies.
- LP655/LP656: the direct test entries do not start a root logical call; the
  production host path is covered by lp03–lp05. Re-enable after the profiler
  root-context fix.
- LP/typed-slot meta-layer (~7 MiB): user ruling 2026-12-01 — keep until after
  v0.4.0, because the losses data is the Phase 4 decision evidence; trim the
  frozen line's apparatus then, keeping the E1 oracle core.
- The trusted-leaf fingerprint in `retention_closure/inventory/leaves.tsv`
  includes `Cargo.lock`; a workspace version bump refreshes five rows.
- Code hygiene (2026-12-20): 1,774 `.rs` files / 453,712 lines; 547 ≥10k,
  147 ≥20k, 12 >35k characters (7 non-test, 5 test-like). Of 853 test-like
  files, 109 ≥15k, 18 ≥25k, 3 >45k. Follow the
  [split plans and exceptions](./docs/dev/code-hygiene-split-plans.md):
  tests first, then the seven non-test files; assess 20–35k on touch.

# TODO

Active work only; history is in git. The 2026-11-30 overhaul replaced the
brief/gate process with a direct workflow; the directive is `rum-plan-v2.md`
(working-tree copy).

## Overhaul queue (2026-11-30)

- [x] Phase 1 rules: `CLAUDE.md` + `AGENTS.md` (`2851dd81`).
- [x] Phase 1 process-doc removal, link fixes, and the backup branch
  `archive/g15-cm-2026-11-28` at `d676c334`.
- [x] Phase 1 `TODO.md` rewrite (this file).
- [ ] Phase 2.2: revert `crates/` to `e66e8531~1` (4 commits, 221 files,
  39 orphan files) with `git restore --source=e66e8531~1 --staged
  --worktree crates/`; the four zero checks must hold. **Blocked on the
  director mod unload**: its commit guard demands a brief for a `crates/`
  commit and is still loaded in this session; restart the session after the
  Phase 1 commit, then revert.
- [ ] Phase 2.3: strip the CM1–CM3 test layer and the retired scripts
  (`campaign-gate.py`, `director-gate.py`, `dispatch-brief.sh`, `report.py`,
  `probe-build.py`, `perf-panel.py`, `tools/perf-panel/`); needs the user's
  confirmation.
- [ ] Phase 3: `v0.3.0` as below.
- [ ] Phase 4: the user chooses the suspension architecture (see Later).

## Standing engineering debt

- Deep `Expr` trees constructed directly through the Rust API can overflow the
  native stack on drop. Three iterative `Drop` designs regressed the hot path by
  20-50% and were rejected. Keep the host limitation documented in
  [docs/host-embedding-and-hardening.md](./docs/host-embedding-and-hardening.md).

## Known environment-dependent test failures

Baseline measured on the reverted tree (2026-11-29, Debian, 8 cores, 15 GiB,
`cargo test --workspace -j6 --no-fail-fast -- --test-threads=6`): 4,312
passed / 21 failed / 65 ignored; `cm_receipts_exact` appears twice in the
output, so 20 unique tests. These fail on `d676c334` too. They depend on
uncommitted `.temp/` artifacts, profiler environment variables, or a rustc
oracle; do not chase them unless the task is about them. Compare by test name,
not by count.

- `rum-host` `tests/lp03_phase_rows.rs`: `lp03_adopted_phases_are_exact_in_completed_and_resumed_runs`, `lp658_host_eval_reset`, `lp658_host_resume_reset`
- `rum-host` `tests/lp04_definition_rows.rs`: `lp04_adopted_definition_rows_are_exact_in_completed_and_resumed_runs`
- `rum-host` `tests/lp05_assignment_rows.rs`: `lp05_adopted_assignment_rows_are_exact_in_completed_and_resumed_runs`
- `rum-runtime` lib: `runtime::profiling::logical::control_tests::lp655_root_context_falsifier`, `runtime::profiling::logical::control_tests::lp656_public_root_context_falsifier`
- `rum-stdlib` lib: `tests::retention_closure::census::tests::production_rejection_census_is_complete`, `tests::retention_closure::compiler_oracle::compiler_oracle_agrees_with_resolution_claims`, `tests::retention_closure::compiler_oracle::corpus::census_constructor_resolutions_are_compiler_observed`, `tests::retention_closure::compiler_oracle::exact::exact_types_and_constructor_claims_match_rustc`, `tests::retention_closure::compiler_oracle::methods::inherent_method_claims_match_rustc`, `tests::retention_closure::local::oracle::local_probe_claims_match_stable_rustc`, `tests::retention_closure::local::production::local_production_acceptance`, `tests::retention_closure::local::promotion_tests::production_inventory_rejects_removed_redirected_stale_and_omitted_evidence`, `tests::retention_closure::local::promotion_tests::production_promotion_cannot_launder_consumers_or_runtime_domain`, `tests::retention_closure::local::reads::oracle::local_option_read_claims_match_stable_rustc`, `tests::retention_closure::production_obligations_are_exact`
- `rum-stdlib` `tests/suspension_oracle.rs`: `oracle::obligations::execution_tests::cm_p0543_receipts_exact`, `oracle::obligations::execution_tests::cm_receipts_exact` (may exceed 20 minutes; time out as a baseline item)

## v0.3.0

Release on a bounded list; the tag needs the user's approval. The 2026-09-02
audit's two fixed items (memory-cap sampling gap, timeout lost while waiting
for input) belong in `CHANGELOG.md`; do not re-list them as open.

1. **Jupyter JSON depth limit (MEDIUM-HIGH).**
   `crates/rum-jupyter/src/json_support.rs:61` (`parse_value` /
   `parse_object` / `parse_array` recurse without a bound). Add a depth limit
   aligned with `MAX_JSON_DEPTH = 256` in `crates/rum-stdlib/src/json.rs:11`;
   add a unit test that a too-deep payload is rejected (do not actually
   exhaust the stack).
2. **Jupyter signature policy (LOW).** `crates/rum-jupyter/src/connection.rs:124-129`
   silently disables verification when the key or scheme is unrecognized.
   Refuse to start on an unknown scheme; keep an empty key as the protocol's
   "no signature" but warn. Switch `transport/codec/validation.rs:45,51` to a
   constant-time comparison. Add tests.
3. **`$Context` across requests (LOW).** Decide in the docs whether
   `$Context` is per-request or per-session, then implement and add a
   regression test for the request after a terminated one.
4. **`restore_from_bytes` consequences (LOW).** Document that restoring
   untrusted bytes executes them under the session's capability policy: a
   sandboxed session refuses the governed part, an unrestricted one does not.
   Update the rustdoc and `docs/host-embedding-and-hardening.md`.
5. **Threat-model section (3 critiques).** Add a "Threat-model boundary"
   section to `docs/host-embedding-and-hardening.md`: which state is
   per-request vs per-session; the bundled Jupyter kernel is a host with full
   permissions and no per-cell timeout or memory cap; the gap between the
   modeled memory cap and the host RSS watchdog is a known limitation for
   v0.4.

Release steps: update `CHANGELOG.md` `[Unreleased]` from `v0.2.0`; set
`[workspace.package] version = "0.3.0"`; `cargo fmt --check`; the workspace
suite against the baseline above (no new failures by name); commit, push, and
tag `v0.3.0` after the user approves.

## Later (v0.4+)

- G13 S10–S54, F1–F23, R; E2.
- Retention line: resume at E0, then Q3, Q1/Q2/Q4/Q5; 13 regions / 195
  declarations.
- Process-level symbol table and the binary snapshot format.
- Phase 2.4: remove the tests' dependency on untracked `.temp/` artifacts
  (the reproducibility debt behind most baseline reds).
- Remaining audit-adjacent details: the 165 `Incremental` declarations, the
  call-cache count-vs-bytes bound, the 1,668 unattributed bytes, and the
  doc/code inconsistencies.
- Phase 4: the suspension architecture choice — route A (worker thread +
  channel, drop the frames; gives up Layer C), route B (bytecode VM), or
  freeze+refuse (keep the working frames, refuse non-resumable
  `InputRequired` instead of losing the continuation).

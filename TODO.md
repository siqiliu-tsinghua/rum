# TODO

Active work only; history is in git. The 2026-11-30 overhaul replaced the
brief/gate process with a direct workflow; the directive is `rum-plan-v2.md`
(working-tree copy).

## Overhaul queue (2026-11-30)

- [x] Phase 1 rules: `CLAUDE.md` + `AGENTS.md` (`2851dd81`).
- [x] Phase 1 process-doc removal, link fixes, and the backup branch
  `archive/g15-cm-2026-11-28` at `d676c334`.
- [x] Phase 1 `TODO.md` rewrite (this file).
- [x] Phase 2.2: `crates/` reverted to `e66e8531~1` (`4e161e3a`; 39 D /
  182 M); the four zero checks hold; workspace 4,323 / 10 / 65, 0 new by name.
- [x] Phase 2.3: CM1–CM3 stripped (3,034 D + 15 M; `crates/` equals
  `85fdf7cb~1` except the regenerated `local-contracts.tsv` fingerprints);
  the six brief/gate scripts and `tools/perf-panel/` removed. Post-strip
  workspace: **4,261 / 12 / 61**, 0 new by name (12 unique, all baseline).
- [ ] Phase 3: `v0.3.0` as below.
- [ ] Phase 4: the user chooses the suspension architecture (see Later).

## Standing engineering debt

- Deep `Expr` trees constructed directly through the Rust API can overflow the
  native stack on drop. Three iterative `Drop` designs regressed the hot path by
  20-50% and were rejected. Keep the host limitation documented in
  [docs/host-embedding-and-hardening.md](./docs/host-embedding-and-hardening.md).

## Known environment-dependent test failures

Baseline measured on the post-Phase 2.3 tree (2026-11-30, this host,
`RUST_TEST_THREADS=8`, `-j8`): 4,261 passed / 12 failed / 61 ignored; 12
unique failing tests, all in the list below. The two
`oracle::obligations::execution_tests::cm_*` entries left with the CM1–CM3
strip, so the conservative list is 18 names. They depend on uncommitted
`.temp/` artifacts, profiler environment variables, or a rustc oracle; do not
chase them unless the task is about them. Compare by test name, not by count.

- `rum-host` `tests/lp03_phase_rows.rs`: `lp03_adopted_phases_are_exact_in_completed_and_resumed_runs`, `lp658_host_eval_reset`, `lp658_host_resume_reset`
- `rum-host` `tests/lp04_definition_rows.rs`: `lp04_adopted_definition_rows_are_exact_in_completed_and_resumed_runs`
- `rum-host` `tests/lp05_assignment_rows.rs`: `lp05_adopted_assignment_rows_are_exact_in_completed_and_resumed_runs`
- `rum-runtime` lib: `runtime::profiling::logical::control_tests::lp655_root_context_falsifier`, `runtime::profiling::logical::control_tests::lp656_public_root_context_falsifier`
- `rum-stdlib` lib: `tests::retention_closure::census::tests::production_rejection_census_is_complete`, `tests::retention_closure::compiler_oracle::compiler_oracle_agrees_with_resolution_claims`, `tests::retention_closure::compiler_oracle::corpus::census_constructor_resolutions_are_compiler_observed`, `tests::retention_closure::compiler_oracle::exact::exact_types_and_constructor_claims_match_rustc`, `tests::retention_closure::compiler_oracle::methods::inherent_method_claims_match_rustc`, `tests::retention_closure::local::oracle::local_probe_claims_match_stable_rustc`, `tests::retention_closure::local::production::local_production_acceptance`, `tests::retention_closure::local::promotion_tests::production_inventory_rejects_removed_redirected_stale_and_omitted_evidence`, `tests::retention_closure::local::promotion_tests::production_promotion_cannot_launder_consumers_or_runtime_domain`, `tests::retention_closure::local::reads::oracle::local_option_read_claims_match_stable_rustc`, `tests::retention_closure::production_obligations_are_exact`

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
- Refresh `crates/rum-stdlib/src/tests/retention_closure/inventory/
  promoted.tsv` against the post-strip fingerprint context: the three
  `retention_closure::local` reds (`local_production_acceptance` and the two
  promotion tests) are in the baseline but were green at Phase 2.2; the strip
  changed the context and the promoted certificates still carry CM-era strings.
  This is an inventory refresh, not a product regression.
